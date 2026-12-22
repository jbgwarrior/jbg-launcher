//! Presses through the pages the way a user does, on made-up files.
//! With JBG_SETUP_SHOTS set to a folder, the pages are saved there as PNG.

use super::*;
use jbg_setup::{drives::Kind, manifest, signature::Signature};
use std::{fs, time::Duration};

const SIZE: (u32, u32) = (1024, 680);

fn write(root: &Path, rel: &str, data: &[u8]) {
    let path = root.join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, data).unwrap();
}

/// Like `write`, with a library header where one belongs.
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

struct Desk {
    app: App,
    dir: tempfile::TempDir,
}

fn hardware() -> Hardware {
    serde_json::from_value(serde_json::json!({
        "gpu": "NVIDIA GeForce RTX 4070 Ti",
        "dedicated_mib": 12282,
        "driver_version": "621.01",
    }))
    .unwrap()
}

fn desk() -> Desk {
    larp_launcher::preflight::disable_registry_writes_for_tests();
    let dir = tempfile::tempdir().unwrap();
    let base = larp_launcher::resolved_root(dir.path()).unwrap();
    let source = base.join("Pobrane pliki ż");
    write(&source, "larp-launcher.exe", b"launcher");
    write(&source, "bin/larp.exe", &vec![7; 1 << 20]);
    write(&source, "bin/version.json", br#"{"version":"v0.8.1"}"#);
    write(&source, "bin/presets/Day.ini", b"day=1\n");
    manifest::make_with(&source, |_| Signature::Signed("Example".into())).unwrap();
    let game = base.join("Gry").join("The Game");
    fs::create_dir_all(&game).unwrap();
    let mut app = App::new(&source, &source.join("larp-launcher.exe"));
    settle(&mut app);
    app.hw = hardware();
    app.checks = pc::checks(
        Some(Os {
            major: 10,
            build: 26100,
            x64: true,
        }),
        &app.hw,
        true,
    );
    app.drives = vec![Drive {
        root: base.clone(),
        kind: Kind::Ssd,
        free: 400 << 30,
        total: 1000 << 30,
    }];
    app.root = base.join("Programy").join("JBG Launcher");
    app.root_set = true;
    app.default_cache = base.join("Lokal").join("cache-v07");
    app.cache = None;
    // This PC may have an LMB cache of its own.
    app.lmb = None;
    app.game = Some(Game {
        hint: game.clone(),
        folder: game,
        warnings: Vec::new(),
    });
    Desk { app, dir }
}

fn settle(app: &mut App) {
    let began = Instant::now();
    while app.working() {
        assert!(began.elapsed() < Duration::from_secs(60), "stuck");
        app.poll();
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn paint(app: &mut App, (w, h): (u32, u32)) {
    app.paint(OutputSpec::new(w, h, 0)).unwrap();
    app.shown();
}

/// Clicks the middle of an element, as the mouse would.
fn click(app: &mut App, what: u32) -> Action {
    paint(app, SIZE);
    let r = app
        .hits
        .iter()
        .find(|h| h.node == what)
        .unwrap_or_else(|| panic!("element {what} is not on page {:?}", app.page))
        .rect;
    let (x, y) = (r.x + r.w * 0.5, r.y + r.h * 0.5);
    app.input(Input::Move(x, y));
    app.input(Input::Down(x, y));
    app.input(Input::Up(x, y))
}

fn on_page(app: &mut App, what: u32) -> bool {
    paint(app, SIZE);
    app.hits.iter().any(|h| h.node == what)
}

fn shot(app: &mut App, name: &str) {
    for (w, h) in [SIZE, (1920, 1080), (1366, 768)] {
        paint(app, (w, h));
        // Nothing to press may lie outside of the window or under the footer.
        for hit in app.hits.iter() {
            let (r, c) = (hit.rect, hit.clip);
            assert!(
                r.x >= 0. && r.right() <= w as f32 && r.y >= c.y && r.bottom() <= c.bottom(),
                "{name} {w}x{h}: element {} at {r:?} is cut off by {c:?}",
                hit.node
            );
        }
        if let Some(dir) = std::env::var_os("JBG_SETUP_SHOTS") {
            let file = PathBuf::from(dir).join(format!("{name}-{w}x{h}.png"));
            larp_ui::soft::write_png(&app.software(), &file).unwrap();
        }
    }
    paint(app, SIZE);
}

fn to_install(app: &mut App) {
    for page in [Page::Game, Page::Drives, Page::Install] {
        assert_eq!(click(app, id::NEXT), Action::None);
        assert_eq!(app.page, page);
    }
}

fn fake_launcher(root: &Path) {
    let exe = std::env::current_exe().unwrap();
    let name = format!("fake_launcher{}", std::env::consts::EXE_SUFFIX);
    let fake = exe.parent().unwrap().parent().unwrap();
    fs::copy(
        fake.join("examples").join(name),
        root.join("larp-launcher.exe"),
    )
    .unwrap();
}

#[test]
fn from_the_first_page_to_the_last() {
    let mut desk = desk();
    let app = &mut desk.app;
    shot(app, "1-pc");
    to_install(app);
    settle(app);
    if let Install::Failed(why) = &app.install {
        panic!("{why}");
    }
    shot(app, "4-install-done");
    assert!(app.root.join("bin/larp.exe").is_file());
    assert_eq!(
        config::game_dir(&app.root).as_deref(),
        app.game.as_ref().map(|g| g.folder.as_path())
    );
    click(app, id::NEXT);
    assert_eq!(app.page, Page::Extras);
    shot(app, "5-extras");
    click(app, id::NEXT);
    assert_eq!(app.page, Page::Heap);
    settle(app);
    shot(app, "6-nvidia-error");
    app.heap = Some(Ok(Reading { mib: Some(1024) }));
    shot(app, "6-nvidia");
    app.heap = Some(Ok(Reading {
        mib: Some(heap::WANTED),
    }));
    assert!(!on_page(app, id::HEAP));
    click(app, id::NEXT);
    assert_eq!(app.page, Page::Shaders);
    shot(app, "7-shaders");
    fake_launcher(&app.root);
    fs::write(app.root.join("mode.txt"), "slow").unwrap();
    click(app, id::PREPARE);
    let began = Instant::now();
    while !matches!(&app.shaders, Shaders::Running(r) if r.progress().done > 0) {
        app.poll();
        assert!(began.elapsed() < Duration::from_secs(20), "no progress");
        std::thread::sleep(Duration::from_millis(5));
    }
    shot(app, "7-shaders-running");
    assert!(!on_page(app, id::NEXT) && !on_page(app, id::BACK));
    click(app, id::CANCEL);
    settle(app);
    let Shaders::Ended(end) = &app.shaders else {
        panic!("still running");
    };
    assert_eq!(*end, End::Canceled);
    shot(app, "7-shaders-canceled");
    fs::remove_file(app.root.join("mode.txt")).unwrap();
    click(app, id::PREPARE);
    settle(app);
    assert!(matches!(app.shaders, Shaders::Ended(End::Ready)));
    click(app, id::NEXT);
    assert_eq!(app.page, Page::Finish);
    shot(app, "8-finish");
    click(app, id::OPEN);
    assert!(!app.open);
    assert_eq!(click(app, id::NEXT), Action::Quit);

    let log = fs::read_to_string(app.root.join("logs/setup.log")).unwrap();
    assert!(log.contains("Installed: "), "{log}");
    let place = desk.dir.path().to_string_lossy().into_owned();
    assert!(!log.contains(&place), "{log}");
}

#[test]
fn install_stops_and_starts_again() {
    let mut desk = desk();
    let app = &mut desk.app;
    to_install(app);
    // The thread may be done before the press; both ends are fine, but never
    // half an install.
    if on_page(app, id::CANCEL) {
        click(app, id::CANCEL);
    }
    settle(app);
    if let Install::Failed(why) = &app.install {
        assert!(why.contains("canceled"), "{why}");
        assert!(!app.root.join("larp-launcher.exe").exists());
        assert!(!app.can_go_on());
        shot(app, "4-install-canceled");
        click(app, id::RETRY);
        settle(app);
    }
    assert!(matches!(app.install, Install::Ready(_)));
}

#[test]
fn problems_block_the_way_and_say_why() {
    let mut desk = desk();
    let app = &mut desk.app;
    // An old Windows.
    let good = app.checks.clone();
    app.checks = pc::checks(
        Some(Os {
            major: 6,
            build: 7601,
            x64: true,
        }),
        &app.hw,
        false,
    );
    assert!(!on_page(app, id::NEXT));
    shot(app, "1-pc-old");
    app.checks = good;
    // The list of files is missing.
    let list = std::mem::replace(
        &mut app.list,
        Err(Problem::NoFiles("jbg-files.json".into()).to_string()),
    );
    assert!(!on_page(app, id::NEXT));
    shot(app, "1-pc-no-files");
    app.list = list;
    click(app, id::NEXT);

    // Not a game.
    let game = app.game.take();
    assert!(!on_page(app, id::NEXT));
    shot(app, "2-game-none");
    assert_eq!(click(app, id::BROWSE), Action::PickFolder(Place::Game));
    app.folder(Place::Game, desk.dir.path().to_owned());
    settle(app);
    assert!(app.game.is_none() && app.game_error.is_some());
    shot(app, "2-game-wrong");
    app.game = game;
    app.game_error = None;
    shot(app, "2-game");
    click(app, id::NEXT);

    // Drives.
    shot(app, "3-drives");
    app.drives[0].free = 4 << 30;
    app.judge();
    assert!(!on_page(app, id::NEXT));
    shot(app, "3-drives-full");
    app.drives[0].free = 400 << 30;
    app.drives[0].kind = Kind::HardDisk;
    app.judge();
    assert!(on_page(app, id::NEXT));
    app.newer = Some("0.9.0".into());
    assert!(!on_page(app, id::NEXT));
    shot(app, "3-drives-newer");
    click(app, id::OLDER);
    assert!(on_page(app, id::NEXT));
    // A cache folder the launcher would refuse.
    app.cache = Some(desk.dir.path().join("cache"));
    app.judge();
    assert!(!on_page(app, id::NEXT));
    click(app, id::DEFAULT_CACHE);
    assert!(on_page(app, id::NEXT));
}

#[test]
fn an_lmb_cache_needs_an_answer_and_is_copied() {
    let mut desk = desk();
    let base = desk.app.drives[0].root.clone();
    let lmb = base.join("larp-more-better").join("cache-v07");
    write(&lmb, "pack.data", b"compiled");
    let app = &mut desk.app;
    click(app, id::NEXT);
    click(app, id::NEXT);
    app.lmb = Some(lmb.clone());
    app.cache = Some(base.join("JBG Shader Cache"));
    app.judge();
    shot(app, "3-drives-lmb");
    assert!(!on_page(app, id::NEXT));
    click(app, id::LMB_NEW);
    assert_eq!(app.lmb_copy, Some(false));
    click(app, id::LMB_COPY);
    shot(app, "3-drives-lmb-copy");
    click(app, id::NEXT);
    settle(app);
    if let Install::Failed(why) = &app.install {
        panic!("{why}");
    }
    assert!(!base.join(".JBG Shader Cache.catalog.lock").exists());
    let copy = base.join("JBG Shader Cache/pack.data");
    assert_eq!(fs::read(copy).unwrap(), b"compiled");
    assert_eq!(fs::read(lmb.join("pack.data")).unwrap(), b"compiled");
    let cfg = larp_launcher::store::load_lmb(&app.root).unwrap();
    assert_eq!(cfg.meta.lmb_cache, "copy");
}

#[test]
fn extras_are_only_copied_after_a_yes() {
    let mut desk = desk();
    let file = desk.dir.path().join("bbc_mods.dll");
    fs::write(&file, dll(b"mod")).unwrap();
    let app = &mut desk.app;
    to_install(app);
    settle(app);
    click(app, id::NEXT);
    let button = id::PART + Part::Mods as u32;
    let target = app.root.join("bin/bbc_mods.dll");

    assert_eq!(click(app, button), Action::PickFiles(Part::Mods));
    app.files(Part::Mods, vec![file.clone()]);
    settle(app);
    assert!(app.picked.is_some(), "{:?}", app.part_notes);
    shot(app, "5-extras-consent");
    // Enter on the page that asks does not mean yes.
    app.input(Input::Enter);
    settle(app);
    assert!(app.picked.is_none() && !target.exists());

    app.files(Part::Mods, vec![file]);
    settle(app);
    click(app, id::YES);
    settle(app);
    assert!(target.is_file(), "{:?}", app.part_notes);
    shot(app, "5-extras-installed");

    app.files(Part::Mfg, vec![desk.dir.path().join("missing.dll")]);
    settle(app);
    assert!(matches!(app.part_notes[1], Some((false, _))));

    app.hw = serde_json::from_value(serde_json::json!({
        "gpu": "AMD Radeon RX 7800 XT", "dedicated_mib": 16368
    }))
    .unwrap();
    assert!(!on_page(app, id::PART) && !on_page(app, id::PART + 1));
    shot(app, "5-extras-amd");
    click(app, id::NEXT);
    assert_eq!(app.page, Page::Shaders, "no NVIDIA page on an AMD card");
}

#[test]
fn uninstall_page_keeps_saves() {
    let mut desk = desk();
    let app = &mut desk.app;
    to_install(app);
    settle(app);
    let root = app.root.clone();
    write(&root, "data/save.bin", b"my save");
    write(&root, "bin/presets/Day.ini", b"day=2\n");
    let mut app = App::uninstall(&root, &root.join("jbg-setup.exe"));
    settle(&mut app);
    shot(&mut app, "9-uninstall");
    assert!(app.removal.keep_saves);
    // Escape and Enter do not remove anything here.
    app.input(Input::Escape);
    assert!(app.removed.is_none() && root.join("larp-launcher.exe").is_file());
    click(&mut app, id::REMOVE);
    settle(&mut app);
    shot(&mut app, "9-uninstall-done");
    assert!(matches!(app.removed, Some(Ok(_))));
    assert_eq!(fs::read(root.join("data/save.bin")).unwrap(), b"my save");
    assert!(!root.join("larp-launcher.exe").exists());
    assert_eq!(click(&mut app, id::BACK), Action::Quit);
}

#[test]
fn keyboard_reaches_everything() {
    let mut desk = desk();
    let app = &mut desk.app;
    for page in [Page::Pc, Page::Game, Page::Drives, Page::Finish] {
        app.page = page;
        paint(app, SIZE);
        let mut left: Vec<u32> = app.hits.iter().map(|h| h.node).collect();
        for _ in 0..left.len() {
            app.input(Input::Tab { back: false });
            let focus = app.focus;
            left.retain(|n| *n != focus);
        }
        assert!(left.is_empty(), "{page:?}: {left:?}");
        shot(app, &format!("k-{page:?}"));
    }
}

#[test]
fn closing_waits_for_running_work() {
    let mut desk = desk();
    let app = &mut desk.app;
    to_install(app);
    if app.close() == Action::None {
        assert!(app.closing);
        let began = Instant::now();
        while app.poll().1 != Action::Quit {
            assert!(began.elapsed() < Duration::from_secs(60));
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    assert!(!matches!(app.install, Install::Running));
}

/// Characters the fonts lack would show as boxes.
#[test]
fn fonts_have_the_signs_in_use() {
    assert_eq!(TextSystem::new().missing_glyphs("…·%:ąéß"), []);
}
