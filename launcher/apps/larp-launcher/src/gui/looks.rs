//! The launcher's looks: colours, the sun on Home and the name it goes by. The pages paint in the
//! colours of `paint.rs`; [`Look::dress`] has the painter swap them, so a page needs to know nothing
//! of the look it is drawn in.
use super::paint::*;
use super::*;
use larp_ui::backdrop;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Brand {
    Jbg,
    Vmb,
}
impl Brand {
    pub const ALL: [Brand; 2] = [Brand::Jbg, Brand::Vmb];
    pub fn key(self) -> &'static str {
        match self {
            Brand::Jbg => "jbg",
            Brand::Vmb => "vmb",
        }
    }
    pub fn badge(self) -> &'static str {
        match self {
            Brand::Jbg => "JBG",
            Brand::Vmb => "VMB",
        }
    }
    /// The motto on Home: a plain line, then the word on the flag.
    pub fn motto(self) -> (&'static str, &'static str) {
        match self {
            Brand::Jbg => ("Just be", "GAY."),
            Brand::Vmb => ("Larp more", "VODKA."),
        }
    }
    pub fn title(self) -> &'static str {
        match self {
            Brand::Jbg => "JBG Launcher",
            Brand::Vmb => "VMB Launcher",
        }
    }
}

type Swap = &'static [(Rgba, Rgba)];
pub(crate) struct Look {
    pub key: &'static str,
    pub label: &'static str,
    pub hint: &'static str,
    /// The name this look brings along until another is picked.
    pub brand: Brand,
    pub base: Rgba,
    swap: Swap,
    /// Left to right on everything selected.
    pub sweep: &'static [Rgba],
    /// Top to bottom on the badge, the motto and the sun.
    pub flag: &'static [u32],
    sky: Sky,
}
enum Sky {
    Pride,
    Sunset,
    Black,
}

const fn c(v: u32) -> Rgba {
    Rgba::hex(v)
}
const RAINBOW_FLAG: [u32; 6] = [0xe40303, 0xff8c00, 0xffed00, 0x00a03a, 0x2f62d9, 0x8a2fa8];
const SUNSET_FLAG: [u32; 7] = [
    0xffd08a, 0xffb37e, 0xffa27a, 0xff7f8e, 0xff5fa2, 0xc2458f, 0x6a1e5c,
];
const VIOLET_FLAG: [u32; 5] = [0xd9c2ff, 0xb79cff, 0x9a7bff, 0x7a55e6, 0x4f2fa8];
const RAINBOW: [Rgba; 7] = [
    c(0xff7070),
    c(0xffa64d),
    c(0xffe066),
    c(0x6fe08c),
    c(0x5cd6e8),
    c(0x7eaaff),
    c(0xc68cff),
];
const SUNSET: [Rgba; 3] = [c(0xffa27a), c(0xff7f8e), c(0xff5fa2)];
const VIOLET: [Rgba; 3] = [c(0xd0b5ff), c(0xb093ff), c(0x9f86ff)];

/// Black surfaces with one accent, its fill, and the ends and middle of its sweep.
const fn black(accent: Rgba, fill: Rgba, info: Rgba, s: [Rgba; 3]) -> [(Rgba, Rgba); 17] {
    [
        (BASE, c(0x000000)),
        (FOOT, c(0x070708)),
        (PANEL, c(0x0d0d0f)),
        (RAISED, c(0x19191c)),
        (HOVER, c(0x29292e)),
        (LINE, c(0x3d3d45)),
        (DARK, c(0x050505)),
        (ALERT, c(0x40141f)),
        (WHITE, c(0xffffff)),
        (SUB, c(0xb6b6c0)),
        (CYAN, info),
        (ACCENT, accent),
        (ACCENT_FILL, fill),
        (GRAD[0], s[0]),
        (GRAD[1], s[1]),
        (GRAD[2], s[2]),
        (AMBER, c(0xffc857)),
    ]
}
static BLACK_RAINBOW: [(Rgba, Rgba); 17] = black(
    c(0xff8fd0),
    c(0x3a1a30),
    c(0x7cd8ff),
    [RAINBOW[0], RAINBOW[3], RAINBOW[6]],
);
static BLACK_PRIDE: [(Rgba, Rgba); 17] = black(ACCENT, c(0x0f332d), CYAN, GRAD);
static BLACK_SUNSET: [(Rgba, Rgba); 17] = black(c(0xffa27a), c(0x3d2018), c(0x5eeaf4), SUNSET);
static BLACK_VIOLET: [(Rgba, Rgba); 17] = black(c(0xb79cff), c(0x281d47), c(0xa9c8ff), VIOLET);
static SUNSET_SWAP: [(Rgba, Rgba); 17] = [
    (BASE, c(0x0d0b14)),
    (FOOT, c(0x120f1b)),
    (PANEL, c(0x191524)),
    (RAISED, c(0x262136)),
    (HOVER, c(0x372f4d)),
    (LINE, c(0x4a4160)),
    (DARK, c(0x14090c)),
    (ALERT, c(0x4d1c2e)),
    (WHITE, c(0xf7f2ee)),
    (SUB, c(0xbdb4c8)),
    (CYAN, c(0x5eeaf4)),
    (ACCENT, c(0xffa27a)),
    (ACCENT_FILL, c(0x4a2632)),
    (GRAD[0], SUNSET[0]),
    (GRAD[1], SUNSET[1]),
    (GRAD[2], SUNSET[2]),
    (AMBER, c(0xffd166)),
];

