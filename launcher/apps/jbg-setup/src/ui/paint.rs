//! Draws the pages with the launcher's fonts, colours and backdrop.
//! Everything is laid out for a window of 1024 x 680 and scaled from there.

use super::*;
use anyhow::ensure;
use jbg_setup::{pc::Level, signature::Signature};
use larp_ui::{
    hits::Part as Hit,
    mask::MaskKind,
    primitives::{Rect, SLOT_MIDDLE},
    text::Weight,
    theme::{Rgba, TypeToken},
    views::Painter,
};

// The launcher's black/pride JBG colours, from its gui/looks.rs (BLACK_PRIDE).
const WHITE: Rgba = Rgba::hex(0xffffff);
const SUB: Rgba = Rgba::hex(0xb6b6c0);
const CYAN: Rgba = Rgba::hex(0x8fd0ff);
const GREEN: Rgba = Rgba::hex(0x6ee7b7);
const PINK: Rgba = Rgba::hex(0xff8fb6);
const AMBER: Rgba = Rgba::hex(0xffc857);
const BASE: Rgba = Rgba::hex(0x000000);
const FOOT: Rgba = Rgba::hex(0x070708);
const PANEL: Rgba = Rgba::hex(0x0d0d0f);
const RAISED: Rgba = Rgba::hex(0x19191c);
const HOVER: Rgba = Rgba::hex(0x29292e);
const LINE: Rgba = Rgba::hex(0x3d3d45);
const DARK: Rgba = Rgba::hex(0x050505);
const ACCENT: Rgba = Rgba::hex(0x3fd6b8);
const GRAD: [Rgba; 3] = [
    Rgba::hex(0x35ccb0),
    Rgba::hex(0x86bfe8),
    Rgba::hex(0x9a8cf5),
];
const SKEW: f32 = 0.24;

pub(super) const WIDE: f32 = 1024.;
pub(super) const HIGH: f32 = 680.;
const LEFT: f32 = 40.;
const W: f32 = WIDE - 2. * LEFT;
const TOP: f32 = 206.;
const FOOT_H: f32 = 76.;

#[derive(Clone, Copy, PartialEq)]
enum Look {
    Main,
    Plain,
    Off,
}

fn ty(size: f32) -> TypeToken {
    TypeToken {
        size,
        line: size * 1.4,
        semibold: true,
    }
}

fn count(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}

/// Cuts at the end.
fn fit(p: &mut Painter, s: &str, w: f32, size: f32) -> String {
    let mut t: String = s.chars().take(200).collect();
    if p.measure(&t, ty(size), false) > w {
        while !t.is_empty() && p.measure(&t, ty(size), false) > w - size {
            t.pop();
        }
        t.push('…');
    }
    t
}

/// Cuts in the middle, so drive and last folder stay readable.
fn fit_path(p: &mut Painter, path: &Path, w: f32, size: f32) -> String {
    // The launcher joins some folders with a slash.
    let all: Vec<char> = path
        .to_string_lossy()
        .chars()
        .map(|c| {
            if c == '/' {
                std::path::MAIN_SEPARATOR
            } else {
                c
            }
        })
        .collect();
    let whole: String = all.iter().collect();
    if p.measure(&whole, ty(size), false) <= w {
        return whole;
    }
    let mut keep = all.len().min(200);
    loop {
        keep -= 1;
        let head = keep / 3;
        let tail = keep - head;
        let t: String = all[..head]
            .iter()
            .chain(&['…'])
            .chain(&all[all.len() - tail..])
            .collect();
        if keep < 8 || p.measure(&t, ty(size), false) <= w {
            return t;
        }
    }
}

fn panel(p: &mut Painter, r: Rect) {
    p.rect(r, PANEL.with_alpha(240), 12.);
    p.border(r, LINE.alpha(0.7), 1., 12., None);
}

fn dot(p: &mut Painter, x: f32, y: f32, level: Level) {
    let c = match level {
        Level::Good => GREEN,
        Level::Note => AMBER,
        Level::Stop => PINK,
    };
    p.rect(Rect::new(x, y, 26., 26.), c.alpha(0.18), 13.);
    if level == Level::Good {
        p.check(x + 7., y + 7., 12., c);
    } else {
        p.rect(Rect::new(x + 11.5, y + 6., 3., 9.), c, 1.);
        p.rect(Rect::new(x + 11.5, y + 17., 3., 3.), c, 1.);
    }
}

fn color(level: Level) -> Rgba {
    match level {
        Level::Good => SUB,
        Level::Note => AMBER,
        Level::Stop => PINK,
    }
}

