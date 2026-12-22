//! The pages of the setup program: what they hold and what a press does.
//! Drawing is in `paint.rs`, the window in `window.rs`.

mod paint;
#[cfg(test)]
mod tests;

use anyhow::Result;
use jbg_setup::{
    Problem, config,
    drives::{self, Advice, Drive},
    extras::{self, Part, Picked},
    game::{self, Game},
    gb,
    heap::{self, Reading},
    install::{self, Outcome, Progress, Request},
    log::Log,
    manifest::Manifest,
    pc::{self, Check, Os},
    prep::{End, Run},
    state, system, uninstall,
};
use larp_launcher::discover::{self, Hardware};
use larp_ui::{
    hits::HitMap,
    primitives::{FramePacket, OutputSpec, SLOT_ALL},
    raster::Image,
    text::TextSystem,
};
use std::{
    path::{Path, PathBuf},
    process::Command,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering::Relaxed},
        mpsc::{Receiver, Sender, channel},
    },
    time::Instant,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Page {
    Pc,
    Game,
    Drives,
    Install,
    Extras,
    Heap,
    Shaders,
    Finish,
    Remove,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Game,
    Install,
    Cache,
}

/// What the window has to do after a press.
#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    None,
    Quit,
    PickFolder(Place),
    PickFiles(Part),
}

pub mod id {
    pub const BACK: u32 = 1;
    pub const NEXT: u32 = 2;
    pub const CHECK_AGAIN: u32 = 3;
    pub const BROWSE: u32 = 4;
    pub const CHANGE_ROOT: u32 = 5;
    pub const CHANGE_CACHE: u32 = 6;
    pub const DEFAULT_CACHE: u32 = 7;
    pub const OLDER: u32 = 8;
    pub const CANCEL: u32 = 9;
    pub const RETRY: u32 = 10;
    pub const YES: u32 = 11;
    pub const NO: u32 = 12;
    pub const HEAP: u32 = 13;
    pub const PREPARE: u32 = 14;
    pub const SHORTCUT: u32 = 15;
    pub const OPEN: u32 = 16;
    pub const KEEP_SAVES: u32 = 17;
    pub const CHANGED: u32 = 18;
    pub const CACHE: u32 = 19;
    pub const REMOVE: u32 = 20;
    pub const LMB_COPY: u32 = 21;
    pub const LMB_NEW: u32 = 22;
    pub const PART: u32 = 30;
    pub const GAME: u32 = 40;
}

#[derive(Clone, Copy, Debug)]
pub enum Input {
    Move(f32, f32),
    #[cfg_attr(not(windows), expect(dead_code))]
    Leave,
    Down(f32, f32),
    Up(f32, f32),
    Tab {
        back: bool,
    },
    Enter,
    Escape,
}

enum Done {
    Pc(Option<Os>, bool, Box<Hardware>, Vec<Drive>, Vec<PathBuf>),
    Games(Vec<Game>),
    Game(Result<Game, String>),
    Install(Result<Outcome>, Option<Result<Option<String>>>),
    Look(Result<Picked>),
    Added(Part, Result<Vec<String>>),
    Heap(Result<Reading>),
    Preview(Result<uninstall::Preview>, Vec<String>),
    Removed(Result<uninstall::Report>),
}

#[derive(Default)]
enum Install {
    #[default]
    Idle,
    Running,
    /// Files are in place and settings are saved.
    Ready(Outcome),
    Failed(String),
}

enum Shaders {
    Idle,
    Running(Box<Run>),
    Ended(End),
}

pub struct App {
    source: PathBuf,
    setup: PathBuf,
    pub page: Page,
    list: Result<Manifest, String>,
    // PC
    checks: Vec<Check>,
    hw: Hardware,
    drives: Vec<Drive>,
    // Game
    games: Vec<Game>,
    searching: bool,
    game: Option<Game>,
    game_error: Option<String>,
    // Folders
    root: PathBuf,
    root_set: bool,
    cache: Option<PathBuf>,
    default_cache: PathBuf,
    /// The shader cache of an LMB install, and whether the user wants a copy of it.
    lmb: Option<PathBuf>,
    lmb_copy: Option<bool>,
    root_error: Option<String>,
    cache_error: Option<String>,
    root_advice: Advice,
    cache_advice: Advice,
    existing: bool,
    newer: Option<String>,
    older_ok: bool,
    // Install
    install: Install,
    progress: Arc<Progress>,
    cancel: Arc<AtomicBool>,
    preset: Option<String>,
    // Optional parts
    picked: Option<Picked>,
    part_notes: [Option<(bool, String)>; 3],
    // NVIDIA
    heap: Option<Result<Reading, String>>,
    // Shaders
    shaders: Shaders,
    // Finish
    shortcut: bool,
    open: bool,
    finish_error: Option<String>,
    // Uninstall
    removal: uninstall::Options,
    preview: Option<Result<uninstall::Preview, String>>,
    damaged: Vec<String>,
    removed: Option<Result<uninstall::Report, String>>,

