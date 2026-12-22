//! Pipelines to prepare on a PC where the game has not been played yet.
//!
//! A release can carry `bin/pipelines`, written by `larp.exe catalog merge`:
//! the engine's `VICPSOS2` list, which names shaders by hash and holds none of
//! their bytes. The shaders themselves are taken from the player's own game
//! files, so what lands in the cache is what the game would have recorded.

use super::*;
use std::{
    collections::{BTreeSet, HashSet},
    io::{Read, Seek, SeekFrom, Write},
    sync::atomic::{AtomicBool, Ordering},
};

pub const LISTS: &str = "bin/pipelines";
const MASTER: &str = "master-recipes.vicpsos2";
const RECIPES: &str = "created-pipelines.bin";
const SHADERS: &str = "created-shaders.bin";
const KEY_LISTS: [&str; 2] = ["drawn-pipelines.txt", "quad-pipelines.txt"];
const RECIPES_TAG: &[u8; 8] = b"VICPSOS1";
const SHADERS_TAG: &[u8; 8] = b"VICPSHD1";
const MASTER_TAG: &[u8; 8] = b"VICPSOS2";
const NO_STATE: u16 = u16::MAX;
/// The engine's own limits.
const MAX_LIST: u64 = 64 << 20;
const MAX_PAYLOAD: u64 = 64 << 20;
const MAX_CONTAINER: usize = 64 << 20;
const MAX_GAME_FILE: u64 = 2 << 30;
/// Marks one packed container in the game's shader archive.
const PACKED: [u8; 4] = 0x000D_DCE7_u32.to_le_bytes();

/// One pipeline as the engine records it.
type Recipe = Vec<u8>;

struct Bytes<'a>(&'a [u8]);
impl<'a> Bytes<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let (head, rest) = self
            .0
            .split_at_checked(n)
            .context("Pipeline list is cut short")?;
        self.0 = rest;
        Ok(head)
    }
    fn u8(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }
    fn u16(&mut self) -> Result<u16> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into()?))
    }
    fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into()?))
    }
}

/// The recipes of a `VICPSOS2` list, in the engine's `VICPSOS1` encoding.
fn decode(file: &[u8]) -> Result<BTreeSet<Recipe>> {
    let mut at = Bytes(file);
    ensure!(at.take(8)? == MASTER_TAG, "Not a pipeline list");
    let size = u64::from(at.u32()?);
    ensure!(size <= MAX_PAYLOAD, "Pipeline list is too large");
    let mut payload = Vec::new();
    flate2::read::ZlibDecoder::new(at.0)
        .take(size + 1)
        .read_to_end(&mut payload)
        .context("Pipeline list is damaged")?;
    ensure!(payload.len() as u64 == size, "Pipeline list is damaged");
    let mut at = Bytes(&payload);
    let mut states = Vec::new();
    for _ in 0..at.u32()? {
        let n = at.u32()? as usize;
        states.push(at.take(n)?);
    }
    let mut out = BTreeSet::new();
    for _ in 0..at.u32()? {
        let count = at.u8()?;
        ensure!((1..=8).contains(&count), "Pipeline list is damaged");
        let mut body = vec![count];
        body.extend(at.take(usize::from(count) * 9)?);
        let state = at.u16()?;
        at.u8()?;
        body.push(u8::from(state != NO_STATE));
        if state != NO_STATE {
            body.extend(
                *states
                    .get(usize::from(state))
                    .context("Pipeline list is damaged")?,
            );
        }
        out.insert(body);
    }
    ensure!(at.0.is_empty(), "Pipeline list is damaged");
    Ok(out)
}

/// The shader hashes a recipe names, as the first eight digest bytes.
fn names(recipe: &[u8]) -> impl Iterator<Item = [u8; 8]> + '_ {
    // The engine reads the hash's hex digits as one number.
    recipe[1..1 + usize::from(recipe[0]) * 9]
        .as_chunks::<9>()
        .0
        .iter()
        .map(|c| u64::from_le_bytes(c[1..].try_into().expect("eight bytes")).to_be_bytes())
}

