//! The whole setup against made-up releases and games in temporary folders.

use anyhow::Result;
use jbg_setup::{
    Problem, config, drives,
    drives::{Drive, Kind},
    extras::{self, Part},
    game, install,
    install::{Outcome, Progress, Request},
    log, manifest,
    pc::{self, Level, Os},
    prep,
    signature::Signature,
    state, uninstall,
};
use larp_launcher::discover::{self, Hardware};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering::Relaxed},
    time::{Duration, Instant},
};

const PLENTY: u64 = 500 << 30;

fn write(root: &Path, rel: &str, data: &[u8]) {
    let path = root.join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, data).unwrap();
}

/// A 64-bit library as far as its header goes.
fn dll(payload: &[u8]) -> Vec<u8> {
    let mut b = vec![0u8; 0x98];
    b[..2].copy_from_slice(b"MZ");
    b[0x3c] = 0x80;
    b[0x80..0x84].copy_from_slice(b"PE\0\0");
    b[0x84..0x86].copy_from_slice(&0x8664u16.to_le_bytes());
    b[0x96..0x98].copy_from_slice(&0x2000u16.to_le_bytes());
    b.extend(payload);
    b
}

fn signed(_: &Path) -> Signature {
    Signature::Signed("Example Corporation".into())
}

fn release(dir: &Path, version: &str) {
    write(dir, "larp-launcher.exe", version.as_bytes());
    write(dir, "bin/larp.exe", &vec![7; 3 << 20]);
    write(dir, "bin/SDL3.dll", &dll(b"sdl"));
    write(
        dir,
        "bin/version.json",
        format!(r#"{{"version":"{version}"}}"#).as_bytes(),
    );
    write(dir, "bin/D3D12/D3D12Core.dll", &dll(b"d3d"));
    write(dir, "bin/streamline/sl.interposer.dll", &dll(b"sl"));
    write(dir, "bin/presets/Day.ini", b"day=1\n");
    write(dir, "bin/legal/LICENSE.txt", b"text");
    write(dir, "jbg-setup.exe", b"the setup program");
    manifest::make_with(dir, signed).unwrap();
}

struct Place {
    _dir: tempfile::TempDir,
    base: PathBuf,
    source: PathBuf,
    root: PathBuf,
}

/// Every test runs in a path with spaces and letters outside ASCII.
fn place() -> Place {
    larp_launcher::preflight::disable_registry_writes_for_tests();
    let dir = tempfile::tempdir().unwrap();
    let base = larp_launcher::resolved_root(dir.path())
        .unwrap()
        .join("Moje gry żółć 日本 (1)");
    let source = base.join("Pobrane pliki");
    fs::create_dir_all(&source).unwrap();
    release(&source, "v0.8.1");
    Place {
        root: base.join("Größe & Übung").join("JBG Launcher"),
        _dir: dir,
        base,
        source,
    }
}

fn install_with(p: &Place, free: u64, progress: &Progress, cancel: &AtomicBool) -> Result<Outcome> {
    install::run(&Request {
        source: &p.source,
        root: &p.root,
        setup: Some(&p.source.join("jbg-setup.exe")),
        free: &|_| Ok(free),
        progress,
        cancel,
    })
}

fn install(p: &Place) -> Result<Outcome> {
    install_with(p, PLENTY, &Progress::default(), &AtomicBool::new(false))
}

fn problem(result: Result<Outcome>) -> Problem {
    result
        .expect_err("should fail")
        .downcast::<Problem>()
        .expect("a problem the user can act on")
}

fn files(root: &Path) -> Vec<(String, Vec<u8>)> {
    fn walk(root: &Path, dir: &Path, out: &mut Vec<(String, Vec<u8>)>) {
        for e in fs::read_dir(dir).into_iter().flatten().flatten() {
            if e.path().is_dir() {
                walk(root, &e.path(), out);
            } else {
                let rel = e.path().strip_prefix(root).unwrap().to_owned();
                out.push((
                    rel.to_str().unwrap().replace('\\', "/"),
                    fs::read(e.path()).unwrap(),
                ));
            }
        }
    }
    let mut out = Vec::new();
    walk(root, root, &mut out);
    out.sort();
    out
}

fn names(root: &Path) -> Vec<String> {
    files(root).into_iter().map(|f| f.0).collect()
}

fn game_folder(dir: &Path) {
    for name in [
        "Bink2Scarlett.dll",
        "libHttpClient.GDK.dll",
        "XboxBvhBuilder.dll",
        "amd_fidelityfx_loader_xbox.dll",
        "appdata0.rpf",
        "Game.exe",
    ] {
        write(dir, name, b"x");
    }
    write(
        dir,
        "MicrosoftGame.config",
        br#"<Game><ExecutableList><Executable Name="Game.exe"/></ExecutableList></Game>"#,
    );
    let ttpf = dir.join(discover::TTPF);
    fs::create_dir_all(ttpf.parent().unwrap()).unwrap();
    fs::File::create(ttpf)
        .unwrap()
        .set_len(discover::TTPF_BYTES)
        .unwrap();
}

fn rtx(name: &str, mib: usize, driver: &str) -> Hardware {
    Hardware {
        gpu: Some(name.into()),
        vendor: Some(0x10de),
        dedicated_mib: Some(mib),
        driver_version: Some(driver.into()),
        ..Default::default()
    }
}

// ---- Release list ----

#[test]
fn list_leaves_out_everything_that_must_not_ship() {
    let p = place();
    for path in [
        "bin/dlssnr/fp16/nvngx_dlssnr.dll",
        "bin/mfg/MFGUnlocker.dll",
        "bin/bbc_mods.dll",
        "bin/vise_core.dll",
        "bin/xinput1_4.dll",
        "bin/plugins/some.asi",
        "bin/pipelines/tool.exe",
        "data/00000000/saves/slot",
        "lmb.toml",
        "logs/play.log",
        "appdata0.rpf",
        "Bink2Scarlett.dll",
    ] {
        write(&p.source, path, &dll(b"other"));
    }
    write(&p.source, "bin/pipelines/list.bin", b"list");
    let made = manifest::make_with(&p.source, signed).unwrap();
    assert_eq!(made.left_out.len(), 12, "{:?}", made.left_out);
    let list = manifest::Manifest::read(&p.source).unwrap();
    assert!(
        list.files
            .iter()
            .any(|f| f.path == "bin/pipelines/list.bin")
    );
    assert!(!list.files.iter().any(|f| f.path.contains("jbg-setup")));
    assert_eq!(made.files, 9);
}

#[test]
fn list_refuses_an_unsigned_library_that_should_be_signed() {
    let p = place();
    let sign = |path: &Path| {
        if path.ends_with("sl.interposer.dll") {
            Signature::Unsigned
        } else {
            signed(path)
        }
    };
    let error = manifest::make_with(&p.source, sign).unwrap_err();
    assert!(format!("{error}").contains("sl.interposer.dll"));
}

#[test]
fn list_with_a_path_outside_the_folder_is_refused() {
    let p = place();
    let good = manifest::Manifest::read(&p.source).unwrap();
    for bad in [
        "../larp.exe",
        "bin/../../x.txt",
        "C:/x.txt",
        "bin\\larp.exe",
        "/etc/x",
        "bin/larp.exe",
        "data/save",
    ] {
        let mut list = good.clone();
        list.files.push(manifest::Entry {
            path: bad.into(),
            ..list.files[0].clone()
        });
        assert!(list.validate().is_err(), "{bad}");
    }
}

// ---- Install ----

#[test]
fn installs_and_a_second_run_changes_nothing() {
    let p = place();
    install::check_folder(&p.root, None).unwrap();
    let first = install(&p).unwrap();
    assert_eq!((first.copied, first.already_right), (9, 0));
    let mut want = names(&p.source);
    want.retain(|n| n != manifest::NAME);
    want.push(state::NAME.into());
    want.sort();
    assert_eq!(names(&p.root), want);
    assert_eq!(install::damaged(&p.root).unwrap(), Vec::<String>::new());

    let before = files(&p.root);
    let second = install(&p).unwrap();
    assert_eq!((second.copied, second.already_right), (0, 9));
    assert_eq!(files(&p.root), before);
}

#[test]
fn second_run_repairs_a_changed_and_a_missing_file() {
    let p = place();
    install(&p).unwrap();
    write(&p.root, "bin/larp.exe", b"broken");
    fs::remove_file(p.root.join("bin/SDL3.dll")).unwrap();
    write(&p.root, "data/1/saves/slot", b"my save");
    assert_eq!(
        install::damaged(&p.root).unwrap(),
        ["bin/SDL3.dll", "bin/larp.exe"]
    );
    assert_eq!(install(&p).unwrap().copied, 2);
    assert!(install::damaged(&p.root).unwrap().is_empty());
    assert_eq!(
        fs::read(p.root.join("data/1/saves/slot")).unwrap(),
        b"my save"
    );
}

#[test]
fn installs_in_the_release_folder_itself() {
    let mut p = place();
    p.root = p.source.clone();
    let done = install(&p).unwrap();
    assert_eq!((done.copied, done.already_right), (0, 9));
    assert!(state::read(&p.root).unwrap().unwrap().complete);
}

#[test]
fn damaged_file_stops_before_anything_changes() {
    let p = place();
    let mut data = fs::read(p.source.join("bin/larp.exe")).unwrap();
    data[1 << 20] ^= 1;
    write(&p.source, "bin/larp.exe", &data);
    assert_eq!(
        problem(install(&p)),
        Problem::Damaged("bin/larp.exe".into())
    );
    assert!(!p.root.exists() && !p.root.parent().unwrap().exists());

    // The same over an existing install leaves the old files.
    release(&p.source, "v0.8.1");
    install(&p).unwrap();
    let before = files(&p.root);
    release(&p.source, "v0.8.2");
    write(&p.source, "bin/version.json", b"cut");
    assert!(matches!(problem(install(&p)), Problem::Damaged(_)));
    assert_eq!(files(&p.root), before);
}

#[test]
fn missing_files_and_a_missing_list_are_named() {
    let p = place();
    fs::remove_file(p.source.join("bin/SDL3.dll")).unwrap();
    assert_eq!(
        problem(install(&p)),
        Problem::NoFiles("bin/SDL3.dll".into())
    );
    fs::remove_file(p.source.join(manifest::NAME)).unwrap();
    assert_eq!(
        problem(install(&p)),
        Problem::NoFiles(manifest::NAME.into())
    );
    assert!(!p.root.exists());
}

#[test]
fn cancel_halfway_leaves_the_folder_as_it_was() {
    let p = place();
    write(&p.source, "bin/larp.exe", &vec![9; 96 << 20]);
    manifest::make_with(&p.source, signed).unwrap();
    let halfway = |p: &Place| {
        let (progress, cancel) = (Progress::default(), AtomicBool::new(false));
        let result = std::thread::scope(|s| {
            s.spawn(|| {
                let end = Instant::now() + Duration::from_secs(60);
                while Instant::now() < end
                    && !(progress.step.load(Relaxed) == 1 && progress.done.load(Relaxed) > 8 << 20)
                {
                    std::hint::spin_loop();
                }
                cancel.store(true, Relaxed);
            });
            install_with(p, PLENTY, &progress, &cancel)
        });
        assert_eq!(problem(result), Problem::Canceled);
        let done = progress.done.load(Relaxed);
        assert!(done > 0 && done < 96 << 20, "not halfway: {done}");
    };
    halfway(&p);
    assert!(!p.root.exists());

    // Over an older install.
    release(&p.source, "v0.8.0");
    install(&p).unwrap();
    let before = files(&p.root);
    release(&p.source, "v0.8.1");
    write(&p.source, "bin/larp.exe", &vec![9; 96 << 20]);
    manifest::make_with(&p.source, signed).unwrap();
    halfway(&p);
    assert_eq!(files(&p.root), before);
    // And then it works.
    assert!(install(&p).unwrap().copied >= 2);
}

#[test]
fn not_enough_space_is_seen_before_copying() {
    let p = place();
    let result = install_with(&p, 1 << 20, &Progress::default(), &AtomicBool::new(false));
    assert!(
        matches!(problem(result), Problem::NoSpace { need, free } if need > 3 << 20 && free == 1 << 20)
    );
    assert!(!p.root.exists());
}

/// Needs a small drive: `JBG_TEST_SMALL_DISK` names a folder on one with less
/// than 60 MB free. Setup is told there is plenty, so the drive runs full.
#[test]
fn drive_that_runs_full_while_copying() {
    let Some(small) = std::env::var_os("JBG_TEST_SMALL_DISK") else {
        eprintln!("SKIPPED: JBG_TEST_SMALL_DISK is not set");
        return;
    };
    let mut p = place();
    write(&p.source, "bin/larp.exe", &vec![9; 64 << 20]);
    manifest::make_with(&p.source, signed).unwrap();
    p.root = PathBuf::from(small).join("JBG Launcher");
    assert!(matches!(problem(install(&p)), Problem::NoSpace { .. }));
    assert!(!p.root.exists());
}

#[test]
fn folders_that_cannot_work_are_refused() {
    let p = place();
    let game = p.base.join("Game");
    game_folder(&game);
    let refused = |root: &Path| {
        install::check_folder(root, Some(&game))
            .expect_err("should be refused")
            .to_string()
    };
    assert!(refused(Path::new("relative")).contains("drive"));
    assert!(refused(p.base.ancestors().last().unwrap()).contains("drive"));
    assert!(refused(&p.base.join("cache/JBG")).contains("cache"));
    assert!(refused(&game.join("JBG Launcher")).contains("game folder"));
    assert!(refused(&p.base).contains("other files"));
    assert!(refused(&p.base.join("x".repeat(180))).contains("too long"));
    write(&p.base, "file", b"");
    assert!(refused(&p.base.join("file")).contains("file with this name"));
    install::check_folder(&p.root, Some(&game)).unwrap();

    assert_eq!(install::folder_in(&p.base), p.base.join("JBG Launcher"));
    install(&p).unwrap();
    assert_eq!(install::folder_in(&p.root), p.root);
    install::check_folder(&p.root, Some(&game)).unwrap();
}

/// Rights do not bind the root user, so this needs an ordinary one.
#[cfg(unix)]
#[test]
fn read_only_folder_is_refused() {
    use std::os::unix::fs::PermissionsExt;
    let mut p = place();
    let locked = p.base.join("locked");
    fs::create_dir(&locked).unwrap();
    let rights = |mode| fs::set_permissions(&locked, fs::Permissions::from_mode(mode)).unwrap();
    rights(0o555);
    if fs::write(locked.join("probe"), b"").is_ok() {
        eprintln!("SKIPPED: running as root");
        rights(0o755);
        return;
    }
    p.root = locked.join("JBG Launcher");
    let check = install::check_folder(&p.root, None).unwrap_err();
    assert!(matches!(
        check.downcast::<Problem>().unwrap(),
        Problem::NotWritable(_)
    ));
    assert!(matches!(problem(install(&p)), Problem::NotWritable(_)));
    assert!(config::check_cache_folder(&locked.join("JBG Shader Cache")).is_err());
    rights(0o755);
    assert!(!p.root.exists());
}

#[test]
fn update_removes_old_files_and_keeps_edited_presets() {
    let p = place();
    write(&p.source, "bin/legal/OLD.txt", b"old");
    write(&p.source, "bin/legal/EDITED.txt", b"old");
    manifest::make_with(&p.source, signed).unwrap();
    install(&p).unwrap();
    write(&p.root, "bin/presets/Day.ini", b"day=mine\n");
    write(&p.root, "bin/legal/EDITED.txt", b"mine");
    write(&p.root, "bin/presets/Mine.ini", b"mine");

    fs::remove_file(p.source.join("bin/legal/OLD.txt")).unwrap();
    fs::remove_file(p.source.join("bin/legal/EDITED.txt")).unwrap();
    release(&p.source, "v0.8.2");
    write(&p.source, "bin/presets/Day.ini", b"day=2\n");
    manifest::make_with(&p.source, signed).unwrap();
    let done = install(&p).unwrap();
    assert_eq!(done.removed, 1);
    let read = |rel: &str| fs::read(p.root.join(rel)).ok();
    assert_eq!(read("bin/legal/OLD.txt"), None);
    assert_eq!(read("bin/legal/EDITED.txt").unwrap(), b"mine");
    assert_eq!(read("bin/presets/Mine.ini").unwrap(), b"mine");
    assert_eq!(read("bin/presets/Day.ini").unwrap(), b"day=2\n");
    assert_eq!(read("bin/presets/Day.ini.bak").unwrap(), b"day=mine\n");
    assert_eq!(
        install::newer_installed(&p.root, "v0.8.1").as_deref(),
        Some("v0.8.2")
    );
    assert_eq!(install::newer_installed(&p.root, "v0.8.2"), None);
}

#[test]
fn failure_while_moving_into_place_is_undone() {
    let p = place();
    install(&p).unwrap();
    let before = files(&p.root);
    release(&p.source, "v0.8.2");
    write(&p.source, "bin/legal/NEW.txt", b"new");
    write(&p.source, "bin/larp.exe", b"new engine");
    manifest::make_with(&p.source, signed).unwrap();
    // The last file to be moved finds a folder in its way.
    fs::create_dir_all(p.root.join("larp-launcher.exe.d")).unwrap();
    fs::remove_file(p.root.join("larp-launcher.exe")).unwrap();
    fs::create_dir(p.root.join("larp-launcher.exe")).unwrap();
    write(&p.root, "larp-launcher.exe/x", b"");
    assert!(install(&p).is_err());
    fs::remove_dir_all(p.root.join("larp-launcher.exe")).unwrap();
    write(&p.root, "larp-launcher.exe", b"v0.8.1");
    assert_eq!(files(&p.root), before);
    assert_eq!(install(&p).unwrap().copied, 4);
}

#[test]
fn run_after_a_crash_restores_and_goes_on() {
    let p = place();
    install(&p).unwrap();
    // Stopped after a file was set aside and before the new one took its place.
    fs::create_dir_all(p.root.join(".jbg-setup/old/bin")).unwrap();
    fs::rename(
        p.root.join("bin/larp.exe"),
        p.root.join(".jbg-setup/old/bin/larp.exe"),
    )
    .unwrap();
    write(&p.root, ".jbg-setup/new/bin/.tmpX.part", b"half");
    let done = install(&p).unwrap();
    assert_eq!(done.copied, 0);
    assert!(!p.root.join(".jbg-setup").exists());
    assert!(install::damaged(&p.root).unwrap().is_empty());

    // Stopped while copying a first install.
    let mut q = place();
    q.root = q.base.join("fresh");
    write(&q.root, ".jbg-setup/new/bin/larp.exe", &vec![7; 3 << 20]);
    write(&q.root, ".jbg-setup/new/bin/SDL3.dll", b"half");
    install::check_folder(&q.root, None).unwrap();
    install(&q).unwrap();
    assert!(install::damaged(&q.root).unwrap().is_empty());
}

// ---- Game folder ----

#[test]
fn game_folder_is_checked_and_problems_are_named() {
    let d = tempfile::tempdir().unwrap();
    let base = larp_launcher::resolved_root(d.path())
        .unwrap()
        .join("Gry żółć");
    let dir = base.join("The Game/Content");
    game_folder(&dir);
    let good = game::check(&dir).unwrap();
    assert_eq!((&good.folder, good.warnings.len()), (&dir, 0));
    // One and two folders too high, and the program itself.
    assert_eq!(game::check(&base.join("The Game")).unwrap().folder, dir);
    assert_eq!(game::check(&base).unwrap().folder, dir);
    assert_eq!(game::check(&dir.join("Game.exe")).unwrap().folder, dir);

    fs::create_dir(base.join("empty")).unwrap();
    assert!(
        game::check(&base.join("empty"))
            .unwrap_err()
            .contains("No game found")
    );
    assert!(
        game::check(&base.join("gone"))
            .unwrap_err()
            .contains("not there")
    );

    fs::write(dir.join(discover::TTPF), b"other build").unwrap();
    let other = game::check(&dir).unwrap();
    assert!(other.warnings[0].contains("another build"), "{other:?}");

    fs::remove_file(dir.join("XboxBvhBuilder.dll")).unwrap();
    assert!(
        game::check(&dir)
            .unwrap_err()
            .contains("XboxBvhBuilder.dll")
    );
}

// ---- PC and drives ----

#[test]
fn pc_checks_block_only_what_cannot_work() {
    let win11 = Some(Os {
        major: 10,
        build: 26100,
        x64: true,
    });
    let card = rtx("NVIDIA GeForce RTX 4070 Ti", 11_900, "621.01");
    let level = |os, hw: &Hardware, cpu| {
        let c = pc::checks(os, hw, cpu);
        (
            pc::can_go_on(&c),
            c.iter().filter(|c| c.level != Level::Good).count(),
        )
    };
    assert_eq!(level(win11, &card, true), (true, 0));
    assert_eq!(
        level(
            win11,
            &rtx("NVIDIA GeForce RTX 4070 Ti", 11_900, "572.42"),
            true
        ),
        (true, 1)
    );
    assert_eq!(level(win11, &Hardware::default(), true), (true, 1));
    assert_eq!(level(win11, &card, false), (false, 1));
    assert_eq!(
        level(
            Some(Os {
                major: 6,
                build: 9600,
                x64: true
            }),
            &card,
            true
        ),
        (false, 1)
    );
    assert_eq!(
        level(
            Some(Os {
                major: 10,
                build: 26100,
                x64: false
            }),
            &card,
            true
        ),
        (false, 1)
    );
}

fn drive(letter: &str, kind: Kind, free_gb: u64) -> Drive {
    Drive {
        root: format!("/{letter}/").into(),
        kind,
        free: free_gb << 30,
        total: 1000 << 30,
    }
}

#[test]
fn drives_suggest_ssds_and_warn_about_the_rest() {
    let local = Path::new("/c/Users/x/Local");
    let default = local.join("jbg-cache/cache-v07");
    let need = 1 << 30;
    let place = |drives: &[Drive]| {
        let root = drives::suggest_install(drives, need, Some(local)).unwrap();
        let cache = drives::suggest_cache(drives, &default, &root, need);
        (root, cache)
    };
    let (ssd, hdd) = (Kind::Ssd, Kind::HardDisk);
    // Room on the first SSD: everything there.
    let both = [drive("c", ssd, 100), drive("d", ssd, 900)];
    assert_eq!(place(&both), (local.join("Programs/JBG Launcher"), None));
    // The first one is nearly full.
    let full = [
        drive("c", ssd, 5),
        drive("d", ssd, 60),
        drive("e", hdd, 900),
    ];
    assert_eq!(
        place(&full),
        ("/d/JBG Launcher".into(), Some("/d/JBG Shader Cache".into()))
    );
    // Hard disk for Windows, SSD beside it.
    let old = [drive("c", hdd, 500), drive("d", ssd, 60)];
    assert_eq!(place(&old).1, Some("/d/JBG Shader Cache".into()));

    let cache = Path::new("/e/JBG Shader Cache");
    let slow = drives::cache_advice(&full, cache, Path::new("/d/x"), need, false);
    assert!(slow.stop.is_none() && slow.warn[0].contains("hard disk"));
    let small = drives::cache_advice(&full, &default, Path::new("/d/x"), need, false);
    assert!(small.stop.unwrap().contains("10.0 GB"));
    // Install and cache share the space.
    let tight = [drive("c", ssd, 10)];
    let shared = drives::cache_advice(&tight, &default, Path::new("/c/x"), need, false);
    assert!(shared.stop.unwrap().contains("after the install"));
    assert!(
        drives::install_advice(&full, Path::new("/c/x"), 6 << 30)
            .stop
            .is_some()
    );
}

// ---- Settings ----

#[test]
fn settings_keep_other_lines_and_move_the_cache() {
    let p = place();
    install(&p).unwrap();
    let game = p.base.join("Gra");
    game_folder(&game);
    fs::write(
        p.root.join("lmb.toml"),
        "[meta]\nschema_version = 1\ncache_dir = \"/old/place\"\nsetup_done = true\n\n[graphics]\nupscaler = \"fsr\"\n\n[overrides]\nLARP_KEEP = \"1\"\n\n[somebody_else]\nvalue = 3\n",
    )
    .unwrap();
    let cache = p.base.join("Dysk ż").join("JBG Shader Cache");
    let hw = rtx("NVIDIA GeForce RTX 4070 Ti", 11_900, "621.01");
    assert_eq!(
        config::apply(&p.root, &hw, &game, Some(&cache)).unwrap(),
        None
    );
    let text = fs::read_to_string(p.root.join("lmb.toml")).unwrap();
    let cfg = larp_launcher::store::load_lmb(&p.root).unwrap();
    assert_eq!(cfg.overrides["LARP_CACHE_DIR"], cache.to_str().unwrap());
    assert_eq!(cfg.overrides["LARP_KEEP"], "1");
    assert_eq!(cfg.graphics.upscaler, "fsr");
    assert_eq!(cfg.meta.game_dir, game.to_str().unwrap());
    assert!(
        text.contains("[somebody_else]") && text.contains("value = 3"),
        "{text}"
    );
    assert_eq!(config::moved_cache(&p.root).unwrap(), cache);
    assert_eq!(
        larp_launcher::frontier::resolved_cache_dir(&p.root, &cfg, None),
        cache
    );
    assert_eq!(config::game_dir(&p.root).unwrap(), game);

    // Back to the default place.
    config::apply(&p.root, &hw, &game, None).unwrap();
    assert_eq!(config::moved_cache(&p.root), None);
    let cfg = larp_launcher::store::load_lmb(&p.root).unwrap();
    assert_eq!(cfg.overrides["LARP_KEEP"], "1");
}

#[test]
fn first_install_gets_the_preset_for_its_card() {
    for (mib, name) in [
        (6_000, "Low-Spec 8GB"),
        (8_000, "Series S"),
        (11_900, "Series X"),
        (16_000, "PS5 Pro"),
        (24_000, "High-End PC"),
    ] {
        let p = place();
        install(&p).unwrap();
        let game = p.base.join("Gra");
        game_folder(&game);
        let hw = rtx("NVIDIA GeForce RTX 4090", mib, "621.01");
        let picked = config::apply(&p.root, &hw, &game, None).unwrap();
        assert_eq!(picked.as_deref(), Some(name));
        let cfg = larp_launcher::store::load_lmb(&p.root).unwrap();
        assert!(cfg.meta.setup_done && !cfg.graphics.dlss_nr);
        // Not again on the next run.
        assert_eq!(config::apply(&p.root, &hw, &game, None).unwrap(), None);
    }
}

// ---- Optional parts ----

#[test]
fn optional_parts_fit_the_card() {
    let refused = |name: &str| {
        let hw = rtx(name, 12_000, "621.01");
        Part::ALL.map(|p| p.refused(&hw).is_some())
    };
    assert_eq!(refused("NVIDIA GeForce RTX 4070 Ti"), [false, false, false]);
    assert_eq!(refused("NVIDIA GeForce RTX 5080"), [false, true, false]);
    assert_eq!(refused("NVIDIA GeForce RTX 3080"), [false, true, false]);
    assert_eq!(refused("NVIDIA GeForce GTX 1080"), [true, true, false]);
    let amd = Hardware {
        gpu: Some("AMD Radeon RX 7900 XTX".into()),
        vendor: Some(0x1002),
        ..Default::default()
    };
    assert_eq!(
        Part::ALL.map(|p| p.refused(&amd).is_some()),
        [true, true, false]
    );
}

#[test]
fn optional_parts_are_shown_first_and_copied_after() {
    let p = place();
    install(&p).unwrap();
    let mine = p.base.join("Moje pliki");
    write(&mine, "nvngx_dlssnr.dll", &dll(b"model"));
    write(&mine, "MFGUnlocker.dll", &dll(b"mfg"));
    write(&mine, "bbc_mods.dll", &dll(b"bbc"));
    write(&mine, "speed.asi", &dll(b"asi"));
    write(&mine, "readme.txt", b"not a library");
    write(&mine, "bad/nvngx_dlssnr.dll", b"not a library");
    let pick = |part, names: &[&str]| {
        let paths: Vec<_> = names.iter().map(|n| mine.join(n)).collect();
        extras::inspect_with(part, &paths, |_| Signature::Unsigned)
    };
    let error = |r: Result<extras::Picked>| format!("{:#}", r.unwrap_err());
    assert!(error(pick(Part::Dlss5, &["readme.txt"])).contains("nvngx_dlssnr.dll"));
    assert!(error(pick(Part::Dlss5, &["bad/nvngx_dlssnr.dll"])).contains("not a 64-bit"));
    assert!(error(pick(Part::Mfg, &["readme.txt"])).contains("MFGUnlocker.dll"));

    let before = files(&p.root);
    let model = pick(Part::Dlss5, &["nvngx_dlssnr.dll"]).unwrap();
    assert!(model.warnings.iter().any(|w| w.starts_with("Not signed")));
    assert!(
        model
            .warnings
            .iter()
            .any(|w| w.contains("not the FP16 model"))
    );
    assert_eq!(files(&p.root), before, "looking must not copy");

    extras::add(&p.root, &model).unwrap();
    extras::add(&p.root, &pick(Part::Mfg, &["MFGUnlocker.dll"]).unwrap()).unwrap();
    extras::add(
        &p.root,
        &pick(Part::Mods, &["bbc_mods.dll", "speed.asi"]).unwrap(),
    )
    .unwrap();
    for path in [
        "bin/dlssnr/fp16/nvngx_dlssnr.dll",
        "bin/mfg/MFGUnlocker.dll",
        "bin/bbc_mods.dll",
        "bin/plugins/speed.asi",
    ] {
        assert!(p.root.join(path).is_file(), "{path}");
        let s = state::read(&p.root).unwrap().unwrap();
        assert!(s.extras.iter().any(|e| e.path == path), "{path}");
    }
    assert!(Part::ALL.iter().all(|part| part.installed(&p.root)));

    // A file that changes between the look and the yes is not copied.
    let model = pick(Part::Dlss5, &["nvngx_dlssnr.dll"]).unwrap();
    write(&mine, "nvngx_dlssnr.dll", &dll(b"swapped"));
    assert!(
        extras::add(&p.root, &model)
            .unwrap_err()
            .to_string()
            .contains("changed")
    );

    // Repairing leaves optional parts alone, and they still count as setup's.
    install(&p).unwrap();
    assert!(Part::Dlss5.installed(&p.root));
    uninstall::run(&p.root, Default::default()).unwrap();
    assert!(!p.root.exists(), "{:?}", names(&p.root));
}

// ---- Shader preparation ----

fn fake_launcher(root: &Path) {
    let exe = std::env::current_exe().unwrap();
    let name = format!("fake_launcher{}", std::env::consts::EXE_SUFFIX);
    let fake = exe
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("examples")
        .join(name);
    fs::create_dir_all(root).unwrap();
    fs::copy(fake, root.join("larp-launcher.exe")).unwrap();
}

fn wait(run: &mut prep::Run, until: impl Fn(&prep::Run) -> bool) -> Option<prep::End> {
    let end = Instant::now() + Duration::from_secs(30);
    loop {
        if let Some(done) = run.poll().unwrap() {
            return Some(done);
        }
        if until(run) {
            return None;
        }
        assert!(Instant::now() < end, "took too long");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn shader_preparation_reports_stops_and_goes_on() {
    let p = place();
    fake_launcher(&p.root);
    let mut run = prep::Run::start(&p.root).unwrap();
    assert_eq!(wait(&mut run, |r| r.progress().done >= 5), None);
    assert!(run.progress().fraction().unwrap() > 0.1);
    run.cancel();
    assert_eq!(wait(&mut run, |_| false), Some(prep::End::Canceled));
    let kept: u64 = fs::read_to_string(p.root.join("done.txt"))
        .unwrap()
        .parse()
        .unwrap();
    assert!((5..40).contains(&kept));

    let mut run = prep::Run::start(&p.root).unwrap();
    assert_eq!(wait(&mut run, |r| r.progress().total > 0), None);
    assert!(
        run.progress().done >= kept,
        "started again from the beginning"
    );
    assert_eq!(wait(&mut run, |_| false), Some(prep::End::Ready));

    for (mode, text) in [("fail", "full"), ("busy", "already running")] {
        fs::write(p.root.join("mode.txt"), mode).unwrap();
        let mut run = prep::Run::start(&p.root).unwrap();
        let Some(prep::End::Failed(why)) = wait(&mut run, |_| false) else {
            panic!("{mode}");
        };
        assert!(why.contains(text), "{why}");
    }
    fs::write(p.root.join("mode.txt"), "nothing").unwrap();
    let mut run = prep::Run::start(&p.root).unwrap();
    assert_eq!(wait(&mut run, |_| false), Some(prep::End::Nothing));
}

// ---- Uninstall ----

#[test]
fn uninstall_keeps_saves_and_files_of_the_user() {
    let p = place();
    install(&p).unwrap();
    write(&p.root, "data/1/saves/slot", b"my save");
    write(&p.root, "lmb.toml", b"[meta]\nschema_version = 1\n");
    write(&p.root, "bin/scripts/mine.lua", b"mine");
    write(&p.root, "bin/SDL3.dll", b"changed later");
    let look = uninstall::preview(&p.root).unwrap();
    assert_eq!((look.files, look.changed, look.saves), (8, 1, true));
    let report = uninstall::run(&p.root, Default::default()).unwrap();
    assert_eq!((report.removed, report.folder_left), (8, true));
    assert_eq!(report.kept_changed, ["bin/SDL3.dll"]);
    assert_eq!(
        names(&p.root),
        [
            "bin/SDL3.dll",
            "bin/scripts/mine.lua",
            "data/1/saves/slot",
            "lmb.toml"
        ]
    );
    assert!(uninstall::run(&p.root, Default::default()).is_err());
    // Installing again finds the saves.
    install(&p).unwrap();
    assert_eq!(
        fs::read(p.root.join("data/1/saves/slot")).unwrap(),
        b"my save"
    );
}

#[test]
fn uninstall_removes_saves_and_cache_only_when_asked() {
    let p = place();
    install(&p).unwrap();
    let game = p.base.join("Gra");
    game_folder(&game);
    let cache = p.base.join("JBG Shader Cache");
    config::apply(&p.root, &Hardware::default(), &game, Some(&cache)).unwrap();
    write(&cache, "shaders/shaders.data", &[1; 5000]);
    write(&p.root, "data/1/saves/slot", b"my save");
    let game_before = files(&game).len();
    assert!(uninstall::preview(&p.root).unwrap().cache.unwrap().1 > 5000);

    let q = uninstall::Options {
        keep_saves: false,
        changed_files: true,
        shader_cache: true,
    };
    uninstall::run(&p.root, q).unwrap();
    assert!(!cache.exists() && !p.root.join("data").exists());
    assert!(!p.root.join("lmb.toml").exists());
    assert_eq!(files(&game).len(), game_before);

    // A folder that was there before setup is never removed.
    let p = place();
    install(&p).unwrap();
    let mine = p.base.join("mine");
    write(&mine, "photo.jpg", b"x");
    config::apply(&p.root, &Hardware::default(), &p.base, Some(&mine)).unwrap();
    assert_eq!(uninstall::preview(&p.root).unwrap().cache, None);
    uninstall::run(&p.root, q).unwrap();
    assert!(mine.join("photo.jpg").exists());
}

#[cfg(unix)]
#[test]
fn uninstall_does_not_follow_links() {
    let p = place();
    install(&p).unwrap();
    let shared = p.base.join("shared saves");
    write(&shared, "slot", b"save");
    std::os::unix::fs::symlink(&shared, p.root.join("data")).unwrap();
    let report = uninstall::run(
        &p.root,
        uninstall::Options {
            keep_saves: false,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(report.notes.len(), 1);
    assert_eq!(fs::read(shared.join("slot")).unwrap(), b"save");
}

// ---- Log ----

#[test]
fn log_holds_no_local_paths() {
    let p = place();
    fs::create_dir_all(&p.root).unwrap();
    let log = log::Log::new(&p.root, vec![(p.source.clone(), "files")]);
    log.line(&format!(
        "Copied {} to {} and (C:\\Users\\Jan Kowalski\\x.txt) \"d:/Gry/a b\"",
        p.source.join("bin").display(),
        p.root.join("bin/larp.exe").display()
    ));
    let text = fs::read_to_string(p.root.join("logs/setup.log")).unwrap();
    for bad in ["Kowalski", "Gry", "Moje", "Pobrane", "Users"] {
        assert!(!text.contains(bad), "{text}");
    }
    assert!(
        text.contains("<files>") && text.contains("<install>"),
        "{text}"
    );
}
