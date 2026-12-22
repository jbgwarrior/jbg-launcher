//! Shader preparation before the game starts.
//!
//! `larp.exe precompile` makes the pipelines the cache's catalog lists. The
//! game writes that catalog while it is played, and [`seed`] adds the pipelines
//! a release lists, so a new installation has something to prepare. The launcher runs a copy of itself with
//! `--prepare-shaders`, which goes through the same checks, locks and
//! environment as a launch, supervises the engine and reports to
//! `logs/shader-prep.json`.

use super::*;
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

pub const REPORT: &str = "logs/shader-prep.json";
pub const LOG: &str = "logs/shader-prep.log";
const ERRORS: &str = "logs/shader-prep.log.err";
const CATALOG: &str = "created-pipelines.bin";
const PRIVATE_PREFIX: &str = ".precompile-";
const PRIVATE_SENTINEL: &str = ".larp-precompile-worker";
const ENGINE_LOCK: &str = "precompile.lock";
/// Exit code when another preparation or launch holds the installation.
pub const BUSY: i32 = 3;
/// Free space left untouched on the cache drive.
const RESERVE: u64 = 2 << 30;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    #[default]
    Checking,
    /// Taking the listed shaders from the game files.
    Collecting,
    Translating,
    Compiling,
    Finishing,
    Stopping,
    /// Everything the catalog lists is compiled.
    Done,
    /// The game has not recorded any shaders yet.
    Nothing,
    Canceled,
    Failed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fault {
    GameRunning,
    PrepRunning,
    LowDisk,
    Unsupported,
    Engine,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Progress {
    pub stage: Stage,
    pub done: u64,
    pub total: u64,
    /// Listed pipelines that needed no work.
    pub ready: u64,
    /// Pipelines the driver refused; the game makes them itself.
    pub refused: u64,
    pub fault: Option<Fault>,
    pub message: String,
}

impl Progress {
    pub fn fraction(&self) -> Option<f32> {
        (self.stage == Stage::Compiling && self.total > 0)
            .then(|| (self.done as f32 / self.total as f32).clamp(0., 1.))
    }
}

pub fn read_progress(root: &Path) -> Option<Progress> {
    let path = inside(root, Path::new(REPORT)).ok()?;
    serde_json::from_slice(&read(&path, 65536).ok()?).ok()
}

pub fn clear_progress(root: &Path) -> Result<()> {
    match fs::remove_file(inside(root, Path::new(REPORT))?) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            Err(e).context("Cannot reset preparation progress")
        }
        _ => Ok(()),
    }
}

/// Takes one line the engine printed. Returns whether it changed anything.
pub fn observe(progress: &mut Progress, line: &str) -> bool {
    let Some(text) = line.trim().strip_prefix("precompile: ") else {
        return false;
    };
    let before = progress.clone();
    let number = |s: &str| s.trim().parse::<u64>().ok();
    if text.starts_with("skipped (no ") {
        progress.stage = Stage::Nothing;
    } else if let Some((_, rest)) = text.split_once(" recipes listed, ") {
        for part in rest.split(", ") {
            if let Some(n) = part.strip_suffix(" already compiled").and_then(number) {
                progress.ready = n;
            } else if let Some(n) = part.strip_suffix(" to compile").and_then(number) {
                progress.total = n;
            }
        }
        progress.stage = Stage::Translating;
    } else if text.starts_with("translated ") {
        progress.stage = Stage::Compiling;
    } else if text.starts_with("workers finished ") {
        progress.stage = Stage::Finishing;
    } else if let Some(rest) = text.strip_prefix("compiled=") {
        for (i, field) in rest.split(' ').enumerate() {
            let value = field.split_once('=').map_or(field, |(_, v)| v);
            match (i, field.split_once('=').map(|(k, _)| k), number(value)) {
                (0, _, Some(n)) => progress.done = n,
                (_, Some("skipped_warm"), Some(n)) => progress.ready = n,
                (_, Some("made"), Some(n)) => {
                    progress.refused = progress.done.saturating_sub(n);
                }
                _ => {}
            }
        }
        progress.stage = Stage::Done;
    } else if let Some((counts, rest)) = text.split_once(" compiled, ")
        && rest.contains(" made, ")
        && let Some((done, total)) = counts.split_once('/')
        && let (Some(done), Some(total)) = (number(done), number(total))
    {
        progress.stage = Stage::Compiling;
        progress.done = done.min(total);
        progress.total = total;
    }
    *progress != before
}

