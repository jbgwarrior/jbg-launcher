//! Copies a release into the install folder.
//!
//! All files are copied to `.jbg-setup/new` and checked there first. Only when
//! every one is right are they moved into place, which takes a moment and needs
//! no more space. A cancel, a full drive or a damaged file before that leaves
//! the install folder as it was. If the move fails halfway, it is undone; if the
//! PC stops halfway, the next run puts back what is missing and carries on.

use crate::{
    Problem, disk_full, existing,
    manifest::{Entry, Manifest, SETUP_EXE, relative},
    sharing,
    state::{self, State},
};
use anyhow::{Context, Result, bail};
use larp_launcher::inside;
use larp_settings::legacy::parse_engine_version;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering::Relaxed},
    },
};

const WORK: &str = ".jbg-setup";
/// Kept free besides the files themselves.
const RESERVE: u64 = 256 << 20;
/// Leaves room for the longest file name below the install folder.
const MAX_ROOT: usize = 180;

#[derive(Default)]
pub struct Progress {
    /// 0 checking, 1 copying, 2 moving into place, 3 copying the shader cache.
    pub step: AtomicU8,
    pub done: AtomicU64,
    pub total: AtomicU64,
    pub file: Mutex<String>,
}

impl Progress {
    pub(crate) fn begin(&self, step: u8, total: u64) {
        self.done.store(0, Relaxed);
        self.total.store(total, Relaxed);
        self.step.store(step, Relaxed);
    }
    pub(crate) fn at(&self, file: &str) {
        if let Ok(mut now) = self.file.lock() {
            file.clone_into(&mut now);
        }
    }
    pub fn fraction(&self) -> f32 {
        let total = self.total.load(Relaxed).max(1);
        (self.done.load(Relaxed) as f32 / total as f32).clamp(0., 1.)
    }
}

pub struct Request<'a> {
    /// Folder with the release and its list.
    pub source: &'a Path,
    pub root: &'a Path,
    /// This setup program, which is installed too so it can uninstall later.
    pub setup: Option<&'a Path>,
    pub free: &'a dyn Fn(&Path) -> std::io::Result<u64>,
    pub progress: &'a Progress,
    pub cancel: &'a AtomicBool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    pub copied: usize,
    pub already_right: usize,
    pub removed: usize,
}

/// Rejects folders that cannot work, before anything is written.
pub fn check_folder(root: &Path, game: Option<&Path>) -> Result<()> {
    let bad = |why: &str| -> Result<()> { bail!(Problem::BadFolder(why.into())) };
    if !root.is_absolute() || root.parent().is_none() {
        return bad("Choose a folder, not a whole drive.");
    }
    if root
        .to_str()
        .is_none_or(|s| s.contains(['"', '\'', '\n', '\r']))
    {
        return bad("Choose a folder without quotes in its name.");
    }
    if root
        .components()
        .any(|c| c.as_os_str().eq_ignore_ascii_case("cache"))
    {
        return bad("The launcher cannot run from a folder named \"cache\". Choose another name.");
    }
    if root.as_os_str().len() > MAX_ROOT {
        return bad("This folder path is too long. Choose a shorter one.");
    }
    if root.exists() && !root.is_dir() {
        return bad("There is a file with this name. Choose another folder.");
    }
    if larp_launcher::clean(root).is_err() {
        return bad("This folder is a link to another place. Choose the real folder.");
    }
    if game.is_some_and(|game| within(root, game)) {
        return bad("Do not install into the game folder. Choose another folder.");
    }
    if std::env::var_os("SystemRoot").is_some_and(|w| within(root, Path::new(&w))) {
        return bad("Do not install into the Windows folder. Choose another folder.");
    }
    if root.is_dir()
        && !state::is_install(root)
        && !root.join(WORK).is_dir()
        && fs::read_dir(root).is_ok_and(|mut d| d.next().is_some())
    {
        return bad("This folder holds other files. Choose an empty or a new folder.");
    }
    if game.is_some_and(|game| within(game, root)) {
        return bad("Do not install into a folder that holds the game. Choose another folder.");
    }
    writable(root)
}

/// Whether `path` is `dir` or lies below it, without regard to case.
pub(crate) fn within(path: &Path, dir: &Path) -> bool {
    let real = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_owned());
    // A folder that does not exist yet is judged by the part that does.
    let path = match existing(path) {
        Some(base) => real(base).join(path.strip_prefix(base).unwrap_or(Path::new(""))),
        None => path.to_owned(),
    };
    let dir = real(dir);
    let mut parts = path.components();
    dir.components().all(|want| {
        parts
            .next()
            .is_some_and(|part| part.as_os_str().eq_ignore_ascii_case(want.as_os_str()))
    })
}

