//! What setup put into an install folder, so that a second run can repair it
//! and an uninstall removes nothing else.

use crate::manifest::{Entry, relative};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fs, path::Path};

pub const NAME: &str = "jbg-setup.json";
const MAX: u64 = 8 << 20;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    pub format: u32,
    pub version: String,
    /// False while files are being put in place.
    pub complete: bool,
    /// Setup made the install folder itself.
    pub made_root: bool,
    pub files: Vec<Entry>,
    /// Files the user picked, such as mods.
    pub extras: Vec<Entry>,
    /// File name of the desktop shortcut.
    pub shortcut: Option<String>,
    /// A shader cache folder that setup made.
    pub cache: Option<String>,
}

pub fn read(root: &Path) -> Result<Option<State>> {
    let path = root.join(NAME);
    if !path.try_exists()? {
        return Ok(None);
    }
    let state: State = serde_json::from_slice(&larp_launcher::read(&path, MAX)?)
        .with_context(|| format!("{NAME} is damaged"))?;
    ensure!(state.format == 1, "{NAME} was made by a newer setup");
    for entry in state.files.iter().chain(&state.extras) {
        relative(&entry.path)?;
    }
    Ok(Some(state))
}

pub fn write(root: &Path, state: &State) -> Result<()> {
    let mut state = state.clone();
    state.format = 1;
    larp_launcher::atomic(&root.join(NAME), &serde_json::to_vec_pretty(&state)?)
}

/// Changes the record of an existing install.
pub fn update(root: &Path, change: impl FnOnce(&mut State)) -> Result<()> {
    let mut state = read(root)?.unwrap_or_default();
    change(&mut state);
    write(root, &state)
}

/// Whether `dir` holds the launcher already.
pub fn is_install(dir: &Path) -> bool {
    dir.join(NAME).is_file() || dir.join("larp-launcher.exe").is_file()
}

/// Sizes and times of the files below the folders that optional parts go to.
pub type Snapshot = BTreeMap<String, (u64, Option<std::time::SystemTime>)>;

pub fn snapshot(root: &Path) -> Snapshot {
    fn walk(dir: &Path, prefix: &str, out: &mut Snapshot) {
        for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
            let (Ok(kind), Ok(name)) = (entry.file_type(), entry.file_name().into_string()) else {
                continue;
            };
            let path = format!("{prefix}{name}");
            if kind.is_dir() {
                walk(&entry.path(), &format!("{path}/"), out);
            } else if kind.is_file()
                && let Ok(meta) = entry.metadata()
            {
                out.insert(path, (meta.len(), meta.modified().ok()));
            }
        }
    }
    let mut out = Snapshot::new();
    walk(&root.join("bin"), "bin/", &mut out);
    walk(&root.join("mods"), "mods/", &mut out);
    if let Ok(meta) = fs::symlink_metadata(root.join("RTX40MFG-UI.ini")) {
        out.insert("RTX40MFG-UI.ini".into(), (meta.len(), meta.modified().ok()));
    }
    out
}

/// Records what changed since `before`: new files, and new contents of files
/// that setup had put there earlier. Files of the user stay the user's.
pub fn record_extras(root: &Path, before: &Snapshot) -> Result<()> {
    let mut state = read(root)?.unwrap_or_default();
    for (path, stamp) in snapshot(root) {
        if before.get(&path) == Some(&stamp) || state.files.iter().any(|f| f.path == path) {
            continue;
        }
        let known = state.extras.iter().position(|f| f.path == path);
        if known.is_none() && before.contains_key(&path) {
            continue;
        }
        let entry = Entry::of(root, &path)?;
        match known {
            Some(i) => state.extras[i] = entry,
            None => state.extras.push(entry),
        }
    }
    write(root, &state)
}