/// Worker processes and compile threads in each. A quarter of the logical
/// processors stays free; the engine's own memory limits on workers are kept.
pub fn split(logical: usize, ram_mib: u64) -> (usize, usize) {
    let budget = (logical * 3 / 4).max(1);
    let workers = match ram_mib / 1024 {
        1..=16 => 2,
        17..=24 => 3,
        _ => (logical / 4).clamp(2, 8),
    }
    .min(budget);
    (workers, (budget / workers).clamp(1, 4))
}

/// Shader-relevant variables the game derives from `lmb.toml` at start-up.
/// `precompile` does not read that file, so without them it could make
/// pipelines the game never asks for. Mirrors the engine's `build_startup_plan`.
pub fn shader_vars(cfg: &LmbConfig) -> Map<String> {
    let doc = cfg.document();
    let flag = |section: &str, key: &str| doc.get(section, key).and_then(|v| v.as_bool());
    let text = |section: &str, key: &str| {
        doc.get(section, key)
            .and_then(|v| v.scalar_text())
            .map(|v| v.trim().to_ascii_lowercase())
            .filter(|v| !v.is_empty())
    };
    let bit = |on: bool| if on { "1" } else { "0" }.to_owned();
    let mut out = Map::from([("LARP_RR_RT_BLEND".into(), "off".into())]);
    if flag("display", "hdr") == Some(true) {
        out.insert("LARP_HDR".into(), "1".into());
    }
    if let Some(v) = text("display", "hdr_tonemap") {
        out.insert("LARP_HDR_TONEMAP".into(), v);
    }
    if let Some(on) = flag("graphics", "vignette") {
        out.insert("LARP_VIGNETTE".into(), bit(on));
        if !on {
            out.insert("LARP_HDR_VIGNETTE".into(), "0".into());
        }
    }
    if let Some(on) = flag("graphics", "aniso_16") {
        out.insert("LARP_ANISO_16".into(), bit(on));
    }
    if let Some(on) = flag("graphics", "gi_steady") {
        out.insert("LARP_GI_STEADY".into(), bit(on));
    }
    match text("graphics", "shader_replace").as_deref() {
        Some("on" | "1" | "true") => {
            out.insert("LARP_SHADER_REPLACE".into(), "1".into());
        }
        Some("off" | "0" | "false") => {
            out.insert("LARP_SHADER_REPLACE".into(), "0".into());
        }
        _ => {}
    }
    for (key, value) in &cfg.overrides {
        if value.trim().is_empty() {
            out.remove(&key.trim().to_ascii_uppercase());
        }
    }
    out
}

/// The part of the catalog to prepare: what the start-up prewarm would cover.
pub fn tier(cfg: &LmbConfig) -> &'static str {
    let low = cfg.graphics.low_memory.trim().eq_ignore_ascii_case("on");
    match cfg.graphics.prewarm_tier.trim() {
        "essential" | "fast" => "essential",
        "off" | "none" => "full",
        _ if low => "essential",
        _ => "full",
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request<'a> {
    pub cache: &'a Path,
    pub settings: Option<&'a Path>,
    pub tier: &'a str,
    pub workers: usize,
    pub threads: usize,
}

