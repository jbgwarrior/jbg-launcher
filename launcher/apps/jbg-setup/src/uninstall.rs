//! Removes what setup installed, and nothing else.

use crate::{
    Problem,
    install::{missing_is_fine, remove_empty_parents},
    manifest::{Entry, SETUP_EXE, relative},
    sharing, state, system,
};
use anyhow::{Context, Result, bail};
use larp_launcher::inside;
use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

/// A file with this name marks a shader cache folder that setup made.
pub const CACHE_MARK: &str = "jbg-shader-cache.txt";

#[derive(Clone, Copy, Debug)]
pub struct Options {
    /// Saves and settings: `data` and `lmb.toml`.
    pub keep_saves: bool,
    /// Also files that are no longer as setup installed them, for example
    /// after an update by the launcher.
    pub changed_files: bool,
    /// The shader cache, if setup made its folder.
    pub shader_cache: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            keep_saves: true,
            changed_files: false,
            shader_cache: false,
        }
    }
}

/// What an uninstall would find, for the screen that asks.
#[derive(Clone, Debug, Default)]
pub struct Preview {
    pub files: usize,
    pub bytes: u64,
    pub changed: usize,
    pub cache: Option<(PathBuf, u64)>,
    pub saves: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub removed: usize,
    pub kept_changed: Vec<String>,
    /// The install folder still holds files, such as saves or logs.
    pub folder_left: bool,
    pub notes: Vec<String>,
}

fn size_of(dir: &Path) -> u64 {
    fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| match e.file_type() {
            Ok(t) if t.is_dir() => size_of(&e.path()),
            Ok(t) if t.is_file() => e.metadata().map_or(0, |m| m.len()),
            _ => 0,
        })
        .sum()
}

/// Removes `dir` and the folders in it that hold no files.
fn remove_empty(dir: &Path) {
    if larp_launcher::no_link(dir).is_err() {
        return;
    }
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if entry.file_type().is_ok_and(|t| t.is_dir()) && larp_launcher::no_link(&path).is_ok() {
            remove_empty(&path);
        }
    }
    let _ = fs::remove_dir(dir);
}

fn own_cache(state: &state::State) -> Option<PathBuf> {
    let dir = PathBuf::from(state.cache.as_ref()?);
    (dir.is_absolute()
        && dir.parent().is_some()
        && dir.join(CACHE_MARK).is_file()
        && larp_launcher::clean(&dir).is_ok())
    .then_some(dir)
}

fn installed(root: &Path) -> Result<state::State> {
    state::read(root)?.context("Setup did not install the launcher in this folder")
}

pub fn preview(root: &Path) -> Result<Preview> {
    let state = installed(root)?;
    let mut out = Preview {
        saves: root.join("data").exists(),
        cache: own_cache(&state).map(|dir| {
            let size = size_of(&dir);
            (dir, size)
        }),
        ..Default::default()
    };
    for entry in state.files.iter().chain(&state.extras) {
        let Ok(path) = inside(root, &relative(&entry.path)?) else {
            continue;
        };
        if entry.matches(&path) {
            out.files += 1;
            out.bytes += entry.size;
        } else if path.is_file() {
            out.changed += 1;
        }
    }
    Ok(out)
}

fn delete(path: &Path, wait: bool) -> Result<()> {
    // The setup program that started this one needs a moment to close.
    let until = Instant::now() + Duration::from_secs(if wait { 10 } else { 0 });
    loop {
        match fs::remove_file(path).or_else(missing_is_fine) {
            Err(e) if wait && Instant::now() < until => {
                let _ = e;
                std::thread::sleep(Duration::from_millis(200));
            }
            Err(e) if sharing(&e) => bail!(Problem::InUse(
                path.file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned()
            )),
            result => return Ok(result?),
        }
    }
}

pub fn run(root: &Path, options: Options) -> Result<Report> {
    let root = &larp_launcher::resolved_root(root)?;
    let mut state = installed(root)?;
    larp_launcher::launch::ensure_idle(root).map_err(|_| Problem::InUse("The game".into()))?;
    let mut report = Report::default();

    let mut left: Vec<Entry> = Vec::new();
    let mut kept: Vec<Entry> = Vec::new();
    let entries: Vec<Entry> = state
        .files
        .drain(..)
        .chain(state.extras.drain(..))
        .collect();
    let mut failure = None;
    for entry in entries {
        let Ok(path) = relative(&entry.path).and_then(|rel| inside(root, &rel)) else {
            // Reached through a link, so it is not the file setup wrote.
            report.kept_changed.push(entry.path);
            continue;
        };
        if !path.exists() {
            continue;
        }
        if failure.is_some() {
            left.push(entry);
        } else if !options.changed_files && !entry.matches(&path) {
            report.kept_changed.push(entry.path.clone());
            kept.push(entry);
        } else if let Err(e) = delete(&path, entry.path == SETUP_EXE) {
            failure = Some(e);
            left.push(entry);
        } else {
            report.removed += 1;
            remove_empty_parents(root, &entry.path);
        }
    }
    if let Some(error) = failure {
        // The record stays, so that a second try can finish.
        kept.extend(left);
        state.files = kept;
        state::write(root, &state)?;
        return Err(error);
    }

    if options.shader_cache
        && let Some(dir) = own_cache(&state)
        && let Err(e) = fs::remove_dir_all(&dir)
    {
        report
            .notes
            .push(format!("The shader cache was not removed: {e}"));
    }
    if !options.keep_saves {
        let data = root.join("data");
        if larp_launcher::no_link(&data).is_err() {
            report
                .notes
                .push("The data folder is a link, so the saves were left alone.".into());
        } else if data.is_dir() {
            fs::remove_dir_all(&data).context("Cannot remove the saves")?;
        }
        for name in ["lmb.toml", "lmb.toml.bak"] {
            fs::remove_file(root.join(name)).or_else(missing_is_fine)?;
        }
    }
    if let Some(name) = &state.shortcut
        && let Err(e) = system::remove_shortcut(root, name)
    {
        report
            .notes
            .push(format!("The desktop shortcut was not removed: {e:#}"));
    }
    system::unregister(root);
    fs::remove_file(root.join(state::NAME)).or_else(missing_is_fine)?;
    fs::remove_file(root.join(".launcher-start.lock"))
        .or_else(missing_is_fine)
        .ok();
    for dir in ["bin", "mods"] {
        remove_empty(&root.join(dir));
    }
    if state.made_root {
        let _ = fs::remove_dir(root);
    }
    report.folder_left = root.exists();
    Ok(report)
}
