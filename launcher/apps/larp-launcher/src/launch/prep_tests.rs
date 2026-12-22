use super::*;

const LISTED: &str = "precompile: 98659 recipes listed, 98659 chosen, 30000 already compiled, 68659 to compile, 0 without shaders";
const TRANSLATED: &str = "precompile: translated 19033 of 19033 shaders (0 failed) and 330 quad mask variants in 228.9 s";
const SUMMARY: &str = "precompile: compiled=400 made=398 skipped_warm=98259 faulty_skipped=0 wall_s=1.74 rate_per_s=229.9";

fn after(lines: &[&str]) -> Progress {
    let mut p = Progress::default();
    for line in lines {
        observe(&mut p, line);
    }
    p
}

#[test]
fn engine_lines_become_stage_count_and_percent() {
    let p = after(&[LISTED]);
    assert_eq!(
        (p.stage, p.ready, p.total),
        (Stage::Translating, 30_000, 68_659)
    );
    assert_eq!(p.fraction(), None, "translation has no count");
    assert_eq!(after(&[LISTED, TRANSLATED]).fraction(), Some(0.));

    let p = after(&[
        LISTED,
        TRANSLATED,
        "precompile: 17164/68659 compiled, 17160 made, 4 faulty, 77.1/s",
    ]);
    assert_eq!(
        (p.stage, p.done, p.total),
        (Stage::Compiling, 17_164, 68_659)
    );
    assert!((p.fraction().unwrap() - 0.25).abs() < 0.001);

    let p = after(&[LISTED, SUMMARY]);
    assert_eq!(
        (p.stage, p.done, p.ready, p.refused),
        (Stage::Done, 400, 98_259, 2)
    );
    let p = after(&["precompile: skipped (no pipeline catalog in this cache)"]);
    assert_eq!(p.stage, Stage::Nothing);
}

#[test]
fn other_engine_output_changes_nothing() {
    let mut p = after(&[LISTED]);
    let before = p.clone();
    for line in [
        "",
        "worker 1: 5/10 compiled, 5 made",
        "precompile: worker 1 (shard 1-2-3) Crashed with exit code: 143; faulty [], left for the next run [], compiled again 0",
        "precompile: 68659 records in 10498 shader groups across 3 workers x 3 threads",
        "precompile: x/y compiled, 1 made, 0 faulty, 0.0/s",
    ] {
        assert!(!observe(&mut p, line), "{line}");
    }
    assert_eq!(p, before);
}

#[test]
fn command_names_the_cache_settings_tier_and_split() -> Result<()> {
    let d = tempfile::tempdir()?;
    let (cache, settings) = (d.path().join("my cache"), d.path().join("settings.ini"));
    let mut request = Request {
        cache: &cache,
        settings: Some(&settings),
        tier: "full",
        workers: 3,
        threads: 2,
    };
    let args = arguments(&request)?;
    let mut expected = vec![
        "precompile",
        "--cache-dir",
        cache.to_str().unwrap(),
        "--skip-missing-catalog",
        "--tier",
        "full",
        "--procs",
        "3",
        "--threads",
        "2",
    ];
    assert_eq!(args[..expected.len()], expected[..]);
    expected.extend(["--settings", settings.to_str().unwrap()]);
    assert_eq!(args, expected);
    request.settings = None;
    assert!(!arguments(&request)?.contains(&"--settings".to_owned()));
    request.cache = Path::new("cache");
    assert!(arguments(&request).is_err());
    // An engine must offer every option the command uses.
    let help = expected.join("\n");
    assert!(supported(&help));
    assert!(!supported(&help.replace("--procs", "")));
    assert!(!supported("Usage: larp.exe run"));
    Ok(())
}