pub(super) fn paint(app: &mut App, spec: OutputSpec) -> Result<()> {
    let (w, h) = (spec.width as f32, spec.height as f32);
    let s = (w / WIDE).min(h / HIGH);
    ensure!(s > 0., "The window has no size");
    app.background(spec.width, spec.height);
    app.revision += 1;
    app.animate = false;
    let mut packet = std::mem::take(&mut app.packet);
    let mut text = app.text.take().expect("one paint at a time");
    text.set_scale(s);
    if text.overflowed() {
        text.start_generation();
    }
    packet.reset(spec, app.revision);
    let mut p = Painter::new(&mut packet, &mut text);
    p.s = s;
    p.begin_slot(SLOT_MIDDLE);
    app.draw(&mut p, w / s, h / s);
    let error = p.error();
    packet.finish();
    packet.require_atlas(text.atlas());
    app.packet = packet;
    app.text = Some(text);
    ensure!(error.is_none(), "Paint failed: {error:?}");
    app.packet
        .validate(spec)
        .map_err(|e| anyhow::anyhow!("Packet {e:?}"))?;
    Ok(())
}

impl App {
    fn background(&mut self, w: u32, h: u32) {
        if (self.backdrop.width, self.backdrop.height) == (w, h) {
            return;
        }
        // Drawn once; resizing the window only stretches it.
        let sky = self.skyline.get_or_insert_with(|| {
            larp_ui::backdrop::black_night(1280, 850, &larp_ui::backdrop::PRIDE)
        });
        self.backdrop = larp_ui::backdrop::cover_fit(sky, w, h, [0.5, 0.5]);
        self.backdrop_revision += 1;
    }

    fn draw(&mut self, p: &mut Painter, w: f32, h: f32) {
        let x = (w - WIDE) * 0.5;
        p.rect(Rect::new(0., 0., w, h), BASE.with_alpha(196), 0.);
        self.header(p, x, w);
        let (title, sub) = self.title();
        p.text_face(&title, x + LEFT, 150., Weight::Headline, 29., WHITE);
        p.wrap(&sub, x + LEFT, 180., W, ty(16.5), SUB);
        p.push_clip(Rect::new(0., 188., w, h - FOOT_H - 188.));
        let y = TOP + ((h - HIGH) * 0.25).max(0.);
        match self.page {
            Page::Pc => self.pc_page(p, x + LEFT, y),
            Page::Game => self.game_page(p, x + LEFT, y),
            Page::Drives => self.drives_page(p, x + LEFT, y),
            Page::Install => self.install_page(p, x + LEFT, y),
            Page::Extras if self.picked.is_some() => self.consent(p, x + LEFT, y),
            Page::Extras => self.extras_page(p, x + LEFT, y),
            Page::Heap => self.heap_page(p, x + LEFT, y),
            Page::Shaders => self.shaders_page(p, x + LEFT, y),
            Page::Finish => self.finish_page(p, x + LEFT, y),
            Page::Remove => self.remove_page(p, x + LEFT, y),
        }
        p.pop_clip();
        self.footer(p, x, w, h);
    }

    fn header(&mut self, p: &mut Painter, x: f32, w: f32) {
        p.rect(Rect::new(0., 0., w, 64.), BASE.with_alpha(244), 0.);
        p.rect(Rect::new(0., 63., w, 1.), LINE.alpha(0.7), 0.);
        let badge = Rect::new(x + LEFT, 14., 66., 36.);
        let flag = larp_ui::backdrop::PRIDE.map(Rgba::hex);
        p.mask_bands(badge, MaskKind::Slant, badge.h * SKEW, 7., &flag);
        let bw = p.measure_face("JBG", Weight::Display, 18.);
        let bx = badge.x + (badge.w - bw) * 0.5;
        // A light edge keeps the letters readable on every stripe.
        for (dx, dy) in [(-1., 0.), (1., 0.), (0., -1.), (0., 1.)] {
            p.text_face("JBG", bx + dx, 38.5 + dy, Weight::Display, 18., WHITE);
        }
        p.text_face("JBG", bx, 38.5, Weight::Display, 18., DARK);
        p.text_face(
            "LAUNCHER SETUP",
            badge.right() + 10.,
            40.,
            Weight::Display,
            23.,
            WHITE,
        );
        if let Ok(list) = &self.list {
            let version = format!("Version {}", list.version.trim_start_matches('v'));
            p.text_right(&version, x + LEFT + W, 38., ty(15.), SUB, false);
        }
        if self.page == Page::Remove {
            return;
        }
        let mut steps = vec![
            (Page::Pc, "Your PC"),
            (Page::Game, "Game"),
            (Page::Drives, "Drives"),
            (Page::Install, "Install"),
            (Page::Extras, "Extras"),
            (Page::Heap, "NVIDIA"),
            (Page::Shaders, "Shaders"),
            (Page::Finish, "Finish"),
        ];
        if !heap::offered(&self.hw) {
            steps.retain(|(page, _)| *page != Page::Heap);
        }
        let step = (W + 8.) / steps.len() as f32;
        for (i, (page, name)) in steps.into_iter().enumerate() {
            let r = Rect::new(x + LEFT + i as f32 * step, 76., step - 8., 5.);
            match page.cmp(&self.page) {
                std::cmp::Ordering::Less => p.rect(r, ACCENT, 2.5),
                std::cmp::Ordering::Equal => p.gradient(r, GRAD, 90., 2.5),
                std::cmp::Ordering::Greater => p.rect(r, LINE, 2.5),
            }
            let c = if page == self.page { WHITE } else { SUB };
            p.text(name, r.x, 101., ty(14.5), c, false);
        }
    }