pub fn arguments(request: &Request) -> Result<Vec<String>> {
    ensure!(
        request.cache.is_absolute(),
        "Shader cache folder is not absolute"
    );
    let mut out = vec![
        "precompile".to_owned(),
        "--cache-dir".into(),
        request.cache.to_str().context("Cache path")?.into(),
        "--skip-missing-catalog".into(),
        "--tier".into(),
        request.tier.into(),
        "--procs".into(),
        request.workers.to_string(),
        "--threads".into(),
        request.threads.to_string(),
    ];
    if let Some(settings) = request.settings {
        out.push("--settings".into());
        out.push(settings.to_str().context("Settings path")?.into());
    }
    Ok(out)
}

/// Whether the help text of `larp.exe precompile` offers every option used here.
pub fn supported(help: &str) -> bool {
    [
        "--cache-dir",
        "--skip-missing-catalog",
        "--tier",
        "--procs",
        "--threads",
        "--settings",
    ]
    .iter()
    .all(|option| help.contains(option))
}

/// Free space a run can need: every worker takes its own copy of the shader
/// translations and lists, and new pipelines are written twice before merging.
pub fn space_needed(cache: &Path, pipelines: &Path, workers: usize) -> u64 {
    let size = |path: PathBuf| fs::metadata(path).map_or(0, |m| m.len());
    let catalog = size(pipelines.join(CATALOG));
    let copies: u64 = ["shaders.data", "shaders.index"]
        .iter()
        .map(|name| size(cache.join("shaders").join(name)))
        .chain(
            [CATALOG, "created-shaders.bin", "root-signatures.bin"]
                .iter()
                .map(|name| size(pipelines.join(name))),
        )
        .sum();
    // About 600 bytes of catalog describe one pipeline of some 26 KB.
    copies * workers as u64 + catalog * 45 * 2 + RESERVE
}

fn gib(bytes: u64) -> String {
    format!("{:.1} GB", bytes as f64 / f64::from(1 << 30))
}

fn check_space(folder: &Path, need: u64, free: u64) -> Result<()> {
    if free >= need {
        return Ok(());
    }
    Err(Refusal(
        Fault::LowDisk,
        format!(
            "Preparing shaders can need {} free on the drive with {}, and {} is free.",
            gib(need),
            folder.display(),
            gib(free)
        ),
    )
    .into())
}

#[derive(Debug)]
struct Refusal(Fault, String);
impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.1)
    }
}
impl std::error::Error for Refusal {}

const ALREADY_RUNNING: &str =
    "Another shader preparation or launch is already running. Wait for it to finish.";

/// What a run that ended with [`BUSY`] would have reported.
pub fn busy() -> Progress {
    Progress {
        stage: Stage::Failed,
        fault: Some(Fault::PrepRunning),
        message: ALREADY_RUNNING.into(),
        ..Default::default()
    }
}

/// Sorts a failure and words it for the player.
pub fn explain(error: &anyhow::Error) -> (Fault, String) {
    if let Some(Refusal(fault, text)) = error.downcast_ref() {
        return (*fault, text.clone());
    }
    let text = format!("{error:#}");
    if text.contains(PREP_RUNNING)
        || text.contains("another precompile is running")
        || text.contains("another launch in progress")
        || text.contains("Another launch or save is in progress")
    {
        return (Fault::PrepRunning, ALREADY_RUNNING.into());
    }
    if text.contains("game already running") || text.contains("is in use by another process") {
        return (
            Fault::GameRunning,
            "The game is running and is using its shader cache. Close it first.".into(),
        );
    }
    if text.contains("os error 112") || text.contains("not enough space") {
        return (
            Fault::LowDisk,
            "The drive with the shader cache is full. Free some space and try again.".into(),
        );
    }
    (Fault::Engine, text)
}

/// The engine's own account of a failed run.
fn engine_failure(errors: &str, code: i32) -> String {
    errors
        .lines()
        .rev()
        .map(str::trim)
        .find_map(|line| line.strip_prefix("Error: "))
        .map(|line| line.strip_prefix("precompile: ").unwrap_or(line).to_owned())
        .unwrap_or_else(|| format!("The engine stopped with code {code:#x}"))
}