pub(crate) static LOOKS: [Look; 6] = [
    Look {
        key: "pride",
        label: "Pride",
        hint: "The original JBG colors",
        brand: Brand::Jbg,
        base: BASE,
        swap: &[],
        sweep: &GRAD,
        flag: &backdrop::PRIDE,
        sky: Sky::Pride,
    },
    Look {
        key: "black_rainbow",
        label: "Black Rainbow",
        hint: "Black with rainbow accents",
        brand: Brand::Jbg,
        base: c(0x000000),
        swap: &BLACK_RAINBOW,
        sweep: &RAINBOW,
        flag: &RAINBOW_FLAG,
        sky: Sky::Black,
    },
    Look {
        key: "sunset",
        label: "Sunset",
        hint: "The original sunset colors",
        brand: Brand::Vmb,
        base: c(0x0d0b14),
        swap: &SUNSET_SWAP,
        sweep: &SUNSET,
        flag: &SUNSET_FLAG,
        sky: Sky::Sunset,
    },
    Look {
        key: "black_sunset",
        label: "Black Sunset",
        hint: "Black with sunset accents",
        brand: Brand::Vmb,
        base: c(0x000000),
        swap: &BLACK_SUNSET,
        sweep: &SUNSET,
        flag: &SUNSET_FLAG,
        sky: Sky::Black,
    },
    Look {
        key: "black_pride",
        label: "Black Pride",
        hint: "Black with teal and violet accents",
        brand: Brand::Jbg,
        base: c(0x000000),
        swap: &BLACK_PRIDE,
        sweep: &GRAD,
        flag: &backdrop::PRIDE,
        sky: Sky::Black,
    },
    Look {
        key: "black_violet",
        label: "Black Violet",
        hint: "Black with violet accents",
        brand: Brand::Jbg,
        base: c(0x000000),
        swap: &BLACK_VIOLET,
        sweep: &VIOLET,
        flag: &VIOLET_FLAG,
        sky: Sky::Black,
    },
];

impl Look {
    /// An unknown name, for example from a newer launcher, is the first look.
    pub fn parse(key: &str) -> &'static Look {
        LOOKS.iter().find(|l| l.key == key).unwrap_or(&LOOKS[0])
    }
    pub fn dress(&self, p: &mut Painter) {
        p.swap = self.swap;
        p.sweep = (&GRAD, self.sweep);
    }
    pub fn color(&self, of: Rgba) -> Rgba {
        self.swap.iter().find(|s| s.0 == of).map_or(of, |s| s.1)
    }
    pub fn sky(&self, w: u32, h: u32) -> Image {
        match self.sky {
            Sky::Pride => backdrop::pride_dusk(w, h),
            Sky::Sunset => backdrop::dusk(w, h),
            Sky::Black => backdrop::black_night(w, h, self.flag),
        }
    }
    pub fn bands(&self) -> Vec<Rgba> {
        self.flag.iter().map(|v| Rgba::hex(*v)).collect()
    }
    /// The sweep under the pointer.
    pub fn hot(&self) -> Vec<Rgba> {
        self.sweep.iter().map(|c| c.mix_srgb(WHITE, 0.16)).collect()
    }
}