    fn title(&self) -> (String, String) {
        let (title, sub) = match self.page {
            Page::Pc if self.existing => (
                "Update or repair",
                "The launcher is installed already. Setup only replaces files that differ and keeps your settings.",
            ),
            Page::Pc => (
                "Welcome",
                "This installs the JBG Launcher for your copy of the game. First, a look at your PC.",
            ),
            Page::Game => (
                "Where is your game?",
                "You need your own legal copy. Setup reads the folder and changes nothing in it.",
            ),
            Page::Drives => (
                "Choose the drives",
                "An SSD is best for both. The shader cache makes the game run without stutter.",
            ),
            Page::Install => match self.install {
                Install::Ready(_) => ("Installed", "Every file was checked after it was copied."),
                Install::Failed(_) => ("This did not work", "Your settings and saves are safe."),
                _ => (
                    "Installing",
                    "Every file is copied and checked before anything is replaced.",
                ),
            },
            Page::Extras if self.picked.is_some() => (
                "Install this file?",
                "Setup did not make this file and cannot vouch for it.",
            ),
            Page::Extras => (
                "Optional extras",
                "None of these are needed. You bring the files, and can also add them later in the launcher.",
            ),
            Page::Heap => (
                "NVIDIA shader cache size",
                "A larger limit stops the driver from throwing finished shaders away.",
            ),
            Page::Shaders => (
                "Prepare shaders",
                "This makes the first start much smoother. It takes about 5 to 25 minutes.",
            ),
            Page::Finish => ("All done", "The launcher is ready."),
            Page::Remove if matches!(self.removed, Some(Ok(_))) => {
                ("Uninstalled", "The launcher was removed.")
            }
            Page::Remove => (
                "Uninstall the launcher",
                "Setup only removes files that it installed. Your game is not touched.",
            ),
        };
        (title.into(), sub.into())
    }

    fn mark(&mut self, p: &mut Painter, id: u32, r: Rect) {
        if self.keys && self.focus == id {
            p.border(r.inset(-3., -3.), CYAN, 2., 12., None);
        }
    }

    fn button(&mut self, p: &mut Painter, id: u32, r: Rect, s: &str, look: Look) {
        let hot = self.hover == id && look != Look::Off;
        match look {
            Look::Main => {
                let stops = if hot {
                    GRAD.map(|c| c.mix_srgb(WHITE, 0.18))
                } else {
                    GRAD
                };
                p.gradient(r, stops, 90., 9.);
            }
            Look::Plain => {
                p.rect(r, if hot { HOVER } else { RAISED }, 9.);
                p.border(r, LINE, 1., 9., None);
            }
            Look::Off => p.rect(r, RAISED.with_alpha(150), 9.),
        }
        let c = match look {
            Look::Main => DARK,
            Look::Plain => WHITE,
            Look::Off => SUB.alpha(0.6),
        };
        let t = fit(p, s, r.w - 16., 16.);
        p.text_center(&t, r.x + r.w * 0.5, r.y + r.h * 0.5 + 5.8, ty(16.), c);
        if look != Look::Off {
            p.hit(id, Hit::Button, r);
            self.mark(p, id, r);
        }
    }

    /// A choice with a tick box. Returns the height it took.
    fn tick(&mut self, p: &mut Painter, id: u32, r: Rect, on: bool, title: &str, detail: &str) {
        if self.hover == id {
            p.rect(r, HOVER.with_alpha(120), 9.);
        }
        let b = Rect::new(r.x + 14., r.y + 12., 24., 24.);
        if on {
            p.gradient(b, GRAD, 90., 6.);
            p.check(b.x + 6., b.y + 6., 12., DARK);
        } else {
            p.rect(b, RAISED, 6.);
            p.border(b, SUB, 1.5, 6., None);
        }
        p.text(title, r.x + 52., r.y + 30., ty(17.), WHITE, false);
        if !detail.is_empty() {
            p.wrap(detail, r.x + 52., r.y + 53., r.w - 66., ty(15.5), SUB);
        }
        p.hit(id, Hit::Toggle, r);
        self.mark(p, id, r);
    }

    fn bar(&mut self, p: &mut Painter, r: Rect, fraction: Option<f32>) {
        p.rect(r, LINE, 6.);
        let (at, w) = match fraction {
            Some(f) => (0., (r.w * f.clamp(0., 1.)).max(12.)),
            None => {
                self.animate = true;
                let t = (self.began.elapsed().as_secs_f32() * 0.6).fract();
                ((r.w * 0.75) * t, r.w * 0.25)
            }
        };
        p.rect(Rect::new(r.x + at, r.y, w, r.h), ACCENT, 6.);
    }

    /// One line of state inside a panel: symbol, title and text.
    fn line(p: &mut Painter, x: f32, y: f32, w: f32, level: Level, title: &str, s: &str) {
        dot(p, x, y, level);
        let t = fit(p, title, w - 42., 17.);
        p.text(&t, x + 42., y + 12., ty(17.), WHITE, false);
        p.wrap(s, x + 42., y + 34., w - 42., ty(15.5), color(level));
    }