#[test]
fn the_split_leaves_processors_free_and_respects_memory() {
    assert_eq!(split(12, 31_861), (3, 3));
    assert_eq!(split(1, 8192), (1, 1));
    for logical in 2..=128 {
        for ram in [0, 8192, 16_384, 24_576, 32_768, 131_072] {
            let (workers, threads) = split(logical, ram);
            assert!(workers >= 1 && threads >= 1);
            assert!(
                workers * threads < logical,
                "{logical} processors, {ram} MiB: {workers}x{threads}"
            );
            assert!(ram == 0 || ram > 16_384 || workers <= 2);
        }
    }
}

#[test]
fn shader_settings_follow_lmb_toml_and_blank_overrides() -> Result<()> {
    let vars = |text: &str| -> Result<Map<String>> { Ok(shader_vars(&LmbConfig::parse(text)?)) };
    assert_eq!(vars("")?["LARP_RR_RT_BLEND"], "off");
    assert!(!vars("")?.contains_key("LARP_HDR"));
    assert!(!vars("")?.contains_key("LARP_GI_STEADY"));
    assert_eq!(
        vars("[graphics]\ngi_steady = true\n")?["LARP_GI_STEADY"],
        "1"
    );
    assert_eq!(
        vars("[graphics]\ngi_steady = false\n")?["LARP_GI_STEADY"],
        "0"
    );
    let hdr = vars("[display]\nhdr = true\n[graphics]\nvignette = false\n")?;
    assert_eq!(hdr["LARP_HDR"], "1");
    assert_eq!(
        (&*hdr["LARP_VIGNETTE"], &*hdr["LARP_HDR_VIGNETTE"]),
        ("0", "0")
    );
    let blank = vars("[display]\nhdr = true\n[overrides]\nLARP_HDR = \"\"\n")?;
    assert!(!blank.contains_key("LARP_HDR"));
    Ok(())
}

#[test]
fn the_tier_matches_the_start_up_prewarm() {
    let mut cfg = LmbConfig::default();
    for (set, low, expected) in [
        ("full", "off", "full"),
        ("fast", "off", "essential"),
        ("essential", "off", "essential"),
        ("off", "off", "full"),
        ("", "on", "essential"),
    ] {
        cfg.graphics.prewarm_tier = set.into();
        cfg.graphics.low_memory = low.into();
        assert_eq!(tier(&cfg), expected, "{set} {low}");
    }
}

#[test]
fn launch_without_prep_turns_the_prewarm_off() {
    let mut vars = Map::from([("LARP_PREWARM_TIER".into(), "full".into())]);
    without_prewarm(&mut vars);
    assert_eq!(vars["LARP_PREWARM_TIER"], "off");
}

#[test]
fn low_disk_space_is_refused_with_both_numbers() -> Result<()> {
    let d = tempfile::tempdir()?;
    let pipelines = d.path().join("pipelines");
    fs::create_dir_all(d.path().join("shaders"))?;
    fs::create_dir_all(&pipelines)?;
    assert_eq!(space_needed(d.path(), &pipelines, 3), RESERVE);
    fs::write(d.path().join("shaders/shaders.data"), [0; 1000])?;
    fs::write(pipelines.join(CATALOG), [0; 10])?;
    let need = space_needed(d.path(), &pipelines, 3);
    assert_eq!(need, 3 * 1010 + 900 + RESERVE);
    check_space(d.path(), need, need)?;
    let (fault, text) = explain(&check_space(d.path(), need, 1 << 30).unwrap_err());
    assert_eq!(fault, Fault::LowDisk);
    assert!(text.contains("2.0 GB") && text.contains("1.0 GB"), "{text}");
    Ok(())
}

