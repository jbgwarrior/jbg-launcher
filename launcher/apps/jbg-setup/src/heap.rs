//! The size of NVIDIA's shader cache, read and changed by the launcher's code.
//! Only the change asks for administrator rights, once, and only the engine's
//! own profile tool runs with them.

use anyhow::Result;
use larp_launcher::discover::Hardware;
use std::path::Path;

/// Size of the shader cache in MB that the launcher recommends.
pub const WANTED: u32 = 2048;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reading {
    /// `None` while the driver's own size applies.
    pub mib: Option<u32>,
}

impl Reading {
    pub fn enough(self) -> bool {
        self.mib.is_some_and(|n| n >= WANTED)
    }
}

pub fn offered(hw: &Hardware) -> bool {
    hw.vendor_name() == "nvidia"
}

#[cfg(windows)]
pub fn read(root: &Path) -> Result<Reading> {
    let root = larp_launcher::resolved_root(root)?;
    let (_, probe) = larp_launcher::nv_heap::open(&root)?;
    let mib = match probe {
        Some(probe) => probe.query()?,
        None => None,
    };
    Ok(Reading { mib })
}

#[cfg(windows)]
pub fn change(root: &Path, hw: &Hardware) -> Result<Reading> {
    use anyhow::Context;
    use larp_launcher::nv_heap::{self, Record};
    let root = larp_launcher::resolved_root(root)?;
    let (release, probe) = nv_heap::open(&root)?;
    let now = probe.map(|p| p.query()).transpose()?.flatten();
    let leaf = release
        .exe
        .file_name()
        .and_then(|n| n.to_str())
        .context("Missing engine")?
        .to_owned();
    drop(release);
    let dir = nv_heap::profile_dir()?;
    let mut record = Record::observe(
        &dir,
        hw.gpu.as_deref().unwrap_or("NVIDIA"),
        hw.driver_version.as_deref().unwrap_or("unknown"),
        &leaf,
        Some(WANTED),
        now,
    )?;
    record.fix_once(&root, &dir, true)?;
    Ok(Reading {
        mib: record.last_read,
    })
}

#[cfg(not(windows))]
pub fn read(_: &Path) -> Result<Reading> {
    anyhow::bail!("The NVIDIA profile needs Windows")
}
#[cfg(not(windows))]
pub fn change(_: &Path, _: &Hardware) -> Result<Reading> {
    anyhow::bail!("The NVIDIA profile needs Windows")
}
