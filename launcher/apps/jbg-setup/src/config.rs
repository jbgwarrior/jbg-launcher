//! Writes the choices into `lmb.toml` with the launcher's own settings code.

use crate::{Problem, install::Progress, state, uninstall::CACHE_MARK};
use anyhow::{Context, Result, bail};
use larp_launcher::{
    discover::{Hardware, VersionManifest},
    frontier, migrate, preflight, preset_library, store,
};
use larp_settings::lmb_config::LmbConfig;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering::Relaxed},
};

const CACHE_KEY: &str = "LARP_CACHE_DIR";
/// Free space the shader cache needs, and what it uses when full.
pub const CACHE_NEEDS: u64 = 10 << 30;
pub const CACHE_USES: u64 = 6 << 30;

pub fn local_app_data() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
}

/// Where the launcher puts the shader cache unless told otherwise.
pub fn default_cache(root: &Path, local: Option<&Path>) -> PathBuf {
    frontier::resolved_cache_dir(root, &LmbConfig::default(), local)
}

/// An LMB shader cache that a new install can copy. `source` holds the release.
pub fn lmb_cache(root: &Path, source: &Path, local: Option<&Path>) -> Option<PathBuf> {
    let mut cfg = store::load_lmb(root).unwrap_or_default();
    if cfg.meta.cache_epoch.trim().is_empty() {
        cfg.meta.cache_epoch = fs::read(source.join("bin/version.json"))
            .ok()
            .and_then(|b| serde_json::from_slice::<VersionManifest>(&b).ok())
            .and_then(|v| v.cache_epoch)
            .unwrap_or_default();
    }
    frontier::lmb_cache_offer(root, &cfg, local)
}

/// Does what the user chose for an LMB cache: copies it when `from` is set. The
/// choice is saved last, so a copy that failed is offered again.
pub fn settle_lmb_cache(
    root: &Path,
    from: Option<&Path>,
    local: Option<&Path>,
    progress: &Progress,
    cancel: &AtomicBool,
) -> Result<()> {
    let root = &larp_launcher::resolved_root(root)?;
    let mut cfg = store::load_lmb(root)?;
    if let Some(from) = from {
        let into = frontier::resolved_cache_dir(root, &cfg, local);
        progress.begin(3, 0);
        progress.at("");
        let copied = frontier::duplicate_cache(from, &into, &|done, total| {
            progress.total.store(total, Relaxed);
            progress.done.store(done, Relaxed);
            !cancel.load(Relaxed)
        });
        if cancel.load(Relaxed) {
            bail!(Problem::BadFolder(
                "Copying the LMB shader cache was canceled. Try again, or go back and choose a new cache."
                    .into()
            ));
        }
        copied.context("The LMB shader cache was not copied")?;
    }
    cfg.meta.lmb_cache = if from.is_some() { "copy" } else { "new" }.into();
    store::save_lmb_checked(root, &cfg, "Setup", || Ok(()))?;
    Ok(())
}

/// The cache folder an existing install uses, if it is not the default.
pub fn moved_cache(root: &Path) -> Option<PathBuf> {
    let cfg = store::load_lmb(root).ok()?;
    let set = [
        cfg.meta.cache_dir.as_str(),
        cfg.overrides.get(CACHE_KEY).map_or("", String::as_str),
    ];
    set.iter()
        .map(|s| s.trim())
        .find(|s| !s.is_empty())
        .map(PathBuf::from)
}

pub fn game_dir(root: &Path) -> Option<PathBuf> {
    let cfg = store::load_lmb(root).ok()?;
    let dir = PathBuf::from(cfg.meta.game_dir.trim());
    dir.is_absolute().then_some(dir)
}

pub fn check_cache_folder(dir: &Path) -> Result<()> {
    let bad = |why: &str| -> Result<()> { bail!(Problem::BadFolder(why.into())) };
    if !dir.is_absolute() || dir.parent().is_none() {
        return bad("Choose a folder for the shader cache, not a whole drive.");
    }
    if dir
        .to_str()
        .is_none_or(|s| s.contains(['"', '\'', '\r', '\n', '\0']))
    {
        return bad("Choose a folder without quotes in its name.");
    }
    if larp_launcher::clean(dir).is_err() {
        return bad(
            "The shader cache folder cannot be a link or be named \"cache\". Choose another one.",
        );
    }
    crate::install::writable(dir)
}

fn preset_name(hw: &Hardware) -> &'static str {
    match preflight::recommended_profile_for_vram(hw.dedicated_mib) {
        "ps5-pro" => "ps5_pro",
        "series-s" => "series_s",
        "low-end" => "low_spec_8gb",
        "high-end" => "high_end_pc",
        _ => "series_x",
    }
}

/// Saves the game folder and the cache folder. On a first install it also picks
/// the quality preset the launcher recommends for this card and returns its name.
pub fn apply(
    root: &Path,
    hw: &Hardware,
    game: &Path,
    cache: Option<&Path>,
) -> Result<Option<String>> {
    let root = &larp_launcher::resolved_root(root)?;
    let game = game
        .to_str()
        .context("The game folder has an unreadable name")?;
    let cache = match cache {
        Some(dir) => {
            check_cache_folder(dir)?;
            let new = !dir.exists();
            fs::create_dir_all(dir).map_err(|e| Problem::NotWritable(e.to_string()))?;
            if new {
                fs::write(
                    dir.join(CACHE_MARK),
                    "Shader cache of the JBG Launcher. You can delete this folder; the shaders are then prepared again.\r\n",
                )?;
                state::update(root, |s| s.cache = dir.to_str().map(Into::into))?;
            }
            Some(dir.to_str().context("Path encoding")?)
        }
        None => None,
    };
    let (old, _) = migrate::migrate_if_needed_with_hardware(root, Some(hw))?;
    let mut cfg = old.clone();
    let first = !cfg.meta.setup_done;
    cfg.meta.game_dir = game.into();
    // This older setting would win over the override.
    cfg.meta.cache_dir.clear();
    match cache {
        Some(dir) => {
            cfg.overrides.insert(CACHE_KEY.into(), dir.into());
        }
        None => {
            cfg.overrides.remove(CACHE_KEY);
        }
    }
    let mut picked = None;
    if first {
        let unset = matches!(
            cfg.meta.profile.trim().to_ascii_lowercase().as_str(),
            "" | "auto" | "default"
        );
        let presets = preset_library::discover(root);
        if unset && let Some(preset) = preset_library::find(&presets, preset_name(hw)) {
            preset_library::apply(&mut cfg, preset);
            picked = Some(preset_library::display_name(&preset.name).to_owned());
        }
        cfg.meta.setup_done = true;
    }
    store::save_lmb_checked(root, &cfg, "Setup", || Ok(()))?;
    let engines = preflight::runtime_exe_paths(root);
    let _ = preflight::ensure_gpu_preference(&engines);
    let _ = preflight::ensure_game_bar_registration(&engines);
    Ok(picked)
}