    /// Name of the work that runs in the background.
    busy: Option<&'static str>,
    closing: bool,
    send: Sender<Done>,
    receive: Receiver<Done>,
    log: Option<Log>,

    hover: u32,
    pressed: u32,
    focus: u32,
    keys: bool,
    packet: FramePacket,
    hits: HitMap,
    text: Option<TextSystem>,
    skyline: Option<Image>,
    backdrop: Image,
    /// Counts new backdrops, so the window uploads each one once.
    pub backdrop_revision: u64,
    revision: u64,
    began: Instant,
    /// Whether the last frame holds something that moves.
    pub animate: bool,
}

fn say(error: &anyhow::Error) -> String {
    match error.downcast_ref::<Problem>() {
        Some(problem) => problem.to_string(),
        None => format!("{error:#}"),
    }
}

impl App {
    /// `source` holds the release, `setup` is this program.
    pub fn new(source: &Path, setup: &Path) -> Self {
        let (send, receive) = channel();
        let list = Manifest::read(source).map_err(|e| say(&e));
        let mut app = Self {
            source: source.to_owned(),
            setup: setup.to_owned(),
            page: Page::Pc,
            list,
            checks: Vec::new(),
            hw: Hardware::default(),
            drives: Vec::new(),
            games: Vec::new(),
            searching: false,
            game: None,
            game_error: None,
            root: PathBuf::new(),
            root_set: false,
            cache: None,
            default_cache: PathBuf::new(),
            lmb: None,
            lmb_copy: None,
            root_error: None,
            cache_error: None,
            root_advice: Advice::default(),
            cache_advice: Advice::default(),
            existing: false,
            newer: None,
            older_ok: false,
            install: Install::Idle,
            progress: Arc::default(),
            cancel: Arc::default(),
            preset: None,
            picked: None,
            part_notes: [None, None, None],
            heap: None,
            shaders: Shaders::Idle,
            shortcut: true,
            open: true,
            finish_error: None,
            removal: uninstall::Options::default(),
            preview: None,
            damaged: Vec::new(),
            removed: None,
            busy: None,
            closing: false,
            send,
            receive,
            log: None,
            hover: 0,
            pressed: 0,
            focus: id::NEXT,
            keys: false,
            packet: FramePacket::with_capacity(),
            hits: HitMap::with_capacity(64),
            text: Some(TextSystem::new()),
            skyline: None,
            backdrop: Image::new(1, 1),
            backdrop_revision: 0,
            revision: 0,
            began: Instant::now(),
            animate: false,
        };
        app.check_pc();
        app
    }

    /// Opens on the uninstall page of the install in `root`.
    pub fn uninstall(root: &Path, setup: &Path) -> Self {
        let mut app = Self::new(root, setup);
        app.page = Page::Remove;
        app.root = root.to_owned();
        app.focus = id::BACK;
        let root = root.to_owned();
        app.start("Looking at the installed files", move || {
            let damaged = install::damaged(&root).unwrap_or_default();
            Done::Preview(uninstall::preview(&root), damaged)
        });
        app
    }

    fn start(&mut self, what: &'static str, job: impl FnOnce() -> Done + Send + 'static) {
        self.busy = Some(what);
        self.spawn(job);
    }
    fn spawn(&self, job: impl FnOnce() -> Done + Send + 'static) {
        let send = self.send.clone();
        std::thread::spawn(move || {
            let _ = send.send(job());
        });
    }