    fn message(&self, p: &mut Painter, x: f32, y: f32, level: Level, s: &str) -> f32 {
        let h = 24. + p.wrapped_height(s, W - 78., ty(16.));
        let r = Rect::new(x, y, W, h.max(50.));
        panel(p, r);
        dot(p, x + 16., y + 12., level);
        p.wrap(s, x + 58., y + 30., W - 78., ty(16.), WHITE);
        r.bottom() + 12.
    }

    fn wait(&mut self, p: &mut Painter, x: f32, y: f32, s: &str) {
        let r = Rect::new(x, y, W, 84.);
        panel(p, r);
        p.text(&format!("{s}…"), x + 20., y + 34., ty(17.), WHITE, false);
        self.bar(p, Rect::new(x + 20., y + 52., W - 40., 12.), None);
    }

    fn pc_page(&mut self, p: &mut Painter, x: f32, y: f32) {
        if self.checks.is_empty() {
            return self.wait(p, x, y, self.busy.unwrap_or("Looking at this PC"));
        }
        let mut lines = self.checks.clone();
        match &self.list {
            Ok(list) => lines.push(pc::Check {
                title: "Setup files".into(),
                detail: format!("{}, {}.", count(list.files.len(), "file"), gb(list.bytes())),
                level: Level::Good,
            }),
            Err(why) => lines.insert(
                0,
                pc::Check {
                    title: "Setup files".into(),
                    detail: why.clone(),
                    level: Level::Stop,
                },
            ),
        }
        let step = 64.;
        panel(p, Rect::new(x, y, W, lines.len() as f32 * step + 12.));
        for (i, c) in lines.iter().enumerate() {
            let top = y + 16. + i as f32 * step;
            Self::line(p, x + 20., top, W - 40., c.level, &c.title, &c.detail);
        }
        let r = Rect::new(x + W - 150., y + 24. + lines.len() as f32 * step, 150., 38.);
        let look = if self.busy.is_some() {
            Look::Off
        } else {
            Look::Plain
        };
        self.button(p, id::CHECK_AGAIN, r, "Check again", look);
    }

    fn game_page(&mut self, p: &mut Painter, x: f32, mut y: f32) {
        let r = Rect::new(x, y, W, 92.);
        panel(p, r);
        match self.game.clone() {
            Some(game) => {
                dot(p, x + 20., y + 20., Level::Good);
                p.text("Game found", x + 62., y + 38., ty(17.), WHITE, false);
                let t = fit_path(p, &game.folder, W - 250., 16.);
                p.text(&t, x + 62., y + 64., ty(16.), SUB, false);
            }
            None => {
                let t = if self.searching {
                    "Searching your game libraries…"
                } else {
                    "No game folder chosen yet"
                };
                p.text(t, x + 20., y + 38., ty(17.), WHITE, false);
                p.text(
                    "Choose the folder that holds the game's EXE file.",
                    x + 20.,
                    y + 64.,
                    ty(16.),
                    SUB,
                    false,
                );
            }
        }
        let busy = self.busy.is_some();
        let look = match (&self.game, busy) {
            (_, true) => Look::Off,
            (None, _) => Look::Main,
            _ => Look::Plain,
        };
        self.button(
            p,
            id::BROWSE,
            Rect::new(x + W - 170., y + 24., 150., 44.),
            if busy { "Checking…" } else { "Choose folder" },
            look,
        );
        y = r.bottom() + 12.;
        if let Some(why) = self.game_error.clone() {
            y = self.message(p, x, y, Level::Stop, &why);
        }
        for text in self
            .game
            .iter()
            .flat_map(|g| g.warnings.clone())
            .take(2)
            .collect::<Vec<_>>()
        {
            y = self.message(p, x, y, Level::Note, &text);
        }
        if self.games.len() > 1 && self.game_error.is_none() {
            p.text("Also found", x, y + 20., ty(16.), SUB, false);
            y += 32.;
            for (i, game) in self.games.clone().iter().enumerate().take(4) {
                if self.game.as_ref().is_some_and(|g| g.folder == game.folder) {
                    continue;
                }
                let t = fit_path(p, &game.folder, W - 24., 16.);
                let r = Rect::new(x, y, W, 40.);
                self.button(p, id::GAME + i as u32, r, &t, Look::Plain);
                y += 48.;
            }
        }
    }

    fn place(
        &mut self,
        p: &mut Painter,
        r: Rect,
        title: &str,
        path: &Path,
        needs: &str,
        buttons: &[(u32, &str)],
    ) {
        panel(p, r);
        p.text(title, r.x + 20., r.y + 30., ty(17.), WHITE, false);
        let t = fit_path(p, path, r.w - 40. - 130. * buttons.len() as f32, 16.);
        p.text(&t, r.x + 20., r.y + 55., ty(16.), CYAN, false);
        let drive = match drives::holding(&self.drives, path) {
            Some(d) => format!(
                "{} {} · {} free of {}",
                d.root.display(),
                d.kind.name(),
                gb(d.free),
                gb(d.total)
            ),
            None => "Drive not checked".into(),
        };
        p.text(
            &format!("{drive} · {needs}"),
            r.x + 20.,
            r.y + 79.,
            ty(15.5),
            SUB,
            false,
        );
        for (i, (id, name)) in buttons.iter().enumerate() {
            let b = Rect::new(r.right() - 130. * (i + 1) as f32 - 2., r.y + 14., 118., 38.);
            self.button(p, *id, b, name, Look::Plain);
        }
    }