/// Tries to create a file at `root`, or where its first new folder would go.
pub fn writable(root: &Path) -> Result<()> {
    let refuse = |e: std::io::Error| Problem::NotWritable(e.to_string());
    let at = existing(root).ok_or_else(|| {
        Problem::BadFolder("This drive is not available. Choose another one.".into())
    })?;
    tempfile::Builder::new()
        .prefix(".jbg-test-")
        .tempfile_in(at)
        .map_err(refuse)?;
    Ok(())
}

/// The folder to use when the user picks `dir`: itself if it is empty, new or
/// holds the launcher, else a new folder in it.
pub fn folder_in(dir: &Path) -> PathBuf {
    let empty = fs::read_dir(dir).map_or(true, |mut d| d.next().is_none());
    if (empty && dir.parent().is_some()) || state::is_install(dir) {
        dir.to_owned()
    } else {
        dir.join("JBG Launcher")
    }
}

/// The installed version, if it is newer than the one setup would copy.
pub fn newer_installed(root: &Path, setup: &str) -> Option<String> {
    let found = larp_launcher::discover::read_version_manifest(root)
        .ok()?
        .version;
    (parse_engine_version(&found)? > parse_engine_version(setup)?).then_some(found)
}

fn holds_files(dir: &Path) -> bool {
    fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .any(|e| e.file_type().is_ok_and(|t| !t.is_dir()) || holds_files(&e.path()))
}

struct Item {
    entry: Entry,
    source: PathBuf,
}

struct Moved {
    target: PathBuf,
    /// Where the file that was there before went.
    saved: Option<PathBuf>,
}

/// Installs, repairs or updates.
pub fn run(r: &Request) -> Result<Outcome> {
    let list = Manifest::read(r.source)?;
    let made_root = !r.root.exists();
    let base = existing(r.root).map(Path::to_owned);
    let result = (|| {
        fs::create_dir_all(r.root).map_err(|e| Problem::NotWritable(e.to_string()))?;
        let root = larp_launcher::resolved_root(r.root)?;
        if root.join("bin/larp.exe").is_file() {
            larp_launcher::launch::ensure_idle(&root)
                .map_err(|_| Problem::InUse("The game".into()))?;
        }
        let work = inside(&root, Path::new(WORK))?;
        fs::create_dir_all(&work).map_err(|e| Problem::NotWritable(e.to_string()))?;
        let lock = larp_launcher::lock(&work, "lock")
            .map_err(|_| Problem::InUse("Another setup".into()))?;
        let result = work_through(r, &root, &work, list, made_root);
        drop(lock);
        let _ = fs::remove_dir_all(work.join("new"));
        // Old files that a running program still holds go on the next run, and
        // so do the ones a failed undo could not return.
        if result.is_ok() || !holds_files(&work.join("old")) {
            let _ = fs::remove_dir_all(&work);
        }
        result
    })();
    if result.is_err() && made_root {
        // Goes up from the new folder and stops at the first one with content.
        for dir in r.root.ancestors() {
            if Some(dir) == base.as_deref() || fs::remove_dir(dir).is_err() {
                break;
            }
        }
    }
    result
}