    fn check_pc(&mut self) {
        self.start("Looking at this PC", || {
            let mut hw = discover::hardware();
            if hw.driver_version.is_none() {
                hw.driver_version = system::driver_version();
            }
            Done::Pc(
                pc::os(),
                pc::cpu_ok(),
                Box::new(hw),
                drives::list(),
                system::registered(),
            )
        });
    }

    fn note(&self, text: &str) {
        if let Some(log) = &self.log {
            log.line(text);
        }
    }

    pub fn working(&self) -> bool {
        self.busy.is_some() || self.searching || matches!(self.shaders, Shaders::Running(_))
    }

    /// Takes results of background work. Returns whether the picture changed.
    pub fn poll(&mut self) -> (bool, Action) {
        let mut changed = false;
        while let Ok(done) = self.receive.try_recv() {
            self.take(done);
            changed = true;
        }
        if let Shaders::Running(run) = &mut self.shaders {
            changed = true;
            let end = match run.poll() {
                Ok(end) => end,
                Err(e) => Some(End::Failed(say(&e))),
            };
            if let Some(end) = end {
                let took = run.began.elapsed().as_secs();
                self.shaders = Shaders::Ended(end.clone());
                self.focus = id::NEXT;
                self.note(&format!("Shader preparation: {end:?} after {took} s"));
            }
        }
        changed |= matches!(self.install, Install::Running);
        if self.closing && !self.must_wait() {
            return (true, Action::Quit);
        }
        (changed, Action::None)
    }

    fn take(&mut self, done: Done) {
        match done {
            Done::Pc(os, cpu, hw, drives, installs) => {
                if self.page != Page::Remove {
                    self.busy = None;
                }
                self.checks = pc::checks(os, &hw, cpu);
                self.hw = *hw;
                self.drives = drives;
                if self.page == Page::Remove {
                    return;
                }
                if let Some(root) = installs.into_iter().next().filter(|_| !self.root_set) {
                    self.root = root;
                    self.root_set = true;
                }
                self.suggest();
                if self.game.is_none() && !self.searching {
                    self.searching = true;
                    let near = self.root.clone();
                    let source = self.source.clone();
                    self.spawn(move || {
                        let mut games = game::search(&near);
                        for game in game::search(&source) {
                            if !games.iter().any(|g| g.folder == game.folder) {
                                games.push(game);
                            }
                        }
                        Done::Games(games)
                    });
                }
            }
            Done::Games(games) => {
                self.searching = false;
                if self.game.is_none() {
                    self.game = games.first().cloned();
                }
                for game in games {
                    if !self.games.iter().any(|g| g.folder == game.folder) {
                        self.games.push(game);
                    }
                }
            }
            Done::Game(result) => {
                self.busy = None;
                match result {
                    Ok(game) => {
                        self.game_error = None;
                        self.games.retain(|g| g.folder != game.folder);
                        self.games.insert(0, game.clone());
                        self.game = Some(game);
                    }
                    Err(why) => self.game_error = Some(why),
                }
            }
            Done::Install(copy, settings) => {
                self.busy = None;
                self.focus = id::NEXT;
                self.log = self.root.is_dir().then(|| {
                    let mut places = vec![(self.source.clone(), "files")];
                    if let Some(game) = &self.game {
                        places.push((game.folder.clone(), "game"));
                    }
                    if let Some(cache) = &self.cache {
                        places.push((cache.clone(), "cache"));
                    }
                    Log::new(&self.root, places)
                });
                self.install = match (copy, settings) {
                    (Ok(done), Some(Ok(preset))) => {
                        self.preset = preset;
                        self.existing = true;
                        self.root_set = true;
                        self.note(&format!(
                            "Installed: {} copied, {} already right, {} old removed",
                            done.copied, done.already_right, done.removed
                        ));
                        Install::Ready(done)
                    }
                    (Ok(_), Some(Err(e))) => {
                        self.note(&format!("Settings failed: {e:#}"));
                        Install::Failed(format!(
                            "The files are in place, but the settings could not be saved. {}",
                            say(&e)
                        ))
                    }
                    (Err(e), _) => {
                        if state::is_install(&self.root) {
                            self.note(&format!("Install failed: {e:#}"));
                        }
                        Install::Failed(say(&e))
                    }
                    (Ok(_), None) => Install::Failed("Setup stopped early.".into()),
                };
            }
            Done::Look(result) => {
                self.busy = None;
                match result {
                    Ok(picked) => {
                        self.part_notes[picked.part as usize] = None;
                        self.picked = Some(picked);
                        self.focus = id::NO;
                    }
                    Err(e) => {
                        if let Some(part) = self.looking() {
                            self.part_notes[part as usize] = Some((false, format!("{e:#}")));
                        }
                    }
                }
            }
            Done::Added(part, result) => {
                self.busy = None;
                self.focus = id::NEXT;
                self.part_notes[part as usize] = match result {
                    Ok(notes) => {
                        self.note(&format!("{} added. {}", part.name(), notes.join(" ")));
                        (!notes.is_empty()).then(|| (true, notes.join(" ")))
                    }
                    Err(e) => {
                        self.note(&format!("{} failed: {e:#}", part.name()));
                        Some((false, say(&e)))
                    }
                };
            }
            Done::Heap(result) => {
                self.busy = None;
                self.focus = id::NEXT;
                self.note(&format!("NVIDIA shader cache size: {result:?}"));
                self.heap = Some(result.map_err(|e| say(&e)));
            }
            Done::Preview(preview, damaged) => {
                self.busy = None;
                self.preview = Some(preview.map_err(|e| say(&e)));
                self.damaged = damaged;
            }
            Done::Removed(result) => {
                self.busy = None;
                self.focus = id::BACK;
                self.removed = Some(result.map_err(|e| say(&e)));
            }
        }
    }