impl AppState {
    pub(crate) fn look(&self) -> &'static Look {
        Look::parse(&self.cfg.launcher.look)
    }
    pub(crate) fn brand(&self) -> Brand {
        Brand::ALL
            .into_iter()
            .find(|b| b.key() == self.cfg.launcher.brand)
            .unwrap_or(self.look().brand)
    }
    /// A look brings its own name; [`Self::set_brand`] can change that afterwards.
    pub(super) fn set_look(&mut self, look: &'static Look) -> Result<()> {
        if look.key == self.look().key {
            return Ok(());
        }
        self.save_now(&format!("Look · {}", look.label), |c| {
            c.launcher.look = look.key.into();
            c.launcher.brand.clear();
            Ok(())
        })
    }
    pub(super) fn set_brand(&mut self, brand: Brand) -> Result<()> {
        if brand == self.brand() {
            return Ok(());
        }
        self.save_now(&format!("Name · {}", brand.title()), |c| {
            c.launcher.brand = brand.key().into();
            Ok(())
        })
    }
    /// The motto in one line, above the setup pages.
    pub(super) fn motto(&self) -> String {
        let (plain, word) = self.brand().motto();
        format!("{plain} {word}")
    }
    /// The badge: the name's three letters on the flag.
    pub(super) fn badge(&self, p: &mut Painter, look: &Look, brand: Brand, r: Rect, size: f32) {
        p.mask_bands(r, MaskKind::Slant, r.h * SKEW, 7., &look.bands());
        let w = p.measure_face(brand.badge(), Weight::Display, size);
        on_flag(
            p,
            brand.badge(),
            r.x + (r.w - w) * 0.5,
            r.y + r.h * 0.5 + size * 0.36,
            size,
        );
    }
    pub(super) fn looks_page(&mut self, p: &mut Painter, x: f32) {
        let current = self.look();
        headline(p, "Launcher Look", x + 48., 152., 19., WHITE);
        for (i, look) in LOOKS.iter().enumerate() {
            let (col, row) = ((i % 3) as f32, (i / 3) as f32);
            let r = Rect::new(x + 48. + col * 401., 170. + row * 206., 382., 190.);
            self.look_card(p, LOOK_CARD + i as u32, r, look, look.key == current.key);
        }
        current.dress(p);
        headline(p, "Launcher Name", x + 48., 610., 19., WHITE);
        for (i, brand) in Brand::ALL.into_iter().enumerate() {
            let (plain, word) = brand.motto();
            self.button(
                p,
                LOOK_NAME + i as u32,
                Rect::new(x + 48. + i as f32 * 401., 626., 382., 46.),
                &format!("{} · {plain} {word}", brand.title()),
                brand == self.brand(),
            );
        }
    }
    /// A small launcher in the look's own colours.
    fn look_card(&mut self, p: &mut Painter, id: u32, r: Rect, look: &'static Look, on: bool) {
        look.dress(p);
        p.rect(r, BASE, 12.);
        let art = Rect::new(r.x + 1., r.y + 1., r.w - 2., 116.);
        self.badge(
            p,
            look,
            look.brand,
            Rect::new(r.x + 18., r.y + 18., 66., 34.),
            17.,
        );
        display(p, "LAUNCHER", r.x + 94., r.y + 43., 20., WHITE);
        // A lit tab, a panel with a setting, and the sun.
        p.mask(
            Rect::new(r.x + 18., r.y + 66., 96., 30.),
            MaskKind::Slant,
            30. * SKEW,
            6.,
            &GRAD,
        );
        let tab = p.measure_face("HOME", Weight::Display, 14.);
        display(p, "HOME", r.x + 66. - tab * 0.5, r.y + 86.5, 14., DARK);
        let panel = Rect::new(r.x + 124., r.y + 66., 124., 30.);
        p.rect(panel, RAISED, 7.);
        p.rect(Rect::new(panel.x + 12., panel.y + 12., 56., 6.), SUB, 3.);
        p.gradient(
            Rect::new(panel.right() - 38., panel.y + 8., 28., 14.),
            GRAD,
            90.,
            7.,
        );
        p.rect(
            Rect::new(panel.right() - 22., panel.y + 10., 10., 10.),
            DARK,
            5.,
        );
        let sun = Rect::new(r.right() - 108., r.y + 18., 82., 82.);
        let bands = look.bands();
        let step = sun.h / bands.len() as f32;
        for (i, band) in bands.iter().enumerate() {
            // Slices of a disc, as wide as the disc is at their middle.
            let mid = (i as f32 + 0.5) * step - sun.h * 0.5;
            let half = ((sun.h * 0.5).powi(2) - mid * mid).max(0.).sqrt();
            p.rect(
                Rect::new(
                    sun.x + sun.w * 0.5 - half,
                    sun.y + i as f32 * step,
                    half * 2.,
                    step - 2.,
                ),
                *band,
                3.,
            );
        }
        let foot = Rect::new(
            r.x + 1.,
            art.bottom() + 1.,
            r.w - 2.,
            r.bottom() - art.bottom() - 2.,
        );
        p.rect_corners(
            foot,
            if self.highlighted(id) { HOVER } else { PANEL },
            [0., 0., 11., 11.],
        );
        headline(p, look.label, r.x + 18., foot.y + 32., 18., WHITE);
        label(p, look.hint, r.x + 18., foot.y + 57., 16., SUB);
        if on {
            p.text_right(
                "In use ✓",
                r.right() - 18.,
                foot.y + 32.,
                ty(16.),
                ACCENT,
                false,
            );
        }
        p.border(
            r,
            if on { ACCENT } else { LINE },
            if on { 2.5 } else { 1. },
            12.,
            None,
        );
        self.look().dress(p);
        p.hit(id, Part::Button, r);
        self.mark(p, id, r);
    }
}
