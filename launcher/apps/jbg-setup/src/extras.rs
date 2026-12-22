//! Optional parts from other makers. Setup brings none of them: the user picks
//! a file, sees what it is and whether it is signed, and agrees to the copy.

use crate::{
    manifest::hash,
    pc,
    signature::{self, Signature},
    state,
};
use anyhow::{Context, Result, bail, ensure};
use larp_launcher::{discover::Hardware, inside, mfg_unlocker, mods::pe, mods::router, store};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

pub const DLSS5_FILE: &str = "nvngx_dlssnr.dll";
const DLSS5_AT: &str = "bin/dlssnr/fp16/nvngx_dlssnr.dll";
/// The one unsigned model the launcher and engine accept (`nvidia.rs`).
const DLSS5_KNOWN: &str = "cdfa6c1ec784867182164c7836f324f087b5c9f374d0c9fe46f54999feabf3ed";
const BBC_FILE: &str = "bbc_mods.dll";
const BBC_AT: &str = "bin/bbc_mods.dll";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Dlss5,
    Mfg,
    Mods,
}

impl Part {
    pub const ALL: [Self; 3] = [Self::Dlss5, Self::Mfg, Self::Mods];
    pub fn name(self) -> &'static str {
        match self {
            Self::Dlss5 => "DLSS 5",
            Self::Mfg => "MFG Unlocker",
            Self::Mods => "Mods",
        }
    }
    pub fn about(self) -> &'static str {
        match self {
            Self::Dlss5 => {
                "An NVIDIA model that redraws the finished picture with more detail. It costs a lot of graphics power. You need your own nvngx_dlssnr.dll."
            }
            Self::Mfg => {
                "Lets an RTX 40 card show up to five made-up frames for each real one. You need your own MFGUnlocker.dll."
            }
            Self::Mods => {
                "Your own mod files: bbc_mods.dll, a VISE bundle (ZIP), or other mods the launcher knows."
            }
        }
    }
    /// Why this part is not offered on this PC.
    pub fn refused(self, hw: &Hardware) -> Option<&'static str> {
        match self {
            Self::Dlss5 if !pc::rtx(hw) => Some("Needs an NVIDIA RTX card."),
            Self::Mfg if hw.arch_name() == "blackwell" => {
                Some("Not needed. Your RTX 50 card has multi frame generation built in.")
            }
            Self::Mfg if !pc::mfg_unlocker(hw) => Some("Needs an NVIDIA RTX 40 card."),
            _ => None,
        }
    }
    pub fn installed(self, root: &Path) -> bool {
        let there = |rel: &str| inside(root, Path::new(rel)).is_ok_and(|p| p.is_file());
        match self {
            Self::Dlss5 => there(DLSS5_AT),
            Self::Mfg => mfg_unlocker::installed_mfg_unlockers(root).next().is_some(),
            Self::Mods => {
                there(BBC_AT)
                    || larp_launcher::mods::vise::installed_vise_version(root).is_some()
                    || state::read(root).ok().flatten().is_some_and(|s| {
                        s.extras.iter().any(|e| {
                            e.path.starts_with("mods/")
                                || e.path.starts_with("bin/scripts/")
                                || e.path.starts_with("bin/plugins/")
                                || e.path.starts_with("bin/mods/")
                        })
                    })
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct File {
    pub path: PathBuf,
    pub name: String,
    pub size: u64,
    pub signature: Signature,
    sha256: String,
}

/// Files the user picked and setup looked at, not copied yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picked {
    pub part: Part,
    pub files: Vec<File>,
    pub warnings: Vec<String>,
}

pub fn inspect(part: Part, paths: &[PathBuf]) -> Result<Picked> {
    inspect_with(part, paths, signature::check)
}

pub fn inspect_with(
    part: Part,
    paths: &[PathBuf],
    sign: impl Fn(&Path) -> Signature,
) -> Result<Picked> {
    ensure!(!paths.is_empty(), "No file was picked");
    ensure!(
        part == Part::Mods || paths.len() == 1,
        "Pick one file for this part"
    );
    let mut files = Vec::new();
    for path in paths {
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .context("This file has an unreadable name")?
            .to_owned();
        let is = |want: &str| name.eq_ignore_ascii_case(want);
        match part {
            Part::Dlss5 if !is(DLSS5_FILE) => {
                bail!("Pick the file named {DLSS5_FILE}. This one is {name}.")
            }
            Part::Mfg if !is("MFGUnlocker.dll") && !is("winmm.dll") => {
                bail!("Pick the file named MFGUnlocker.dll. If you have a ZIP, extract it first.")
            }
            _ => {}
        }
        let program = path.extension().is_some_and(|e| {
            ["dll", "asi", "addon", "addon64"]
                .iter()
                .any(|p| e.eq_ignore_ascii_case(p))
        });
        if program {
            check_dll(path).with_context(|| {
                format!("{name} is not a 64-bit Windows library, or it is damaged")
            })?;
        }
        let (size, sha256) = hash(path).with_context(|| format!("Cannot read {name}"))?;
        files.push(File {
            path: path.clone(),
            name,
            size,
            signature: if program {
                sign(path)
            } else {
                Signature::NotChecked
            },
            sha256,
        });
    }
    let mut warnings = Vec::new();
    if files.iter().any(|f| f.signature == Signature::Broken) {
        warnings.push(
            "The signature does not fit the file. It was changed after its maker signed it. Better not use it."
                .into(),
        );
    }
    if files.iter().any(|f| f.signature == Signature::Unsigned) {
        warnings.push(
            "Not signed: nobody can prove who made this file or that it was not changed. It runs with your rights. Only go on if you trust where you got it."
                .into(),
        );
    }
    if files.iter().any(|f| f.signature == Signature::NotChecked) {
        warnings.push(
            "Setup cannot tell who made this file. Only go on if you trust where you got it."
                .into(),
        );
    }
    if part == Part::Dlss5 && !files[0].signature.trusted() && files[0].sha256 != DLSS5_KNOWN {
        warnings.push(
            "This is not the FP16 model the launcher knows, so DLSS 5 will probably stay off with it."
                .into(),
        );
    }
    Ok(Picked {
        part,
        files,
        warnings,
    })
}

/// Reads the header only; the DLSS 5 model is over 250 MB.
fn check_dll(path: &Path) -> Result<()> {
    use std::io::Read;
    let mut head = Vec::new();
    fs::File::open(path)?.take(1 << 20).read_to_end(&mut head)?;
    pe::validate_x64_dll_bytes(&head)?;
    Ok(())
}

/// Copies files the user agreed to, and records them for the uninstall.
/// Returns notes for the user.
pub fn add(root: &Path, picked: &Picked) -> Result<Vec<String>> {
    let root = &larp_launcher::resolved_root(root)?;
    for file in &picked.files {
        ensure!(
            hash(&file.path).is_ok_and(|(_, sum)| sum == file.sha256),
            "{} changed after you picked it. Pick it again.",
            file.name
        );
    }
    let before = state::snapshot(root);
    let result = place(root, picked);
    // Also after a failure, so that nothing is left without a record.
    state::record_extras(root, &before)?;
    result
}

fn place(root: &Path, picked: &Picked) -> Result<Vec<String>> {
    match picked.part {
        Part::Dlss5 => {
            put(root, &picked.files[0], DLSS5_AT)?;
            Ok(vec![
                "Turn it on in the launcher under Settings, Graphics.".into(),
            ])
        }
        Part::Mfg => {
            mfg_unlocker::install_mfg_unlocker(root, &picked.files[0].path)?;
            Ok(vec![])
        }
        Part::Mods => {
            let (bbc, rest): (Vec<_>, Vec<_>) = picked
                .files
                .iter()
                .partition(|f| f.name.eq_ignore_ascii_case(BBC_FILE));
            for file in bbc {
                put(root, file, BBC_AT)?;
            }
            if rest.is_empty() {
                return Ok(vec![]);
            }
            let paths: Vec<PathBuf> = rest.iter().map(|f| f.path.clone()).collect();
            let done = router::import_paths(root, &paths, &store::load_lmb(root)?)?;
            let mut notes = done.warnings;
            if done.needs_vise_hint {
                notes.push("These mods also need VISE.".into());
            }
            Ok(notes)
        }
    }
}

/// Copies under a temporary name, checks the copy, then renames it.
fn put(root: &Path, file: &File, rel: &str) -> Result<()> {
    let target = inside(root, Path::new(rel))?;
    let dir = target.parent().context("Folder")?;
    fs::create_dir_all(dir)?;
    let free = crate::free_space(dir)?;
    if free < file.size + (64 << 20) {
        bail!(crate::Problem::NoSpace {
            need: file.size + (64 << 20),
            free
        });
    }
    let mut temp = tempfile::NamedTempFile::new_in(dir)?;
    std::io::copy(&mut fs::File::open(&file.path)?, &mut temp)?;
    temp.flush()?;
    temp.as_file().sync_all()?;
    ensure!(
        hash(temp.path())?.1 == file.sha256,
        "The copy of {} is damaged. Try again.",
        file.name
    );
    temp.persist(&target)
        .map_err(|e| e.error)
        .with_context(|| format!("Cannot replace {}. Close the game first", file.name))?;
    Ok(())
}