    /// The part whose file is being looked at; its note says so.
    fn looking(&self) -> Option<Part> {
        Part::ALL
            .into_iter()
            .find(|p| matches!(&self.part_notes[*p as usize], Some((_, t)) if t == LOOKING))
    }

    fn bytes(&self) -> u64 {
        self.list.as_ref().map_or(0, Manifest::bytes)
    }

    /// Fills in the folders that the user has not chosen.
    fn suggest(&mut self) {
        let local = config::local_app_data();
        if !self.root_set
            && let Some(root) =
                drives::suggest_install(&self.drives, self.bytes(), local.as_deref())
        {
            self.root = root;
        }
        self.look_at_root();
        self.default_cache = config::default_cache(&self.root, local.as_deref());
        self.cache = match config::moved_cache(&self.root) {
            Some(moved) => Some(moved).filter(|m| *m != self.default_cache),
            None if self.existing => None,
            None => {
                drives::suggest_cache(&self.drives, &self.default_cache, &self.root, self.bytes())
            }
        };
        self.lmb = config::lmb_cache(&self.root, &self.source, local.as_deref());
        self.judge();
    }

    /// Reads what an existing install in the folder already knows.
    fn look_at_root(&mut self) {
        self.existing = state::is_install(&self.root);
        self.older_ok = false;
        self.newer = self
            .list
            .as_ref()
            .ok()
            .and_then(|l| install::newer_installed(&self.root, &l.version));
        if self.existing
            && self.game.is_none()
            && let Some(dir) = config::game_dir(&self.root)
            && let Ok(game) = game::check(&dir)
        {
            self.games.insert(0, game.clone());
            self.game = Some(game);
        }
    }

    fn judge(&mut self) {
        let game = self.game.as_ref().map(|g| g.folder.clone());
        self.root_error = install::check_folder(&self.root, game.as_deref())
            .err()
            .map(|e| say(&e));
        self.root_advice = drives::install_advice(&self.drives, &self.root, self.bytes());
        if self.existing {
            // Most of the files are there already; the copy itself checks again.
            self.root_advice.stop = None;
        }
        let cache = self.cache.clone().unwrap_or(self.default_cache.clone());
        self.cache_error = self
            .cache
            .as_ref()
            .and_then(|c| config::check_cache_folder(c).err())
            .map(|e| say(&e));
        self.cache_advice = drives::cache_advice(
            &self.drives,
            &cache,
            &self.root,
            if self.existing { 0 } else { self.bytes() },
            cache.is_dir(),
        );
    }

