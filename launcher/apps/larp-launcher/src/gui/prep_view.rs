//! The choice behind the arrow beside PLAY, and shader preparation.

use super::{
    paint::{
        ACCENT, ACCENT_FILL, AMBER, CYAN, DARK, GRAD, HOVER, LINE, PANEL, PINK, SKEW, SUB, WHITE,
        boxy, display, fit, headline, label, ty,
    },
    *,
};
use larp_launcher::launch::prep::{self, Fault, Progress, Stage};
use std::process::{Child, ChildStdin};

/// How long a canceled preparation may take to tidy up before it is ended.
const STOP_LIMIT: Duration = Duration::from_secs(20);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum PlayMode {
    /// Nothing chosen yet: the game prewarms while it starts, as it always did.
    #[default]
    Standard,
    NoPrep,
    PrepOnly,
    PrepLaunch,
}

impl PlayMode {
    pub const CHOICES: [Self; 3] = [Self::NoPrep, Self::PrepOnly, Self::PrepLaunch];

    pub fn parse(key: &str) -> Self {
        Self::CHOICES
            .into_iter()
            .find(|mode| mode.key() == key)
            .unwrap_or_default()
    }
    pub fn key(self) -> &'static str {
        match self {
            Self::Standard => "",
            Self::NoPrep => "no_prep",
            Self::PrepOnly => "prep_only",
            Self::PrepLaunch => "prep_launch",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Standard => "Standard Start-Up",
            Self::NoPrep => "Launch Without Prep",
            Self::PrepOnly => "Prepare Shaders Only",
            Self::PrepLaunch => "Prepare, Then Launch",
        }
    }
    fn hint(self) -> &'static str {
        match self {
            Self::Standard => "The game prepares shaders while it starts",
            Self::NoPrep => "Fastest start. The first minutes may stutter",
            Self::PrepOnly => "Compile now, play later",
            Self::PrepLaunch => "Compile first, then start the game",
        }
    }
    pub fn action(self) -> Action {
        match self {
            Self::Standard | Self::NoPrep => Action::Play,
            Self::PrepOnly => Action::Prepare { launch: false },
            Self::PrepLaunch => Action::Prepare { launch: true },
        }
    }
}

/// A preparation shown on the launch page.
pub(crate) struct Prep {
    pub launch: bool,
    pub progress: Progress,
    pub began: Instant,
}

/// What the page after a preparation says.
pub(crate) struct PrepResult {
    pub launch: bool,
    pub progress: Progress,
    pub took: Duration,
}

/// The launcher copy that supervises the engine. Closing its input asks it to
/// stop the workers and tidy up, which also happens when this launcher ends.
pub(crate) struct PrepProcess {
    child: Child,
    input: Option<ChildStdin>,
    asked: Option<Instant>,
}

impl PrepProcess {
    pub fn new(mut child: Child) -> Self {
        Self {
            input: child.stdin.take(),
            child,
            asked: None,
        }
    }
}

impl GameProcess for PrepProcess {
    fn try_wait(&mut self) -> Result<Option<i32>> {
        if self.asked.is_some_and(|at| at.elapsed() > STOP_LIMIT) {
            // Its job object ends the workers with it.
            let _ = self.child.kill();
        }
        GameProcess::try_wait(&mut self.child)
    }
    fn kill(&mut self) -> Result<()> {
        self.input = None;
        self.asked.get_or_insert_with(Instant::now);
        Ok(())
    }
}

