use larp_settings::lmb_config::LmbConfig;
use larp_settings_core::{
    pipeline::FgBackend,
    registry::{self, BlockKind, RAW_BLOCK_REGISTRY, REGISTRY, SearchHit, SettingId, Tab, When},
    toml::{LmbDoc, LmbValue, parse_tolerant_bool},
};
use std::sync::LazyLock;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Section {
    Core,
    Display,
    Controls,
    Overlay,
    Advanced,
    PreLaunch,
    Raw,
}

impl Section {
    pub(crate) const ALL: [Self; 7] = [
        Self::Core,
        Self::Display,
        Self::Controls,
        Self::Overlay,
        Self::Advanced,
        Self::PreLaunch,
        Self::Raw,
    ];

    pub(crate) fn title(self) -> &'static str {
        match self {
            Self::Core => "Graphics",
            Self::Display => "Display & HDR",
            Self::Controls => "Controls",
            Self::Overlay => "Overlay & HUD",
            Self::Advanced => "Experimental",
            Self::PreLaunch => "Pre-Launch",
            Self::Raw => "Raw Engine Tweaks",
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum Kind {
    Choice,
    Toggle,
    Slider {
        min: i64,
        max: i64,
        step: i64,
        unit: &'static str,
    },
    Monitor,
    Preset,
    Text,
}

#[derive(Clone, Copy)]
pub(crate) struct Row {
    pub source: SearchHit,
    pub key: &'static str,
    pub title: &'static str,
    pub about: &'static str,
    pub help: &'static str,
    pub section: Section,
    pub kind: Kind,
}

pub(crate) static ROWS: LazyLock<Vec<Row>> = LazyLock::new(|| {
    let mut rows: Vec<Row> = REGISTRY
        .iter()
        .map(SearchHit::Setting)
        .chain(RAW_BLOCK_REGISTRY.iter().map(SearchHit::RawBlock))
        .map(Row::new)
        .collect();
    place_after(&mut rows, "rr_raw", "ray_reconstruction");
    place_after(&mut rows, "full_reflections", "rt_ultra");
    place_after(&mut rows, "fg_camera", "fg_multiplier");
    rows
});

fn place_after(rows: &mut Vec<Row>, key: &str, neighbour: &str) {
    let Some(from) = rows.iter().position(|row| row.key == key) else {
        return;
    };
    let row = rows.remove(from);
    let at = rows
        .iter()
        .position(|row| row.key == neighbour)
        .map_or(from, |i| i + 1);
    rows.insert(at, row);
}

fn about(key: &str) -> &'static str {
    match key {
        "fg_backend" => {
            "Auto picks for you: Streamline (Skodar) on RTX 40/50 with DLSS (RTX 20/30 too once the MFG Unlocker is installed), XeSS when XeSS is the upscaler, and FSR on AMD, Intel and everything else. Streamline (Skodar) is NVIDIA DLSS frame generation with multi-frame. DLSS NGX is the older NVIDIA path, 2x only. MVFG is the engine's own generator, 2x to 6x on any GPU. FSR runs on any GPU at 2x. XeSS reaches 4x on Intel Arc."
        }
        "fg_multiplier" => {
            "How many frames are shown for each rendered frame. 2x works on every backend. 3x and up need Streamline (Skodar) on RTX 50 (or the MFG Unlocker on RTX 40), MVFG, or XeSS on Intel Arc. On RTX 20/30, Streamline (Skodar) needs the MFG Unlocker in bin/mfg even at 2x; without it Auto uses FSR."
        }
        "ray_reconstruction" => {
            "DLSS Ray Reconstruction cleans up ray-traced lighting and reflections with NVIDIA's AI denoiser. Needs an RTX GPU and DLSS as the upscaler."
        }
        "rr_raw" => {
            "Sharper, cleaner ray-traced reflections: raw reflection rays go straight to DLSS Ray Reconstruction. Needs an NVIDIA RTX GPU; on AMD, Intel and GTX cards it stays inactive, also inside the PS5 Pro and High-End PC presets that ship with it. One click wires the whole combo: DLSS + Ray Reconstruction + RT Quality (Crisp) + Raw Reflections, with the legacy RR blend switched off. Turning it off leaves the rest alone."
        }
        "full_reflections" => {
            "Traces ray-traced reflections at full detail at every quality level. Sharper reflections in water and glass; costs some GPU time."
        }
        "fg_camera" => {
            "Camera data sent to DLSS Frame Generation. Projection avoids pan ghosting; Synced (GPU) uses render-frame matrices to reduce character warble; Real uses legacy CPU camera."
        }
        "ds_ps5_feel" => {
            "Uses PS5 engine and shake tuning on PlayStation DualSense controllers only. Auto leaves Xbox controllers on stock Xbox rumble."
        }
        "rt_gi_ultra" => {
            "Higher-quality ray-traced indirect light, the bounce lighting in shade and interiors. Costs GPU time and video memory, so it suits high-end cards."
        }
        "gi_steady" => {
            "Keeps lighting around moving vehicles for a few more frames. Can calm flicker, but leaves a dark trail behind cars when driving in the shade."
        }
        "rr_shimmer_filter" => {
            "Calms sparkling on shiny road, car and water surfaces while DLSS Ray Reconstruction is on. Makes fine highlights a little softer."
        }
        "rt_minimize" => {
            "Asks the graphics driver for smaller ray tracing data. How much it saves and what it costs in speed depend on the driver. Auto turns it on when the game has under 9 GB of video memory."
        }
        "traffic_density" => {
            "How many cars the game spawns, driving and parked. Lower takes load off the CPU."
        }
        "crowd_density" => {
            "How many pedestrians the game spawns. Lower takes load off the CPU in busy areas."
        }
        "draw_scale" => {
            "How far objects and grass are drawn. Lower takes load off the CPU. Below 100% small objects also disappear sooner."
        }
        "dlss_nr_preset" => {
            "The DLSS 5 render preset. Preset B is lighter and faster than Preset A."
        }
        "dlss_nr_auto_mask" => {
            "Finds people in the picture by itself, so that DLSS 5 Skin Detail applies to them."
        }
        "dlss_nr_skin" => {
            "Detail on people's skin, set apart from the rest of the picture. Needs DLSS 5 Auto Mask."
        }
        "dlss_nr_tone" => "How much DLSS 5 changes local light and contrast.",
        "dlss_nr_structure" => {
            "Fine surface detail DLSS 5 adds. It does not change the resolution."
        }
        "dlss_nr_intensity" => "How much of the DLSS 5 change is applied to the picture.",
        "dlss_nr_style" => {
            "Natural stays closest to the game's own light and colours. Standard and Cinematic add stronger contrast."
        }
        "dlss_nr_passes" => {
            "Runs DLSS 5 again on its own result. 2× and 3× deepen the look, and each extra pass costs GPU time and about 0.4 GB of video memory. Extra passes are left out while video memory is short, and cards with 8 GB or less always use 1×."
        }
        "dlss_nr_scale" => {
            "The part of each side of the picture DLSS 5 works at. 75% or 50% gives back FPS and video memory; the game's own detail stays, only the change DLSS 5 makes gets coarser."
        }
        _ => "",
    }
}

impl Row {
    fn new(source: SearchHit) -> Self {
        let (section, kind, when) = match source {
            SearchHit::Setting(def) => {
                let section = match def.tab {
                    Tab::Graphics if def.id == SettingId::StreamBudget => Section::PreLaunch,
                    Tab::Graphics => Section::Core,
                    Tab::Experimental
                        if matches!(def.id, SettingId::RrRaw | SettingId::FullReflections) =>
                    {
                        Section::Core
                    }
                    Tab::DisplayHdr => Section::Display,
                    Tab::Controls => Section::Controls,
                    Tab::OverlayHud => Section::Overlay,
                    Tab::Experimental => Section::Advanced,
                    Tab::PreLaunch => Section::PreLaunch,
                };
                let kind = match (def.id, def.kind) {
                    (SettingId::Monitor, _) => Kind::Monitor,
                    (SettingId::GraphicsPreset, _) => Kind::Preset,
                    (_, registry::Kind::Bool) => Kind::Toggle,
                    (_, registry::Kind::IntRange { max, .. }) if max > 10_000 => Kind::Text,
                    (
                        _,
                        registry::Kind::IntRange {
                            min,
                            max,
                            step,
                            unit,
                        },
                    ) => {
                        let min = if def.id == SettingId::FirstPersonFov {
                            min - 1
                        } else {
                            min
                        };
                        Kind::Slider {
                            min,
                            max,
                            step,
                            unit,
                        }
                    }
                    (_, registry::Kind::Text) => Kind::Text,
                    _ => Kind::Choice,
                };
                (section, kind, def.when)
            }
            SearchHit::RawBlock(raw) => (Section::Raw, Kind::Choice, raw.when),
        };
        let help = match when {
            When::Live => "Can be changed in F10 during play.",
            When::FrameReset => "Takes effect when the game resets the renderer.",
            When::Restart => "Takes effect on game restart.",
        };
        Self {
            source,
            key: source.key(),
            title: source.label(),
            about: about(source.key()),
            help,
            section,
            kind,
        }
    }

