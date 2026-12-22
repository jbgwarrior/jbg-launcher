//! Finds drives and suggests places for the install and the shader cache.

use crate::config::{CACHE_NEEDS, CACHE_USES};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Ssd,
    HardDisk,
    Removable,
    Unknown,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Ssd => "SSD",
            Self::HardDisk => "Hard disk",
            Self::Removable => "Removable",
            Self::Unknown => "Drive",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Drive {
    pub root: PathBuf,
    pub kind: Kind,
    pub free: u64,
    pub total: u64,
}

/// The drives of this PC that can hold files, without network drives.
pub fn list() -> Vec<Drive> {
    crate::system::drives()
}

fn text(path: &Path) -> String {
    path.to_string_lossy().to_lowercase()
}

pub fn holding<'a>(drives: &'a [Drive], path: &Path) -> Option<&'a Drive> {
    drives
        .iter()
        .filter(|d| text(path).starts_with(&text(&d.root)))
        .max_by_key(|d| d.root.as_os_str().len())
}

pub fn same(drives: &[Drive], a: &Path, b: &Path) -> bool {
    matches!((holding(drives, a), holding(drives, b)), (Some(a), Some(b)) if a.root == b.root)
}

/// The SSD with the most free space that has at least `need`, else any other
/// fixed drive. The drive of `prefer` wins among good ones.
fn pick<'a>(drives: &'a [Drive], need: u64, prefer: Option<&Path>) -> Option<&'a Drive> {
    let home = prefer.and_then(|p| holding(drives, p));
    let rank = |d: &Drive| {
        (
            d.free >= need,
            match d.kind {
                Kind::Ssd => 3,
                Kind::Unknown => 2,
                Kind::HardDisk => 1,
                Kind::Removable => 0,
            },
            home.is_some_and(|h| h.root == d.root),
            d.free,
        )
    };
    drives.iter().max_by_key(|d| rank(d))
}

/// A folder for the launcher. On the drive of the user's profile it goes where
/// programs for one user belong, which needs no administrator rights.
pub fn suggest_install(drives: &[Drive], bytes: u64, local: Option<&Path>) -> Option<PathBuf> {
    // Leaves room for the shader cache on the same drive.
    let drive = pick(drives, bytes + CACHE_NEEDS + (2 << 30), local)?;
    Some(match local {
        Some(local) if holding(drives, local).is_some_and(|d| d.root == drive.root) => {
            local.join("Programs").join("JBG Launcher")
        }
        _ => drive.root.join("JBG Launcher"),
    })
}

/// `None` keeps the default place.
pub fn suggest_cache(
    drives: &[Drive],
    default: &Path,
    install: &Path,
    install_bytes: u64,
) -> Option<PathBuf> {
    let spare = |d: &Drive, path: &Path| {
        let install = if holding(drives, install).is_some_and(|i| i.root == d.root) {
            install_bytes
        } else {
            0
        };
        let _ = path;
        d.free.saturating_sub(install)
    };
    let home = holding(drives, default)?;
    if home.kind == Kind::Ssd && spare(home, default) >= CACHE_NEEDS {
        return None;
    }
    let adjusted: Vec<Drive> = drives
        .iter()
        .map(|d| Drive {
            free: spare(d, install),
            ..d.clone()
        })
        .collect();
    let best = pick(&adjusted, CACHE_NEEDS, Some(default))?;
    (best.root != home.root).then(|| cache_folder(&best.root))
}

/// The folder setup makes for the cache in a folder or on a drive.
pub fn cache_folder(place: &Path) -> PathBuf {
    if place
        .file_name()
        .is_some_and(|n| n.eq_ignore_ascii_case("JBG Shader Cache"))
    {
        place.to_owned()
    } else {
        place.join("JBG Shader Cache")
    }
}

/// What the user should know about a place. The first text is a reason to stop.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Advice {
    pub stop: Option<String>,
    pub warn: Vec<String>,
}

pub fn install_advice(drives: &[Drive], root: &Path, bytes: u64) -> Advice {
    let mut out = Advice::default();
    let Some(d) = holding(drives, root) else {
        out.warn
            .push("This drive could not be checked. A fast SSD in the PC is best.".into());
        return out;
    };
    slow(d, "The game loads slower from it.", &mut out);
    if d.free < bytes {
        out.stop = Some(format!(
            "Not enough space on this drive: {} is needed and {} is free.",
            crate::gb(bytes),
            crate::gb(d.free)
        ));
    }
    out
}

pub fn cache_advice(
    drives: &[Drive],
    cache: &Path,
    root: &Path,
    bytes: u64,
    cache_exists: bool,
) -> Advice {
    let mut out = Advice::default();
    let Some(d) = holding(drives, cache) else {
        out.warn
            .push("This drive could not be checked. The cache needs 10 GB free.".into());
        return out;
    };
    slow(d, "The game may stutter while it reads shaders.", &mut out);
    let used = if same(drives, cache, root) { bytes } else { 0 };
    let free = d.free.saturating_sub(used);
    // A cache that is there already has taken its share.
    let need = if cache_exists {
        CACHE_NEEDS - CACHE_USES
    } else {
        CACHE_NEEDS
    };
    if free < need {
        out.stop = Some(format!(
            "The shader cache needs {} free. This drive has {}{}.",
            crate::gb(need),
            crate::gb(free),
            if used > 0 {
                " left after the install"
            } else {
                ""
            }
        ));
    }
    out
}

fn slow(d: &Drive, why: &str, out: &mut Advice) {
    match d.kind {
        Kind::HardDisk => out
            .warn
            .push(format!("This is a hard disk. {why} An SSD is better.")),
        Kind::Removable => out.warn.push(
            "This drive can be unplugged. The launcher only works while it is connected.".into(),
        ),
        Kind::Ssd | Kind::Unknown => {}
    }
}
