use super::*;
use launch::prep::{Fault, Progress, Stage};

const LEFT: u32 = 37;
const UP: u32 = 38;
const DOWN: u32 = 40;
const ENTER: u32 = 13;
const ESC: u32 = 27;
const PAD_DOWN: u16 = 2;
const PAD_A: u16 = 4096;
const PAD_B: u16 = 8192;
const SIZES: [(u32, u32); 2] = [(1280, 800), (1024, 680)];

fn mode_on_disk(a: &AppState) -> Result<String> {
    Ok(saved(a)?.launcher.play_mode)
}

fn choice(mode: PlayMode) -> u32 {
    PLAY_CHOICE
        + PlayMode::CHOICES
            .iter()
            .position(|m| *m == mode)
            .expect("a choice") as u32
}

fn report(a: &AppState, progress: &Progress) -> Result<()> {
    fs::create_dir_all(a.root.join("logs"))?;
    Ok(fs::write(
        a.root.join(launch::prep::REPORT),
        serde_json::to_vec(progress)?,
    )?)
}

fn prepare(a: &mut AppState, launch: bool) -> (Arc<Mutex<Option<i32>>>, Arc<AtomicBool>) {
    let code = Arc::new(Mutex::new(None));
    let killed = Arc::new(AtomicBool::new(false));
    a.begin_prep(
        Box::new(Fake {
            code: code.clone(),
            killed: killed.clone(),
        }),
        launch,
    );
    (code, killed)
}

fn failure(fault: Fault) -> Progress {
    Progress {
        stage: Stage::Failed,
        fault: Some(fault),
        message: "Preparing shaders can need 5.0 GB free on the drive with C:\\Users\\someone\\AppData\\Local\\jbg-cache\\cache-v07, and 1.0 GB is free.".into(),
        ..Default::default()
    }
}

/// A whole preparation that ends with `progress`.
fn ended(a: &mut AppState, launch: bool, code: i32, progress: &Progress) -> Result<Action> {
    let (exit, _) = prepare(a, launch);
    report(a, progress)?;
    *exit.lock().unwrap() = Some(code);
    let action = poll_now(a)?;
    a.until = 0.;
    frame(a)?;
    Ok(action)
}

#[test]
fn play_starts_as_before_until_a_choice_is_made() -> Result<()> {
    let d = tempfile::tempdir()?;
    let mut a = app(d.path())?;
    assert_eq!(a.play_mode(), PlayMode::Standard);
    assert!(!a.skips_prewarm());
    assert_eq!(click(&mut a, PLAY)?, Action::Play);
    assert!(!fs::read_to_string(d.path().join("lmb.toml"))?.contains("play_mode"));
    Ok(())
}

#[test]
fn each_choice_runs_is_remembered_and_becomes_play() -> Result<()> {
    for mode in PlayMode::CHOICES {
        let d = tempfile::tempdir()?;
        let mut a = app(d.path())?;
        click(&mut a, PLAY_MORE)?;
        frame(&mut a)?;
        assert_eq!(click(&mut a, choice(mode))?, mode.action());
        assert!(!a.play_menu);
        assert_eq!(mode_on_disk(&a)?, mode.key());
        assert_eq!(a.skips_prewarm(), mode == PlayMode::NoPrep);
        let mut again = reopened_at_home(d.path())?;
        assert_eq!(again.play_mode(), mode);
        frame(&mut again)?;
        assert_eq!(click(&mut again, PLAY)?, mode.action());
    }
    Ok(())
}

#[test]
fn an_unknown_saved_choice_means_the_standard_start() {
    assert_eq!(PlayMode::parse("later"), PlayMode::Standard);
    for mode in PlayMode::CHOICES {
        assert_eq!(PlayMode::parse(mode.key()), mode);
    }
}