#[test]
fn failures_are_sorted_for_the_player() {
    for (text, fault) in [
        (PREP_RUNNING, Fault::PrepRunning),
        (
            "another precompile is running on D:\\cache",
            Fault::PrepRunning,
        ),
        ("another launch in progress", Fault::PrepRunning),
        (
            "game already running at this installation",
            Fault::GameRunning,
        ),
        (
            "blobs.data is in use by another process (a running game or precompile)",
            Fault::GameRunning,
        ),
        (
            "write blobs: There is not enough space (os error 112)",
            Fault::LowDisk,
        ),
        ("device removed", Fault::Engine),
    ] {
        let (got, message) = explain(&anyhow::anyhow!("{text}").context("Outer"));
        assert_eq!(got, fault, "{text}");
        assert!(!message.is_empty());
    }
    assert_eq!(
        engine_failure("noise\nError: precompile: device removed\n\n", 1),
        "device removed"
    );
    assert!(engine_failure("", -1_073_741_819).contains("0xc0000005"));
}

#[test]
fn a_tail_returns_whole_lines_once() -> Result<()> {
    let d = tempfile::tempdir()?;
    let path = d.path().join("log");
    let mut tail = Tail::default();
    assert!(tail.lines(&path).is_empty());
    let mut file = fs::File::create(&path)?;
    file.write_all(b"one\ntw")?;
    assert_eq!(tail.lines(&path), ["one"]);
    assert!(tail.lines(&path).is_empty());
    file.write_all(b"o\r\nthree\n")?;
    assert_eq!(tail.lines(&path), ["two", "three"]);
    Ok(())
}

#[test]
fn leftovers_of_stopped_workers_go_and_finished_work_stays() -> Result<()> {
    let d = tempfile::tempdir()?;
    let pipelines = d.path();
    let ours = pipelines.join(".precompile-1-w0");
    let foreign = pipelines.join(".precompile-mine");
    for dir in [&ours, &foreign] {
        fs::create_dir_all(dir.join("shaders"))?;
        fs::write(dir.join("shaders/shaders.data"), [0; 100])?;
        fs::write(dir.join("root-signatures.bin"), [0; 5])?;
    }
    fs::write(ours.join(PRIVATE_SENTINEL), [])?;
    fs::write(ours.join(CATALOG), [0; 10])?;
    fs::write(pipelines.join(CATALOG), [0; 10])?;
    fs::write(pipelines.join("blobs.shard-1.bin"), [0; 10])?;
    assert_eq!(
        clear_worker_copies(pipelines)?,
        0,
        "no engine lock file yet"
    );
    let lock = fs::File::create(pipelines.join(ENGINE_LOCK))?;
    lock.try_lock()?;
    assert!(clear_worker_copies(pipelines).is_err());
    assert!(ours.join("shaders").exists());
    // A worker the driver still holds lets go a moment later.
    let late = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        drop(lock);
    });
    assert_eq!(clear_after_stop(pipelines, Duration::from_secs(10))?, 110);
    late.join().unwrap();
    assert!(!ours.join("shaders").exists() && ours.join("root-signatures.bin").exists());
    assert!(foreign.join("shaders/shaders.data").exists());
    assert!(pipelines.join(CATALOG).exists() && pipelines.join("blobs.shard-1.bin").exists());
    Ok(())
}

/// Stands in for the engine and, as `worker`, for a process it started.
#[test]
fn stand_in_engine() {
    let Ok(mode) = std::env::var("LARP_PREP_STAND_IN") else {
        return;
    };
    println!();
    match mode.as_str() {
        "worker" => std::thread::sleep(Duration::from_secs(60)),
        "done" => println!("{LISTED}\n{SUMMARY}"),
        "silent" => println!("{LISTED}"),
        "broken" => {
            println!("{LISTED}\n{TRANSLATED}");
            eprintln!("Error: precompile: device removed");
            std::process::exit(1);
        }
        _ => {
            let worker = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", STAND_IN, "--nocapture"])
                .env("LARP_PREP_STAND_IN", "worker")
                .spawn()
                .unwrap();
            fs::write("worker.pid", worker.id().to_string()).unwrap();
            println!(
                "{LISTED}\n{TRANSLATED}\nprecompile: 5/68659 compiled, 5 made, 0 faulty, 1.0/s"
            );
            std::thread::sleep(Duration::from_secs(60));
        }
    }
    std::process::exit(0);
}
const STAND_IN: &str = "launch::prep::tests::stand_in_engine";