fn work_through(
    r: &Request,
    root: &Path,
    work: &Path,
    list: Manifest,
    made_root: bool,
) -> Result<Outcome> {
    let (new, old) = (work.join("new"), work.join("old"));
    put_back(root, &old)?;
    let before = state::read(root).unwrap_or(None);

    let mut items: Vec<Item> = Vec::new();
    for entry in list.files {
        let source = r.source.join(relative(&entry.path)?);
        items.push(Item { entry, source });
    }
    if let Some(setup) = r.setup.filter(|p| p.is_file()) {
        let (size, sha256) = crate::manifest::hash(setup)?;
        items.push(Item {
            entry: Entry {
                path: SETUP_EXE.into(),
                size,
                sha256,
            },
            source: setup.to_owned(),
        });
    }

    r.progress
        .begin(0, items.iter().map(|i| i.entry.size).sum());
    let mut wanted = Vec::new();
    for item in &items {
        stop(r.cancel)?;
        r.progress.at(&item.entry.path);
        if !item
            .entry
            .matches(&inside(root, &relative(&item.entry.path)?)?)
        {
            wanted.push(item);
        }
        r.progress.done.fetch_add(item.entry.size, Relaxed);
    }

    let mut staged = Vec::new();
    let mut bytes = 0;
    for item in &wanted {
        let at = inside(&new, &relative(&item.entry.path)?).or_else(|_| -> Result<_> {
            fs::create_dir_all(&new)?;
            inside(&new, &relative(&item.entry.path)?)
        })?;
        let ready = item.entry.matches(&at);
        if !ready {
            bytes += item.entry.size;
        }
        staged.push((*item, at, ready));
    }
    let free = (r.free)(root).context("Cannot read the free space of this drive")?;
    if bytes > 0 && free < bytes + RESERVE {
        bail!(Problem::NoSpace {
            need: bytes + RESERVE,
            free
        });
    }

    r.progress.begin(1, bytes);
    for (item, at, ready) in &staged {
        stop(r.cancel)?;
        if !ready {
            r.progress.at(&item.entry.path);
            copy(item, at, r)?;
        }
    }
    stop(r.cancel)?;

    let kept: Vec<Entry> = items.iter().map(|i| i.entry.clone()).collect();
    let mut record = State {
        version: list.version,
        complete: false,
        files: kept,
        ..before.clone().unwrap_or(State {
            made_root,
            ..Default::default()
        })
    };
    // Files of the last version that this one no longer has, if nobody changed them.
    let gone: Vec<Entry> = before
        .iter()
        .flat_map(|b| &b.files)
        .filter(|f| {
            !record
                .files
                .iter()
                .any(|n| n.path.eq_ignore_ascii_case(&f.path))
                && inside(root, Path::new(&f.path)).is_ok_and(|p| f.matches(&p))
        })
        .cloned()
        .collect();
    let mut during = record.clone();
    during.files.extend(gone.iter().cloned());
    state::write(root, &during)?;

    r.progress.begin(2, (staged.len() + gone.len()) as u64);
    let mut moved: Vec<Moved> = Vec::new();
    let result = (|| -> Result<()> {
        for (item, at, _) in &staged {
            let path = &item.entry.path;
            r.progress.at(path);
            let target = inside(root, &relative(path)?)?;
            fs::create_dir_all(target.parent().context("Folder")?)?;
            // A preset the user edited is kept under another name.
            let edited = path.to_ascii_lowercase().ends_with(".ini")
                && target.is_file()
                && !before
                    .iter()
                    .flat_map(|b| &b.files)
                    .any(|f| f.path == *path && f.matches(&target));
            let aside = if edited {
                spare_name(&target)
            } else {
                old.join(relative(path)?)
            };
            let saved = set_aside(&target, aside).map_err(|e| in_use(e, path))?;
            moved.push(Moved {
                target: target.clone(),
                saved,
            });
            rename(at, &target).map_err(|e| in_use(e, path))?;
            r.progress.done.fetch_add(1, Relaxed);
        }
        for entry in &gone {
            let rel = relative(&entry.path)?;
            let target = inside(root, &rel)?;
            let saved = set_aside(&target, old.join(rel)).map_err(|e| in_use(e, &entry.path))?;
            moved.push(Moved { target, saved });
            r.progress.done.fetch_add(1, Relaxed);
        }
        record.complete = true;
        state::write(root, &record)
    })();
    if let Err(error) = result {
        undo(root, moved, before.as_ref())?;
        return Err(error);
    }
    for entry in &gone {
        remove_empty_parents(root, &entry.path);
    }
    Ok(Outcome {
        copied: staged.len(),
        already_right: items.len() - staged.len(),
        removed: gone.len(),
    })
}

fn stop(cancel: &AtomicBool) -> Result<()> {
    if cancel.load(Relaxed) {
        bail!(Problem::Canceled);
    }
    Ok(())
}

fn in_use(error: std::io::Error, path: &str) -> anyhow::Error {
    if sharing(&error) {
        Problem::InUse(path.into()).into()
    } else {
        anyhow::Error::new(error).context(format!("Cannot put {path} in place"))
    }
}

/// Copies one file under a temporary name and checks it on the way.
fn copy(item: &Item, at: &Path, r: &Request) -> Result<()> {
    let name = &item.entry.path;
    let mut from = match fs::File::open(&item.source) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            bail!(Problem::NoFiles(name.clone()))
        }
        other => other.with_context(|| format!("Cannot read {name}"))?,
    };
    let dir = at.parent().context("Folder")?;
    fs::create_dir_all(dir)?;
    let full = |e: std::io::Error| -> anyhow::Error {
        if disk_full(&e) {
            Problem::NoSpace {
                need: item.entry.size + RESERVE,
                free: (r.free)(dir).unwrap_or(0),
            }
            .into()
        } else {
            anyhow::Error::new(e).context(format!("Cannot copy {name}"))
        }
    };
    let mut to = tempfile::Builder::new()
        .suffix(".part")
        .tempfile_in(dir)
        .map_err(full)?;
    let mut sum = Sha256::new();
    let mut size = 0u64;
    let mut buf = vec![0; 1 << 20];
    loop {
        stop(r.cancel)?;
        let n = from
            .read(&mut buf)
            .with_context(|| format!("Cannot read {name}"))?;
        if n == 0 {
            break;
        }
        size += n as u64;
        if size > item.entry.size {
            break;
        }
        sum.update(&buf[..n]);
        to.write_all(&buf[..n]).map_err(full)?;
        r.progress.done.fetch_add(n as u64, Relaxed);
    }
    if size != item.entry.size || format!("{:x}", sum.finalize()) != item.entry.sha256 {
        bail!(Problem::Damaged(name.clone()));
    }
    to.as_file().sync_all().map_err(full)?;
    to.persist(at).map_err(|e| full(e.error))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(at, fs::Permissions::from_mode(0o755))?;
    }
    Ok(())
}