#[test]
fn the_menu_works_with_the_keyboard() -> Result<()> {
    let d = tempfile::tempdir()?;
    let mut a = app(d.path())?;
    a.focus = PLAY_MORE;
    a.input(Input::Key(ENTER))?;
    frame(&mut a)?;
    assert!(a.play_menu);
    assert_eq!(a.focus, PLAY_CHOICE);
    a.input(Input::Key(UP))?;
    assert_eq!(a.focus, PLAY_CHOICE + 2, "wraps inside the menu");
    a.input(Input::Key(LEFT))?;
    a.input(Input::Key(DOWN))?;
    assert_eq!(a.focus, PLAY_CHOICE + 2);
    assert_eq!(a.input(Input::Key(ESC))?, Action::None);
    assert!(!a.play_menu);
    assert_eq!((a.page, a.focus), (Page::Home, PLAY_MORE));
    assert_eq!(mode_on_disk(&a)?, "");
    a.input(Input::Key(ENTER))?;
    frame(&mut a)?;
    a.input(Input::Key(DOWN))?;
    assert_eq!(
        a.input(Input::Key(ENTER))?,
        Action::Prepare { launch: false }
    );
    assert_eq!(mode_on_disk(&a)?, "prep_only");
    Ok(())
}

#[test]
fn the_menu_works_with_a_gamepad() -> Result<()> {
    let d = tempfile::tempdir()?;
    let mut a = app(d.path())?;
    a.focus = PLAY;
    a.input(Input::Pad(8))?;
    assert_eq!(a.focus, PLAY_MORE, "the arrow is right of PLAY");
    a.input(Input::Pad(PAD_A))?;
    frame(&mut a)?;
    assert!(a.play_menu);
    a.input(Input::Pad(PAD_B))?;
    assert!(!a.play_menu);
    a.input(Input::Pad(PAD_A))?;
    frame(&mut a)?;
    a.input(Input::Pad(PAD_DOWN))?;
    a.input(Input::Pad(PAD_DOWN))?;
    assert_eq!(
        a.input(Input::Pad(PAD_A))?,
        Action::Prepare { launch: true }
    );
    assert_eq!(mode_on_disk(&a)?, "prep_launch");
    Ok(())
}

#[test]
fn a_click_elsewhere_only_closes_the_menu() -> Result<()> {
    let d = tempfile::tempdir()?;
    let mut a = app(d.path())?;
    click(&mut a, PLAY_MORE)?;
    frame(&mut a)?;
    assert_eq!(click(&mut a, NAV_SETTINGS)?, Action::None);
    assert!(!a.play_menu);
    assert_eq!(a.page, Page::Home);
    frame(&mut a)?;
    click(&mut a, PLAY_MORE)?;
    frame(&mut a)?;
    click(&mut a, PLAY_MORE)?;
    assert!(!a.play_menu, "the arrow closes it too");
    Ok(())
}

#[test]
fn the_shader_cache_page_offers_the_choices_and_the_way_back() -> Result<()> {
    let d = tempfile::tempdir()?;
    let mut a = app(d.path())?;
    for (i, mode) in PlayMode::CHOICES.into_iter().enumerate() {
        a.goto(Page::Shader);
        frame(&mut a)?;
        assert_eq!(click(&mut a, PREP_PAGE + i as u32)?, mode.action());
        assert_eq!(mode_on_disk(&a)?, mode.key());
    }
    a.goto(Page::Shader);
    frame(&mut a)?;
    assert_eq!(click(&mut a, PREP_PAGE + 3)?, Action::None);
    assert_eq!(a.play_mode(), PlayMode::Standard);
    assert!(!fs::read_to_string(d.path().join("lmb.toml"))?.contains("play_mode"));
    Ok(())
}

#[test]
fn without_a_game_folder_a_choice_asks_for_it() -> Result<()> {
    let d = tempfile::tempdir()?;
    let mut a = app(d.path())?;
    a.game = None;
    assert_eq!(a.start_mode(PlayMode::PrepLaunch)?, Action::None);
    assert_eq!(a.page, Page::Setup(1));
    Ok(())
}