    pub(crate) fn listed(self) -> bool {
        self.key != "rr_rt_blend"
    }

    pub(crate) fn grants_addon(self) -> bool {
        matches!(
            self.source,
            SearchHit::Setting(def)
                if matches!(def.id, SettingId::UltimateEdition | SettingId::ViceCityPack)
        )
    }

    pub(crate) fn location(self) -> (&'static str, &'static str) {
        match self.source {
            SearchHit::Setting(def) => (def.section, def.key),
            SearchHit::RawBlock(raw) => ("raw_block", raw.key),
        }
    }

    pub(crate) fn default(self) -> &'static str {
        match self.source {
            SearchHit::Setting(def) => def.default,
            SearchHit::RawBlock(_) => "default",
        }
    }

    pub(crate) fn value(self, doc: &LmbDoc) -> String {
        let (section, key) = self.location();
        let Some(value) = doc.get(section, key) else {
            return self.default().into();
        };
        if matches!(self.kind, Kind::Toggle) {
            return if value.as_bool().unwrap_or(self.default() == "on") {
                "on"
            } else {
                "off"
            }
            .into();
        }
        if let LmbValue::Array(items) = value {
            return items
                .iter()
                .filter_map(LmbValue::as_str)
                .collect::<Vec<_>>()
                .join(", ");
        }
        value.scalar_text().unwrap_or_else(|| self.default().into())
    }