    fn drives_page(&mut self, p: &mut Painter, x: f32, mut y: f32) {
        let needs = format!("needs {}", gb(self.bytes()));
        let root = self.root.clone();
        let unset = root.as_os_str().is_empty();
        self.place(
            p,
            Rect::new(x, y, W, 94.),
            if self.existing {
                "Launcher (installed here)"
            } else {
                "Launcher"
            },
            if unset {
                Path::new("No folder chosen")
            } else {
                &root
            },
            &needs,
            &[(id::CHANGE_ROOT, "Change")],
        );
        y += 102.;
        let cache = self.cache.clone().unwrap_or(self.default_cache.clone());
        let mut buttons = vec![(id::CHANGE_CACHE, "Change")];
        if self.cache.is_some() {
            buttons.push((id::DEFAULT_CACHE, "Default"));
        }
        self.place(
            p,
            Rect::new(x, y, W, 94.),
            "Shader cache",
            &cache,
            "needs 10 GB free, uses about 6 GB",
            &buttons,
        );
        y += 102.;
        if self.lmb.is_some() {
            let r = Rect::new(x, y, W, 132.);
            panel(p, r);
            p.text(
                "LMB shader cache found. Your LMB files are not changed.",
                x + 20.,
                y + 28.,
                ty(17.),
                WHITE,
                false,
            );
            let half = (W - 24.) * 0.5;
            for (i, (id, on, title, detail)) in [
                (
                    id::LMB_COPY,
                    self.lmb_copy == Some(true),
                    "Duplicate it",
                    "Keeps finished shaders. Uses the same disk space again.",
                ),
                (
                    id::LMB_NEW,
                    self.lmb_copy == Some(false),
                    "Set up a new cache",
                    "Starts empty. Shaders are prepared again.",
                ),
            ]
            .into_iter()
            .enumerate()
            {
                let at = Rect::new(x + 8. + i as f32 * (half + 8.), y + 38., half, 88.);
                self.tick(p, id, at, on, title, detail);
            }
            y += 140.;
        }
        if let Some(newer) = self.newer.clone() {
            let r = Rect::new(x, y, W, 72.);
            panel(p, r);
            self.tick(
                p,
                id::OLDER,
                r,
                self.older_ok,
                "Go back to the older version",
                &format!("Version {newer} is installed. This setup holds an older one."),
            );
            y += 80.;
        }
        let stops = [
            self.root_error.clone().filter(|_| !unset),
            self.cache_error.clone(),
            self.root_advice.stop.clone().filter(|_| !unset),
            self.cache_advice.stop.clone(),
        ];
        let mut notes: Vec<(Level, String)> = stops
            .into_iter()
            .flatten()
            .map(|s| (Level::Stop, s))
            .collect();
        for s in &self.root_advice.warn {
            if !unset {
                notes.push((Level::Note, format!("Launcher: {s}")));
            }
        }
        for s in &self.cache_advice.warn {
            notes.push((Level::Note, format!("Shader cache: {s}")));
        }
        for (level, s) in notes.into_iter().take(3) {
            y = self.message(p, x, y, level, &s) - 4.;
        }
    }

    fn install_page(&mut self, p: &mut Painter, x: f32, y: f32) {
        match &self.install {
            Install::Ready(done) => {
                let files = match (done.copied, done.already_right) {
                    (0, _) => "Every file was right already.".into(),
                    (n, 0) => format!("{} copied and checked.", count(n, "file")),
                    (n, m) => format!("{} copied. {m} already right.", count(n, "file")),
                };
                let settings = match &self.preset {
                    Some(name) => format!(
                        "Your game folder is set. Graphics start with the {name} preset, picked for this PC."
                    ),
                    None => "Your game folder is set. Your other settings were kept.".into(),
                };
                panel(p, Rect::new(x, y, W, 152.));
                Self::line(p, x + 20., y + 20., W - 40., Level::Good, "Files", &files);
                Self::line(
                    p,
                    x + 20.,
                    y + 84.,
                    W - 40.,
                    Level::Good,
                    "Settings",
                    &settings,
                );
            }
            Install::Failed(why) => {
                let why = why.clone();
                let y = self.message(p, x, y, Level::Stop, &why);
                self.button(
                    p,
                    id::RETRY,
                    Rect::new(x, y, 150., 44.),
                    "Try again",
                    Look::Main,
                );
            }
            _ => {
                panel(p, Rect::new(x, y, W, 128.));
                let done = self.progress.fraction();
                let what = if self.cancel.load(Relaxed) {
                    "Stopping…"
                } else {
                    match self.progress.step.load(Relaxed) {
                        0 => "Checking files",
                        1 => "Copying files",
                        3 => "Copying the LMB shader cache",
                        _ => "Putting files in place",
                    }
                };
                p.text(what, x + 20., y + 34., ty(17.), WHITE, false);
                p.text_right(
                    &format!("{:.0}%", done * 100.),
                    x + W - 20.,
                    y + 34.,
                    ty(17.),
                    WHITE,
                    true,
                );
                self.bar(p, Rect::new(x + 20., y + 52., W - 40., 12.), Some(done));
                let file = self
                    .progress
                    .file
                    .lock()
                    .map(|f| f.clone())
                    .unwrap_or_default();
                let t = fit_path(p, Path::new(&file), W - 40., 15.);
                p.text(&t, x + 20., y + 96., ty(15.), SUB, false);
            }
        }
    }

