//! The list of files a release holds, with sizes and SHA-256 sums.
//!
//! The list guards against damaged downloads and copies. It is not signed, so
//! it says nothing about who made the files.

use crate::signature::{self, Signature};
use anyhow::{Context, Result, bail, ensure};
use larp_launcher::mods::safe_name;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    fs,
    io::Read,
    path::{Path, PathBuf},
};

pub const NAME: &str = "jbg-files.json";
pub const SETUP_EXE: &str = "jbg-setup.exe";
const FORMAT: u32 = 1;
const MAX: u64 = 8 << 20;
const REQUIRED: [&str; 3] = ["larp-launcher.exe", "bin/larp.exe", "bin/version.json"];

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    /// Relative to the install folder, with forward slashes.
    pub path: String,
    pub size: u64,
    pub sha256: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    pub format: u32,
    pub version: String,
    pub files: Vec<Entry>,
}

/// What a release may hold. Everything else is left out, above all parts from
/// others that carry no signature, game files and personal data.
pub fn allowed(path: &str) -> bool {
    let p = path.to_ascii_lowercase();
    let ext = p.rsplit_once('.').map_or("", |(_, e)| e);
    let text = matches!(ext, "txt" | "md" | "json");
    let Some(rest) = p.strip_prefix("bin/") else {
        return matches!(
            p.as_str(),
            "larp-launcher.exe"
                | "readme.txt"
                | "readme.md"
                | "license"
                | "license.txt"
                | "credits.md"
                | "recomplauncher.json"
        );
    };
    match rest.split_once('/') {
        None => {
            matches!(
                rest,
                "larp.exe"
                    | "larp-znver5.exe"
                    | "larp-alderlake.exe"
                    | "sdl3.dll"
                    | "version.json"
                    | "msvcp140.dll"
            ) || (rest.starts_with("vcruntime140") && ext == "dll")
        }
        Some(("d3d12", leaf)) => leaf == "d3d12core.dll",
        Some(("dlss", leaf)) => leaf == "nvngx_dlssd.dll" || text,
        Some(("streamline" | "xess" | "fsr", leaf)) => {
            !leaf.contains('/') && (ext == "dll" || text)
        }
        Some(("pipelines", _)) => !matches!(ext, "dll" | "exe" | "asi" | "cmd" | "bat" | "ps1"),
        Some(("presets", leaf)) => ext == "ini" && !leaf.contains('/'),
        Some(("legal", _)) => text,
        _ => false,
    }
}

/// Files whose maker signs them. A release with an unsigned one was tampered
/// with or is incomplete.
fn must_be_signed(path: &str) -> bool {
    let p = path.to_ascii_lowercase();
    p.ends_with(".dll") && p != "bin/sdl3.dll"
}

/// Turns a list path into a path below the install folder.
pub fn relative(path: &str) -> Result<PathBuf> {
    let mut out = PathBuf::new();
    for part in path.split('/') {
        out.push(safe_name(part).with_context(|| format!("Unsafe path {path:?} in {NAME}"))?);
    }
    Ok(out)
}

pub fn hash(path: &Path) -> Result<(u64, String)> {
    let mut file = fs::File::open(path)?;
    let mut sum = Sha256::new();
    let mut size = 0;
    let mut buf = vec![0; 1 << 20];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        sum.update(&buf[..n]);
        size += n as u64;
    }
    Ok((size, format!("{:x}", sum.finalize())))
}

impl Entry {
    pub fn of(root: &Path, path: &str) -> Result<Self> {
        let (size, sha256) =
            hash(&root.join(relative(path)?)).with_context(|| format!("Cannot read {path}"))?;
        Ok(Self {
            path: path.into(),
            size,
            sha256,
        })
    }
    /// Whether `file` has exactly this content. The size is compared first.
    pub fn matches(&self, file: &Path) -> bool {
        fs::symlink_metadata(file).is_ok_and(|m| m.is_file() && m.len() == self.size)
            && hash(file).is_ok_and(|(_, sum)| sum == self.sha256)
    }
}