#[test]
fn progress_is_shown_and_success_starts_the_game_only_when_asked() -> Result<()> {
    let d = tempfile::tempdir()?;
    let mut a = app(d.path())?;
    let done = Progress {
        stage: Stage::Done,
        done: 400,
        ready: 98_259,
        ..Default::default()
    };
    prepare(&mut a, true);
    report(
        &a,
        &Progress {
            stage: Stage::Compiling,
            done: 50,
            total: 200,
            ..Default::default()
        },
    )?;
    assert_eq!(poll_now(&mut a)?, Action::None);
    let shown = &a.launch.as_ref().unwrap().prep.as_ref().unwrap().progress;
    assert_eq!(shown.fraction(), Some(0.25));
    frame(&mut a)?;
    assert_eq!(parts(&a, CANCEL), [Part::Button]);
    assert!(parts(&a, PLAY).is_empty() && parts(&a, PLAY_MORE).is_empty());
    a.launch = None;

    assert_eq!(ended(&mut a, true, 0, &done)?, Action::Play);
    let nothing = Progress {
        stage: Stage::Nothing,
        ..Default::default()
    };
    assert_eq!(ended(&mut a, true, 0, &nothing)?, Action::Play);
    for progress in [&done, &nothing] {
        assert_eq!(ended(&mut a, false, 0, progress)?, Action::None);
        assert_eq!(a.page, Page::PrepResult);
        assert_eq!(a.focus, PREP_LAUNCH);
    }
    assert_eq!(click(&mut a, PREP_LAUNCH)?, Action::Play);
    Ok(())
}

#[test]
fn cancel_stops_preparation_and_never_starts_the_game() -> Result<()> {
    let d = tempfile::tempdir()?;
    let mut a = app(d.path())?;
    let (_, killed) = prepare(&mut a, true);
    frame(&mut a)?;
    click(&mut a, CANCEL)?;
    assert!(killed.load(Ordering::SeqCst));
    frame(&mut a)?;
    assert!(parts(&a, CANCEL).is_empty(), "Cancel is offered once");
    assert_eq!(poll_now(&mut a)?, Action::None);
    assert_eq!(a.page, Page::Home);
    assert!(a.message.contains("canceled"), "{}", a.message);

    // Even when the engine finished in the same moment.
    let (code, _) = prepare(&mut a, true);
    frame(&mut a)?;
    click(&mut a, CANCEL)?;
    report(
        &a,
        &Progress {
            stage: Stage::Done,
            ..Default::default()
        },
    )?;
    *code.lock().unwrap() = Some(0);
    assert_eq!(poll_now(&mut a)?, Action::None);

    let (_, killed) = prepare(&mut a, false);
    a.closing();
    assert!(
        killed.load(Ordering::SeqCst),
        "closing the launcher cancels"
    );
    Ok(())
}

#[test]
fn every_failure_before_a_launch_asks_first() -> Result<()> {
    let d = tempfile::tempdir()?;
    let mut a = app(d.path())?;
    for fault in [
        Fault::GameRunning,
        Fault::PrepRunning,
        Fault::LowDisk,
        Fault::Unsupported,
        Fault::Engine,
    ] {
        assert_eq!(ended(&mut a, true, 1, &failure(fault))?, Action::None);
        assert_eq!(a.page, Page::PrepResult, "{fault:?}");
        assert!(!parts(&a, PREP_CLOSE).is_empty());
        assert_eq!(click(&mut a, PREP_LAUNCH)?, Action::Play, "{fault:?}");

        ended(&mut a, true, 1, &failure(fault))?;
        assert_eq!(
            click(&mut a, PREP_RETRY)?,
            Action::Prepare { launch: true },
            "{fault:?}"
        );
        ended(&mut a, true, 1, &failure(fault))?;
        assert_eq!(a.input(Input::Key(ESC))?, Action::None);
        assert_eq!(a.page, Page::Home);

        assert_eq!(ended(&mut a, false, 1, &failure(fault))?, Action::None);
        assert!(parts(&a, PREP_LAUNCH).is_empty());
        assert_eq!(a.focus, PREP_RETRY);
        assert_eq!(
            click(&mut a, PREP_RETRY)?,
            Action::Prepare { launch: false }
        );
    }
    Ok(())
}