fn short(container: &[u8]) -> [u8; 8] {
    blake3::hash(container).as_bytes()[..8]
        .try_into()
        .expect("eight bytes")
}

fn word(data: &[u8], at: usize) -> Option<usize> {
    Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?) as usize)
}

/// Visits every shader container in a game file: packed records of the shader
/// archive, and containers stored as they are. Anything found by accident has
/// a hash nobody asks for.
fn containers(data: &[u8], mut visit: impl FnMut(&[u8])) {
    for at in memchr::memmem::find_iter(data, &PACKED) {
        let packed = (|| {
            let n = word(data, at.checked_sub(4)?)?;
            let size = word(data, at + 8)?;
            if word(data, at + 4)? != n || n < 12 || size > MAX_CONTAINER {
                return None;
            }
            Some((data.get(at + 12..at + n)?, size))
        })();
        let Some((packed, size)) = packed else {
            continue;
        };
        let mut out = Vec::new();
        if flate2::read::DeflateDecoder::new(packed)
            .take(size as u64 + 1)
            .read_to_end(&mut out)
            .is_ok()
            && out.len() == size
        {
            visit(&out);
        }
    }
    for at in memchr::memmem::find_iter(data, b"DXBC") {
        if let Some(size) = word(data, at + 24)
            && (32..=MAX_CONTAINER).contains(&size)
            && let Some(raw) = data.get(at..at + size)
        {
            visit(raw);
        }
    }
}

/// Files of the game, the ones that hold shaders first.
fn game_files(dir: &Path) -> Vec<PathBuf> {
    fn walk(dir: &Path, depth: u32, out: &mut Vec<(u8, u64, PathBuf)>) {
        for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() && depth < 8 {
                walk(&path, depth + 1, out);
            } else if kind.is_file()
                && let Ok(size) = entry.metadata().map(|m| m.len())
                && size <= MAX_GAME_FILE
            {
                let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
                let rank = if name.contains("shader") {
                    0
                } else if name.ends_with(".exe") {
                    1
                } else {
                    2
                };
                out.push((rank, size, path));
            }
        }
    }
    let mut out = vec![];
    walk(dir, 0, &mut out);
    out.sort();
    out.into_iter().map(|(_, _, path)| path).collect()
}

/// The records of an engine list, and where the whole ones end.
fn records(file: &[u8], tag: &[u8; 8]) -> Result<(Vec<std::ops::Range<usize>>, u64)> {
    if file.is_empty() {
        return Ok((vec![], 0));
    }
    ensure!(file.starts_with(tag), "Unknown shader cache list");
    let (mut out, mut at) = (vec![], 8);
    while let Some(n) = word(file, at)
        && let Some(end) = (at + 4).checked_add(n)
        && end <= file.len()
    {
        out.push(at + 4..end);
        at = end;
    }
    Ok((out, at as u64))
}

/// Adds records behind the whole ones. A write that is cut short leaves a torn
/// last record, which the engine and [`records`] drop.
fn append<'a>(
    path: &Path,
    tag: &[u8; 8],
    whole: u64,
    items: impl Iterator<Item = &'a [u8]>,
) -> Result<()> {
    let mut file = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)?;
    file.set_len(whole)?;
    file.seek(SeekFrom::End(0))?;
    let mut out = std::io::BufWriter::with_capacity(1 << 20, file);
    if whole == 0 {
        out.write_all(tag)?;
    }
    for item in items {
        out.write_all(&u32::try_from(item.len())?.to_le_bytes())?;
        out.write_all(item)?;
    }
    out.into_inner().map_err(|e| e.into_error())?.sync_all()?;
    Ok(())
}

fn existing(path: &Path) -> Result<Vec<u8>> {
    match fs::read(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(vec![]),
        other => Ok(other?),
    }
}

