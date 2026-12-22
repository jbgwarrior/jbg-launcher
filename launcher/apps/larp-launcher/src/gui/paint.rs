use super::*;
use image::{
    DynamicImage,
    imageops::{self, FilterType},
};
use larp_launcher::preflight::{HealthCheck, HealthSeverity};

pub(super) const WHITE: Rgba = Rgba::hex(0xf5fbff);
pub(super) const SUB: Rgba = Rgba::hex(0xa9b8d0);
pub(super) const CYAN: Rgba = Rgba::hex(0x8fd0ff);
pub(super) const GREEN: Rgba = Rgba::hex(0x6ee7b7);
pub(super) const PINK: Rgba = Rgba::hex(0xff8fb6);
pub(super) const AMBER: Rgba = Rgba::hex(0xffc573);
pub(super) const BASE: Rgba = Rgba::hex(0x090c18);
pub(super) const FOOT: Rgba = Rgba::hex(0x0e1324);
pub(super) const PANEL: Rgba = Rgba::hex(0x11182c);
pub(super) const RAISED: Rgba = Rgba::hex(0x1a2440);
pub(super) const HOVER: Rgba = Rgba::hex(0x263458);
pub(super) const LINE: Rgba = Rgba::hex(0x34456e);
pub(super) const DARK: Rgba = Rgba::hex(0x07101c);
pub(super) const ALERT: Rgba = Rgba::hex(0x4a2038);
/// Selection, changed settings and progress. Cyan is kept for status and focus.
pub(super) const ACCENT: Rgba = Rgba::hex(0x3fd6b8);
pub(super) const ACCENT_FILL: Rgba = Rgba::hex(0x143f49);
pub(super) const GRAD: [Rgba; 3] = [
    Rgba::hex(0x35ccb0),
    Rgba::hex(0x86bfe8),
    Rgba::hex(0x9a8cf5),
];
/// Lean of every slanted shape, as a fraction of its height.
pub(super) const SKEW: f32 = 0.24;
const TOP_H: f32 = 70.;
const SUB_BOTTOM: f32 = 112.;
const FOOT_H: f32 = 76.;
const LIST_TOP: f32 = SUB_BOTTOM;
pub(super) const LIST_X: f32 = 48.;
pub(super) const LIST_W: f32 = 764.;
const ROW_H: f32 = 54.;
const ROW_STRIDE: f32 = 57.;
const HEAD_H: f32 = 44.;
const GROUP_H: f32 = 54.;
const GUARD_H: f32 = 103.;
const OPTION_H: f32 = 38.;
pub(super) const SIDE_X: f32 = 844.;
pub(super) const SIDE_W: f32 = 388.;
type Tab = (u32, &'static str, Rect, bool);
const SETTINGS_TABS: &[(u32, &str, f32)] = &[
    (NAV + 1, TABS[1], 76.),
    (NAV + 2, TABS[2], 116.),
    (NAV + 3, TABS[3], 72.),
    (NAV + 4, TABS[4], 122.),
    (NAV + 5, TABS[5], 112.),
    (NAV + 6, TABS[6], 98.),
];
const SYSTEM_TABS: &[(u32, &str, f32)] = &[
    (SYS_TOOLS, "Tools", 48.),
    (SHADERS, "Shader Cache", 112.),
    (SAVES, "Saves", 50.),
    (HISTORY, "Snapshots", 88.),
    (LOOK_TAB, "Look", 44.),
];

/// Text below the 16.5 minimum of `ty`, for captions only.
fn cap(size: f32) -> TypeToken {
    TypeToken {
        size,
        line: size * 1.43,
        semibold: true,
    }
}
pub(super) fn display(p: &mut Painter, s: &str, x: f32, y: f32, size: f32, c: Rgba) {
    p.text_face(s, x, y, Weight::Display, size, c);
}
/// Dark text with a light edge, so it reads on every stripe of the flag.
pub(super) fn on_flag(p: &mut Painter, s: &str, x: f32, y: f32, size: f32) {
    let e = (size * 0.045).max(1.);
    for (dx, dy) in [
        (-e, 0.),
        (e, 0.),
        (0., -e),
        (0., e),
        (-e, -e),
        (e, -e),
        (-e, e),
        (e, e),
    ] {
        display(p, s, x + dx, y + dy, size, Rgba::hex(0xffffff));
    }
    display(p, s, x, y, size, DARK);
}
pub(super) fn headline(p: &mut Painter, s: &str, x: f32, y: f32, size: f32, c: Rgba) {
    p.text_face(s, x, y, Weight::Headline, size, c);
}
#[derive(Clone, Copy)]
enum Arrow {
    Left,
    Right,
    Up,
    Down,
}
fn fit_color(fit: vram::Fit) -> Rgba {
    match fit {
        vram::Fit::Fits => WHITE,
        vram::Fit::Tight => AMBER,
        vram::Fit::Over => PINK,
    }
}
fn chevron(p: &mut Painter, x: f32, y: f32, arrow: Arrow, c: Rgba) {
    let (a, tip, b) = match arrow {
        Arrow::Left => ([2.5, -5.], [-2.5, 0.], [2.5, 5.]),
        Arrow::Right => ([-2.5, -5.], [2.5, 0.], [-2.5, 5.]),
        Arrow::Up => ([-5., 2.5], [0., -2.5], [5., 2.5]),
        Arrow::Down => ([-5., -2.5], [0., 2.5], [5., -2.5]),
    };
    let at = |o: [f32; 2]| [x + o[0], y + o[1]];
    p.segment(at(a), at(tip), 2., c);
    p.segment(at(tip), at(b), 2., c);
}
fn top_tabs(x: f32, current: Option<usize>) -> [Tab; 4] {
    let settings = current.is_some_and(|i| (1..=6).contains(&i));
    let mut left = x + 316.;
    [
        (NAV, "HOME", 98., current == Some(0)),
        (NAV_SETTINGS, "SETTINGS", 144., settings),
        (NAV + 7, "MODS", 98., current == Some(7)),
        (NAV + 8, "SYSTEM", 124., current == Some(8)),
    ]
    .map(|(id, name, w, on)| {
        let r = Rect::new(left, 14., w, 42.);
        left += w + 4.;
        (id, name, r, on)
    })
}
fn sub_rects(
    x: f32,
    tabs: &'static [(u32, &'static str, f32)],
    page: Page,
) -> impl Iterator<Item = Tab> {
    let mut left = x + 48.;
    tabs.iter().map(move |&(id, name, w)| {
        let r = Rect::new(left, TOP_H, w, SUB_BOTTOM - TOP_H);
        left += w + 28.;
        let on = match id {
            SYS_TOOLS => page == Page::Tools,
            SHADERS => page == Page::Shader,
            SAVES => page == Page::Saves,
            HISTORY => page == Page::Snapshots,
            LOOK_TAB => page == Page::Look,
            _ => page.tab() == Some((id - NAV) as usize),
        };
        (id, name, r, on)
    })
}
/// A pixel that shows the selection colour while tab `i` is current.
#[cfg(test)]
pub(crate) fn tab_probe(i: usize) -> (f32, f32) {
    let id = NAV + i as u32;
    if let Some((_, _, r, _)) = top_tabs(0., None).into_iter().find(|t| t.0 == id) {
        return (r.x + r.w * 0.5, r.y + 5.);
    }
    sub_rects(0., SETTINGS_TABS, Page::Home)
        .find(|t| t.0 == id)
        .map(|(_, _, r, _)| (r.x + r.w * 0.5, r.bottom() - 2.))
        .unwrap()
}
pub(super) fn ty(size: f32) -> TypeToken {
    let size = size.max(16.5);
    TypeToken {
        size,
        line: size * 1.43,
        semibold: true,
    }
}
pub(super) fn label(p: &mut Painter, s: &str, x: f32, y: f32, size: f32, c: Rgba) {
    p.text(s, x, y, ty(size), c, false);
}
pub(super) fn fit(p: &mut Painter, s: &str, w: f32, size: f32) -> String {
    let mut t = s.chars().take(150).collect::<String>();
    if p.measure(&t, ty(size), false) > w {
        while p.measure(&t, ty(size), false) > w - 22. && !t.is_empty() {
            t.pop();
        }
        t.push('…')
    }
    t
}
pub(super) fn boxy(p: &mut Painter, r: Rect, c: Rgba) {
    p.rect(r, c, 12.);
    p.border(r, LINE.alpha(0.7), 1., 12., None);
}
fn health_detail(p: &mut Painter, panel: Rect, row_top: f32, check: &HealthCheck) {
    let w = panel.w - 24.;
    let h = 46. + p.wrapped_height(&check.detail, w - 32., ty(14.));
    let r = Rect::new(panel.x + 12., row_top - h - 4., w, h);
    p.rect(r, HOVER, 12.);
    p.border(r, CYAN.alpha(0.6), 1., 12., None);
    let title = fit(p, &check.title, w - 32., 15.);
    label(p, &title, r.x + 16., r.y + 26., 15., WHITE);
    p.wrap(&check.detail, r.x + 16., r.y + 48., w - 32., ty(14.), WHITE);
}
fn load_artwork(
    root: &Path,
    game: Option<&Path>,
    state_art: &Path,
    stem: &str,
) -> Option<DynamicImage> {
    let dirs = core::art::search_dirs(root, game.and_then(|g| g.parent()), Some(state_art));
    core::art::load_custom_image(&dirs, stem)
}
fn shade(img: &mut image::RgbaImage, base: Rgba, s: f32, x: f32, left: f32, floor: f32) {
    // Clear above the skyline, solid by the time the preset cards start.
    let fade = img.height() as f32 / s - 340.;
    for (u, v, p) in img.enumerate_pixels_mut() {
        let a = ((u as f32 / s - x - left) / 530.).clamp(0., 1.);
        let b = ((v as f32 / s - fade) / 130.).clamp(0., 1.);
        let f = (floor + (1. - floor) * a) * (1. - b * b * (3. - 2. * b));
        for (c, k) in p.0[..3]
            .iter_mut()
            .zip([base.r, base.g, base.b].map(f32::from))
        {
            *c = (k + (*c as f32 - k) * f) as u8
        }
        p.0[3] = 255;
    }
}
fn readable_mib(mib: usize) -> String {
    format!("{:.0} GB", mib as f64 / 1024.)
}
impl AppState {
    fn background(&mut self, w: u32, h: u32, s: f32, x: f32, y: f32) {
        let home = self.page == Page::Home;
        let cheap = self.live_resize;
        let look = self.look();
        if self.bg_look == look.key
            && (self.backdrop.width, self.backdrop.height) == (w, h)
            && (self.resampled || cheap)
        {
            if self.home_bg != home
                && let Some(other) = &mut self.alternate
            {
                std::mem::swap(&mut self.backdrop, other);
                self.home_bg = home;
            }
            return;
        }
        self.bg_look = look.key;
        self.resampled = !cheap;
        let filter = if cheap {
            FilterType::Nearest
        } else {
            FilterType::Triangle
        };
        self.alternate = None;
        self.home_bg = home;
        let root = self.root.clone();
        let game = self.game.clone();
        let art_dir = self.art.clone();
        let (logo, hero) = self.sources.get_or_insert_with(|| {
            (
                load_artwork(&root, game.as_deref(), &art_dir, "logo"),
                load_artwork(&root, game.as_deref(), &art_dir, "launcher_hero"),
            )
        });
        let (logo, hero) = (logo.as_ref(), hero.as_ref());
        self.custom_art = hero.is_some();
        self.logo_art = logo.is_some();
        let mut img = if let Some(hero) = hero {
            let mut out = image::RgbaImage::from_pixel(
                w,
                h,
                image::Rgba([look.base.r, look.base.g, look.base.b, 255]),
            );
            let height = (w as f32 * 9. / 16.).round() as u32;
            let resized = hero.resize_exact(w, height.max(1), filter);
            imageops::overlay(&mut out, &resized, 0, 0);
            out
        } else {
            let dusk = look.sky(w, h);
            image::RgbaImage::from_raw(w, h, dusk.rgba).unwrap()
        };
        let mut plain = img.clone();
        shade(&mut img, look.base, s, x, 70., 0.22);
        if let Some(logo) = logo {
            shade(&mut plain, look.base, s, x, 440., 0.09);
            let mark = logo.resize_exact((356. * s) as u32, (200. * s) as u32, filter);
            imageops::overlay(
                &mut img,
                &mark,
                ((x + 40.) * s) as i64,
                ((y + 104.) * s) as i64,
            );
            if !home {
                std::mem::swap(&mut img, &mut plain)
            }
            self.alternate = Some(Image {
                width: w,
                height: h,
                rgba: plain.into_raw(),
            });
        }
        self.backdrop = Image {
            width: w,
            height: h,
            rgba: img.into_raw(),
        };
        self.bg_revision += 1;
    }
    pub(super) fn reduced(&self) -> bool {
        self.cfg.ui.reduce_motion || self.os_reduce || self.smoke
    }
    pub(super) fn spring(&mut self, id: u32, start: f32, target: f32, token: SpringToken) -> f32 {
        let now = self.now();
        let reduced = self.reduced();
        let sp = self
            .springs
            .entry(id)
            .or_insert_with(|| Spring::at_rest(start as f64, token, now));
        if reduced {
            *sp = Spring::at_rest(target as f64, token, now)
        }
        if sp.target != target as f64 {
            sp.retarget(target as f64, now)
        }
        self.animate |= !sp.is_settled(now);
        sp.sample(now, None) as f32
    }
    pub(super) fn mark(&mut self, p: &mut Painter, id: u32, r: Rect) {
        if !self.highlighted(id) {
            return;
        }
        if self.mode == InputMode::Pointer {
            p.border(r, WHITE.alpha(0.48), 1.5, 12., None);
            return;
        }
        let a = [r.x, r.y, r.w, r.h];
        let [x, y, w, h] = std::array::from_fn(|i| {
            self.spring(
                920 + i as u32,
                a[i],
                a[i],
                SpringToken {
                    k: 5200.,
                    ..SPRING_FOCUS
                },
            )
        });
        p.border(
            Rect::new(x, y, w, h).inset(-3., -3.),
            CYAN,
            2.,
            14.,
            Some((CYAN.alpha(0.22), 6.)),
        );
    }
    pub(super) fn button(&mut self, p: &mut Painter, id: u32, r: Rect, s: &str, active: bool) {
        let primary = matches!(
            id,
            NEXT | MOD_ADD | UPDATE_APPLY | MFG_DOWNLOAD | ACH_IMPORT
        ) && (active || matches!(id, NEXT | MOD_ADD));
        let hot = self.highlighted(id);
        if id == PLAY {
            self.play_button(p, r, s);
            return;
        }
        if primary {
            p.gradient(r, GRAD, 90., 9.);
        } else if active {
            p.rect(r, ACCENT_FILL, 9.);
            p.border(r, ACCENT.alpha(0.75), 1., 9., None);
        } else {
            p.rect(r, if hot { HOVER } else { RAISED }, 9.);
        }
        let mid = r.y + r.h * 0.5;
        if primary {
            let mut size = 15.;
            while size > 11. && p.measure_face(s, Weight::Headline, size) > r.w - 20. {
                size -= 0.5;
            }
            let w = p.measure_face(s, Weight::Headline, size);
            headline(p, s, r.x + (r.w - w) * 0.5, mid + 5.4, size, DARK);
        } else {
            let t = fit(p, s, r.w - 16., 16.);
            p.text_center(&t, r.x + r.w * 0.5, mid + 5.8, ty(16.), WHITE);
        }
        if id != 0 {
            p.hit(id, Part::Button, r);
            self.mark(p, id, r)
        }
    }
    fn play_button(&mut self, p: &mut Painter, r: Rect, s: &str) {
        let stops = if self.highlighted(PLAY) {
            self.look().hot()
        } else {
            GRAD.to_vec()
        };
        p.mask(r, MaskKind::Slant, r.h * SKEW, 8., &stops);
        let mut size = 26.;
        while size > 18. && p.measure_face(s, Weight::Display, size) > r.w - 76. {
            size -= 0.5;
        }
        let w = p.measure_face(s, Weight::Display, size);
        let left = r.x + (r.w - w - 32.) * 0.5;
        p.shape(
            Rect::new(left, r.y + r.h * 0.5 - 10., 17., 20.),
            Shape::TriangleRight,
            DARK,
        );
        display(p, s, left + 32., r.y + r.h * 0.5 + 9.5, size, DARK);
        p.hit(PLAY, Part::Button, r);
        if self.mode != InputMode::Pointer {
            self.mark(p, PLAY, r);
        }
    }
    pub(super) fn toggle(&mut self, p: &mut Painter, id: u32, x: f32, y: f32, on: bool) {
        let t = if on { 24. } else { 0. };
        let dx = self.spring(1000 + id, t, t, SPRING_TOGGLE);
        let track = Rect::new(x, y, 54., 30.);
        if on {
            p.gradient(track, GRAD, 90., 15.);
        } else {
            p.rect(track, LINE, 15.);
        }
        p.rect(
            Rect::new(x + 4. + dx, y + 4., 22., 22.),
            if on { DARK } else { WHITE },
            11.,
        )
    }
    fn cards(&mut self, p: &mut Painter, x: f32, y: f32, enabled: bool) {
        let selected = self.selected();
        let recommended = self.recommended();
        let n = BUILTIN_PRESETS.len() as f32;
        let h = 104.;
        let skew = h * SKEW;
        // Slanted neighbours overlap by their lean, less a small gap.
        let step = (1184. - skew) / n;
        // Blockier suns for lighter presets.
        let cells = [2, 4, 7, 10, 1];
        let mut sun = self.look().bands();
        sun.iter_mut().for_each(|c| *c = c.alpha(0.065));
        for (i, preset) in BUILTIN_PRESETS.iter().enumerate() {
            let name = preset_library::display_name(&preset.name);
            let subtitle = match preset.name.as_str() {
                "ps5_pro" | "high_end_pc" if self.beer_rr_offered() => "Beer RR · 2× FG",
                "ps5_pro" | "high_end_pc" => "Balanced RR · 2× FG",
                "series_x" => "Quality · 2× FG",
                "series_s" => "Balanced · 2× FG",
                _ => "8 GB VRAM · 2× FG",
            };
            let r = Rect::new(x + i as f32 * step, y, step + skew - 10., h);
            let id = PRESET + i as u32;
            let on = selected == Some(i);
            let hot = enabled && self.highlighted(id);
            if on {
                p.mask(r, MaskKind::Slant, skew, 10., &GRAD);
            } else {
                p.mask(
                    r,
                    MaskKind::Slant,
                    skew,
                    10.,
                    &[if hot { HOVER } else { PANEL }],
                );
            }
            let cell = cells.get(i).copied().unwrap_or(1);
            let kind = MaskKind::Sun { cell };
            if on {
                p.mask(r, kind, skew, 10., &[WHITE.alpha(0.16)]);
            } else {
                p.mask_bands(r, kind, skew, 10., &sun);
            }
            let rec = recommended == i;
            if rec && !on {
                p.mask(
                    r,
                    MaskKind::Ring { stroke: 2 },
                    skew,
                    10.,
                    &[AMBER.alpha(0.85)],
                );
            }
            let (ink, soft) = if on { (DARK, DARK) } else { (WHITE, SUB) };
            if rec {
                let c = if on { DARK } else { AMBER };
                p.text("Recommended", r.x + 32., y + 27., cap(14.5), c, false);
            }
            let room = r.w - skew - 26.;
            let mut size = 20.;
            while size > 15. && p.measure_face(name, Weight::Display, size) > room {
                size -= 0.5;
            }
            display(p, name, r.x + 26., y + 60., size, ink);
            let mut token = cap(15.5);
            while token.size > 13. && p.measure(subtitle, token, false) > room {
                token.size -= 0.5;
            }
            p.text(subtitle, r.x + 21., y + 84., token, soft, false);
            if enabled {
                // Hits stay clear of the slanted edges so neighbours never overlap.
                let hit = Rect::new(r.x + skew * 0.5, r.y, r.w - skew, r.h);
                p.hit(id, Part::Button, hit);
                if self.mode != InputMode::Pointer {
                    self.mark(p, id, hit);
                }
            }
        }
    }
    pub fn paint(&mut self, spec: OutputSpec) -> Result<()> {
        let (w, h) = (spec.width, spec.height);
        let s = (w as f32 / 1280.).min(h as f32 / 800.);
        // Header and footer hug the window edges; only the setup and launch
        // screens are centred vertically.
        self.vh = h as f32 / s;
        let (x, y) = ((w as f32 / s - 1280.) / 2., (self.vh - 800.) / 2.);
        self.background(w, h, s, x, 0.);
        self.seq += 1;
        self.animate = false;
        let mut packet = std::mem::take(&mut self.packet);
        let mut text = self.text.take().unwrap();
        text.set_scale(s);
        packet.reset(spec, self.seq);
        let mut p = Painter::new(&mut packet, &mut text);
        p.s = s;
        self.look().dress(&mut p);
        p.begin_slot(SLOT_MIDDLE);
        if self.page != Page::Home {
            p.rect(
                Rect::new(0., 0., w as f32 / s, h as f32 / s),
                BASE.with_alpha(if matches!(self.page, Page::Setup(_)) {
                    155
                } else {
                    255
                }),
                0.,
            );
        }
        let slide = self.spring(900, 19., 0., SPRING_PAGE);
        if let Page::Setup(n) = self.page {
            self.setup(&mut p, x + slide, y, n)
        } else {
            let at = x + slide;
            match self.page {
                Page::Home => self.home(&mut p, at),
                Page::Graphics
                | Page::Display
                | Page::Controls
                | Page::Overlay
                | Page::Experimental
                | Page::PreLaunch => self.list(&mut p, at),
                Page::Mods => self.paint_mods(&mut p, at, -12.),
                Page::Tools => self.tools(&mut p, at),
                Page::Achievements => self.paint_achievements(&mut p, at, -8.),
                Page::Shader => self.shader(&mut p, at, -34.),
                Page::Saves => self.saves(&mut p, at, -42.),
                Page::Snapshots => self.history(&mut p, at, -34.),
                Page::Look => self.looks_page(&mut p, at),
                Page::Launching if self.launch.as_ref().is_some_and(|l| l.prep.is_some()) => {
                    self.prep_view(&mut p, x, y)
                }
                Page::Launching => self.launching_view(&mut p, x, y),
                Page::PrepResult => self.prep_result_view(&mut p, x, y),
                Page::Crash => self.crash_view(&mut p, at, -20.),
                Page::LmbCache => self.lmb_cache_view(&mut p, x, y),
                Page::Setup(_) => {}
            }
            self.header(&mut p, x);
            if !matches!(
                self.page,
                Page::Launching | Page::PrepResult | Page::Crash | Page::LmbCache
            ) {
                self.footer(&mut p, x);
                self.external_strip(&mut p, x);
                self.play_choices(&mut p, x + 1232., self.vh - FOOT_H - 8.);
            }
        }
        if let Some(error) = self.save_error.clone()
            && !self.external
        {
            let top = if matches!(self.page, Page::Setup(_)) {
                y + 24.
            } else {
                self.vh - FOOT_H - 40.
            };
            let error = fit(&mut p, &error, 1186., 17.);
            p.rect(Rect::new(x + 35., top, 1210., 32.), ALERT, 8.);
            p.text_center(&error, x + 640., top + 22., ty(17.), WHITE);
        }
        if self.now() >= self.until {
            self.until = 0.;
        }
        if self.until > 0. || self.task.is_some() {
            let off = self.spring(901, 45., 0., SPRING_TOAST);
            let r = Rect::new(x + 350., self.vh - FOOT_H - 66. + off, 580., 54.);
            p.rect(r, HOVER, 12.);
            p.border(r, ACCENT.alpha(0.55), 1., 12., None);
            let mut bar_frac: Option<Option<f32>> = None;
            let msg = if let Some(t) = &self.task {
                if let Some(up) = &t.update_progress {
                    let snap = up.lock().map(|g| g.clone()).unwrap_or_default();
                    bar_frac = Some(snap.fraction());
                    let s = snap.summary();
                    if s.is_empty() {
                        format!("{}…", t.label)
                    } else {
                        s
                    }
                } else {
                    let n = t.progress.load(Ordering::Relaxed);
                    if n == 0 {
                        format!("{}…", t.label)
                    } else if t.label == COPYING_LMB {
                        format!("{} · {n}%", t.label)
                    } else {
                        format!("{} · {n}", t.label)
                    }
                }
            } else {
                self.message.clone()
            };
            let undo = self.undo.is_some() && self.task.is_none();
            let text_y = if bar_frac.is_some() {
                r.y + 27.
            } else {
                r.y + 33.
            };
            let t = fit(&mut p, &msg, if undo { 435. } else { 540. }, 16.);
            label(&mut p, &t, r.x + 17., text_y, 16., WHITE);
            if let Some(frac) = bar_frac {
                let bar = Rect::new(r.x + 17., r.bottom() - 12., r.w - 34., 5.);
                p.rect(bar, LINE, 3.);
                match frac {
                    Some(f) => {
                        p.rect(
                            Rect::new(bar.x, bar.y, (bar.w * f).max(8.), bar.h),
                            ACCENT,
                            3.,
                        );
                    }
                    None => {
                        let phase = if self.reduced() {
                            0.35
                        } else {
                            self.animate = true;
                            (self.now() * 0.6).fract() as f32
                        };
                        let w = bar.w * 0.25;
                        p.rect(
                            Rect::new(bar.x + (bar.w - w) * phase, bar.y, w, bar.h),
                            ACCENT,
                            3.,
                        );
                    }
                }
            }
            if undo {
                self.button(
                    &mut p,
                    UNDO,
                    Rect::new(r.right() - 108., r.y + 8., 98., 38.),
                    "Undo",
                    true,
                )
            }
        }
        let err = p.error();
        packet.finish();
        packet.require_atlas(text.atlas());
        self.packet = packet;
        self.text = Some(text);
        ensure!(err.is_none(), "Paint failed {err:?}");
        self.packet
            .validate(spec)
            .map_err(|e| anyhow::anyhow!("Packet {e:?}"))?;
        Ok(())
    }
    fn header(&mut self, p: &mut Painter, x: f32) {
        let full = x * 2. + 1280.;
        let sub = self.sub_tabs();
        let h = if sub.is_some() { SUB_BOTTOM } else { TOP_H };
        p.rect(Rect::new(0., 0., full, h), BASE.with_alpha(244), 0.);
        p.rect(Rect::new(0., h - 1., full, 1.), LINE.alpha(0.7), 0.);
        let badge = Rect::new(x + 48., 17., 66., 36.);
        self.badge(p, self.look(), self.brand(), badge, 18.);
        display(p, "LAUNCHER", badge.right() + 10., 43., 23., WHITE);
        if matches!(
            self.page,
            Page::Launching | Page::PrepResult | Page::Crash | Page::LmbCache
        ) {
            return;
        }
        let word = p.measure_face("LAUNCHER", Weight::Display, 23.);
        let logo = Rect::new(badge.x - 9., 11., badge.w + 10. + word + 18., 48.);
        p.hit(LOOK_LOGO, Part::Button, logo);
        if self.mode != InputMode::Pointer {
            self.mark(p, LOOK_LOGO, logo);
        }
        let current = self.page.tab();
        for (id, name, r, on) in top_tabs(x, current) {
            let hot = self.highlighted(id);
            if on {
                p.mask(r, MaskKind::Slant, r.h * SKEW, 7., &GRAD);
            }
            let w = p.measure_face(name, Weight::Display, 18.5);
            let c = if on {
                DARK
            } else if hot {
                WHITE
            } else {
                SUB
            };
            display(p, name, r.x + (r.w - w) * 0.5, r.y + 28., 18.5, c);
            p.hit(id, Part::Button, r);
            if self.mode != InputMode::Pointer {
                self.mark(p, id, r);
            }
        }
        if self.cfg.achievements.enabled && self.page != Page::Achievements {
            self.paint_home_trophy_pill(p, Rect::new(x + 1016., 14., 216., 42.));
        }
        let Some(sub) = sub else {
            return;
        };
        for (id, name, r, on) in sub_rects(x, sub, self.page) {
            let hot = self.highlighted(id);
            let c = if on || hot { WHITE } else { SUB };
            p.text_center(name, r.x + r.w * 0.5, r.y + 27., ty(17.), c);
            if on {
                p.gradient(Rect::new(r.x, r.bottom() - 4., r.w, 4.), GRAD, 90., 2.);
            }
            p.hit(id, Part::Button, r);
            if self.mode != InputMode::Pointer {
                self.mark(p, id, r.inset(-6., 4.));
            }
        }
        if self.page.list() {
            self.search_box(p, Rect::new(x + 932., 72., 300., 34.));
        }
    }
    fn sub_tabs(&self) -> Option<&'static [(u32, &'static str, f32)]> {
        match self.page {
            Page::Home => Some(SETTINGS_TABS),
            page if page.list() => Some(SETTINGS_TABS),
            Page::Tools | Page::Shader | Page::Saves | Page::Snapshots | Page::Look => {
                Some(SYSTEM_TABS)
            }
            _ => None,
        }
    }
    fn search_box(&mut self, p: &mut Painter, bar: Rect) {
        let has_query = !self.settings_search.is_empty();
        p.rect(bar, RAISED, 9.);
        if self.search_focused || has_query {
            p.border(bar, ACCENT, 1.5, 9., None);
        }
        let input = if has_query {
            Rect::new(bar.x, bar.y, bar.w - 38., bar.h)
        } else {
            bar
        };
        let shown = if self.search_focused {
            format!("{}|", self.settings_search)
        } else if has_query {
            self.settings_search.clone()
        } else {
            "Find a setting".into()
        };
        let (cx, cy) = (bar.x + 18., bar.y + 16.);
        p.border(Rect::new(cx - 6., cy - 6., 12., 12.), SUB, 1.8, 6., None);
        p.segment([cx + 4.6, cy + 4.6], [cx + 8.6, cy + 8.6], 1.8, SUB);
        let query = fit(p, &shown, input.w - 48., 16.);
        let c = if has_query || self.search_focused {
            WHITE
        } else {
            SUB
        };
        label(p, &query, input.x + 36., input.y + 23., 16., c);
        if !has_query && !self.search_focused {
            p.text_right("/", bar.right() - 14., bar.y + 23., cap(15.), SUB, false);
        }
        p.hit(SETTINGS_SEARCH, Part::Value, input);
        self.mark(p, SETTINGS_SEARCH, input);
        if has_query {
            let clear = Rect::new(bar.right() - 34., bar.y + 2., 30., 30.);
            if self.highlighted(SETTINGS_SEARCH_CLEAR) {
                p.rect(clear, HOVER, 8.);
            }
            p.text_center("×", clear.x + 15., clear.y + 21., ty(16.5), WHITE);
            p.hit(SETTINGS_SEARCH_CLEAR, Part::Button, clear);
            self.mark(p, SETTINGS_SEARCH_CLEAR, clear);
        }
    }
    fn footer(&mut self, p: &mut Painter, x: f32) {
        let top = self.vh - FOOT_H;
        let full = x * 2. + 1280.;
        p.rect(Rect::new(0., top, full, FOOT_H), FOOT, 0.);
        p.rect(Rect::new(0., top, full, 1.), LINE, 0.);

        let chip = Rect::new(x + 48., top + 13., 190., 50.);
        let hot = self.highlighted(UPDATE_CHECK);
        p.rect(chip, if hot { HOVER } else { RAISED }, 9.);
        let version = updater::format_display_version(&self.version);
        let version = fit(p, &version, chip.w - 28., 16.);
        label(p, &version, chip.x + 14., chip.y + 21., 16., WHITE);
        let (line, c) = if self.update_job.is_some() {
            ("Checking…", SUB)
        } else if self.update.is_some() {
            ("Update available", AMBER)
        } else if !self.public_updates {
            ("Updates are off", SUB)
        } else {
            ("Check for updates", SUB)
        };
        p.text(line, chip.x + 14., chip.y + 41., cap(14.5), c, false);
        p.hit(UPDATE_CHECK, Part::Button, chip);
        self.mark(p, UPDATE_CHECK, chip);

        let (head, detail) = self.play_status();
        let left = chip.right() + 24.;
        headline(p, &head, left, top + 34., 18., WHITE);
        let detail = fit(p, &detail, 660., 15.5);
        p.text(&detail, left, top + 56., cap(15.5), SUB, false);

        self.button(
            p,
            PLAY,
            Rect::new(x + 964., top + 10., 214., 56.),
            self.play_label(),
            false,
        );
        // The slants run parallel with a narrow gap between them.
        self.play_more(p, Rect::new(x + 1180., top + 10., 60., 56.));
    }
    fn play_status(&self) -> (String, String) {
        if self.game_running {
            return (
                "Game is running".into(),
                "Edit settings in F10. Changes reload here when you exit.".into(),
            );
        }
        if self.game.is_none() {
            return (
                "Choose your game".into(),
                "Use Change Game on Home to pick the game folder.".into(),
            );
        }
        let value = |key: &str| self.value_label(rows::index(key));
        let mut parts = vec![self.play_mode().label().to_owned(), self.subtitle()];
        let upscaler = value("upscaler");
        parts.push(if upscaler == "Off" {
            "No upscaling".into()
        } else {
            format!("{upscaler} {}", value("upscaler_mode"))
        });
        let fg = value("fg_multiplier");
        if fg != "Off" {
            parts.push(format!("{fg} FG"));
        }
        parts.push(value("resolution"));
        ("Ready to play".into(), parts.join(" · "))
    }
    /// Notices that need an answer on every page but Home, which has banners.
    fn external_strip(&mut self, p: &mut Painter, x: f32) {
        if !self.external || self.page == Page::Home {
            return;
        }
        let r = Rect::new(x + 40., self.vh - FOOT_H - 52., 1200., 44.);
        p.rect(r, ALERT, 10.);
        p.border(r, PINK.alpha(0.5), 1., 10., None);
        label(
            p,
            "lmb.toml changed outside the launcher",
            r.x + 16.,
            r.y + 28.,
            16.,
            WHITE,
        );
        self.button(
            p,
            EXT_RELOAD,
            Rect::new(r.right() - 268., r.y + 6., 124., 32.),
            "Reload",
            true,
        );
        self.button(
            p,
            EXT_KEEP,
            Rect::new(r.right() - 136., r.y + 6., 128., 32.),
            "Keep Mine",
            false,
        );
    }
    fn banner_strip(&mut self, p: &mut Painter, r: Rect, b: &Banner) {
        p.rect(r, if b.alert { ALERT } else { RAISED }, 10.);
        p.border(
            r,
            if b.alert { PINK.alpha(0.5) } else { LINE },
            1.,
            10.,
            None,
        );
        let is_release_update = b
            .buttons
            .iter()
            .any(|(id, _)| *id == UPDATE_APPLY || *id == UPDATE_LATER);
        if is_release_update && r.h >= 60. {
            let heading = fit(p, &b.text, r.w - 28., 15.);
            label(p, &heading, r.x + 14., r.y + 24., 15., WHITE);
            let mut left = r.x + 14.;
            for (id, text) in &b.buttons {
                let bw = (p.measure(text, ty(15.), false) + 28.).min(260.);
                let primary = *id == UPDATE_APPLY;
                self.button(p, *id, Rect::new(left, r.y + 34., bw, 30.), text, primary);
                left += bw + 8.;
            }
            return;
        }
        let mut right = r.right() - 4.;
        for (id, text) in b.buttons.iter().rev() {
            let bw = (p.measure(text, ty(15.), false) + 28.).min(330.);
            right -= bw;
            self.button(p, *id, Rect::new(right, r.y + 4., bw, 30.), text, false);
            right -= 6.;
        }
        let room = right - r.x - 24.;
        if r.h > 38. {
            p.wrap(&b.text, r.x + 14., r.y + 25., room, ty(14.), WHITE);
            return;
        }
        let t = fit(p, &b.text, room, 15.);
        label(p, &t, r.x + 14., r.y + r.h * 0.5 + 6., 15., WHITE);
    }
    pub(crate) fn subtitle(&self) -> String {
        preset_library::display_name(self.active_preset()).to_owned()
    }
    fn home(&mut self, p: &mut Painter, x: f32) {
        let foot = self.vh - FOOT_H;
        let mut top = if self.logo_art {
            334.
        } else {
            let (plain, word) = self.brand().motto();
            display(p, plain, x + 48., 192., 50., WHITE);
            let w = p.measure_face(word, Weight::Display, 54.);
            let band = Rect::new(x + 40., 206., w + 56., 70.);
            p.mask_bands(
                band,
                MaskKind::Slant,
                band.h * SKEW,
                8.,
                &self.look().bands(),
            );
            on_flag(p, word, x + 66., 260., 54.);
            306.
        };
        if let Some(game) = &self.game {
            let name = game
                .parent()
                .and_then(|d| d.file_name())
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let line = fit(p, &format!("{} · {name}", self.subtitle()), 540., 17.);
            label(p, &line, x + 48., top, 17., SUB);
        }
        top += 18.;
        let mods_text = if self.cfg.mods.clean_launch {
            "Clean Session ON · Mods bypassed".to_string()
        } else if self.mod_inv.mods_active(false) {
            let n = self.mod_inv.active_count();
            if self.mod_inv.vise_active() {
                format!("Mods: VISE + {n} active")
            } else {
                format!("Mods: {n} active")
            }
        } else {
            "Mods · Open Mods Tab".to_string()
        };
        let ult_on = self.home_dlc_owned(HOME_DLC_ULTIMATE);
        let vc_on = self.home_dlc_owned(HOME_DLC_VICE_CITY);
        let tick = |name: &str, on: bool| {
            if on {
                format!("{name} ✓")
            } else {
                name.to_string()
            }
        };
        let game = if self.game.is_some() {
            "Change Game"
        } else {
            "Choose Game"
        };
        let steam = if self.installed {
            "In Steam · Add Again"
        } else {
            "Add to Steam"
        };
        let mut chips = vec![
            (HOME_MODS_PILL, mods_text, self.cfg.mods.clean_launch),
            (GAME, game.to_string(), false),
            (STEAM, steam.to_string(), false),
            (HOME_DLC_ULTIMATE, tick("Ultimate Edition", ult_on), ult_on),
            (HOME_DLC_VICE_CITY, tick("Vice City Pack", vc_on), vc_on),
        ];
        if let Some(clean) = self.cleanup.label(true) {
            let armed = self.cleanup.armed();
            chips.push((if armed { CONFIRM_CLEAN } else { CLEAN }, clean, armed));
        }
        let (mut left, right) = (x + 48., x + 612.);
        for (id, text, active) in chips {
            let w = (p.measure(&text, ty(16.), false) + 34.).min(560.);
            if left + w > right && left > x + 48. {
                left = x + 48.;
                top += 48.;
            }
            self.button(p, id, Rect::new(left, top, w, 40.), &text, active);
            left += w + 8.;
        }

        let mut slot = 0.;
        for b in self.banners() {
            let release = b
                .buttons
                .iter()
                .any(|(id, _)| *id == UPDATE_APPLY || *id == UPDATE_LATER);
            let rows = if release || b.buttons.iter().any(|(id, _)| *id == UPDATE_DISMISS) {
                2.
            } else {
                1.
            };
            if slot + rows > 3. {
                break;
            }
            let height = if release {
                74.
            } else {
                38. + (rows - 1.) * 24.
            };
            self.banner_strip(p, Rect::new(x + 640., 126. + slot * 44., 592., height), &b);
            slot += rows;
        }
        let presets = foot - 122.;
        let head = presets - 18.;
        let health = Rect::new(x + 640., 126. + slot * 44. + 2., 592., self.health_height());
        let health_hover = self.health_panel(p, health);

        headline(p, "Quality Preset", x + 48., head, 19., WHITE);
        if self.beer_rr_offered() {
            let on = beer_rr::is_on(&self.settings);
            let text = tick(beer_rr::PILL, on);
            let w = p.measure(&text, ty(16.), false) + 32.;
            self.button(
                p,
                BEER_RR,
                Rect::new(x + 232., head - 23., w, 34.),
                &text,
                on,
            );
        }
        if let Some(e) = self.vram() {
            let mut right = x + 1232.;
            if self.trimmable(&e) {
                right -= 122.;
                self.button(
                    p,
                    VRAM_TRIM,
                    Rect::new(right, head - 23., 122., 34.),
                    "Trim to Fit",
                    true,
                );
                right -= 14.;
            }
            let text = format!(
                "VRAM: about {:.1} to {:.1} of {:.1} GB",
                e.low_gib, e.high_gib, e.budget_gib
            );
            p.text_right(&text, right, head, ty(16.5), fit_color(e.fit()), false);
        }
        let enabled = self.writable();
        self.cards(p, x + 48., presets, enabled);
        if let Some((top, check)) = health_hover {
            health_detail(p, health, top, &check);
        }
    }
    fn health_height(&self) -> f32 {
        let rows = self
            .health
            .as_ref()
            .map_or(1, |h| h.checks.len().clamp(1, 5));
        72. + rows as f32 * 45.
    }
    fn health_panel(&mut self, p: &mut Painter, r: Rect) -> Option<(f32, HealthCheck)> {
        boxy(p, r, PANEL.with_alpha(228));
        headline(p, "System Health", r.x + 20., r.y + 36., 19., WHITE);
        let Some(report) = &self.health else {
            let t = if self.smoke {
                "Health checks run when the launcher opens"
            } else {
                "Checking your PC…"
            };
            label(p, t, r.x + 20., r.y + 74., 16., SUB);
            return None;
        };
        let mut checks: Vec<_> = report.checks.clone();
        checks.sort_by_key(|c| match c.severity {
            HealthSeverity::Critical => 0,
            HealthSeverity::Warning => 1,
            HealthSeverity::Tip => 2,
            HealthSeverity::Ok => 3,
        });
        let issues = report.issue_count();
        let (pill, color) = match issues {
            0 => ("All good".to_string(), CYAN),
            1 => ("1 issue".to_string(), AMBER),
            n => (format!("{n} issues"), AMBER),
        };
        let pw = p.measure(&pill, ty(14.), false) + 24.;
        let pr = Rect::new(r.right() - pw - 18., r.y + 14., pw, 28.);
        p.rect(pr, color.alpha(0.2), 14.);
        p.text_center(&pill, pr.x + pw * 0.5, pr.y + 20., ty(14.), color);
        let mut hovered = None;
        for (i, c) in checks.iter().take(5).enumerate() {
            let top = r.y + 58. + i as f32 * 45.;
            let dot = match c.severity {
                HealthSeverity::Critical => PINK,
                HealthSeverity::Warning => AMBER,
                HealthSeverity::Tip | HealthSeverity::Ok => CYAN,
            };
            p.rect(Rect::new(r.x + 20., top + 12., 10., 10.), dot, 5.);
            let buttons: &[(u32, &str, f32)] = match (c.id.as_str(), c.severity) {
                (_, HealthSeverity::Ok) => &[],
                ("nvidia.shader_heap", _) => &[(HEAP, "Fix", 132.)],
                ("windows.developer_mode", _) => &[(DEVELOPER, "Open Settings", 132.)],
                ("windows.power_plan", _) => &[(POWER_SETTINGS, "Open Settings", 132.)],
                ("system.pagefile", HealthSeverity::Warning) => &[
                    (PAGEFILE, "Fix Pagefile (Admin)", 184.),
                    (PAGEFILE_SETTINGS, "Manual", 80.),
                ],
                _ => &[],
            };
            let room = 530. - buttons.iter().map(|(_, _, w)| w + 8.).sum::<f32>();
            let t = fit(p, &c.title, room, 15.);
            label(p, &t, r.x + 40., top + 21., 15., WHITE);
            let d = fit(p, &c.detail, room, 13.);
            p.text(&d, r.x + 40., top + 39., ty(13.), SUB, false);
            let row = HEALTH_ROW + i as u32;
            p.hit(row, Part::Label, Rect::new(r.x + 12., top, room + 36., 44.));
            if self.highlighted(row) {
                hovered = Some((top, c.clone()));
            }
            let mut right = r.right() - 18.;
            for &(id, text, w) in buttons.iter().rev() {
                self.button(p, id, Rect::new(right - w, top + 4., w, 34.), text, false);
                right -= w + 8.;
            }
        }
        hovered
    }
    fn consent(&mut self, p: &mut Painter, r: Rect) {
        boxy(p, r, PANEL);
        label(p, "Close Steam for me", r.x + 14., r.y + 29., 16., WHITE);
        let on = self.close_steam;
        self.toggle(p, CONSENT, r.right() - 72., r.y + 8., on);
        p.hit(CONSENT, Part::Toggle, r);
        self.mark(p, CONSENT, r);
    }
    fn hardware(&self) -> [(&'static str, String); 3] {
        let hw = &self.hw;
        [
            (
                "GRAPHICS",
                hw.gpu.clone().unwrap_or("System adapter".into()),
            ),
            (
                "VIDEO MEMORY",
                hw.dedicated_mib
                    .map(|n| format!("{:.1} GB", n as f64 / 1024.))
                    .unwrap_or("Unknown".into()),
            ),
            (
                "DISPLAY",
                hw.resolution
                    .clone()
                    .zip(hw.refresh)
                    .map(|(r, h)| format!("{r}  ·  {h} Hz"))
                    .unwrap_or("No active display".into()),
            ),
        ]
    }
    fn setup(&mut self, p: &mut Painter, x: f32, y: f32, n: u8) {
        let left = x + 96.;
        display(p, &self.motto(), left, y + 116., 22., ACCENT);
        for i in 0..3 {
            p.rect(
                Rect::new(left + i as f32 * 83., y + 145., 73., 5.),
                if i < n { ACCENT } else { LINE },
                3.,
            );
        }
        let back = if n == 1 && !self.cfg.meta.setup_done {
            "Quit"
        } else {
            "‹ Back"
        };
        self.button(p, BACK, Rect::new(left, y + 690., 150., 56.), back, false);
        match n {
            1 => {
                headline(p, "Choose Your Game", left, y + 210., 36., WHITE);
                for (i, (k, v)) in self.hardware().iter().enumerate() {
                    let hx = left + i as f32 * 362.;
                    label(p, k, hx, y + 252., 12., SUB);
                    let t = fit(p, v, 340., 16.);
                    label(p, &t, hx, y + 276., 16., WHITE);
                }
                let current = self
                    .game
                    .as_ref()
                    .and_then(|g| g.parent())
                    .map(Path::to_path_buf);
                let titles = self.titles.clone();
                for (i, dir) in titles.iter().take(3).enumerate() {
                    let r = Rect::new(left, y + 300. + i as f32 * 78., 1088., 66.);
                    let on = current.as_deref() == Some(dir.as_path());
                    p.rect(r, if on { ACCENT_FILL } else { PANEL }, 14.);
                    p.border(
                        r,
                        if on { ACCENT } else { LINE },
                        if on { 2. } else { 1. },
                        14.,
                        None,
                    );
                    let name = dir
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    label(p, &name, r.x + 20., r.y + 28., 19., WHITE);
                    let path = fit(p, &dir.display().to_string(), 1040., 13.);
                    p.text(&path, r.x + 20., r.y + 52., ty(13.), SUB, false);
                    let id = TITLE + i as u32;
                    p.hit(id, Part::Button, r);
                    self.mark(p, id, r);
                }
                let below = y + 300. + titles.len().min(3) as f32 * 78.;
                if titles.is_empty() {
                    label(
                        p,
                        "No game found automatically. Browse to the folder that holds the game.",
                        left,
                        below + 24.,
                        16.,
                        SUB,
                    );
                }
                let by = if titles.is_empty() {
                    below + 44.
                } else {
                    below
                };
                self.button(
                    p,
                    BROWSE,
                    Rect::new(left, by, 240., 50.),
                    "Browse Folder…",
                    false,
                );
                if let Some(dir) = current.filter(|c| !titles.contains(c)) {
                    let t = fit(p, &format!("Selected · {}", dir.display()), 820., 15.);
                    label(p, &t, left + 260., by + 32., 15., CYAN);
                }
                self.button(
                    p,
                    NEXT,
                    Rect::new(left + 904., y + 690., 184., 56.),
                    "NEXT",
                    false,
                );
            }
            2 => {
                headline(p, "Pick a Quality Preset", left, y + 210., 36., WHITE);
                let gb = self
                    .hw
                    .dedicated_mib
                    .map_or("your".to_string(), readable_mib);
                label(
                    p,
                    &format!(
                        "Recommended for your {gb} GPU: {}",
                        preset_library::display_name(&BUILTIN_PRESETS[self.recommended()].name)
                    ),
                    left,
                    y + 256.,
                    18.,
                    AMBER,
                );
                label(
                    p,
                    "You can change this any time on Home.",
                    left,
                    y + 290.,
                    16.,
                    SUB,
                );
                self.cards(p, x + 48., y + 330., true);
                self.button(
                    p,
                    NEXT,
                    Rect::new(left + 904., y + 690., 184., 56.),
                    "NEXT",
                    false,
                );
            }
            _ => {
                headline(p, "Ready to Play", left, y + 210., 36., WHITE);
                let sub = fit(p, &self.subtitle(), 1000., 18.);
                label(p, &sub, left, y + 256., 18., SUB);
                if !self.steam.is_empty() && !self.installed {
                    let r = Rect::new(left, y + 300., 560., 46.);
                    boxy(p, r, PANEL);
                    label(p, "Add to Steam", r.x + 16., r.y + 29., 17., WHITE);
                    let on = self.first_steam;
                    self.toggle(p, STEAM, r.right() - 72., r.y + 8., on);
                    p.hit(STEAM, Part::Toggle, r);
                    self.mark(p, STEAM, r);
                    if self.first_steam {
                        self.consent(p, Rect::new(left, y + 358., 560., 46.));
                    }
                }
                self.button(
                    p,
                    DONE,
                    Rect::new(left + 628., y + 690., 252., 56.),
                    "Customize Settings",
                    true,
                );
                self.button(
                    p,
                    PLAY,
                    Rect::new(left + 896., y + 690., 192., 56.),
                    "PLAY",
                    false,
                );
            }
        }
    }
    fn item_height(item: Item) -> f32 {
        match item {
            Item::Head(_) => HEAD_H,
            Item::Group(_) => GROUP_H,
            Item::Row(_) => ROW_STRIDE,
            Item::MfgUnlocker => 54.,
            Item::Guard(_) => GUARD_H,
            Item::Preset(_) | Item::Choice(..) => OPTION_H,
        }
    }
    fn list(&mut self, p: &mut Painter, x: f32) {
        let bottom = self.vh - FOOT_H;
        let has_query = !self.settings_search.is_empty();
        let items = self.items();
        let total: f32 = items.iter().map(|i| Self::item_height(*i)).sum::<f32>() + 14.;
        let view = bottom - LIST_TOP;
        self.scroll_max = (total - view).max(0.);
        if std::mem::take(&mut self.reveal) {
            let mut top = 0.;
            for item in &items {
                let hh = Self::item_height(*item);
                let id = match item {
                    Item::Row(i) => ROW + *i as u32,
                    Item::Head(Section::Raw) => RAW_TOGGLE,
                    Item::Preset(i) => TEMPLATE + *i as u32,
                    Item::Choice(_, j) => CHOICE + *j as u32,
                    Item::Guard(i) => GUARD + *i as u32 * 4,
                    Item::MfgUnlocker if matches!(self.focus, MFG_REMOVE | MFG_DOWNLOAD) => {
                        self.focus
                    }
                    Item::MfgUnlocker => MFG_INSTALL,
                    Item::Head(_) | Item::Group(_) => 0,
                };
                if id == self.focus {
                    // Keep the group heading in view above its first row.
                    let lead = if top <= GROUP_H { top } else { 0. };
                    if top - lead < self.scroll {
                        self.scroll = top - lead;
                    } else if top + hh + 14. > self.scroll + view {
                        self.scroll = top + hh + 14. - view;
                    }
                    break;
                }
                top += hh;
            }
        }
        self.scroll = self.scroll.clamp(0., self.scroll_max);
        let target = self.scroll;
        let sc = self.spring(902, target, target, SPRING_GENTLE);
        let clip = Rect::new(x + LIST_X - 8., LIST_TOP, LIST_W + 16., view);
        p.push_clip(clip);
        let mut top = LIST_TOP - sc;
        if items.is_empty() && has_query {
            let msg = fit(
                p,
                &format!("No settings match \"{}\"", self.settings_search.trim()),
                LIST_W - 24.,
                18.,
            );
            headline(p, &msg, x + LIST_X + 16., LIST_TOP + 44., 18., WHITE);
            label(
                p,
                "Press Esc or click × to clear search.",
                x + LIST_X + 16.,
                LIST_TOP + 74.,
                16.,
                SUB,
            );
        }
        for item in items {
            let hh = Self::item_height(item);
            if top + hh >= LIST_TOP && top <= bottom {
                match item {
                    Item::Head(section) => self.section_head(p, x, top, section),
                    Item::Group(name) => {
                        headline(p, name, x + LIST_X + 16., top + 36., 18., WHITE);
                    }
                    Item::Row(i) => self.row(p, x, top, i),
                    Item::Preset(i) => {
                        let name = preset_library::display_name(&self.presets[i].name).to_owned();
                        self.list_option(
                            p,
                            x,
                            top,
                            TEMPLATE + i as u32,
                            &name,
                            self.selected() == Some(i),
                        );
                    }
                    Item::Choice(i, j) => {
                        let (value, label) = &self.choices(i)[j];
                        self.list_option(
                            p,
                            x,
                            top,
                            CHOICE + j as u32,
                            label,
                            ROWS[i].value(&self.settings) == *value,
                        );
                    }
                    Item::Guard(i) => self.setting_guard(p, x, top, i),
                    Item::MfgUnlocker => self.mfg_controls(p, x + LIST_X, top),
                }
            }
            top += hh;
        }
        p.pop_clip();
        if self.scroll_max - sc > 1. {
            let fade = Rect::new(clip.x, bottom - 34., clip.w, 34.);
            p.gradient(fade, [BASE.alpha(0.), BASE.alpha(0.55), BASE], 180., 0.);
        }
        if self.scroll_max > 0. {
            let track = view - 16.;
            let bar = track * view / (view + self.scroll_max);
            let at = (track - bar) * (sc / self.scroll_max).clamp(0., 1.);
            p.rect(
                Rect::new(x + LIST_X + LIST_W + 10., LIST_TOP + 8. + at, 4., bar),
                LINE,
                2.,
            );
        }
        self.side(p, x);
    }
    fn section_head(&mut self, p: &mut Painter, x: f32, top: f32, section: Section) {
        if section == Section::Raw {
            self.button(
                p,
                RAW_TOGGLE,
                Rect::new(x + LIST_X, top + 4., LIST_W, HEAD_H - 8.),
                section.title(),
                self.raw_tweaks,
            );
        } else if !self.settings_search.trim().is_empty() {
            headline(p, section.title(), x + LIST_X + 16., top + 32., 18., ACCENT);
        }
    }
    fn list_option(
        &mut self,
        p: &mut Painter,
        x: f32,
        top: f32,
        id: u32,
        name: &str,
        selected: bool,
    ) {
        let rect = Rect::new(x + LIST_X + LIST_W - 296., top + 1., 282., OPTION_H - 4.);
        self.button(p, id, rect, name, selected);
    }
    fn setting_guard(&mut self, p: &mut Painter, x: f32, top: f32, i: usize) {
        let guard = self.guardrails[i].clone();
        let r = Rect::new(x + LIST_X, top, LIST_W, GUARD_H - 6.);
        let color = if guard.severity == frontier::GuardrailSeverity::Conflict {
            PINK
        } else {
            AMBER
        };
        p.rect(r, PANEL, 9.);
        p.border(r, color.alpha(0.5), 1., 9., None);
        label(p, &guard.title, r.x + 14., r.y + 22., 16., color);
        p.wrap(&guard.detail, r.x + 14., r.y + 43., r.w - 28., ty(14.), SUB);
        if self.writable() {
            for (j, fix) in guard.fixes.iter().enumerate() {
                let w = if guard.fixes.len() == 1 { 610. } else { 300. };
                let rect = Rect::new(r.x + 14. + j as f32 * 310., r.bottom() - 34., w, 28.);
                let title = fit(p, &fix.label, rect.w - 18., 14.);
                self.button(p, GUARD + i as u32 * 4 + j as u32, rect, &title, false);
            }
        }
    }
    fn row(&mut self, p: &mut Painter, x: f32, top: f32, i: usize) {
        let row = ROWS[i];
        let id = ROW + i as u32;
        let r = Rect::new(x + LIST_X, top, LIST_W, ROW_H);
        let enabled = self.enabled(i);
        let a = if enabled { 1. } else { 0.42 };
        if self.highlighted(id) {
            p.rect(r, PANEL, 11.);
            p.border(r, LINE, 1., 11., None);
        }
        let t = fit(p, row.title, 420., 17.);
        let badge = self.row_badge(i);
        let base = r.y + if badge.is_some() { 24. } else { 34. };
        label(p, &t, r.x + 16., base, 17., WHITE.alpha(a));
        let raw = row.value(&self.settings);
        if !matches!(row.kind, Kind::Preset) && !raw.eq_ignore_ascii_case(row.default()) {
            let w = p.measure(&t, ty(17.), false);
            p.rect(
                Rect::new(r.x + 26. + w, base - 10., 8., 8.),
                ACCENT.alpha(a),
                4.,
            );
        }
        if let Some(badge) = badge {
            p.text(badge, r.x + 16., r.y + 45., cap(14.5), AMBER, false);
        }
        if !enabled {
            p.hit(id, Part::Label, r);
            self.mark(p, id, r);
            let v = fit(p, &self.value_label(i), 280., 16.);
            p.text_right(&v, r.right() - 16., r.y + 34., ty(16.), SUB.alpha(a), false);
            return;
        }
        let typing = self
            .typing
            .as_ref()
            .filter(|(t, _)| *t == i)
            .map(|(_, s)| s.clone());
        let field = Rect::new(r.right() - 296., r.y + 5., 282., 44.);
        match row.kind {
            Kind::Toggle => {
                p.hit(id, Part::Toggle, r);
                self.toggle(p, id, r.right() - 68., r.y + 12., raw == "on");
            }
            Kind::Slider { min, max, .. } => {
                let v = raw.parse::<i64>().unwrap_or(min);
                let track = Rect::new(field.x + 8., r.y + 24., 176., 6.);
                let f = ((v - min) as f32 / (max - min).max(1) as f32).clamp(0., 1.);
                p.hit(id, Part::Row, r);
                p.rect(track, LINE, 3.);
                if f > 0. {
                    p.gradient(
                        Rect::new(track.x, track.y, (track.w * f).max(6.), 6.),
                        GRAD,
                        90.,
                        3.,
                    );
                }
                p.rect(
                    Rect::new(track.x + track.w * f - 9., r.y + 18., 18., 18.),
                    WHITE,
                    9.,
                );
                p.hit(id, Part::SliderTrack, track.inset(0., -8.));
                p.text_right(
                    &row.label(&raw),
                    r.right() - 16.,
                    r.y + 34.,
                    ty(16.),
                    WHITE,
                    true,
                );
            }
            Kind::Text => {
                let shown = match &typing {
                    Some(s) => format!("{s}|"),
                    None if raw.is_empty() => "None".into(),
                    None => raw,
                };
                p.rect(field, RAISED, 9.);
                if typing.is_some() {
                    p.border(field, ACCENT, 1.5, 9., None);
                }
                let v = fit(p, &shown, field.w - 28., 16.);
                label(p, &v, field.x + 14., field.y + 28., 16., WHITE);
                p.hit(id, Part::Row, r);
                p.hit(id, Part::Value, field);
            }
            _ if self.dropdown(i) || matches!(row.kind, Kind::Preset) => {
                let value = self.value_label(i);
                let shown = fit(p, &value, field.w - 56., 16.);
                p.rect(field, RAISED, 9.);
                label(p, &shown, field.x + 16., field.y + 28., 16., WHITE);
                let open = if matches!(row.kind, Kind::Preset) {
                    self.preset_open
                } else {
                    self.open_choice == Some(i)
                };
                chevron(
                    p,
                    field.right() - 24.,
                    field.y + 22.,
                    if open { Arrow::Up } else { Arrow::Down },
                    SUB,
                );
                p.hit(id, Part::Value, field);
            }
            _ => {
                let shown = match &typing {
                    Some(s) => format!("{s}| FPS · Enter"),
                    None => self.value_label(i),
                };
                let choices = self.choices(i);
                let at = choices
                    .iter()
                    .position(|(v, _)| v.eq_ignore_ascii_case(&raw));
                p.rect(field, RAISED, 9.);
                p.hit(id, Part::Row, r);
                let left = Rect::new(field.x, field.y, 44., 44.);
                let right = Rect::new(field.right() - 44., field.y, 44., 44.);
                let cy = field.y + 22.;
                chevron(p, left.x + 20., cy, Arrow::Left, SUB);
                chevron(p, right.x + 24., cy, Arrow::Right, SUB);
                // Dashes show how many choices there are and where this one sits.
                let dashes = (2..=14).contains(&choices.len());
                let v = fit(p, &shown, field.w - 92., 16.);
                p.text_center(
                    &v,
                    field.x + field.w * 0.5,
                    field.y + if dashes { 24. } else { 28. },
                    ty(16.),
                    WHITE,
                );
                if dashes {
                    let n = choices.len() as f32;
                    let w = ((field.w - 100.) / n - 4.).min(16.);
                    let mut dx = field.x + (field.w - n * (w + 4.) + 4.) * 0.5;
                    for j in 0..choices.len() {
                        let c = if at == Some(j) { ACCENT } else { LINE };
                        p.rect(Rect::new(dx, field.y + 34., w, 3.), c, 1.5);
                        dx += w + 4.;
                    }
                }
                p.hit(id, Part::StepLeft, left);
                p.hit(id, Part::StepRight, right);
            }
        }
        if self.mode != InputMode::Pointer {
            self.mark(p, id, r);
        }
    }
    fn side(&mut self, p: &mut Painter, x: f32) {
        let focus = if self.mode == InputMode::Pointer {
            self.hover.unwrap_or(self.focus)
        } else {
            self.focus
        };
        // The panel keeps its last setting instead of going blank.
        if (ROW..TITLE).contains(&focus) && ((focus - ROW) as usize) < ROWS.len() {
            self.side_row = Some((focus - ROW) as usize);
        }
        let shown = self
            .side_row
            .or_else(|| self.first_row().checked_sub(ROW).map(|i| i as usize))
            .and_then(|i| ROWS.get(i).map(|row| (i, row)));
        let mut top = LIST_TOP + 12.;
        if matches!(
            self.page,
            Page::Graphics | Page::Display | Page::Experimental
        ) {
            top = self.vram_card(p, x + SIDE_X, top, SIDE_W);
        }
        if let Some((i, row)) = shown {
            let room = SIDE_W - 40.;
            let body = ty(16.);
            let about_h = if row.about.is_empty() {
                0.
            } else {
                p.wrapped_height(row.about, room, body) + 8.
            };
            let help_h = p.wrapped_height(row.help, room, body);
            let status: Vec<String> = frontier::pipeline_features(&self.pipeline)
                .into_iter()
                .filter(|(id, _, _)| Self::guard_for_row(row.key).contains(id))
                .map(|(_, name, truth)| format!("{name} · {}", truth.effective))
                .collect();
            let has_default = !matches!(row.kind, Kind::Preset);
            let h = 62.
                + about_h
                + help_h
                + status.len() as f32 * 26.
                + if has_default { 38. } else { 8. };
            let r = Rect::new(x + SIDE_X, top, SIDE_W, h);
            boxy(p, r, PANEL);
            let mut size = 19.;
            while size > 14. && p.measure_face(row.title, Weight::Headline, size) > room {
                size -= 0.5;
            }
            headline(p, row.title, r.x + 20., r.y + 36., size, WHITE);
            let mut line = r.y + 66.;
            if !row.about.is_empty() {
                p.wrap(row.about, r.x + 20., line, room, body, WHITE);
                line += about_h;
            }
            p.wrap(row.help, r.x + 20., line, room, body, SUB);
            line += help_h + 2.;
            for s in &status {
                let s = fit(p, s, room, 16.);
                label(p, &s, r.x + 20., line, 16., CYAN);
                line += 26.;
            }
            if has_default {
                let default = row.default();
                let default = if default.is_empty() {
                    "None".into()
                } else if matches!(row.kind, Kind::Monitor) {
                    "Primary Display".into()
                } else {
                    row.label(default)
                };
                label(p, "Default", r.x + 20., line + 6., 16., SUB);
                let v = fit(p, &default, room - 80., 16.);
                let same = row
                    .value(&self.settings)
                    .eq_ignore_ascii_case(ROWS[i].default());
                p.text_right(
                    &v,
                    r.right() - 20.,
                    line + 6.,
                    ty(16.),
                    if same { WHITE } else { ACCENT },
                    false,
                );
            }
            top = r.bottom() + 12.;
        }
        if self.page == Page::Graphics {
            if self.writable() {
                self.button(
                    p,
                    PRESET_IMPORT,
                    Rect::new(x + SIDE_X, top, 188., 40.),
                    "Import Preset",
                    false,
                );
            }
            self.button(
                p,
                PRESET_EXPORT,
                Rect::new(x + SIDE_X + 200., top, 188., 40.),
                "Export Preset",
                false,
            );
            if let Some(notice) = &self.preset_notice {
                p.wrap(
                    notice,
                    x + SIDE_X + 4.,
                    top + 66.,
                    SIDE_W - 8.,
                    ty(16.),
                    AMBER,
                );
            }
        }
        if self.page == Page::Experimental {
            self.paint_large_pages_card(p, x + SIDE_X, top, SIDE_W);
        }
        if self.page == Page::PreLaunch {
            let mut h = 112.;
            if self.update.is_some() {
                h += 84.;
            }
            if self.rollback.is_some() {
                h += 44.;
            }
            self.paint_updates_card(p, Rect::new(x + SIDE_X, top, SIDE_W, h));
        }
    }
    fn trimmable(&self, e: &vram::Estimate) -> bool {
        e.fit() == vram::Fit::Over
            && self.writable()
            && !vram::trim_to_fit_for_gpu(
                &self.settings,
                self.hw.dedicated_mib.unwrap_or(0),
                self.hw.vendor_name() == "amd",
            )
            .is_empty()
    }
    /// The estimate against what the card can spare. Returns the next free `y`.
    fn vram_card(&mut self, p: &mut Painter, x: f32, y: f32, w: f32) -> f32 {
        let Some(e) = self.vram() else {
            return y;
        };
        let trim = self.trimmable(&e);
        let r = Rect::new(x, y, w, if trim { 152. } else { 104. });
        boxy(p, r, PANEL);
        headline(p, "VRAM", r.x + 20., r.y + 32., 17., WHITE);
        p.text_right(
            &format!(
                "{:.1}–{:.1} of {:.1} GB",
                e.low_gib, e.high_gib, e.budget_gib
            ),
            r.right() - 20.,
            r.y + 32.,
            ty(16.5),
            fit_color(e.fit()),
            false,
        );
        let bar = Rect::new(r.x + 20., r.y + 46., w - 40., 8.);
        let full = (e.budget_gib * 1.1).max(e.high_gib * 1.02);
        let at = |v: f32| bar.w * (v / full).clamp(0., 1.);
        p.rect(bar, LINE, 4.);
        p.rect(
            Rect::new(bar.x, bar.y, at(e.high_gib), bar.h),
            self.look()
                .color(ACCENT)
                .mix_srgb(self.look().color(LINE), 0.5),
            4.,
        );
        p.gradient(
            Rect::new(bar.x, bar.y, at(e.low_gib).max(8.), bar.h),
            GRAD,
            90.,
            4.,
        );
        p.rect(
            Rect::new(bar.x + at(e.budget_gib) - 1.5, bar.y - 4., 3., 16.),
            WHITE,
            1.5,
        );
        let mut largest: Vec<_> = e
            .parts
            .iter()
            .take(3)
            .map(|(name, gib)| format!("{name} {gib:.1}"))
            .collect();
        let mut token = cap(14.5);
        while p.measure(&largest.join(" · "), token, false) > w - 40. {
            if token.size > 13. {
                token.size -= 0.25;
            } else if largest.len() > 1 {
                largest.pop();
                token = cap(14.5);
            } else {
                break;
            }
        }
        let largest = largest.join(" · ");
        p.text(&largest, r.x + 20., r.y + 82., token, SUB, false);
        if trim {
            self.button(
                p,
                VRAM_TRIM,
                Rect::new(r.x + 18., r.y + 98., w - 36., 38.),
                "Trim to Fit",
                true,
            );
        }
        r.bottom() + 12.
    }
    fn paint_large_pages_card(&mut self, p: &mut Painter, x: f32, y: f32, w: f32) {
        if self.large_pages == large_pages::LargePageStatus::Available {
            let r = Rect::new(x, y, w, 62.);
            boxy(p, r, PANEL.with_alpha(235));
            label(
                p,
                "2 MB Large Pages: Active",
                r.x + 20.,
                r.y + 37.,
                16.,
                GREEN,
            );
            return;
        }
        if matches!(
            self.large_pages_note,
            Some(LargePageNotice::EnabledNeedsSignOut)
        ) {
            let r = Rect::new(x, y, w, 114.);
            boxy(p, r, PANEL.with_alpha(235));
            label(p, "2 MB Large Pages", r.x + 20., r.y + 32., 18., WHITE);
            p.wrap(
                "Enabled — sign out or reboot Windows once to activate.",
                r.x + 20.,
                r.y + 56.,
                r.w - 40.,
                ty(15.),
                GREEN,
            );
            return;
        }
        if matches!(
            self.large_pages_note,
            Some(LargePageNotice::GrantedRebootAndRunAsAdmin)
        ) {
            let r = Rect::new(x, y, w, 168.);
            boxy(p, r, PANEL.with_alpha(235));
            label(p, "2 MB Large Pages", r.x + 20., r.y + 32., 18., WHITE);
            p.wrap(
                "Granted — sign out or reboot once, then launch as Administrator (or use a standard Windows user account for automatic 2 MB pages without UAC).",
                r.x + 20.,
                r.y + 56.,
                r.w - 40.,
                ty(14.),
                GREEN,
            );
            return;
        }
        let is_filtered = self.large_pages == large_pages::LargePageStatus::FilteredAdminToken;
        if !is_filtered && self.large_pages != large_pages::LargePageStatus::NeedsPrivilege {
            return;
        }
        let status_extra = match &self.large_pages_note {
            Some(LargePageNotice::Canceled) | Some(LargePageNotice::Error(_)) => 30.,
            _ => 0.,
        };
        let note = if is_filtered {
            "Optional CPU boost (~1–2% FPS, steadier 0.1% lows) from 2 MB memory pages. Windows 11 strips 'Lock pages in memory' from admin accounts unless the app runs as Administrator: grant once (one UAC prompt), reboot, then launch as Administrator — or use a standard user account."
        } else {
            "Optional CPU boost (~1–2% FPS, steadier 0.1% lows): the game keeps its memory in 2 MB pages instead of 4 KB ones. One Windows admin prompt (UAC) grants 'Lock pages in memory'; sign out or reboot once to activate."
        };
        let note_h = p.wrapped_height(note, w - 40., ty(14.));
        let r = Rect::new(x, y, w, 120. + note_h + status_extra);
        boxy(p, r, PANEL.with_alpha(235));
        label(
            p,
            if is_filtered {
                "2 MB Large Pages · Filtered Admin"
            } else {
                "2 MB Large Pages"
            },
            r.x + 20.,
            r.y + 32.,
            18.,
            if is_filtered { AMBER } else { WHITE },
        );
        self.button(
            p,
            LARGE_PAGES,
            Rect::new(r.x + 18., r.y + 46., r.w - 36., 38.),
            if is_filtered {
                "Grant 2 MB Large Pages (Admin)"
            } else {
                "Enable 2 MB Large Pages (Admin)"
            },
            false,
        );
        p.wrap(note, r.x + 20., r.y + 104., r.w - 40., ty(14.), SUB);
        match &self.large_pages_note {
            Some(LargePageNotice::Canceled) => {
                let s = fit(p, "Canceled — no system changes made.", r.w - 40., 14.);
                label(p, &s, r.x + 20., r.bottom() - 16., 14., AMBER);
            }
            Some(LargePageNotice::Error(err)) => {
                let s = fit(p, err, r.w - 40., 14.);
                label(p, &s, r.x + 20., r.bottom() - 16., 14., PINK);
            }
            _ => {}
        }
    }
    fn tile(&mut self, p: &mut Painter, id: u32, r: Rect, title: &str, sub: &str) {
        p.rect(r, if self.highlighted(id) { HOVER } else { PANEL }, 12.);
        p.border(r, LINE.alpha(0.7), 1., 12., None);
        headline(p, title, r.x + 20., r.y + 38., 17., WHITE);
        let s = fit(p, sub, r.w - 40., 16.);
        label(p, &s, r.x + 20., r.y + 66., 16., SUB);
        p.hit(id, Part::Button, r);
        self.mark(p, id, r);
    }
    fn heap_line(&self) -> String {
        match &self.heap {
            Some(r) => match r.state {
                nv_heap::State::Offer => format!(
                    "Raise to {} MB · {}",
                    r.target,
                    r.last_read.map_or_else(
                        || "now 512 MB (default)".to_string(),
                        |v| format!("now {v} MB")
                    )
                ),
                nv_heap::State::Adequate | nv_heap::State::Verified => {
                    format!("OK · {} MB", r.last_read.unwrap_or(r.target))
                }
                nv_heap::State::Unknown => {
                    if r.target > 0 {
                        format!("Raise to {} MB", r.target)
                    } else {
                        "Click to configure".into()
                    }
                }
                nv_heap::State::Failed => format!("Failed · Click to retry ({} MB)", r.target),
                state => format!("{state:?} · Retry"),
            },
            None => self.heap_status.clone(),
        }
    }
    fn paint_updates_card(&mut self, p: &mut Painter, r: Rect) {
        boxy(p, r, PANEL.with_alpha(235));
        headline(p, "Launcher Updates", r.x + 20., r.y + 34., 19., WHITE);
        let ver_line = format!(
            "Installed {} · Channel: {}",
            updater::format_display_version(&self.version),
            updater::UpdateChannel::parse(&self.cfg.updates.channel).label()
        );
        let ver_fit = fit(p, &ver_line, r.w - 40., 15.);
        label(p, &ver_fit, r.x + 20., r.y + 62., 15., SUB);
        let status_line = self.update_status_line();
        let status_fit = fit(p, &status_line, r.w - 40., 15.);
        let status_col = if self.update.is_some() { CYAN } else { WHITE };
        label(p, &status_fit, r.x + 20., r.y + 90., 15., status_col);
        let mut btn_y = r.y + 104.;
        if let Some(u) = self.update.clone() {
            let (id, txt) = if u.has_download() {
                (UPDATE_APPLY, "Update & Restart")
            } else {
                (UPDATE_OPEN, "Release Notes")
            };
            self.button(
                p,
                id,
                Rect::new(r.x + 18., btn_y, r.w - 36., 36.),
                txt,
                true,
            );
            btn_y += 44.;
            self.button(
                p,
                UPDATE_SKIP,
                Rect::new(r.x + 18., btn_y, r.w - 36., 32.),
                "Skip This Version",
                false,
            );
            btn_y += 40.;
        }
        if let Some(rb) = self.rollback.clone() {
            let rb_label = if !rb.from_version.is_empty() {
                format!(
                    "Roll Back to {}",
                    updater::format_display_version(&rb.from_version)
                )
            } else {
                "Roll Back Previous Update".to_string()
            };
            self.button(
                p,
                UPDATE_ROLLBACK,
                Rect::new(r.x + 18., btn_y, r.w - 36., 34.),
                &rb_label,
                false,
            );
        }
    }
    fn mfg_controls(&mut self, p: &mut Painter, x: f32, y: f32) {
        let installed: Vec<_> = mfg_unlocker::installed_mfg_unlockers(&self.root).collect();
        let has_dll = !installed.is_empty();
        let writable = self.writable() && !self.busy();
        if has_dll {
            let paths: Vec<_> = installed
                .iter()
                .map(|name| format!("bin\\mfg\\{name}"))
                .collect();
            let status = fit(p, &format!("Installed: {}", paths.join(", ")), 405., 15.);
            label(p, &status, x + 4., y + 32., 15., SUB);
            self.button(
                p,
                if writable { MFG_REMOVE } else { 0 },
                Rect::new(x + 634., y + 5., 130., 42.),
                "Remove",
                false,
            );
        } else {
            self.button(
                p,
                if writable { MFG_DOWNLOAD } else { 0 },
                Rect::new(x, y + 5., 282., 42.),
                mfg_unlocker::DOWNLOAD_LABEL,
                writable,
            );
        }
        self.button(
            p,
            if writable { MFG_INSTALL } else { 0 },
            Rect::new(x + if has_dll { 420. } else { 294. }, y + 5., 202., 42.),
            "Locate DLL / ZIP...",
            false,
        );
    }

    fn tools(&mut self, p: &mut Painter, x: f32) {
        let y = -30.;
        let overrides = self.cfg.overrides.len();
        let steam = if self.installed {
            "Already in Steam · Add Again".to_string()
        } else if self.steam.is_empty() {
            "Sign into Steam once first".to_string()
        } else {
            "Shortcut with artwork".to_string()
        };
        let report = if self.include_save {
            "Zip of logs · includes latest save"
        } else {
            "Zip of logs for a bug report"
        };
        let ach = &self.achievements.summary;
        let ach = format!(
            "{} of {} unlocked · {} G",
            ach.base_unlocked, ach.base_total, ach.gamerscore
        );
        let tiles: [(u32, &str, String); 9] = [
            (STEAM, "Add to Steam", steam),
            (
                DESKTOP,
                "Desktop Shortcut",
                "Start the game from your desktop".into(),
            ),
            (TOOLS_ACHIEVEMENTS, "Achievements", ach),
            (HEAP, "NVIDIA Shader Heap", self.heap_line()),
            (REPORT, "Bug Report", report.into()),
            (LOGS, "Open Logs Folder", "Launcher and game logs".into()),
            (
                LMB_FILE,
                "Open lmb.toml",
                "All launcher settings in one file".into(),
            ),
            (
                OVERRIDES,
                "Developer Overrides",
                format!("{overrides} active · edit in lmb.toml"),
            ),
            (
                INCLUDE_SAVE,
                "Include Latest Save",
                "Attach your newest save to reports".into(),
            ),
        ];
        for (n, (id, title, sub)) in tiles.iter().enumerate() {
            let (col, row) = ((n % 3) as f32, (n / 3) as f32);
            let r = Rect::new(x + 48. + col * 401., y + 164. + row * 102., 382., 92.);
            self.tile(p, *id, r, title, sub);
            if *id == INCLUDE_SAVE {
                let on = self.include_save;
                self.toggle(p, INCLUDE_SAVE, r.right() - 76., r.y + 16., on);
            }
        }
        headline(p, "Options", x + 48., y + 502., 18., WHITE);
        let row1 = y + 520.;
        self.button(
            p,
            PRESET_IMPORT,
            Rect::new(x + 48., row1, 185., 44.),
            "Import Preset…",
            false,
        );
        self.button(
            p,
            PRESET_EXPORT,
            Rect::new(x + 245., row1, 185., 44.),
            "Export Preset…",
            false,
        );
        let bypass_r = Rect::new(x + 449., row1, 382., 44.);
        let bypass_on = self.cfg.launcher.allow_custom_binary;
        boxy(p, bypass_r, if bypass_on { ALERT } else { PANEL });
        label(
            p,
            if bypass_on {
                "Custom larp.exe · BYPASS ON"
            } else {
                "Allow Custom larp.exe"
            },
            bypass_r.x + 14.,
            bypass_r.y + 28.,
            15.,
            if bypass_on { AMBER } else { WHITE },
        );
        self.toggle(
            p,
            ALLOW_CUSTOM_EXE,
            bypass_r.right() - 72.,
            bypass_r.y + 7.,
            bypass_on,
        );
        p.hit(ALLOW_CUSTOM_EXE, Part::Toggle, bypass_r);
        self.mark(p, ALLOW_CUSTOM_EXE, bypass_r);
        let row2 = row1 + 54.;
        if self.steam.len() > 1 {
            let name = format!("Steam account {} of {}", self.account + 1, self.steam.len());
            self.button(
                p,
                ACCOUNT,
                Rect::new(x + 48., row2, 300., 44.),
                &name,
                false,
            );
        }
        self.consent(p, Rect::new(x + 449., row2, 382., 46.));
        let lp_r = Rect::new(x + 850., row1, 382., 44.);
        if self.large_pages == large_pages::LargePageStatus::Available {
            boxy(p, lp_r, PANEL.with_alpha(235));
            label(
                p,
                "2 MB Large Pages: Active",
                lp_r.x + 16.,
                lp_r.y + 28.,
                15.,
                GREEN,
            );
        } else if matches!(
            self.large_pages_note,
            Some(LargePageNotice::EnabledNeedsSignOut)
        ) {
            boxy(p, lp_r, PANEL.with_alpha(235));
            label(
                p,
                "2 MB Large Pages · Reboot to activate",
                lp_r.x + 16.,
                lp_r.y + 28.,
                15.,
                GREEN,
            );
        } else if matches!(
            self.large_pages_note,
            Some(LargePageNotice::GrantedRebootAndRunAsAdmin)
        ) {
            boxy(p, lp_r, PANEL.with_alpha(235));
            label(
                p,
                "2 MB Large Pages · Reboot & run as Admin",
                lp_r.x + 16.,
                lp_r.y + 28.,
                15.,
                GREEN,
            );
        } else if self.large_pages == large_pages::LargePageStatus::FilteredAdminToken {
            self.button(
                p,
                LARGE_PAGES,
                lp_r,
                "Grant 2 MB Large Pages (Admin)",
                false,
            );
        } else if self.large_pages == large_pages::LargePageStatus::NeedsPrivilege {
            self.button(
                p,
                LARGE_PAGES,
                lp_r,
                "Enable 2 MB Large Pages (Admin)",
                false,
            );
        }
        let mut report_y = row2 + 52.;
        if self.mfg_controls_visible() {
            self.mfg_controls(p, x + 48., report_y);
            report_y += 53.;
        }
        if let Some(path) = self.last_report.clone() {
            let t = fit(p, &format!("Last report · {}", path.display()), 860., 15.);
            label(p, &t, x + 48., report_y + 24., 15., SUB);
            self.button(
                p,
                REPORT_REVEAL,
                Rect::new(x + 1064., report_y, 168., 38.),
                "Show File",
                false,
            );
        }
    }
    fn shader(&mut self, p: &mut Painter, x: f32, y: f32) {
        let dir = self.cache_dir();
        let r = Rect::new(x + 48., y + 170., 1184., 92.);
        boxy(p, r, PANEL.with_alpha(235));
        let portable = self.is_portable_cache();
        let custom = !self.cfg.meta.cache_dir.trim().is_empty();
        let size_str = if self.cache_bytes > 0 {
            legacy_cache::readable(self.cache_bytes)
        } else {
            "Empty (0 B)".into()
        };
        let heading = format!(
            "{} · {size_str}",
            if portable {
                "Portable Folder (beside launcher)"
            } else if custom {
                "Custom Folder"
            } else {
                "Default Folder"
            }
        );
        label(p, &heading, r.x + 20., r.y + 32., 15., SUB);
        let t = fit(p, &dir.display().to_string(), r.w - 40., 18.);
        label(p, &t, r.x + 20., r.y + 66., 18., WHITE);
        let row_a = [
            (CACHE_PICK, "Choose Folder…", false),
            (
                CACHE_PORTABLE,
                if portable {
                    "Portable Folder ✓"
                } else {
                    "Use Portable Folder"
                },
                portable,
            ),
            (CACHE_RESET, "Reset to Default", false),
        ];
        for (i, (id, text, active)) in row_a.iter().enumerate() {
            self.button(
                p,
                *id,
                Rect::new(x + 48. + i as f32 * 284., y + 286., 270., 48.),
                text,
                *active,
            );
        }
        let row_b = [(CACHE_OPEN, "Open Folder"), (CACHE_CLEAR, "Clear Cache")];
        for (i, (id, text)) in row_b.iter().enumerate() {
            self.button(
                p,
                *id,
                Rect::new(x + 48. + i as f32 * 284., y + 346., 270., 46.),
                text,
                false,
            );
        }
        p.wrap(
            "Portable mode moves your shader cache beside the launcher (cache-v07) so your install stays self-contained. Clearing the cache makes the next launch compile shaders again.",
            x + 48.,
            y + 428.,
            1184.,
            ty(15.),
            SUB,
        );
        if let Some(clean) = self.cleanup.label(false) {
            let armed = self.cleanup.armed();
            self.button(
                p,
                if armed { CONFIRM_CLEAN } else { CLEAN },
                Rect::new(x + 48., y + 474., 560., 50.),
                &clean,
                armed,
            );
        } else if let Some(old) = self.old_cache() {
            let name = old
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            self.button(
                p,
                OLD_CACHE,
                Rect::new(x + 48., y + 474., 560., 50.),
                &format!("Delete Old Shader Cache · {name}"),
                false,
            );
        }
        self.prep_panel(p, x + 48., y + 562.);
    }
    fn saves(&mut self, p: &mut Painter, x: f32, y: f32) {
        headline(p, "Found Save Folders", x + 48., y + 190., 18., WHITE);
        let sources = self.save_sources.clone();
        if sources.is_empty() {
            label(
                p,
                "No other saves found. Use Import From Folder…",
                x + 48.,
                y + 230.,
                16.,
                SUB,
            );
        }
        for (i, src) in sources.iter().take(4).enumerate() {
            let r = Rect::new(x + 48., y + 204. + i as f32 * 60., 1184., 52.);
            boxy(p, r, PANEL.with_alpha(235));
            let line = format!(
                "{} · {} saves · {}",
                src.label,
                src.slot_count,
                legacy_cache::readable(src.total_bytes)
            );
            let t = fit(p, &line, 980., 16.);
            label(p, &t, r.x + 18., r.y + 32., 16., WHITE);
            self.button(
                p,
                SAVE_SOURCE + i as u32,
                Rect::new(r.right() - 150., r.y + 7., 140., 38.),
                "Import",
                false,
            );
        }
        let mid = y + 204. + sources.len().clamp(1, 4) as f32 * 60. + 16.;
        self.button(
            p,
            SAVE_BACKUP,
            Rect::new(x + 48., mid, 236., 48.),
            "Back Up Now",
            false,
        );
        self.button(
            p,
            SAVE_PICK,
            Rect::new(x + 296., mid, 260., 48.),
            "Import From Folder…",
            false,
        );
        headline(p, "Backups", x + 48., mid + 88., 18., WHITE);
        let backups = self.backups.clone();
        if backups.is_empty() {
            label(p, "No backups yet", x + 48., mid + 124., 16., SUB);
        }
        let room = ((self.vh - FOOT_H - 8. - mid - 104.) / 56.).max(1.) as usize;
        for (i, dir) in backups.iter().take(room.min(4)).enumerate() {
            let r = Rect::new(x + 48., mid + 104. + i as f32 * 56., 1184., 48.);
            boxy(p, r, PANEL.with_alpha(235));
            let name = dir
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let t = fit(p, &name, 980., 15.);
            label(p, &t, r.x + 18., r.y + 30., 15., WHITE);
            self.button(
                p,
                BACKUP + i as u32,
                Rect::new(r.right() - 150., r.y + 6., 140., 36.),
                "Restore",
                false,
            );
        }
    }
    fn history(&mut self, p: &mut Painter, x: f32, y: f32) {
        let rows: Vec<_> = self
            .snapshots
            .iter()
            .skip(self.offset)
            .take(PAGE_SIZE)
            .cloned()
            .collect();
        if rows.is_empty() {
            label(p, "No saved settings yet", x + 48., y + 200., 17., SUB);
        }
        for (i, snap) in rows.iter().enumerate() {
            let r = Rect::new(x + 48., y + 168. + i as f32 * 70., 1184., 60.);
            boxy(p, r, PANEL.with_alpha(235));
            let pin = if snap.pinned { "★ " } else { "" };
            label(
                p,
                &format!("{pin}{}", snap.display_time),
                r.x + 18.,
                r.y + 26.,
                15.,
                CYAN,
            );
            let summary = if snap.summary.is_empty() {
                "Settings saved"
            } else {
                snap.summary.as_str()
            };
            let t = fit(p, summary, 980., 15.);
            label(p, &t, r.x + 18., r.y + 48., 15., WHITE);
            self.button(
                p,
                RESTORE + i as u32,
                Rect::new(r.right() - 150., r.y + 10., 140., 40.),
                "Restore",
                false,
            );
        }
        if self.offset > 0 {
            self.button(
                p,
                PREV,
                Rect::new(x + 48., y + 668., 160., 44.),
                "Newer",
                false,
            );
        }
        if self.offset + PAGE_SIZE < self.snapshots.len() {
            self.button(
                p,
                MORE,
                Rect::new(x + 1072., y + 668., 160., 44.),
                "Older",
                false,
            );
        }
    }
    pub(super) fn progress_bar(&mut self, p: &mut Painter, bar: Rect, fraction: Option<f32>) {
        p.rect(bar, LINE, 6.);
        match fraction {
            Some(f) => p.rect(
                Rect::new(bar.x, bar.y, (bar.w * f).max(12.), 12.),
                ACCENT,
                6.,
            ),
            None => {
                let t = if self.reduced() {
                    0.35
                } else {
                    self.animate = true;
                    (self.now() * 0.6).fract() as f32
                };
                let w = bar.w * 0.25;
                p.rect(
                    Rect::new(bar.x + (bar.w - w) * t, bar.y, w, 12.),
                    ACCENT,
                    6.,
                );
            }
        }
    }
    fn launching_view(&mut self, p: &mut Painter, x: f32, y: f32) {
        let r = Rect::new(x + 290., y + 210., 700., 340.);
        boxy(p, r, PANEL.with_alpha(240));
        headline(p, "Starting the game", r.x + 40., r.y + 64., 28., WHITE);
        let (phase, fraction, message) = match &self.launch {
            Some(l) => (
                self.carry_status()
                    .filter(|_| l.progress.is_none())
                    .unwrap_or_else(|| l.phase()),
                l.fraction(),
                l.progress
                    .as_ref()
                    .map(|p| p.message.clone())
                    .unwrap_or_default(),
            ),
            None => ("Finishing".into(), Some(1.), String::new()),
        };
        label(p, &phase, r.x + 40., r.y + 118., 19., CYAN);
        let bar = Rect::new(r.x + 40., r.y + 150., r.w - 80., 12.);
        self.progress_bar(p, bar, fraction);
        if let Some(f) = fraction {
            p.text_right(
                &format!("{:.0}%", f * 100.),
                bar.right(),
                r.y + 196.,
                ty(16.),
                SUB,
                true,
            );
        }
        let m = fit(p, &message, r.w - 160., 16.);
        label(p, &m, r.x + 40., r.y + 196., 16., SUB);
        p.wrap(
            "The launcher minimizes when the game window opens and comes back when you quit.",
            r.x + 40.,
            r.y + 240.,
            r.w - 80.,
            ty(14.),
            SUB,
        );
        self.button(
            p,
            CANCEL,
            Rect::new(r.right() - 200., r.bottom() - 70., 160., 48.),
            "Cancel",
            false,
        );
    }
    fn lmb_cache_view(&mut self, p: &mut Painter, x: f32, y: f32) {
        let r = Rect::new(x + 190., y + 170., 900., 420.);
        boxy(p, r, PANEL.with_alpha(240));
        let (left, w) = (r.x + 40., r.w - 80.);
        headline(p, "LMB shader cache found", left, r.y + 62., 28., WHITE);
        if let Some(dir) = self.lmb_cache() {
            let t = fit(p, &dir.display().to_string(), w, 16.);
            label(p, &t, left, r.y + 96., 16., CYAN);
        }
        p.wrap(
            "JBG keeps its own shader cache, so LMB and JBG can both be updated without getting in each other's way. Your LMB files are not changed.",
            left,
            r.y + 136.,
            w,
            ty(16.),
            SUB,
        );
        let busy = self.task.is_some();
        for (i, (id, name, text)) in [
            (
                LMB_COPY,
                "Duplicate LMB Cache",
                "Keeps the shaders you already have. Uses the same amount of disk space again.",
            ),
            (
                LMB_NEW,
                "Set Up New Cache",
                "Starts empty. Shaders are prepared again, which takes a while the first time.",
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let top = r.y + 196. + i as f32 * 74.;
            let b = Rect::new(left, top, 270., 54.);
            self.button(p, if busy { 0 } else { id }, b, name, i == 0 && !busy);
            p.wrap(text, left + 296., top + 23., w - 296., ty(16.), WHITE);
        }
        if !busy {
            self.button(
                p,
                BACK,
                Rect::new(left, r.bottom() - 62., 160., 42.),
                "Decide Later",
                false,
            );
        }
    }
    fn crash_view(&mut self, p: &mut Painter, x: f32, y: f32) {
        let Some(diag) = self.crash.clone() else {
            return;
        };
        label(
            p,
            "The game closed unexpectedly",
            x + 48.,
            y + 134.,
            17.,
            PINK,
        );
        let mut size = 30.;
        while size > 16. && p.measure_face(&diag.title, Weight::Headline, size) > 1184. {
            size -= 0.5;
        }
        headline(p, &diag.title, x + 48., y + 180., size, WHITE);
        label(
            p,
            &format!("Exit code {}", diag.code_hex),
            x + 48.,
            y + 214.,
            16.,
            SUB,
        );
        let bottom = p.wrap(&diag.summary, x + 48., y + 254., 1184., ty(16.), WHITE);
        let mut top = bottom + 30.;
        if !diag.faulting_pipelines.is_empty() {
            label(p, "Shaders in flight", x + 48., top, 15., AMBER);
            let mut shown = diag
                .faulting_pipelines
                .iter()
                .take(4)
                .cloned()
                .collect::<Vec<_>>()
                .join("  ");
            if diag.faulting_pipelines.len() > 4 {
                shown.push_str(&format!("  +{} more", diag.faulting_pipelines.len() - 4));
            }
            p.text(&shown, x + 48., top + 26., ty(15.), WHITE, true);
            top += 56.;
        }
        let fixes = self.crash_fixes();
        for (i, fix) in fixes.iter().enumerate() {
            let (col, row) = ((i % 3) as f32, (i / 3) as f32);
            let r = Rect::new(x + 48. + col * 398., top + row * 62., 382., 50.);
            self.button(p, CRASH + i as u32, r, fix.label(), fix.recommended(&diag));
        }
    }
}