fn start(root: &Path, mode: &str) -> Result<(Child, Reporter)> {
    let child = spawn(
        root,
        &std::env::current_exe()?,
        &["--exact", STAND_IN, "--nocapture"].map(str::to_owned),
        &Map::from([("LARP_PREP_STAND_IN".into(), mode.into())]),
        &Map::new(),
        open_logs(root)?,
        true,
    )?;
    let report = Reporter {
        root: root.to_owned(),
        now: Progress::default(),
    };
    Ok((child, report))
}

fn alive(pid: u32) -> bool {
    let pid = sysinfo::Pid::from_u32(pid);
    let mut sys = sysinfo::System::new();
    sys.refresh_processes(sysinfo::ProcessesToUpdate::Some(&[pid]), true);
    sys.process(pid).is_some()
}

#[cfg(windows)]
#[test]
fn cancel_ends_the_engine_and_its_workers() -> Result<()> {
    let d = tempfile::tempdir()?;
    let root = d.path().to_owned();
    let (child, mut report) = start(&root, "work")?;
    let cancel = Arc::new(AtomicBool::new(false));
    let asker = {
        let (root, cancel) = (root.clone(), cancel.clone());
        std::thread::spawn(move || {
            let end = Instant::now() + Duration::from_secs(20);
            let mut seen = None;
            while Instant::now() < end {
                seen = read_progress(&root).filter(|p| p.done == 5);
                if seen.is_some() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            let pid = fs::read_to_string(root.join("worker.pid")).unwrap_or_default();
            let running = pid.parse().is_ok_and(alive);
            cancel.store(true, Ordering::Relaxed);
            (seen, pid, running)
        })
    };
    let began = Instant::now();
    supervise(child, &root, &mut report, &cancel)?;
    assert!(began.elapsed() < Duration::from_secs(30));
    let (seen, pid, running) = asker.join().unwrap();
    assert_eq!(
        seen.context("progress was reported")?.stage,
        Stage::Compiling
    );
    assert!(running, "the worker ran before the cancel");
    assert!(!alive(pid.parse()?), "the worker outlived the cancel");
    assert_eq!(report.now.stage, Stage::Canceled);
    Ok(())
}

#[test]
fn the_engine_exit_decides_between_done_and_failed() -> Result<()> {
    let cancel = AtomicBool::new(false);
    let d = tempfile::tempdir()?;
    let (child, mut report) = start(d.path(), "done")?;
    supervise(child, d.path(), &mut report, &cancel)?;
    assert_eq!((report.now.stage, report.now.done), (Stage::Done, 400));

    let (child, mut report) = start(d.path(), "broken")?;
    let error = supervise(child, d.path(), &mut report, &cancel).unwrap_err();
    assert_eq!(explain(&error), (Fault::Engine, "device removed".into()));

    let (child, mut report) = start(d.path(), "silent")?;
    let error = supervise(child, d.path(), &mut report, &cancel).unwrap_err();
    assert!(error.to_string().contains("without a preparation summary"));
    Ok(())
}

#[test]
fn reports_round_trip_and_reset() -> Result<()> {
    let d = tempfile::tempdir()?;
    assert_eq!(read_progress(d.path()), None);
    clear_progress(d.path())?;
    let report = Reporter {
        root: d.path().to_owned(),
        now: Progress {
            stage: Stage::Failed,
            fault: Some(Fault::LowDisk),
            message: "full".into(),
            ..after(&[LISTED])
        },
    };
    report.write(1);
    assert_eq!(read_progress(d.path()), Some(report.now.clone()));
    clear_progress(d.path())?;
    assert_eq!(read_progress(d.path()), None);
    Ok(())
}