/// Deletes the large copies that stopped workers leave in `pipelines`. Their
/// new root signatures and finished pipelines stay for the engine to merge.
pub fn clear_worker_copies(pipelines: &Path) -> Result<u64> {
    let Ok(lock) = fs::OpenOptions::new()
        .write(true)
        .open(pipelines.join(ENGINE_LOCK))
    else {
        return Ok(0);
    };
    ensure!(
        lock.try_lock().is_ok(),
        "Shader preparation is still running"
    );
    let mut freed = 0;
    for entry in fs::read_dir(pipelines)?.flatten() {
        let private = entry.path();
        if !entry
            .file_name()
            .to_string_lossy()
            .starts_with(PRIVATE_PREFIX)
            || !entry.file_type().is_ok_and(|t| t.is_dir())
            || !private.join(PRIVATE_SENTINEL).is_file()
        {
            continue;
        }
        let shaders = private.join("shaders");
        if fs::symlink_metadata(&shaders).is_ok_and(|m| m.is_dir()) {
            let bytes: u64 = fs::read_dir(&shaders)?
                .flatten()
                .filter_map(|e| e.metadata().ok())
                .map(|m| m.len())
                .sum();
            if fs::remove_dir_all(&shaders).is_ok() {
                freed += bytes;
            }
        }
        for name in [CATALOG, "created-shaders.bin"] {
            let path = private.join(name);
            let bytes = fs::metadata(&path).map_or(0, |m| m.len());
            if fs::remove_file(&path).is_ok() {
                freed += bytes;
            }
        }
    }
    Ok(freed)
}

/// Clears up after a run that was stopped. The graphics driver can hold an
/// ended worker, and with it the engine's lock, for a moment.
fn clear_after_stop(pipelines: &Path, limit: Duration) -> Result<u64> {
    let end = Instant::now() + limit;
    loop {
        match clear_worker_copies(pipelines) {
            Err(_) if Instant::now() < end => std::thread::sleep(Duration::from_millis(100)),
            result => return result,
        }
    }
}