fn rename(from: &Path, to: &Path) -> std::io::Result<()> {
    // A virus scanner can hold a new program for a moment.
    let mut tries = 0;
    loop {
        match fs::rename(from, to) {
            Err(e) if sharing(&e) && tries < 20 => {
                tries += 1;
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            result => return result,
        }
    }
}

/// Moves an existing file away, so that a failure can bring it back.
fn set_aside(target: &Path, aside: PathBuf) -> std::io::Result<Option<PathBuf>> {
    if !target.is_file() {
        return Ok(None);
    }
    if let Some(dir) = aside.parent() {
        fs::create_dir_all(dir)?;
    }
    rename(target, &aside)?;
    Ok(Some(aside))
}

fn spare_name(target: &Path) -> PathBuf {
    let name = target.file_name().unwrap_or_default().to_string_lossy();
    (1..)
        .map(|n| match n {
            1 => target.with_file_name(format!("{name}.bak")),
            n => target.with_file_name(format!("{name}.{n}.bak")),
        })
        .find(|p| !p.exists())
        .unwrap()
}

fn undo(root: &Path, moved: Vec<Moved>, before: Option<&State>) -> Result<()> {
    let mut failed = None;
    for m in moved.into_iter().rev() {
        let result = match &m.saved {
            Some(saved) => fs::remove_file(&m.target)
                .or_else(missing_is_fine)
                .and_then(|()| rename(saved, &m.target)),
            None => fs::remove_file(&m.target).or_else(missing_is_fine),
        };
        if let Err(e) = result {
            failed.get_or_insert(e);
        }
        if m.saved.is_none()
            && let Ok(rel) = m.target.strip_prefix(root)
        {
            remove_empty_parents(root, &rel.to_string_lossy().replace('\\', "/"));
        }
    }
    match before {
        Some(state) => state::write(root, state)?,
        None => fs::remove_file(root.join(state::NAME)).or_else(missing_is_fine)?,
    }
    match failed {
        Some(e) => Err(e).context("Some files could not be put back. Run setup again."),
        None => Ok(()),
    }
}

pub(crate) fn missing_is_fine(e: std::io::Error) -> std::io::Result<()> {
    if e.kind() == std::io::ErrorKind::NotFound {
        Ok(())
    } else {
        Err(e)
    }
}

/// After a stop in the middle of the last run, returns files that were set
/// aside and never replaced.
fn put_back(root: &Path, old: &Path) -> Result<()> {
    fn walk(from: &Path, to: &Path) -> Result<()> {
        for entry in fs::read_dir(from)? {
            let entry = entry?;
            let target = to.join(entry.file_name());
            if entry.file_type()?.is_dir() {
                walk(&entry.path(), &target)?;
            } else if !target.exists() {
                fs::create_dir_all(to)?;
                fs::rename(entry.path(), target)?;
            }
        }
        Ok(())
    }
    if old.is_dir() {
        walk(old, root).context("Cannot restore files of the last run")?;
        fs::remove_dir_all(old)?;
    }
    Ok(())
}

/// Removes the folders of `path` below `root` that are empty now.
pub(crate) fn remove_empty_parents(root: &Path, path: &str) {
    let mut path = path;
    while let Some((dir, _)) = path.rsplit_once('/') {
        if fs::remove_dir(root.join(dir)).is_err() {
            break;
        }
        path = dir;
    }
}

/// Files of an install that are missing or no longer as setup left them.
pub fn damaged(root: &Path) -> Result<Vec<String>> {
    Ok(state::read(root)?
        .context("Setup did not install this folder")?
        .files
        .into_iter()
        .filter(|f| !inside(root, Path::new(&f.path)).is_ok_and(|p| f.matches(&p)))
        .map(|f| f.path)
        .collect())
}