    fn extras_page(&mut self, p: &mut Painter, x: f32, mut y: f32) {
        for (i, part) in Part::ALL.into_iter().enumerate() {
            let r = Rect::new(x, y, W, 118.);
            panel(p, r);
            let refused = part.refused(&self.hw);
            let here = part.installed(&self.root);
            let end = p.text(part.name(), x + 20., y + 31., ty(18.), WHITE, false);
            if here {
                p.text("Installed", x + 34. + end, y + 31., ty(15.), GREEN, false);
            }
            p.wrap(part.about(), x + 20., y + 56., W - 230., ty(15.5), SUB);
            let note = match (&self.part_notes[i], refused) {
                (_, Some(why)) => Some((why.into(), AMBER)),
                (Some((good, s)), _) => Some((s.clone(), if *good { GREEN } else { PINK })),
                _ => None,
            };
            if let Some((s, c)) = note {
                // Long notes are in the log as well.
                let t = fit(p, &s, W - 40., 15.);
                p.text(&t, x + 20., y + 103., ty(15.), c, false);
            }
            let look = if refused.is_some() || self.busy.is_some() {
                Look::Off
            } else {
                Look::Plain
            };
            self.button(
                p,
                id::PART + i as u32,
                Rect::new(r.right() - 170., y + 22., 150., 42.),
                if here { "Replace file" } else { "Choose file" },
                look,
            );
            y += 126.;
        }
    }

    /// Shows what the user picked, and asks before anything is copied.
    fn consent(&mut self, p: &mut Painter, x: f32, mut y: f32) {
        let Some(picked) = self.picked.clone() else {
            return;
        };
        let shown = picked.files.len().min(3);
        let h = 48. + shown as f32 * 50. + if picked.files.len() > shown { 24. } else { 0. };
        panel(p, Rect::new(x, y, W, h));
        p.text(
            &format!("For: {}", picked.part.name()),
            x + 20.,
            y + 30.,
            ty(17.),
            WHITE,
            false,
        );
        for (i, file) in picked.files.iter().take(shown).enumerate() {
            let top = y + 58. + i as f32 * 50.;
            let name = fit(
                p,
                &format!("{} · {}", file.name, gb(file.size)),
                W - 40.,
                16.,
            );
            p.text(&name, x + 20., top, ty(16.), CYAN, false);
            let c = if file.signature.trusted() {
                GREEN
            } else if file.signature == Signature::NotChecked {
                SUB
            } else {
                AMBER
            };
            let t = fit(p, &file.signature.text(), W - 40., 15.5);
            p.text(&t, x + 20., top + 21., ty(15.5), c, false);
        }
        if picked.files.len() > shown {
            p.text(
                &format!("and {} more", picked.files.len() - shown),
                x + 20.,
                y + h - 14.,
                ty(15.5),
                SUB,
                false,
            );
        }
        y += h + 10.;
        for text in picked.warnings.iter().take(3) {
            y = self.message(p, x, y, Level::Note, text) - 4.;
        }
        self.button(
            p,
            id::NO,
            Rect::new(x, y + 4., 200., 44.),
            "Do not install",
            Look::Plain,
        );
        self.button(
            p,
            id::YES,
            Rect::new(x + 212., y + 4., 200., 44.),
            "I trust it, install",
            Look::Plain,
        );
    }

    fn heap_page(&mut self, p: &mut Painter, x: f32, y: f32) {
        if let Some(what) = self.busy {
            self.wait(p, x, y, what);
            if what == "Waiting for Windows" {
                self.message(
                    p,
                    x,
                    y + 96.,
                    Level::Note,
                    "Windows asks once for administrator rights. They are only used for this one driver setting.",
                );
            }
            return;
        }
        let mut offer = true;
        let y = match self.heap.clone() {
            Some(Ok(now)) if now.enough() => {
                offer = false;
                self.message(
                    p,
                    x,
                    y,
                    Level::Good,
                    &format!(
                        "The limit is {} GB. Nothing to do here.",
                        now.mib.unwrap_or(0) / 1024
                    ),
                )
            }
            Some(Ok(now)) => {
                let now = match now.mib {
                    Some(n) => format!("The limit for this game is {n} MB now."),
                    None => "The driver uses its own limit now.".into(),
                };
                self.message(
                    p,
                    x,
                    y,
                    Level::Note,
                    &format!(
                        "{now} The launcher recommends {} MB. Windows will ask once for administrator rights. You can skip this and do it later in the launcher.",
                        heap::WANTED
                    ),
                )
            }
            Some(Err(why)) => self.message(
                p,
                x,
                y,
                Level::Stop,
                &format!("This could not be done: {why}. You can go on without it."),
            ),
            None => y,
        };
        if offer {
            self.button(
                p,
                id::HEAP,
                Rect::new(x, y, 220., 44.),
                &format!("Set it to {} MB", heap::WANTED),
                Look::Plain,
            );
        }
    }