    /// Whether the main button of this page can be used now.
    pub fn can_go_on(&self) -> bool {
        if self.closing {
            return false;
        }
        match self.page {
            Page::Pc => {
                self.busy.is_none()
                    && !self.checks.is_empty()
                    && pc::can_go_on(&self.checks)
                    && self.list.is_ok()
            }
            Page::Game => self.game.is_some() && self.busy.is_none(),
            Page::Drives => {
                self.root_error.is_none()
                    && self.cache_error.is_none()
                    && self.root_advice.stop.is_none()
                    && self.cache_advice.stop.is_none()
                    && (self.newer.is_none() || self.older_ok)
                    && (self.lmb.is_none() || self.lmb_copy.is_some())
            }
            Page::Install => matches!(self.install, Install::Ready(_)),
            Page::Extras | Page::Heap => self.busy.is_none(),
            Page::Shaders => !matches!(self.shaders, Shaders::Running(_)),
            Page::Finish => true,
            Page::Remove => false,
        }
    }

    fn can_go_back(&self) -> bool {
        match self.page {
            Page::Pc | Page::Finish | Page::Remove => false,
            Page::Install => !matches!(self.install, Install::Running),
            _ => !self.working() || self.page == Page::Game,
        }
    }

    fn goto(&mut self, page: Page) {
        self.page = page;
        self.focus = id::NEXT;
        self.hover = 0;
        match page {
            Page::Drives => {
                self.look_at_root();
                self.judge();
            }
            Page::Heap if self.heap.is_none() => {
                let root = self.root.clone();
                self.start("Reading the NVIDIA profile", move || {
                    Done::Heap(heap::read(&root))
                });
            }
            _ => {}
        }
    }

    fn next(&mut self) -> Action {
        if !self.can_go_on() {
            return Action::None;
        }
        match self.page {
            Page::Pc => self.goto(Page::Game),
            Page::Game => self.goto(Page::Drives),
            Page::Drives => {
                self.goto(Page::Install);
                self.begin_install();
            }
            Page::Install => self.goto(Page::Extras),
            Page::Extras if heap::offered(&self.hw) => self.goto(Page::Heap),
            Page::Extras | Page::Heap => self.goto(Page::Shaders),
            Page::Shaders => self.goto(Page::Finish),
            Page::Finish => return self.finish(),
            Page::Remove => {}
        }
        Action::None
    }

    fn back(&mut self) -> Action {
        if self.page == Page::Remove {
            return self.close();
        }
        if self.can_go_back() {
            self.goto(match self.page {
                Page::Pc | Page::Game => Page::Pc,
                Page::Drives => Page::Game,
                Page::Install | Page::Extras => Page::Drives,
                Page::Heap => Page::Extras,
                Page::Shaders if heap::offered(&self.hw) => Page::Heap,
                Page::Shaders => Page::Extras,
                Page::Finish | Page::Remove => return Action::None,
            });
        }
        Action::None
    }

    fn begin_install(&mut self) {
        let Some(game) = self.game.clone() else {
            return;
        };
        self.install = Install::Running;
        self.focus = id::CANCEL;
        self.progress = Arc::default();
        self.cancel = Arc::default();
        let (source, root, setup) = (self.source.clone(), self.root.clone(), self.setup.clone());
        let (progress, cancel) = (self.progress.clone(), self.cancel.clone());
        let (cache, hw) = (self.cache.clone(), self.hw.clone());
        let lmb = self.lmb.clone().zip(self.lmb_copy);
        self.start("Installing", move || {
            let copy = install::run(&Request {
                source: &source,
                root: &root,
                setup: Some(&setup),
                free: &jbg_setup::free_space,
                progress: &progress,
                cancel: &cancel,
            });
            let settings = copy.is_ok().then(|| -> Result<Option<String>> {
                let preset = config::apply(&root, &hw, &game.hint, cache.as_deref())?;
                if let Some((from, copy)) = lmb {
                    config::settle_lmb_cache(
                        &root,
                        copy.then_some(from.as_path()),
                        config::local_app_data().as_deref(),
                        &progress,
                        &cancel,
                    )?;
                }
                if !cfg!(test)
                    && let Some(state) = state::read(&root)?
                {
                    let bytes = state.files.iter().map(|f| f.size).sum();
                    // Uninstalling also works from the folder, so go on without it.
                    let _ = system::register(&root, &state.version, bytes);
                }
                Ok(preset)
            });
            Done::Install(copy, settings)
        });
    }