pub(super) fn clock(time: Duration) -> String {
    let s = time.as_secs();
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

pub(super) fn count(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn stage_text(progress: &Progress) -> (&'static str, String) {
    match progress.stage {
        Stage::Checking => (
            "Checking the shader cache",
            "Looking for shaders that are not ready yet".into(),
        ),
        Stage::Collecting => (
            "Reading the game's shaders",
            "First preparation only. This can take a few minutes".into(),
        ),
        Stage::Translating => (
            "Translating shaders",
            format!(
                "{} to prepare · {} already prepared",
                count(progress.total),
                count(progress.ready)
            ),
        ),
        Stage::Compiling => (
            "Compiling shaders",
            format!("{} of {}", count(progress.done), count(progress.total)),
        ),
        Stage::Stopping | Stage::Canceled => {
            ("Stopping", "Finished shaders stay in the cache".into())
        }
        _ => ("Saving to the shader cache", String::new()),
    }
}

impl AppState {
    pub(crate) fn play_mode(&self) -> PlayMode {
        PlayMode::parse(&self.cfg.launcher.play_mode)
    }
    pub(crate) fn set_play_mode(&mut self, mode: PlayMode) -> Result<()> {
        if mode == self.play_mode() {
            return Ok(());
        }
        self.save_now(&format!("PLAY · {}", mode.label()), |c| {
            c.launcher.play_mode = mode.key().into();
            Ok(())
        })
    }
    pub(super) fn close_play_menu(&mut self) -> bool {
        let open = std::mem::take(&mut self.play_menu);
        if open {
            self.focus = PLAY_MORE;
        }
        open
    }
    pub(super) fn toggle_play_menu(&mut self) {
        if !self.close_play_menu() {
            self.play_menu = true;
            let at = PlayMode::CHOICES
                .iter()
                .position(|mode| *mode == self.play_mode())
                .unwrap_or(0);
            self.focus = PLAY_CHOICE + at as u32;
        }
    }
    /// Starts what `mode` stands for, or asks for the game folder first.
    pub(super) fn start_mode(&mut self, mode: PlayMode) -> Result<Action> {
        ensure!(!self.busy(), "Wait for the current operation");
        if self.game.is_none() && self.writable() {
            self.goto(Page::Setup(1));
            return Ok(Action::None);
        }
        if let Some(reason) = &self.banner {
            bail!("{reason}");
        }
        self.commit_edits(false)?;
        self.flush()?;
        if self.lmb_cache().is_some() {
            self.goto(Page::LmbCache);
            return Ok(Action::None);
        }
        Ok(mode.action())
    }
    pub(crate) fn begin_prep(&mut self, process: Box<dyn GameProcess>, launch: bool) {
        self.begin_launch(process);
        if let Some(l) = &mut self.launch {
            l.prep = Some(Prep {
                launch,
                progress: Progress::default(),
                began: Instant::now(),
            });
        }
    }
    pub(super) fn finish_prep(&mut self, code: i32, prep: Prep, canceled: bool) -> Action {
        self.game_running = false;
        // Ended workers can linger in the process list for a moment.
        self.next_game_probe = Instant::now() + Duration::from_secs(2);
        self.reload_after_game();
        self.refresh_cache_size();
        let Prep {
            launch,
            mut progress,
            began,
        } = prep;
        if code == prep::BUSY {
            progress = prep::busy();
        } else if let Some(last) = prep::read_progress(&self.root) {
            progress = last;
        }
        if canceled || progress.stage == Stage::Canceled {
            self.goto(Page::Home);
            self.toast(
                "Shader preparation canceled · Finished shaders are kept".into(),
                None,
            );
            return Action::None;
        }
        let ready = code == 0 && matches!(progress.stage, Stage::Done | Stage::Nothing);
        if ready && launch {
            self.goto(Page::Home);
            return Action::Play;
        }
        if !ready && progress.stage != Stage::Failed {
            progress.stage = Stage::Failed;
            progress.fault = Some(Fault::Engine);
            progress.message = format!("Shader preparation stopped with code {code}");
        }
        self.prep_result = Some(PrepResult {
            launch,
            progress,
            took: began.elapsed(),
        });
        self.goto(Page::PrepResult);
        Action::None
    }

    pub(super) fn play_label(&self) -> &'static str {
        if self.play_mode() == PlayMode::PrepOnly {
            "PREPARE"
        } else {
            "PLAY"
        }
    }
    /// The slanted arrow that opens the three choices.
    pub(super) fn play_more(&mut self, p: &mut Painter, r: Rect) {
        let hot = self.highlighted(PLAY_MORE) || self.play_menu;
        let stops = if hot {
            self.look().hot()
        } else {
            self.look().sweep.to_vec()
        };
        p.mask(
            r,
            MaskKind::Slant,
            r.h * SKEW,
            8.,
            &stops[stops.len() - 1..],
        );
        let (cx, cy) = (r.x + r.w * 0.5, r.y + r.h * 0.5);
        let tip = if self.play_menu { 3.5 } else { -3.5 };
        p.segment([cx - 7., cy - tip], [cx, cy + tip], 3., DARK);
        p.segment([cx, cy + tip], [cx + 7., cy - tip], 3., DARK);
        p.hit(PLAY_MORE, Part::Button, r);
        if self.mode != InputMode::Pointer {
            self.mark(p, PLAY_MORE, r);
        }
    }
    pub(super) fn play_choices(&mut self, p: &mut Painter, right: f32, bottom: f32) {
        if !self.play_menu {
            return;
        }
        const ROW: f32 = 64.;
        let r = Rect::new(right - 440., bottom - ROW * 3. - 16., 440., ROW * 3. + 16.);
        p.rect(r, PANEL, 12.);
        p.border(
            r,
            ACCENT.alpha(0.75),
            1.5,
            12.,
            Some((DARK.alpha(0.6), 14.)),
        );
        let current = self.play_mode();
        for (i, mode) in PlayMode::CHOICES.into_iter().enumerate() {
            let id = PLAY_CHOICE + i as u32;
            let row = Rect::new(r.x + 8., r.y + 8. + i as f32 * ROW, r.w - 16., ROW);
            let on = mode == current;
            if self.highlighted(id) {
                p.rect(row, HOVER, 8.);
            } else if on {
                p.rect(row, ACCENT_FILL, 8.);
            }
            if on {
                p.gradient(
                    Rect::new(row.x, row.y + 12., 4., row.h - 24.),
                    GRAD,
                    180.,
                    2.,
                );
            }
            headline(p, mode.label(), row.x + 20., row.y + 27., 18., WHITE);
            label(p, mode.hint(), row.x + 20., row.y + 50., 16., SUB);
            p.hit(id, Part::Button, row);
            self.mark(p, id, row.inset(3., 3.));
        }
    }
    /// The same choices on System > Shader Cache.
    pub(super) fn prep_panel(&mut self, p: &mut Painter, x: f32, y: f32) {
        headline(p, "Shader Preparation", x, y, 18., WHITE);
        p.wrap(
            "Compiles the shaders this version lists and those the game recorded on this PC. The first time takes the longest. A new graphics driver or engine means preparing again.",
            x,
            y + 28.,
            1184.,
            ty(15.),
            SUB,
        );
        let current = self.play_mode();
        let modes = PlayMode::CHOICES.into_iter().chain([PlayMode::Standard]);
        for (i, mode) in modes.enumerate() {
            let r = Rect::new(x + i as f32 * 299.5, y + 72., 285.5, 48.);
            self.button(
                p,
                PREP_PAGE + i as u32,
                r,
                if mode == PlayMode::Standard {
                    "Use Standard Start-Up"
                } else {
                    mode.label()
                },
                mode == current,
            );
        }
    }
    pub(super) fn prep_view(&mut self, p: &mut Painter, x: f32, y: f32) {
        let Some(l) = &self.launch else { return };
        let Some(prep) = &l.prep else { return };
        let stopping = l.canceled;
        let mut progress = prep.progress.clone();
        if stopping {
            progress.stage = Stage::Stopping;
        }
        let elapsed = clock(prep.began.elapsed());
        let then = prep.launch;
        self.animate |= !self.reduced();

        let r = Rect::new(x + 290., y + 210., 700., 340.);
        boxy(p, r, PANEL.with_alpha(240));
        headline(p, "Preparing shaders", r.x + 40., r.y + 64., 28., WHITE);
        p.text_right(&elapsed, r.right() - 40., r.y + 62., ty(20.), SUB, true);
        let (stage, detail) = stage_text(&progress);
        label(p, stage, r.x + 40., r.y + 118., 19., CYAN);
        let bar = Rect::new(r.x + 40., r.y + 150., r.w - 80., 12.);
        let fraction = progress.fraction();
        self.progress_bar(p, bar, fraction);
        if let Some(f) = fraction {
            // 100% only once the engine says so.
            p.text_right(
                &format!("{}%", ((f * 100.) as u32).min(99)),
                bar.right(),
                r.y + 196.,
                ty(16.),
                SUB,
                true,
            );
        }
        let detail = fit(p, &detail, r.w - 160., 16.);
        label(p, &detail, r.x + 40., r.y + 196., 16., SUB);
        p.wrap(
            if stopping {
                "The game does not start."
            } else if then {
                "The game starts when this is done. You can keep using your PC."
            } else {
                "The game does not start. You can keep using your PC."
            },
            r.x + 40.,
            r.y + 240.,
            r.w - 80.,
            ty(14.),
            SUB,
        );
        if !stopping {
            self.button(
                p,
                CANCEL,
                Rect::new(r.right() - 200., r.bottom() - 70., 160., 48.),
                "Cancel",
                false,
            );
        }
    }
    pub(super) fn prep_result_view(&mut self, p: &mut Painter, x: f32, y: f32) {
        let Some(result) = &self.prep_result else {
            return;
        };
        let progress = &result.progress;
        let failed = progress.stage == Stage::Failed;
        let launch = result.launch;
        let (title, text) = match progress.stage {
            Stage::Failed => (
                match progress.fault {
                    Some(Fault::GameRunning) => "The game is running",
                    Some(Fault::PrepRunning) => "Preparation is already running",
                    Some(Fault::LowDisk) => "Not enough free space",
                    Some(Fault::Unsupported) => "Not available with this engine",
                    _ => "Shader preparation failed",
                },
                progress.message.clone(),
            ),
            Stage::Nothing => (
                "Nothing to prepare yet",
                "The game records its shaders while you play. Play once, and the next preparation can compile them before launch.".into(),
            ),
            _ if progress.done == 0 => (
                "Shaders are ready",
                format!(
                    "All {} recorded shaders were already prepared.",
                    count(progress.ready)
                ),
            ),
            _ => (
                "Shaders are ready",
                format!(
                    "{} shaders prepared in {}. {} were ready before.{}",
                    count(progress.done),
                    clock(result.took),
                    count(progress.ready),
                    if progress.refused > 0 {
                        format!(" {} are left for the game to compile.", count(progress.refused))
                    } else {
                        String::new()
                    }
                ),
            ),
        };
        let r = Rect::new(x + 290., y + 190., 700., 400.);
        boxy(p, r, PANEL.with_alpha(240));
        if failed {
            p.border(r, PINK.alpha(0.5), 1.5, 12., None);
        }
        display(
            p,
            title,
            r.x + 40.,
            r.y + 66.,
            24.,
            if failed { PINK } else { WHITE },
        );
        let text: String = text.chars().take(320).collect();
        let bottom = p.wrap(&text, r.x + 40., r.y + 108., r.w - 80., ty(17.), WHITE);
        if failed {
            let note = if launch {
                "Launch anyway? The game compiles missing shaders itself and may stutter."
            } else {
                "The shader cache is still usable. The game compiles missing shaders itself."
            };
            p.wrap(note, r.x + 40., bottom + 32., r.w - 80., ty(16.), AMBER);
        }
        p.rect(
            Rect::new(r.x + 40., r.bottom() - 90., r.w - 80., 1.),
            LINE,
            0.,
        );
        let buttons: &[(u32, &str)] = match (failed, launch) {
            (true, true) => &[
                (PREP_LAUNCH, "Launch Anyway"),
                (PREP_RETRY, "Try Again"),
                (PREP_LOG, "Open Log"),
                (PREP_CLOSE, "Don't Launch"),
            ],
            (true, false) => &[
                (PREP_RETRY, "Try Again"),
                (PREP_LOG, "Open Log"),
                (PREP_CLOSE, "Close"),
            ],
            _ => &[(PREP_LAUNCH, "Play Now"), (PREP_CLOSE, "Close")],
        };
        // Longer labels get wider buttons.
        let share = |text: &str| text.len() as f32 + 6.;
        let shares: f32 = buttons.iter().map(|(_, text)| share(text)).sum();
        let room = r.w - 80. - 12. * (buttons.len() as f32 - 1.);
        let mut left = r.x + 40.;
        for (i, (id, text)) in buttons.iter().enumerate() {
            let w = room * share(text) / shares;
            let b = Rect::new(left, r.bottom() - 70., w, 48.);
            self.button(p, *id, b, text, i == 0);
            left += w + 12.;
        }
    }
}