    #[cfg(test)]
    pub(crate) fn get(self, cfg: &LmbConfig) -> String {
        self.value(&cfg.document())
    }

    pub(crate) fn accepts(self, raw: &str) -> bool {
        match self.source {
            SearchHit::Setting(def) if def.id == SettingId::ExtraIds => valid_extra_ids(raw),
            SearchHit::Setting(def) => def.accepts(raw),
            SearchHit::RawBlock(raw_def) => raw == "default" || raw_def.accepts(raw),
        }
    }

    pub(crate) fn set(self, cfg: &mut LmbConfig, raw: &str) {
        if !self.accepts(raw) {
            return;
        }
        if matches!(self.source, SearchHit::Setting(def) if def.id == SettingId::ControlPreset)
            && raw != "custom"
        {
            cfg.apply_controls_preset(raw);
        }
        let (section, key) = self.location();
        cfg.edit_document(|doc| {
            let value = match self.source {
                SearchHit::Setting(def) if def.id == SettingId::ExtraIds => LmbValue::Array(
                    raw.split(',')
                        .map(str::trim)
                        .filter(|id| !id.is_empty())
                        .map(LmbValue::from)
                        .collect(),
                ),
                SearchHit::RawBlock(_) if raw == "default" => {
                    doc.remove(section, key);
                    return;
                }
                SearchHit::RawBlock(def) if def.kind == BlockKind::Bool => {
                    LmbValue::Bool(parse_tolerant_bool(raw).unwrap_or_default())
                }
                _ => raw.into(), // The shared migration normalizes the on-disk type.
            };
            doc.set(section, key, value);
        });
    }