    fn finish(&mut self) -> Action {
        self.finish_error = None;
        if self.shortcut && !cfg!(test) {
            let made = system::desktop().and_then(|d| system::create_shortcut(&self.root, &d));
            match made {
                Ok(true) => {
                    let _ = state::update(&self.root, |s| s.shortcut = Some(system::LINK.into()));
                }
                Ok(false) if cfg!(windows) => {
                    self.shortcut = false;
                    self.finish_error = Some(
                        "The desktop has another shortcut named JBG Launcher. It was left as it is."
                            .into(),
                    );
                    return Action::None;
                }
                Ok(false) => {}
                Err(e) => {
                    self.shortcut = false;
                    self.finish_error = Some(format!("No shortcut was made: {e:#}"));
                    return Action::None;
                }
            }
        }
        self.note("Setup finished");
        if self.open && !cfg!(test) {
            let started = Command::new(self.root.join("larp-launcher.exe"))
                .current_dir(&self.root)
                .spawn();
            if let Err(e) = started {
                self.open = false;
                self.finish_error = Some(format!("The launcher did not open: {e}"));
                return Action::None;
            }
        }
        Action::Quit
    }

    /// Work that must end before the program may.
    fn must_wait(&self) -> bool {
        let writes = match self.page {
            Page::Install | Page::Extras | Page::Heap => true,
            // Before that it only looks at the files.
            Page::Remove => self.preview.is_some(),
            _ => false,
        };
        matches!(self.shaders, Shaders::Running(_)) || (writes && self.busy.is_some())
    }

    /// The user wants to leave. Running work is stopped cleanly first.
    pub fn close(&mut self) -> Action {
        if !self.must_wait() {
            return Action::Quit;
        }
        self.closing = true;
        self.stop();
        Action::None
    }

    fn stop(&mut self) {
        self.cancel.store(true, Relaxed);
        if let Shaders::Running(run) = &mut self.shaders {
            run.cancel();
        }
    }

    /// The user picked a folder in the Windows dialog.
    pub fn folder(&mut self, place: Place, dir: PathBuf) {
        match place {
            Place::Game => {
                self.game_error = None;
                self.start("Checking the game", move || Done::Game(game::check(&dir)));
            }
            Place::Install => {
                let old = self.root.clone();
                self.root = install::folder_in(&dir);
                self.root_set = true;
                if self.root != old {
                    let local = config::local_app_data();
                    self.default_cache = config::default_cache(&self.root, local.as_deref());
                    self.lmb = config::lmb_cache(&self.root, &self.source, local.as_deref());
                    if let Some(moved) = config::moved_cache(&self.root) {
                        self.cache = Some(moved);
                    }
                }
                self.look_at_root();
                self.judge();
            }
            Place::Cache => {
                self.cache = Some(drives::cache_folder(&dir));
                self.judge();
            }
        }
    }

    pub fn files(&mut self, part: Part, paths: Vec<PathBuf>) {
        self.part_notes[part as usize] = Some((true, LOOKING.into()));
        self.start("Checking the file", move || {
            Done::Look(extras::inspect(part, &paths))
        });
    }