#[test]
fn a_supervisor_that_dies_without_a_word_is_a_failure() -> Result<()> {
    let d = tempfile::tempdir()?;
    let mut a = app(d.path())?;
    // The report on disk is then the other run's.
    ended(&mut a, true, launch::prep::BUSY, &Progress::default())?;
    let shown = &a.prep_result.as_ref().unwrap().progress;
    assert_eq!(shown.fault, Some(Fault::PrepRunning));
    let half = Progress {
        stage: Stage::Compiling,
        done: 5,
        total: 10,
        ..Default::default()
    };
    for (code, progress) in [(-1, half.clone()), (0, half), (0, Progress::default())] {
        assert_eq!(ended(&mut a, true, code, &progress)?, Action::None);
        let shown = &a.prep_result.as_ref().unwrap().progress;
        assert_eq!(
            (shown.stage, shown.fault),
            (Stage::Failed, Some(Fault::Engine))
        );
    }
    Ok(())
}

#[test]
fn preparation_starts_from_a_clean_report_and_not_twice() -> Result<()> {
    let d = tempfile::tempdir()?;
    let mut a = app(d.path())?;
    report(&a, &failure(Fault::Engine))?;
    a.prep_preflight()?;
    assert_eq!(launch::prep::read_progress(&a.root), None);
    prepare(&mut a, false);
    assert!(a.prep_preflight().is_err() && a.preflight().is_err());
    Ok(())
}

/// Every control can be hit at its middle and stays inside the window.
fn check_hits(a: &mut AppState, what: &str) -> Result<()> {
    for (w, h) in SIZES {
        a.paint(OutputSpec::new(w, h, 1))?;
        a.soft_publish();
        let menu = a.play_menu.then(|| {
            a.hits
                .iter()
                .filter(|h| (PLAY_CHOICE..PREP_PAGE).contains(&h.node))
                .map(|h| h.rect)
                .collect::<Vec<_>>()
        });
        let mut tested = 0;
        for hit in a.hits.iter().filter(|h| h.part != Part::Label) {
            let r = hit.rect;
            let (x, y) = (r.x + r.w * 0.5, r.y + r.h * 0.5);
            assert!(
                r.x >= 0. && r.y >= 0. && r.right() <= w as f32 && r.bottom() <= h as f32,
                "{} leaves the window: {what} {w}x{h}",
                hit.node
            );
            let ours = (PLAY_MORE..=2093).contains(&hit.node);
            // The open menu covers what lies under it.
            if !ours && menu.iter().flatten().any(|m| m.contains(x, y)) {
                continue;
            }
            assert!(
                a.hits
                    .test(x, y, a.displayed, a.mask)
                    .is_some_and(|got| got.node == hit.node && got.part == hit.part),
                "{} is covered: {what} {w}x{h}",
                hit.node
            );
            tested += 1;
        }
        assert_eq!(tested == 0, what == "progress-stopping", "{what}");
        let ours: Vec<_> = a
            .hits
            .iter()
            .filter(|h| h.node == PLAY || (PLAY_MORE..=2093).contains(&h.node))
            .map(|h| (h.node, h.rect))
            .collect();
        for (i, (id, p)) in ours.iter().enumerate() {
            assert!(
                p.w >= 36. && p.h >= 30.,
                "{id} is too small: {what} {w}x{h}"
            );
            for (other, q) in &ours[i + 1..] {
                let apart = p.right() <= q.x + 0.5
                    || q.right() <= p.x + 0.5
                    || p.bottom() <= q.y + 0.5
                    || q.bottom() <= p.y + 0.5;
                assert!(apart, "{id} overlaps {other}: {what} {w}x{h}");
            }
        }
    }
    Ok(())
}