struct Reporter {
    root: PathBuf,
    now: Progress,
}
impl Reporter {
    /// The launcher may be reading the file, so a refused write is skipped
    /// while running and tried again for the final report.
    fn write(&self, tries: u32) {
        let Ok(path) = inside(&self.root, Path::new(REPORT)) else {
            return;
        };
        let Ok(data) = serde_json::to_vec(&self.now) else {
            return;
        };
        let _ = fs::create_dir_all(self.root.join("logs"));
        for _ in 0..tries {
            if atomic(&path, &data).is_ok() {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    fn stage(&mut self, stage: Stage) {
        self.now.stage = stage;
        self.write(1);
    }
}

/// Whole lines appended to a file since the last call.
#[derive(Default)]
struct Tail {
    at: u64,
    rest: Vec<u8>,
}
impl Tail {
    fn lines(&mut self, path: &Path) -> Vec<String> {
        use std::io::{Read, Seek, SeekFrom};
        let mut fresh = Vec::new();
        if let Ok(mut file) = fs::File::open(path)
            && file.seek(SeekFrom::Start(self.at)).is_ok()
            && let Ok(n) = file.read_to_end(&mut fresh)
        {
            self.at += n as u64;
        }
        self.rest.extend(fresh);
        let Some(end) = self.rest.iter().rposition(|b| *b == b'\n') else {
            return vec![];
        };
        let whole: Vec<u8> = self.rest.drain(..=end).collect();
        String::from_utf8_lossy(&whole)
            .lines()
            .map(str::to_owned)
            .collect()
    }
}

fn open_logs(root: &Path) -> Result<(fs::File, fs::File)> {
    fs::create_dir_all(root.join("logs"))?;
    let open =
        |name: &str| -> Result<fs::File> { Ok(fs::File::create(inside(root, Path::new(name))?)?) };
    Ok((open(LOG)?, open(ERRORS)?))
}

fn engine_help(exe: &Path, root: &Path) -> Result<String> {
    use std::process::{Command, Stdio};
    let mut cmd = Command::new(exe);
    cmd.args(["precompile", "--help"])
        .current_dir(root)
        .env("LARP_NO_MODS", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(windows::Win32::System::Threading::CREATE_NO_WINDOW.0);
    }
    let mut child = cmd.spawn()?;
    let status = crate::nv_heap::bounded(&mut child, Duration::from_secs(10))?;
    let mut text = String::new();
    use std::io::Read;
    child
        .stdout
        .take()
        .context("engine help")?
        .take(65536)
        .read_to_string(&mut text)?;
    ensure!(status.success(), "no precompile command");
    Ok(text)
}

/// Runs the engine to its end or until `cancel` is set. Every process it
/// started is gone when this returns.
fn supervise(
    mut child: Child,
    root: &Path,
    report: &mut Reporter,
    cancel: &AtomicBool,
) -> Result<()> {
    let (log, errors) = (root.join(LOG), root.join(ERRORS));
    let mut tail = Tail::default();
    let code = loop {
        let code = child.wait_for(100)?;
        let mut changed = false;
        for line in tail.lines(&log) {
            changed |= observe(&mut report.now, &line);
        }
        if let Some(code) = code {
            break code;
        }
        if cancel.load(Ordering::Relaxed) {
            report.stage(Stage::Stopping);
            child.stop()?;
            report.now.stage = Stage::Canceled;
            return Ok(());
        }
        if changed {
            report.write(1);
        }
    };
    child.stop()?;
    if code == 0 {
        ensure!(
            matches!(report.now.stage, Stage::Done | Stage::Nothing),
            "The engine ended without a preparation summary"
        );
        return Ok(());
    }
    let text = String::from_utf8_lossy(&fs::read(errors).unwrap_or_default()).into_owned();
    bail!("{}", engine_failure(&text, code))
}

/// Adds the pipelines the release lists to the cache about to be prepared.
fn seed_cache(
    root: &Path,
    exe: &Path,
    cache: &Path,
    pipelines: &Path,
    report: &mut Reporter,
    cancel: &AtomicBool,
) -> Result<()> {
    let title = discover::game(root, &discover::steam_roots(), &discover::xbox_roots())
        .context("Select target executable")?;
    fs::create_dir_all(pipelines)?;
    if let Ok(free) = fs2::available_space(pipelines) {
        check_space(cache, RESERVE, free)?;
    }
    let game = title.parent().context("Game folder")?;
    let added = seed::plant(root, exe, game, pipelines, cancel, || {
        report.stage(Stage::Collecting);
    })?;
    if added != seed::Added::default() {
        launcher_log(
            root,
            &format!(
                "Listed pipelines: {} added with {} shaders from the game files, {} need another game build",
                added.pipelines, added.shaders, added.unknown
            ),
        );
    }
    Ok(())
}

fn work(
    root: &Path,
    facts: Option<&str>,
    report: &mut Reporter,
    cancel: &AtomicBool,
) -> Result<()> {
    let mut ram = 0;
    let plan = prepare(root, None, false, || {
        let hw = launch_hardware(root, facts)?;
        ram = hw.ram_mib;
        Ok(hw)
    })?;
    let base = plan.base.clone();
    let root = base.as_path();
    if !plan.use_v07 || !engine_help(&plan.r.exe, root).is_ok_and(|help| supported(&help)) {
        return Err(Refusal(
            Fault::Unsupported,
            "The installed engine cannot prepare shaders before launch. It still prepares them while the game starts.".into(),
        )
        .into());
    }
    let cfg = store::load_lmb(root)?;
    let LaunchPlan {
        r,
        vars: launch_vars,
        env,
        title_id,
        slot,
        _lock,
        #[cfg(windows)]
        _mutex,
        ..
    } = plan;
    let _slot = claim_cache_slot(root, slot)?;
    let mut vars = shader_vars(&cfg);
    // The launch environment, `[overrides]` included, wins as it does in the game.
    vars.extend(launch_vars);
    for key in [
        "LARP_NO_MODS",
        "VISE_XINPUT_NO_BOOTSTRAP",
        "VISE_DISABLE_BOOTSTRAP",
    ] {
        vars.insert(key.into(), "1".into());
    }
    let cache = PathBuf::from(vars.get("LARP_CACHE_DIR").context("Shader cache folder")?);
    let pipelines = vars
        .get("LARP_PIPELINE_CACHE_DIR")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| cache.join("pipelines"));
    if let Err(e) = seed_cache(root, &r.exe, &cache, &pipelines, report, cancel) {
        if e.is::<Refusal>() {
            return Err(e);
        }
        launcher_log(root, &format!("Listed pipelines not added: {e:#}"));
    }
    if cancel.load(Ordering::Relaxed) {
        report.now.stage = Stage::Canceled;
        return Ok(());
    }
    report.now.stage = Stage::Checking;
    if !pipelines.join(CATALOG).is_file() {
        report.now.stage = Stage::Nothing;
        return Ok(());
    }
    if let Err(e) = clear_worker_copies(&pipelines) {
        launcher_log(root, &format!("Shader preparation leftovers: {e:#}"));
    }
    let logical = std::thread::available_parallelism().map_or(4, std::num::NonZeroUsize::get);
    let (workers, threads) = split(logical, ram);
    if let Ok(free) = fs2::available_space(&pipelines) {
        check_space(&cache, space_needed(&cache, &pipelines, workers), free)?;
    }
    let settings = root.join(discover::settings_rel(&title_id));
    let args = arguments(&Request {
        cache: &cache,
        settings: settings.is_file().then_some(settings.as_path()),
        tier: tier(&cfg),
        workers,
        threads,
    })?;
    if cancel.load(Ordering::Relaxed) {
        report.now.stage = Stage::Canceled;
        return Ok(());
    }
    let child = spawn(root, &r.exe, &args, &vars, &env, open_logs(root)?, true)?;
    let result = supervise(child, root, report, cancel);
    if result.is_err() || report.now.stage == Stage::Canceled {
        match clear_after_stop(&pipelines, Duration::from_secs(12)) {
            Ok(freed) => launcher_log(root, &format!("Shader preparation cleared {}", gib(freed))),
            Err(e) => launcher_log(root, &format!("Shader preparation leftovers: {e:#}")),
        }
    }
    result
}

/// Prepares shaders and reports to `logs/shader-prep.json`. With `supervised`,
/// the end of standard input cancels, so closing the launcher does too.
/// Returns 0 when the cache is ready or there is nothing to prepare, 2 when
/// canceled, [`BUSY`] without touching the report of the run that holds the
/// installation, and 1 after any other failure.
pub fn run(root: &Path, facts: Option<&str>, supervised: bool) -> i32 {
    let cancel = Arc::new(AtomicBool::new(false));
    if supervised {
        let cancel = cancel.clone();
        std::thread::spawn(move || {
            let _ = std::io::copy(&mut std::io::stdin().lock(), &mut std::io::sink());
            cancel.store(true, Ordering::Relaxed);
        });
    }
    let began = Instant::now();
    let mut report = Reporter {
        root: root.to_owned(),
        now: Progress::default(),
    };
    if let Err(e) = work(root, facts, &mut report, &cancel) {
        let (fault, message) = explain(&e);
        report.now.stage = Stage::Failed;
        report.now.fault = Some(fault);
        report.now.message = message;
        launcher_log(root, &format!("Shader preparation failed: {e:#}"));
    }
    let now = &report.now;
    launcher_log(
        root,
        &format!(
            "Shader preparation: {:?}, {} made, {} already there, {} s",
            now.stage,
            now.done,
            now.ready,
            began.elapsed().as_secs()
        ),
    );
    if now.fault == Some(Fault::PrepRunning) {
        return BUSY;
    }
    report.write(40);
    match report.now.stage {
        Stage::Done | Stage::Nothing => 0,
        Stage::Canceled => 2,
        _ => 1,
    }
}

#[cfg(test)]
#[path = "prep_tests.rs"]
mod tests;