    /// A press of the element `what`.
    pub fn press(&mut self, what: u32) -> Action {
        if self.closing {
            return Action::None;
        }
        if self.picked.is_some() && !matches!(what, id::YES | id::NO) {
            return Action::None;
        }
        match what {
            id::BACK => return self.back(),
            id::NEXT => return self.next(),
            id::CHECK_AGAIN if self.busy.is_none() => {
                self.list = Manifest::read(&self.source).map_err(|e| say(&e));
                self.check_pc();
            }
            id::BROWSE if self.busy.is_none() => return Action::PickFolder(Place::Game),
            id::CHANGE_ROOT => return Action::PickFolder(Place::Install),
            id::CHANGE_CACHE => return Action::PickFolder(Place::Cache),
            id::DEFAULT_CACHE => {
                self.cache = None;
                self.judge();
            }
            id::LMB_COPY => self.lmb_copy = Some(true),
            id::LMB_NEW => self.lmb_copy = Some(false),
            id::OLDER => self.older_ok = !self.older_ok,
            id::CANCEL => self.stop(),
            id::RETRY if matches!(self.install, Install::Failed(_)) => self.begin_install(),
            id::YES if self.busy.is_none() => {
                if let Some(picked) = self.picked.take() {
                    let root = self.root.clone();
                    self.start("Copying", move || {
                        Done::Added(picked.part, extras::add(&root, &picked))
                    });
                }
            }
            id::NO => {
                self.picked = None;
                self.focus = id::NEXT;
            }
            id::HEAP if self.busy.is_none() => {
                let (root, hw) = (self.root.clone(), self.hw.clone());
                self.start("Waiting for Windows", move || {
                    Done::Heap(heap::change(&root, &hw))
                });
            }
            id::PREPARE if !matches!(self.shaders, Shaders::Running(_)) => {
                self.shaders = match Run::start(&self.root) {
                    Ok(run) => Shaders::Running(Box::new(run)),
                    Err(e) => Shaders::Ended(End::Failed(say(&e))),
                };
                self.focus = id::CANCEL;
            }
            id::SHORTCUT => self.shortcut = !self.shortcut,
            id::OPEN => self.open = !self.open,
            id::KEEP_SAVES => self.removal.keep_saves = !self.removal.keep_saves,
            id::CHANGED => self.removal.changed_files = !self.removal.changed_files,
            id::CACHE => self.removal.shader_cache = !self.removal.shader_cache,
            id::REMOVE if self.busy.is_none() => {
                let (root, options) = (self.root.clone(), self.removal);
                self.start("Removing", move || {
                    Done::Removed(uninstall::run(&root, options))
                });
            }
            n if (id::PART..id::PART + 3).contains(&n) && self.busy.is_none() => {
                return Action::PickFiles(Part::ALL[(n - id::PART) as usize]);
            }
            n if (id::GAME..id::GAME + 4).contains(&n) => {
                if let Some(game) = self.games.get((n - id::GAME) as usize) {
                    self.game = Some(game.clone());
                    self.game_error = None;
                }
            }
            _ => {}
        }
        Action::None
    }

    fn at(&self, x: f32, y: f32) -> u32 {
        self.hits
            .test(x, y, self.hits.stamp(), SLOT_ALL)
            .map_or(0, |h| h.node)
    }

    pub fn input(&mut self, input: Input) -> Action {
        match input {
            Input::Move(x, y) => {
                self.hover = self.at(x, y);
                self.keys = false;
            }
            Input::Leave => {
                self.hover = 0;
                self.pressed = 0;
            }
            Input::Down(x, y) => {
                self.pressed = self.at(x, y);
                self.keys = false;
            }
            Input::Up(x, y) => {
                let was = std::mem::take(&mut self.pressed);
                if was != 0 && was == self.at(x, y) {
                    self.focus = was;
                    return self.press(was);
                }
            }
            Input::Tab { back } => {
                self.keys = true;
                let ids: Vec<u32> = self.hits.iter().map(|h| h.node).collect();
                if !ids.is_empty() {
                    let step = if back { ids.len() - 1 } else { 1 };
                    let i = ids.iter().position(|n| *n == self.focus);
                    self.focus = ids[match i {
                        Some(i) => (i + step) % ids.len(),
                        None if back => ids.len() - 1,
                        None => 0,
                    }];
                }
            }
            Input::Enter => {
                self.keys = true;
                if self.hits.iter().any(|h| h.node == self.focus) {
                    return self.press(self.focus);
                }
            }
            Input::Escape if self.picked.is_some() => return self.press(id::NO),
            Input::Escape => return self.back_or_stay(),
        }
        Action::None
    }

    /// Escape goes back but never closes the program.
    fn back_or_stay(&mut self) -> Action {
        if self.page != Page::Remove {
            return self.back();
        }
        Action::None
    }

    /// The picture on the screen is the last one painted.
    pub fn shown(&mut self) {
        self.hits.copy_display(self.packet.hits());
    }
    #[cfg(windows)]
    pub fn packet(&self) -> &FramePacket {
        &self.packet
    }
    pub fn text(&self) -> &TextSystem {
        self.text
            .as_ref()
            .expect("text is only taken while painting")
    }
    #[cfg(windows)]
    pub fn backdrop(&self) -> &Image {
        &self.backdrop
    }
    pub fn software(&self) -> Image {
        larp_ui::raster::render(
            &self.packet,
            &self.backdrop,
            self.text().atlas().pixels(),
            larp_ui::text::ATLAS_SIZE,
            Default::default(),
        )
    }
    pub fn paint(&mut self, spec: OutputSpec) -> Result<()> {
        paint::paint(self, spec)
    }
}

const LOOKING: &str = "Checking the file…";