    pub(crate) fn choices(self) -> Vec<(String, String)> {
        let tokens: Vec<String> = match self.source {
            SearchHit::Setting(def) => match def.kind {
                registry::Kind::Enum(values) => {
                    values.iter().map(|choice| choice.text.into()).collect()
                }
                registry::Kind::FloatStep { values } => values.iter().map(f64::to_string).collect(),
                registry::Kind::Bool => ["off".into(), "on".into()].into(),
                _ => vec![],
            },
            SearchHit::RawBlock(raw) => std::iter::once("default".into())
                .chain(raw.choices.iter().map(|choice| choice.text.into()))
                .collect(),
        };
        tokens
            .into_iter()
            .map(|token| {
                let label = self.label(&token);
                (token, label)
            })
            .collect()
    }

    pub(crate) fn label(self, raw: &str) -> String {
        if let Kind::Slider { unit, .. } = self.kind {
            return match (self.key, raw, unit) {
                ("first_person_fov", "0", _) => "Default".into(),
                ("frame_rate", "0", _) => "Uncapped".into(),
                ("hdr_peak_nits", "0", _) => "Auto (EDID)".into(),
                ("sync_interval", "0", _) => "Default".into(),
                (_, _, "fps") => format!("{raw} FPS"),
                (_, _, "") => raw.into(),
                (_, _, "%") => format!("{raw}%"),
                _ => format!("{raw} {unit}"),
            };
        }
        if self.key == "hdr_brightness"
            && let Ok(value) = raw.parse::<f64>()
        {
            return format!("{value:.2}×");
        }
        if self.key == "fg_backend"
            && let Some(backend) = FgBackend::from_token(raw)
        {
            return backend.label().into();
        }
        match raw {
            "vanilla" | "game" if self.key == "hdr_tonemap" => "Vanilla (Game)".into(),
            "projection" if self.key == "fg_camera" => "Projection (Default)".into(),
            "synced" if self.key == "fg_camera" => "Synced (GPU)".into(),
            "real" if self.key == "fg_camera" => "Real (CPU)".into(),
            "j" | "k" | "l" | "m" | "a" | "b"
                if matches!(self.key, "dlss_preset" | "dlss_nr_preset") =>
            {
                format!("Preset {}", raw.to_ascii_uppercase())
            }
            "perf" => "Performance".into(),
            "ultra-perf" => "Ultra Performance".into(),
            "steam_grip" => "Steam Right Grip".into(),
            "square_dpad_down" => "Square / X + D-Pad Down".into(),
            "renodrt" => "RenoDRT".into(),
            "renodx" => "RenoDX".into(),
            "psychov" => "PsychoV".into(),
            "frame_warp" => "Frame Warp (Exp.)".into(),
            "dlss" => "DLSS".into(),
            "fsr" => "FSR".into(),
            "xess" => "XeSS".into(),
            "dittosr" => "DittoSR".into(),
            "match_monitor" => "Match Monitor".into(),
            "auto_vrr" => "Auto VRR".into(),
            "nis" => "NIS".into(),
            "cas" => "CAS".into(),
            "fp8" | "fp16" => raw.to_ascii_uppercase(),
            raw if matches!(self.key, "fg_multiplier" | "dlss_nr_passes") && raw.ends_with('x') => {
                raw.replace('x', "×")
            }
            raw if self.key == "dlss_nr_scale" => format!("{raw}%"),
            raw if self.key == "resolution" => raw.replace('x', "×"),
            raw => raw
                .replace(['_', '-'], " ")
                .split_whitespace()
                .map(|word| {
                    let mut chars = word.chars();
                    chars.next().map_or_else(String::new, |c| {
                        c.to_uppercase().chain(chars).collect::<String>()
                    })
                })
                .collect::<Vec<_>>()
                .join(" "),
        }
    }
}

pub(crate) fn valid_extra_ids(text: &str) -> bool {
    text.trim().is_empty()
        || text.split(',').all(|id| {
            let id = id.trim();
            (4..=20).contains(&id.len()) && id.bytes().all(|ch| ch.is_ascii_alphanumeric())
        })
}

pub(crate) fn index(key: &str) -> usize {
    ROWS.iter()
        .position(|row| row.key == key)
        .unwrap_or_else(|| panic!("missing row {key}"))
}