/// Every state of the feature, for the hit test and the review images.
fn each_state(
    a: &mut AppState,
    mut check: impl FnMut(&mut AppState, &str) -> Result<()>,
) -> Result<()> {
    a.goto(Page::Home);
    a.until = 0.;
    check(a, "home")?;
    a.toggle_play_menu();
    check(a, "menu")?;
    a.close_play_menu();
    for mode in PlayMode::CHOICES {
        a.set_play_mode(mode)?;
        a.until = 0.;
        check(a, mode.key())?;
    }
    a.toggle_play_menu();
    check(a, "menu-remembered")?;
    a.close_play_menu();
    a.goto(Page::Shader);
    check(a, "shader-page")?;

    let running = Progress {
        stage: Stage::Compiling,
        done: 23_517,
        total: 68_659,
        ready: 30_000,
        ..Default::default()
    };
    prepare(a, true);
    check(a, "progress-checking")?;
    for (name, stage) in [
        ("progress-collecting", Stage::Collecting),
        ("progress-translating", Stage::Translating),
        ("progress-compiling", Stage::Compiling),
        ("progress-finishing", Stage::Finishing),
    ] {
        let prep = a.launch.as_mut().unwrap().prep.as_mut().unwrap();
        prep.progress = Progress {
            stage,
            ..running.clone()
        };
        prep.began = Instant::now()
            .checked_sub(Duration::from_secs(432))
            .unwrap_or_else(Instant::now);
        check(a, name)?;
    }
    a.launch.as_mut().unwrap().canceled = true;
    check(a, "progress-stopping")?;
    a.launch = None;

    let done = Progress {
        stage: Stage::Done,
        done: 68_659,
        ready: 30_000,
        refused: 3,
        ..Default::default()
    };
    for (name, launch, code, progress) in [
        ("result-done", false, 0, done.clone()),
        ("result-already", false, 0, Progress { done: 0, refused: 0, ..done }),
        ("result-nothing", false, 0, Progress { stage: Stage::Nothing, ..Default::default() }),
        ("error-disk", false, 1, failure(Fault::LowDisk)),
        ("error-disk-launch", true, 1, failure(Fault::LowDisk)),
        ("error-game-launch", true, 1, Progress {
            message: "The game is running and is using its shader cache. Close it first.".into(),
            ..failure(Fault::GameRunning)
        }),
        ("error-prep", false, 1, Progress {
            message: "Another shader preparation or launch is already running. Wait for it to finish.".into(),
            ..failure(Fault::PrepRunning)
        }),
        ("error-unsupported", true, 1, Progress {
            message: "The installed engine cannot prepare shaders before launch. It still prepares them while the game starts.".into(),
            ..failure(Fault::Unsupported)
        }),
        ("error-long", true, 1, Progress {
            message: "worker 1 failed while writing the pipeline pack ".repeat(12),
            ..failure(Fault::Engine)
        }),
    ] {
        ended(a, launch, code, &progress)?;
        check(a, name)?;
    }
    Ok(())
}

#[test]
fn every_state_has_free_hit_areas_at_both_sizes() -> Result<()> {
    let d = tempfile::tempdir()?;
    let mut a = app(d.path())?;
    a.hw.vendor = Some(0x10de);
    a.hw.dedicated_mib = Some(12281);
    each_state(&mut a, check_hits)
}

/// Writes every state to `LARP_PREVIEW_OUT`. A layout review aid.
#[test]
#[ignore = "writes review images"]
fn preview_states() -> Result<()> {
    let out = PathBuf::from(std::env::var_os("LARP_PREVIEW_OUT").context("LARP_PREVIEW_OUT")?);
    fs::create_dir_all(&out)?;
    let d = tempfile::tempdir()?;
    let mut a = app(d.path())?;
    a.public_updates = false;
    a.hw.vendor = Some(0x10de);
    a.hw.gpu_arch = Some("ada".into());
    a.hw.dedicated_mib = Some(12281);
    a.recheck();
    each_state(&mut a, |a, name| {
        for (w, h) in SIZES {
            a.paint(OutputSpec::new(w, h, 1))?;
            a.soft_publish();
            larp_ui::soft::write_png(&a.software(), &out.join(format!("{name}-{w}x{h}.png")))?;
        }
        Ok(())
    })
}