/// What the game recorded so far, brought into the list's form by the engine.
fn recorded(exe: &Path, root: &Path, pipelines: &Path) -> Result<BTreeSet<Recipe>> {
    if !pipelines.join(RECIPES).is_file() {
        return Ok(BTreeSet::new());
    }
    let out = tempfile::Builder::new()
        .prefix(".launcher-merge-")
        .tempdir_in(pipelines)?;
    use std::process::{Command, Stdio};
    let mut cmd = Command::new(exe);
    cmd.args(["catalog", "merge", "--out"])
        .arg(out.path())
        .arg(pipelines)
        .current_dir(root)
        .env("LARP_NO_MODS", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(windows::Win32::System::Threading::CREATE_NO_WINDOW.0);
    }
    let mut child = cmd.spawn()?;
    let status = crate::nv_heap::bounded(&mut child, std::time::Duration::from_secs(120))?;
    ensure!(
        status.success(),
        "The engine could not read the recorded pipelines"
    );
    decode(&read(&out.path().join(MASTER), MAX_LIST)?)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Added {
    pub pipelines: usize,
    pub shaders: usize,
    /// Listed pipelines left out: this copy of the game lacks their shaders.
    pub unknown: usize,
}

/// Adds the release's pipelines to the cache. Does nothing without a list or
/// when the cache has them all. `searching` is called before the game files
/// are read.
pub fn plant(
    root: &Path,
    exe: &Path,
    game: &Path,
    pipelines: &Path,
    cancel: &AtomicBool,
    searching: impl FnOnce(),
) -> Result<Added> {
    let lists = inside(root, Path::new(LISTS))?;
    let master = lists.join(MASTER);
    if !master.is_file() {
        return Ok(Added::default());
    }
    let mut wanted = decode(&read(&master, MAX_LIST)?)?;
    let known = recorded(exe, root, pipelines)?;
    wanted.retain(|recipe| !known.contains(recipe));
    if wanted.is_empty() {
        return Ok(Added::default());
    }
    fs::create_dir_all(pipelines)?;
    let shaders = pipelines.join(SHADERS);
    let old = existing(&shaders)?;
    let (at, whole) = records(&old, SHADERS_TAG)?;
    let mut have: HashSet<[u8; 8]> = at.into_iter().map(|r| short(&old[r])).collect();
    drop(old);
    let mut missing: HashSet<[u8; 8]> = wanted
        .iter()
        .flat_map(|r| names(r))
        .filter(|name| !have.contains(name))
        .collect();
    let mut found: Vec<Vec<u8>> = vec![];
    if !missing.is_empty() {
        searching();
        for path in game_files(game) {
            if missing.is_empty() || cancel.load(Ordering::Relaxed) {
                break;
            }
            let Ok(data) = fs::read(&path) else { continue };
            containers(&data, |container| {
                let name = short(container);
                if missing.remove(&name) {
                    have.insert(name);
                    found.push(container.to_vec());
                }
            });
        }
    }
    if cancel.load(Ordering::Relaxed) {
        return Ok(Added::default());
    }
    let listed = wanted.len();
    wanted.retain(|recipe| names(recipe).all(|name| have.contains(&name)));
    let added = Added {
        pipelines: wanted.len(),
        shaders: found.len(),
        unknown: listed - wanted.len(),
    };
    if wanted.is_empty() {
        return Ok(added);
    }
    // Shaders first: a recipe without its shader would be skipped.
    append(
        &shaders,
        SHADERS_TAG,
        whole,
        found.iter().map(Vec::as_slice),
    )?;
    let recipes = pipelines.join(RECIPES);
    let (_, whole) = records(&existing(&recipes)?, RECIPES_TAG)?;
    append(
        &recipes,
        RECIPES_TAG,
        whole,
        wanted.iter().map(Vec::as_slice),
    )?;
    for name in KEY_LISTS {
        let (from, to) = (lists.join(name), pipelines.join(name));
        if from.is_file() && !to.exists() {
            atomic(&to, &read(&from, 16 << 20)?)?;
        }
    }
    Ok(added)
}

#[cfg(test)]
#[path = "seed_tests.rs"]
mod tests;