impl Manifest {
    pub fn read(dir: &Path) -> Result<Self> {
        let path = dir.join(NAME);
        if !path.is_file() {
            bail!(crate::Problem::NoFiles(NAME.into()));
        }
        let mut raw = Vec::new();
        fs::File::open(path)?.take(MAX + 1).read_to_end(&mut raw)?;
        ensure!(raw.len() as u64 <= MAX, "{NAME} is too large");
        let list: Self =
            serde_json::from_slice(&raw).map_err(|_| crate::Problem::Damaged(NAME.into()))?;
        list.validate()?;
        Ok(list)
    }
    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.format == FORMAT,
            "These files need a newer setup program"
        );
        let mut seen = HashSet::new();
        for file in &self.files {
            relative(&file.path)?;
            ensure!(allowed(&file.path), "{} does not belong here", file.path);
            ensure!(
                file.sha256.len() == 64
                    && file
                        .sha256
                        .bytes()
                        .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')),
                "Bad checksum for {}",
                file.path
            );
            ensure!(
                seen.insert(file.path.to_lowercase()),
                "{} is listed twice",
                file.path
            );
        }
        for name in REQUIRED {
            ensure!(seen.contains(name), "The release has no {name}");
        }
        Ok(())
    }
    pub fn bytes(&self) -> u64 {
        self.files.iter().map(|f| f.size).sum()
    }
}

/// What [`make`] did, for the person who builds the release.
#[derive(Debug, Default)]
pub struct Made {
    pub files: usize,
    pub bytes: u64,
    pub left_out: Vec<String>,
    /// False where signatures cannot be checked, which is everywhere but on Windows.
    pub signatures_checked: bool,
}

fn walk(root: &Path, dir: &Path, out: &mut Vec<String>) -> Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let kind = entry.file_type()?;
        ensure!(!kind.is_symlink(), "{} is a link", path.display());
        if kind.is_dir() {
            walk(root, &path, out)?;
        } else {
            let parts: Option<Vec<_>> = path
                .strip_prefix(root)?
                .iter()
                .map(|part| part.to_str())
                .collect();
            out.push(
                parts
                    .with_context(|| format!("Unreadable name {}", path.display()))?
                    .join("/"),
            );
        }
    }
    Ok(())
}

/// Lists the files of the release in `dir` and writes the list beside them.
pub fn make(dir: &Path) -> Result<Made> {
    make_with(dir, signature::check)
}

pub fn make_with(dir: &Path, sign: impl Fn(&Path) -> Signature) -> Result<Made> {
    ensure!(dir.is_dir(), "Not a folder");
    let version = larp_launcher::discover::read_version_manifest(dir)
        .context("Not a release folder")?
        .version;
    let mut paths = Vec::new();
    walk(dir, dir, &mut paths)?;
    paths.sort();
    let mut made = Made {
        signatures_checked: true,
        ..Default::default()
    };
    let mut files = Vec::new();
    for path in paths {
        if path.eq_ignore_ascii_case(NAME) || path.eq_ignore_ascii_case(SETUP_EXE) {
            continue;
        }
        if !allowed(&path) {
            made.left_out.push(path);
            continue;
        }
        if must_be_signed(&path) {
            match sign(&dir.join(relative(&path)?)) {
                Signature::Signed(_) => {}
                Signature::NotChecked => made.signatures_checked = false,
                Signature::Unsigned | Signature::Broken => {
                    bail!("{path} has no valid signature. Use the file as its maker published it.")
                }
            }
        }
        files.push(Entry::of(dir, &path)?);
    }
    let list = Manifest {
        format: FORMAT,
        version,
        files,
    };
    list.validate()?;
    made.files = list.files.len();
    made.bytes = list.bytes();
    let mut text = serde_json::to_vec_pretty(&list)?;
    text.push(b'\n');
    larp_launcher::atomic(&dir.join(NAME), &text)?;
    Ok(made)
}
