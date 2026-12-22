use super::*;

fn container(fill: u8, len: usize) -> Vec<u8> {
    let mut c = vec![fill; len];
    c[..4].copy_from_slice(b"DXBC");
    c[24..28].copy_from_slice(&(len as u32).to_le_bytes());
    c
}

fn packed(container: &[u8]) -> Vec<u8> {
    let mut z = flate2::write::DeflateEncoder::new(vec![], flate2::Compression::default());
    z.write_all(container).unwrap();
    let z = z.finish().unwrap();
    let n = (z.len() + 12) as u32;
    let mut out = b"SGD5\0".to_vec();
    out.extend(n.to_le_bytes());
    out.extend(PACKED);
    out.extend(n.to_le_bytes());
    out.extend((container.len() as u32).to_le_bytes());
    out.extend(z);
    out
}

fn hash_field(container: &[u8]) -> [u8; 8] {
    let hex = blake3::hash(container).to_hex()[..16].to_owned();
    u64::from_str_radix(&hex, 16).unwrap().to_le_bytes()
}

/// A list with one compute pipeline per container.
fn list(shaders: &[&[u8]]) -> Vec<u8> {
    let mut p = 0u32.to_le_bytes().to_vec();
    p.extend((shaders.len() as u32).to_le_bytes());
    for s in shaders {
        p.extend([1, 5]);
        p.extend(hash_field(s));
        p.extend(NO_STATE.to_le_bytes());
        p.push(1);
    }
    let mut z = flate2::write::ZlibEncoder::new(vec![], flate2::Compression::default());
    z.write_all(&p).unwrap();
    let mut out = MASTER_TAG.to_vec();
    out.extend((p.len() as u32).to_le_bytes());
    out.extend(z.finish().unwrap());
    out
}

struct Setup {
    dir: tempfile::TempDir,
}
impl Setup {
    fn new(shaders: &[&[u8]]) -> Result<Self> {
        let dir = tempfile::tempdir()?;
        fs::create_dir_all(dir.path().join(LISTS))?;
        fs::create_dir_all(dir.path().join("game"))?;
        fs::write(dir.path().join(LISTS).join(MASTER), list(shaders))?;
        fs::write(
            dir.path().join(LISTS).join(KEY_LISTS[0]),
            "00112233445566778899aabbccddeeff\n",
        )?;
        Ok(Self { dir })
    }
    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }
    fn plant(&self, cancel: bool) -> Result<Added> {
        plant(
            self.dir.path(),
            Path::new("no-engine.exe"),
            &self.path("game"),
            &self.path("pipelines"),
            &AtomicBool::new(cancel),
            || {},
        )
    }
}

#[test]
fn a_new_cache_gets_the_listed_pipelines_with_shaders_from_the_game() -> Result<()> {
    let (a, b, c) = (container(1, 400), container(2, 300), container(3, 200));
    let s = Setup::new(&[&a, &b, &c])?;
    let mut archive = b"junk".to_vec();
    archive.extend(packed(&a));
    fs::write(s.path("game/shaders.rpf"), archive)?;
    let mut exe = b"MZ padding".to_vec();
    exe.extend(&b);
    exe.extend(b"tail");
    fs::write(s.path("game/title.exe"), exe)?;
    // `c` is in no game file, as with another build of the game.
    assert_eq!(
        s.plant(false)?,
        Added {
            pipelines: 2,
            shaders: 2,
            unknown: 1
        }
    );
    let shaders = fs::read(s.path("pipelines").join(SHADERS))?;
    let (at, whole) = records(&shaders, SHADERS_TAG)?;
    assert_eq!(whole, shaders.len() as u64);
    let held: BTreeSet<&[u8]> = at.into_iter().map(|r| &shaders[r]).collect();
    assert_eq!(held, BTreeSet::from([a.as_slice(), b.as_slice()]));
    let recipes = fs::read(s.path("pipelines").join(RECIPES))?;
    let (at, _) = records(&recipes, RECIPES_TAG)?;
    assert_eq!(at.len(), 2);
    for r in at {
        let body = &recipes[r];
        // One compute shader and no graphics state.
        assert_eq!((body.len(), body[0], body[1], body[10]), (11, 1, 5, 0));
    }
    assert!(s.path("pipelines").join(KEY_LISTS[0]).is_file());
    Ok(())
}

#[test]
fn a_canceled_or_unlisted_run_writes_nothing() -> Result<()> {
    let a = container(1, 400);
    let s = Setup::new(&[&a])?;
    fs::write(s.path("game/shaders.rpf"), packed(&a))?;
    assert_eq!(s.plant(true)?, Added::default());
    assert!(!s.path("pipelines").join(RECIPES).exists());
    fs::remove_file(s.path(LISTS).join(MASTER))?;
    assert_eq!(s.plant(false)?, Added::default());
    assert!(!s.path("pipelines").join(RECIPES).exists());
    Ok(())
}

#[test]
fn a_damaged_list_is_refused() -> Result<()> {
    let a = container(1, 400);
    let good = list(&[&a]);
    assert_eq!(decode(&good)?.len(), 1);
    for bad in [&good[..good.len() - 6], b"VICPSOS1".as_slice(), &[]] {
        assert!(decode(bad).is_err());
    }
    let mut torn = good;
    torn[8] ^= 1;
    assert!(decode(&torn).is_err());
    Ok(())
}

#[test]
fn appending_drops_a_torn_tail_and_keeps_whole_records() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join(SHADERS);
    append(&path, SHADERS_TAG, 0, [b"one".as_slice()].into_iter())?;
    let mut torn = fs::read(&path)?;
    let whole = torn.len() as u64;
    torn.extend(99u32.to_le_bytes());
    torn.extend(b"cut");
    fs::write(&path, &torn)?;
    assert_eq!(records(&torn, SHADERS_TAG)?.1, whole);
    append(&path, SHADERS_TAG, whole, [b"two".as_slice()].into_iter())?;
    let data = fs::read(&path)?;
    let (at, end) = records(&data, SHADERS_TAG)?;
    assert_eq!(end, data.len() as u64);
    let items: Vec<&[u8]> = at.into_iter().map(|r| &data[r]).collect();
    assert_eq!(items, [b"one".as_slice(), b"two"]);
    Ok(())
}