    fn shaders_page(&mut self, p: &mut Painter, x: f32, y: f32) {
        let (level, text) = match &self.shaders {
            Shaders::Running(run) => {
                let now = run.progress();
                let stopping = run.stopping();
                let known = now.total > 0;
                let done = if known {
                    now.done as f32 / now.total as f32
                } else {
                    0.
                };
                let secs = run.began.elapsed().as_secs();
                panel(p, Rect::new(x, y, W, 152.));
                let what = if stopping {
                    "Stopping. Finished shaders are kept…"
                } else if known {
                    "Preparing shaders"
                } else {
                    "Getting ready"
                };
                p.text(what, x + 20., y + 34., ty(17.), WHITE, false);
                if known {
                    let n = format!("{} of {}", now.done, now.total);
                    p.text_right(&n, x + W - 20., y + 34., ty(17.), WHITE, true);
                }
                self.bar(
                    p,
                    Rect::new(x + 20., y + 52., W - 40., 12.),
                    known.then_some(done),
                );
                let mut t = format!("{}:{:02} so far", secs / 60, secs % 60);
                // Says nothing until there is enough to go by.
                if known && done > 0.05 && secs > 20 && !stopping {
                    let left = secs as f32 * (1. - done) / done;
                    t += &format!(", about {:.0} min left", (left / 60.).max(1.));
                }
                p.text(&t, x + 20., y + 94., ty(16.), SUB, false);
                p.text(
                    "The PC is busy during this. You can stop at any time and go on later.",
                    x + 20.,
                    y + 124.,
                    ty(16.),
                    SUB,
                    false,
                );
                return;
            }
            Shaders::Idle => (
                Level::Good,
                "Setup starts the launcher's own shader preparation in the background. If you do it later, the launcher offers it before the first game start.".to_string(),
            ),
            Shaders::Ended(End::Ready) => (Level::Good, "All shaders are ready.".into()),
            Shaders::Ended(End::Nothing) => (
                Level::Note,
                "There is no list of shaders to prepare yet. The game does this itself while you play.".into(),
            ),
            Shaders::Ended(End::Canceled) => (
                Level::Note,
                "Stopped. The finished shaders are kept, and the next run goes on from there.".into(),
            ),
            Shaders::Ended(End::Failed(why)) => (
                Level::Stop,
                format!("The preparation stopped: {why} You can try again, or do it later in the launcher."),
            ),
        };
        let again = match &self.shaders {
            Shaders::Idle => Some("Prepare now"),
            Shaders::Ended(End::Canceled) => Some("Go on"),
            Shaders::Ended(End::Failed(_)) => Some("Try again"),
            _ => None,
        };
        let y = self.message(p, x, y, level, &text);
        if let Some(name) = again {
            self.button(p, id::PREPARE, Rect::new(x, y, 200., 48.), name, Look::Main);
        }
    }

    fn finish_page(&mut self, p: &mut Painter, x: f32, y: f32) {
        panel(p, Rect::new(x, y, W, 116.));
        let (a, b) = (self.shortcut, self.open);
        self.tick(
            p,
            id::SHORTCUT,
            Rect::new(x + 6., y + 6., W - 12., 50.),
            a,
            "Put a shortcut on the desktop",
            "",
        );
        self.tick(
            p,
            id::OPEN,
            Rect::new(x + 6., y + 60., W - 12., 50.),
            b,
            "Open the launcher now",
            "",
        );
        let mut y = y + 128.;
        if let Some(why) = self.finish_error.clone() {
            y = self.message(p, x, y, Level::Note, &why);
        }
        self.message(
            p,
            x,
            y,
            Level::Good,
            "To repair or update, run setup again. To uninstall, use Installed apps in Windows Settings. Your saves are kept.",
        );
    }

