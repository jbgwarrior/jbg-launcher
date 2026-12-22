//! Setup logic for the JBG Launcher, without any user interface.
//!
//! Everything here works on plain folders, so the tests run on any system. The
//! parts that only Windows has (drive types, signatures, shortcuts and the
//! registry) sit behind small functions that report "unknown" elsewhere.

pub mod config;
pub mod drives;
pub mod extras;
pub mod game;
pub mod heap;
pub mod install;
pub mod log;
pub mod manifest;
pub mod pc;
pub mod prep;
pub mod signature;
pub mod state;
pub mod system;
pub mod uninstall;

use std::path::Path;

/// A problem the user can act on. The text is shown as it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    Canceled,
    NoFiles(String),
    Damaged(String),
    NoSpace { need: u64, free: u64 },
    NotWritable(String),
    InUse(String),
    BadFolder(String),
}

impl std::fmt::Display for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Canceled => f.write_str("Setup was canceled. Nothing was changed."),
            Self::NoFiles(what) => write!(
                f,
                "{what} is missing beside the setup program. If you opened a ZIP, extract all of it first."
            ),
            Self::Damaged(what) => write!(
                f,
                "{what} is damaged. Nothing was changed. Download or extract the files again."
            ),
            Self::NoSpace { need, free } => write!(
                f,
                "Not enough space: {} is needed and {} is free. Free some space or choose another drive.",
                gb(*need),
                gb(*free)
            ),
            Self::NotWritable(why) => write!(
                f,
                "Setup cannot write to this folder. Choose another one, for example on another drive. ({why})"
            ),
            Self::InUse(what) => write!(
                f,
                "{what} is in use. Close the game and the launcher, then try again."
            ),
            Self::BadFolder(why) => f.write_str(why),
        }
    }
}
impl std::error::Error for Problem {}

/// Sizes in the unit Windows Explorer uses.
pub fn gb(bytes: u64) -> String {
    let mib = bytes as f64 / f64::from(1 << 20);
    if mib < 1. {
        format!("{} KB", bytes.div_ceil(1024))
    } else if mib < 1000. {
        format!("{mib:.0} MB")
    } else {
        format!("{:.1} GB", mib / 1024.)
    }
}

/// The nearest folder at or above `path` that exists.
pub fn existing(path: &Path) -> Option<&Path> {
    path.ancestors()
        .find(|p| !p.as_os_str().is_empty() && p.is_dir())
}

/// Free space on the drive that holds `path`, which need not exist yet.
pub fn free_space(path: &Path) -> std::io::Result<u64> {
    let at = existing(path).ok_or(std::io::ErrorKind::NotFound)?;
    fs2::available_space(at)
}

/// Whether `error` means the drive is full.
pub(crate) fn disk_full(error: &std::io::Error) -> bool {
    matches!(
        error.kind(),
        std::io::ErrorKind::StorageFull | std::io::ErrorKind::QuotaExceeded
    )
}

/// Whether a file could not be replaced because a program has it open.
pub(crate) fn sharing(error: &std::io::Error) -> bool {
    cfg!(windows) && matches!(error.raw_os_error(), Some(32 | 33))
}
