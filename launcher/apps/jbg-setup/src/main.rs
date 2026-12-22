#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
//! `jbg-setup.exe` opens the setup window.
//! `jbg-setup.exe --make-manifest <folder>` writes the file list of a release.
//! `jbg-setup.exe --uninstall` removes the install that the program lies in.

#[cfg(any(windows, test))]
mod ui;
#[cfg(windows)]
mod window;

use anyhow::{Context, Result, bail};
use jbg_setup::manifest;
#[cfg(windows)]
use jbg_setup::state;
use std::path::{Path, PathBuf};

const HELP: &str = "jbg-setup                           open the setup window
jbg-setup --make-manifest <folder>  write the file list of a release folder
jbg-setup --uninstall               remove the launcher this program was installed with";

fn main() {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let words: Vec<_> = args.iter().map(|a| a.to_string_lossy()).collect();
    #[cfg(windows)]
    if matches!(
        words.first().map(AsRef::as_ref),
        Some("--make-manifest" | "--help")
    ) {
        window::console();
    }
    let result = match words
        .iter()
        .map(AsRef::as_ref)
        .collect::<Vec<_>>()
        .as_slice()
    {
        ["--help"] => {
            println!("{HELP}");
            Ok(())
        }
        ["--make-manifest", _] => make_manifest(Path::new(&args[1])),
        ["--make-manifest", ..] => Err(anyhow::anyhow!("{HELP}")),
        [] => open(),
        ["--uninstall"] => home().and_then(|(dir, _)| move_out(&dir)),
        ["--remove", _, "--wait", pid] => pid
            .parse()
            .context("Wrong process number")
            .and_then(|pid| remove(Path::new(&args[1]), pid)),
        _ => Err(anyhow::anyhow!("{HELP}")),
    };
    if let Err(e) = result {
        eprintln!("{e:#}");
        #[cfg(windows)]
        if !matches!(words.first().map(AsRef::as_ref), Some("--make-manifest")) {
            window::sorry(&format!("{e:#}"));
        }
        std::process::exit(1);
    }
}

/// The folder of this program, and the program.
fn home() -> Result<(PathBuf, PathBuf)> {
    let exe = std::env::current_exe().context("Cannot find this program")?;
    let dir = exe.parent().context("This program has no folder")?;
    Ok((dir.to_owned(), exe))
}

fn make_manifest(dir: &Path) -> Result<()> {
    let made = manifest::make(dir)?;
    println!(
        "{} files, {}, written to {}",
        made.files,
        jbg_setup::gb(made.bytes),
        manifest::NAME
    );
    if !made.signatures_checked {
        println!("Signatures were not checked. Run this on Windows before a release.");
    }
    for path in made.left_out {
        println!("left out: {path}");
    }
    Ok(())
}

#[cfg(windows)]
fn open() -> Result<()> {
    let (dir, exe) = home()?;
    if dir.join(state::NAME).is_file() && !dir.join(manifest::NAME).is_file() {
        return move_out(&dir);
    }
    window::run(|| ui::App::new(&dir, &exe))
}

/// Windows does not let a program delete itself, so a copy outside of the
/// install folder does the work.
#[cfg(windows)]
fn move_out(root: &Path) -> Result<()> {
    if !root.join(state::NAME).is_file() {
        bail!("There is no launcher in this folder that setup installed.");
    }
    clear_old_copies();
    let (_, exe) = home()?;
    let dir = tempfile::Builder::new()
        .prefix(COPY)
        .tempdir()
        .context("Cannot make a temporary folder")?
        .keep();
    let copy = dir.join(manifest::SETUP_EXE);
    std::fs::copy(&exe, &copy).context("Cannot copy the setup program")?;
    std::process::Command::new(&copy)
        .arg("--remove")
        .arg(root)
        .arg("--wait")
        .arg(std::process::id().to_string())
        .current_dir(&dir)
        .spawn()
        .context("Cannot start the uninstaller")?;
    Ok(())
}

#[cfg(windows)]
const COPY: &str = "jbg-setup-remove-";

/// Copies of earlier uninstalls. One that still runs cannot be deleted.
#[cfg(windows)]
fn clear_old_copies() {
    for entry in std::fs::read_dir(std::env::temp_dir())
        .into_iter()
        .flatten()
        .flatten()
    {
        if entry.file_name().to_string_lossy().starts_with(COPY)
            && entry.file_type().is_ok_and(|t| t.is_dir())
            && std::fs::remove_file(entry.path().join(manifest::SETUP_EXE)).is_ok()
        {
            let _ = std::fs::remove_dir(entry.path());
        }
    }
}

#[cfg(windows)]
fn remove(root: &Path, pid: u32) -> Result<()> {
    window::wait_for(pid);
    let (_, exe) = home()?;
    window::run(|| ui::App::uninstall(root, &exe))
}

#[cfg(not(windows))]
fn open() -> Result<()> {
    bail!("Setup needs Windows. Only --make-manifest works here.")
}
#[cfg(not(windows))]
fn move_out(_: &Path) -> Result<()> {
    open()
}
#[cfg(not(windows))]
fn remove(_: &Path, _: u32) -> Result<()> {
    open()
}
