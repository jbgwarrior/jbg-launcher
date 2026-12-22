//! Runs `larp-launcher.exe --prepare-shaders` and follows its report.

use anyhow::{Context, Result};
use larp_launcher::launch::prep::{self, Progress, Stage};
use std::{
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    time::{Duration, Instant},
};

/// The launcher stops the engine when its input closes. After this time it is
/// ended; its job object takes the engine's workers with it.
const STOP_LIMIT: Duration = Duration::from_secs(20);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum End {
    Ready,
    /// The engine has no list of shaders yet; the game prepares them itself.
    Nothing,
    Canceled,
    Failed(String),
}

pub struct Run {
    root: PathBuf,
    child: Child,
    input: Option<ChildStdin>,
    asked: Option<Instant>,
    pub began: Instant,
}

impl Run {
    /// Finished shaders stay in the cache, so a new run goes on where the last
    /// one stopped.
    pub fn start(root: &Path) -> Result<Self> {
        let root = larp_launcher::resolved_root(root)?;
        prep::clear_progress(&root)?;
        let mut child = Command::new(root.join("larp-launcher.exe"))
            .args(["--prepare-shaders", "--supervised"])
            .env("LMB_LAUNCHER_PARENT", "1")
            .current_dir(&root)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .context("Cannot start the launcher")?;
        Ok(Self {
            input: child.stdin.take(),
            root,
            child,
            asked: None,
            began: Instant::now(),
        })
    }
    pub fn progress(&self) -> Progress {
        prep::read_progress(&self.root).unwrap_or_default()
    }
    pub fn cancel(&mut self) {
        self.input = None;
        self.asked.get_or_insert_with(Instant::now);
    }
    pub fn stopping(&self) -> bool {
        self.asked.is_some()
    }
    /// `None` while it runs.
    pub fn poll(&mut self) -> Result<Option<End>> {
        if self.asked.is_some_and(|at| at.elapsed() > STOP_LIMIT) {
            let _ = self.child.kill();
        }
        let Some(status) = self.child.try_wait()? else {
            return Ok(None);
        };
        let last = self.progress();
        Ok(Some(match status.code() {
            Some(0) if last.stage == Stage::Nothing => End::Nothing,
            Some(0) => End::Ready,
            _ if self.asked.is_some() => End::Canceled,
            Some(2) => End::Canceled,
            Some(prep::BUSY) => End::Failed(prep::busy().message),
            _ if !last.message.is_empty() => End::Failed(last.message),
            Some(code) => End::Failed(format!("The launcher stopped with code {code:#x}.")),
            None => End::Failed("The launcher was ended.".into()),
        }))
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        // Closing the input asks for a clean stop, also if setup itself fails.
        self.input = None;
    }
}