    fn remove_page(&mut self, p: &mut Painter, x: f32, y: f32) {
        if let Some(what) = self.busy {
            return self.wait(p, x, y, what);
        }
        match (self.removed.clone(), self.preview.clone()) {
            (Some(Ok(done)), _) => {
                let mut y = self.message(
                    p,
                    x,
                    y,
                    Level::Good,
                    &format!("Removed: {}.", count(done.removed, "file")),
                );
                if done.folder_left {
                    let t = format!(
                        "The folder {} still holds files, such as your saves.",
                        fit_path(p, &self.root, 420., 16.)
                    );
                    y = self.message(p, x, y, Level::Note, &t);
                }
                if !done.kept_changed.is_empty() {
                    let t = format!(
                        "Kept, because changed since the install: {}.",
                        count(done.kept_changed.len(), "file")
                    );
                    y = self.message(p, x, y, Level::Note, &t);
                }
                for note in done.notes.iter().take(2) {
                    y = self.message(p, x, y, Level::Note, note);
                }
            }
            (Some(Err(why)), _) | (None, Some(Err(why))) => {
                let y = self.message(p, x, y, Level::Stop, &why);
                if self.preview.as_ref().is_some_and(Result::is_ok) {
                    self.button(
                        p,
                        id::REMOVE,
                        Rect::new(x, y, 150., 44.),
                        "Try again",
                        Look::Plain,
                    );
                }
            }
            (None, Some(Ok(found))) => {
                let t = fit_path(p, &self.root, 560., 16.);
                let mut y = self.message(
                    p,
                    x,
                    y,
                    Level::Note,
                    &format!(
                        "{}, {}, in {t}",
                        count(found.files, "file"),
                        gb(found.bytes)
                    ),
                );
                let o = self.removal;
                let mut rows = vec![(
                    id::KEEP_SAVES,
                    o.keep_saves,
                    "Keep my saves and settings".to_string(),
                    if o.keep_saves {
                        "The data folder and lmb.toml stay where they are."
                    } else {
                        "Your saves in the data folder will be deleted for good."
                    },
                )];
                if found.changed > 0 {
                    rows.push((
                        id::CHANGED,
                        o.changed_files,
                        format!("Also remove {}", count(found.changed, "changed file")),
                        "They are no longer as setup installed them, for example after an update.",
                    ));
                }
                if let Some((_, size)) = &found.cache {
                    rows.push((
                        id::CACHE,
                        o.shader_cache,
                        format!("Also remove the shader cache ({})", gb(*size)),
                        "The next install would have to prepare all shaders again.",
                    ));
                }
                panel(p, Rect::new(x, y, W, rows.len() as f32 * 72. + 8.));
                for (i, (id, on, title, detail)) in rows.iter().enumerate() {
                    let r = Rect::new(x + 6., y + 4. + i as f32 * 72., W - 12., 70.);
                    self.tick(p, *id, r, *on, title, detail);
                }
                y += rows.len() as f32 * 72. + 20.;
                self.button(
                    p,
                    id::REMOVE,
                    Rect::new(x, y, 170., 46.),
                    "Uninstall",
                    Look::Main,
                );
                if !self.damaged.is_empty() {
                    let t = format!(
                        "Missing or changed: {}. To repair, run setup from the folder you downloaded.",
                        count(self.damaged.len(), "file")
                    );
                    self.message(p, x, y + 58., Level::Note, &t);
                }
            }
            (None, None) => {}
        }
    }

    fn footer(&mut self, p: &mut Painter, x: f32, w: f32, h: f32) {
        let y = h - FOOT_H;
        p.rect(Rect::new(0., y, w, FOOT_H), FOOT, 0.);
        p.rect(Rect::new(0., y, w, 1.), LINE.alpha(0.7), 0.);
        if self.closing {
            p.text(
                "Closing as soon as the running work has stopped safely…",
                x + LEFT,
                y + 44.,
                ty(16.5),
                WHITE,
                false,
            );
            return;
        }
        if self.picked.is_some() {
            return;
        }
        let back = Rect::new(x + LEFT, y + 15., 130., 46.);
        let main = Rect::new(x + LEFT + W - 200., y + 15., 200., 46.);
        if self.page == Page::Remove {
            if self.busy.is_none() {
                self.button(p, id::BACK, back, "Close", Look::Plain);
            }
            return;
        }
        let running = matches!(self.install, Install::Running) && self.page == Page::Install
            || matches!(self.shaders, Shaders::Running(_));
        if running {
            let sent = self.cancel.load(Relaxed) && self.page == Page::Install
                || matches!(&self.shaders, Shaders::Running(r) if r.stopping());
            self.button(
                p,
                id::CANCEL,
                main,
                if sent { "Stopping…" } else { "Cancel" },
                if sent { Look::Off } else { Look::Plain },
            );
            return;
        }
        if !matches!(self.page, Page::Pc | Page::Finish) {
            let look = if self.can_go_back() {
                Look::Plain
            } else {
                Look::Off
            };
            self.button(p, id::BACK, back, "Back", look);
        }
        let skip = matches!(&self.heap, Some(Ok(r)) if !r.enough());
        let name = match self.page {
            Page::Drives if self.existing => "Update or repair",
            Page::Drives => "Install",
            Page::Extras if !Part::ALL.iter().any(|part| part.installed(&self.root)) => {
                "Go on without"
            }
            Page::Heap if skip => "Skip",
            Page::Shaders if !matches!(self.shaders, Shaders::Ended(End::Ready | End::Nothing)) => {
                "Do it later"
            }
            Page::Finish => "Finish",
            _ => "Next",
        };
        let look = if self.can_go_on() {
            // The page's own main button comes first here.
            if self.page == Page::Shaders && name == "Do it later" {
                Look::Plain
            } else {
                Look::Main
            }
        } else {
            Look::Off
        };
        self.button(p, id::NEXT, main, name, look);
    }
}
