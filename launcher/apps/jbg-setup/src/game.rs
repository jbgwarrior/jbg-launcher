//! Finds and checks the user's own copy of the game, the way the launcher does.

use larp_launcher::discover;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Game {
    /// What goes into the settings: the folder, or the program if the folder
    /// alone does not lead to it.
    pub hint: PathBuf,
    pub folder: PathBuf,
    /// The launcher warns about these but still starts the game.
    pub warnings: Vec<String>,
}

fn is_link(path: &Path) -> bool {
    larp_launcher::clean(path).is_err()
}

/// Checks a folder or program the user picked. The error says what is wrong.
pub fn check(picked: &Path) -> Result<Game, String> {
    if !picked.exists() {
        return Err("This folder is not there any more. Choose it again.".into());
    }
    if is_link(picked) {
        return Err(
            "This folder is a link or is named \"cache\". Choose the real game folder.".into(),
        );
    }
    let mut tries = vec![picked.to_owned()];
    if picked.is_dir() {
        // People often pick the folder above the one that holds the game.
        tries.push(picked.join("Content"));
        for entry in std::fs::read_dir(picked).into_iter().flatten().flatten() {
            for dir in [entry.path(), entry.path().join("Content")] {
                if dir.join("MicrosoftGame.config").is_file() {
                    tries.push(dir);
                }
            }
        }
    }
    let Some(exe) = tries
        .iter()
        .filter(|p| p.exists())
        .filter_map(|p| larp_launcher::resolved_root(p).ok())
        .find_map(|p| discover::resolve_executable(&p))
    else {
        return Err(
            "No game found here. Choose the folder that holds the game's .exe file and MicrosoftGame.Config."
                .into(),
        );
    };
    let folder = exe.parent().unwrap_or(&exe).to_owned();
    let files = discover::game_files(&folder);
    if !files.missing.is_empty() {
        return Err(format!(
            "The game is not complete. Missing: {}. Verify or reinstall the game, then choose the folder again.",
            files.missing.join(", ")
        ));
    }
    let mut warnings = Vec::new();
    match files.ttpf_bytes {
        Some(discover::TTPF_BYTES) => {}
        Some(_) => warnings.push(
            "This is another build of the game than the one the launcher was made for. It may not start."
                .into(),
        ),
        None => warnings.push(format!("{} is missing. The game may not start.", discover::TTPF)),
    }
    if !files.appdata {
        warnings.push(format!(
            "{} is missing. Verify or reinstall the game.",
            discover::APPDATA_RPF
        ));
    }
    let hint = if discover::resolve_executable(&folder).as_deref() == Some(&*exe) {
        folder.clone()
    } else {
        exe
    };
    Ok(Game {
        hint,
        folder,
        warnings,
    })
}

/// Game folders on this PC that pass the check.
pub fn search(near: &Path) -> Vec<Game> {
    let mut out: Vec<Game> = Vec::new();
    for dir in
        discover::auto_discover_titles(near, &discover::steam_roots(), &discover::xbox_roots())
    {
        if let Ok(game) = check(&dir)
            && !out.iter().any(|g| g.folder == game.folder)
        {
            out.push(game);
        }
    }
    out
}
