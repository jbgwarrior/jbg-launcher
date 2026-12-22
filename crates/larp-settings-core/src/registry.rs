//! Canonical setting locations and the exact layout of the title's settings block.

pub const BLOCK_SIZE: usize = 0x6F8;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Tab {
    Graphics,
    DisplayHdr,
    Controls,
    OverlayHud,
    Experimental,
    PreLaunch,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Tier {
    Standard,
    Experimental,
    RawBlock,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum When {
    Live,
    FrameReset,
    Restart,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Surface {
    Both,
    LauncherOnly,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SurfaceFilter {
    All,
    Launcher,
    F10,
}

/// Whether built-in graphics presets own and reset this setting (`Quality`) or
/// leave the user's personal hardware/UI/control choice intact (`UserPersonal`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PresetScope {
    Quality,
    UserPersonal,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Choice {
    pub text: &'static str,
    pub value: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Bool,
    Enum(&'static [Choice]),
    IntRange {
        min: i64,
        max: i64,
        step: i64,
        unit: &'static str,
    },
    FloatStep {
        values: &'static [f64],
    },
    Text,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BlockKind {
    Bool,
    U32,
    I32,
    F32,
    /// Consecutive width and height, each a u32.
    Resolution,
}

impl BlockKind {
    pub const fn size(self) -> usize {
        match self {
            Self::Bool => 1,
            Self::U32 | Self::I32 | Self::F32 => 4,
            Self::Resolution => 8,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Backend {
    GameBlock { offset: usize, kind: BlockKind },
    Engine(&'static str),
    LauncherOnly,
}

#[derive(Clone, Copy, Debug)]
pub struct SettingDef {
    pub id: SettingId,
    pub section: &'static str,
    pub key: &'static str,
    pub label: &'static str,
    pub tab: Tab,
    pub tier: Tier,
    pub when: When,
    pub surface: Surface,
    pub preset_scope: PresetScope,
    pub kind: Kind,
    /// "default" in a block choice means inherit the title's current preset.
    pub default: &'static str,
    pub backend: Backend,
}

#[derive(Clone, Copy, Debug)]
pub struct RawBlockDef {
    pub key: &'static str,
    pub label: &'static str,
    pub offset: usize,
    pub kind: BlockKind,
    pub choices: &'static [Choice],
    pub when: When,
}

const fn c(text: &'static str, value: f64) -> Choice {
    Choice { text, value }
}
const SWITCH: &[Choice] = &[c("off", 0.0), c("on", 1.0)];
const QUALITY: &[Choice] = &[
    c("low", 0.0),
    c("medium", 1.0),
    c("high", 2.0),
    c("ultra", 3.0),
];
const QUALITY_BVH: &[Choice] = &[
    c("low", 0.0),
    c("medium", 1.0),
    c("high", 2.0),
    c("ultra", 3.0),
    c("ultra+", 4.0),
];
const INHERITED_QUALITY: Kind = Kind::Enum(&[
    c("default", -1.0),
    c("low", 0.0),
    c("medium", 1.0),
    c("high", 2.0),
    c("ultra", 3.0),
]);
const LOD_SCALE: Kind = Kind::Enum(&[
    c("default", -1.0),
    c("0.25", 0.25),
    c("0.5", 0.5),
    c("0.75", 0.75),
    c("1", 1.0),
    c("1.5", 1.5),
    c("2", 2.0),
    c("4", 4.0),
]);

// Text choices use their token. Numeric codes are populated where writing a
// title field depends on the code rather than the token itself.
macro_rules! choices {
    ($($token:literal),+ $(,)?) => { Kind::Enum(&[$(c($token, 0.0)),+]) };
}
const fn int(min: i64, max: i64, step: i64, unit: &'static str) -> Kind {
    Kind::IntRange {
        min,
        max,
        step,
        unit,
    }
}
const fn floats(values: &'static [f64]) -> Kind {
    Kind::FloatStep { values }
}
const fn output_size(text: &'static str, width: u32, height: u32) -> Choice {
    c(text, (width as u64 * 65536 + height as u64) as f64)
}

const fn block(offset: usize, kind: BlockKind) -> Backend {
    Backend::GameBlock { offset, kind }
}

use Backend::Engine;
use BlockKind::{F32, I32, U32};

macro_rules! registry {
    ($($tab:ident / $tier:ident / $surface:ident {
        $($id:ident, $section:literal, $key:literal, $label:literal, $when:ident, $scope:ident, $kind:expr, $default:literal, $backend:expr;)*
    })*) => {
        #[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
        pub enum SettingId { $($($id,)*)* }

        pub const REGISTRY: &[SettingDef] = &[$($(SettingDef {
            id: SettingId::$id,
            section: $section,
            key: $key,
            label: $label,
            tab: Tab::$tab,
            tier: Tier::$tier,
            when: When::$when,
            surface: Surface::$surface,
            preset_scope: PresetScope::$scope,
            kind: $kind,
            default: $default,
            backend: $backend,
        },)*)*];
    };
}

registry! {
    Graphics / Standard / Both {
        GraphicsPreset, "meta", "profile", "Graphics Preset", Restart, UserPersonal, choices!("custom", "ps5_pro", "series_x", "series_s", "low_spec_8gb", "high_end_pc", "low-end", "performance", "restore"), "custom", Engine("graphics_preset");
        Upscaler, "graphics", "upscaler", "Upscaler", FrameReset, Quality, choices!("off", "dlss", "fsr", "dittosr", "xess"), "dlss", Engine("LARP_UPSCALER");
        UpscalerMode, "graphics", "upscaler_mode", "Upscaling Quality", FrameReset, Quality, choices!("native", "ultra-quality", "quality", "balanced", "perf", "ultra-perf"), "quality", Engine("LARP_UPSCALER_SCALE");
        DlssPreset, "graphics", "dlss_preset", "DLSS Model Preset", FrameReset, Quality, choices!("default", "j", "k", "l", "m"), "default", Engine("LARP_DLSS_PRESET");
        RayReconstruction, "graphics", "ray_reconstruction", "Ray Reconstruction", FrameReset, Quality, Kind::Bool, "off", Engine("LARP_UPSCALER");
        RrMode, "graphics", "rr_mode", "Ray Reconstruction Quality", FrameReset, Quality, choices!("default", "native", "quality", "balanced", "perf", "ultra-perf"), "default", Engine("LARP_DLSS_RR_SCALE");
        FgCamera, "graphics", "fg_camera", "FG Camera Mode", Restart, Quality, choices!("projection", "synced", "real"), "projection", Engine("LARP_FG_CAMERA");
        FgBackend, "graphics", "fg_backend", "Frame Generation Backend", Restart, Quality, choices!("auto", "off", "dlss_streamline", "dlss_ngx", "fsr", "xess", "mvfg"), "auto", Engine("LARP_FG_BACKEND");
        FgMultiplier, "graphics", "fg_multiplier", "Frame Generation Multiplier", FrameReset, Quality, choices!("off", "2x", "3x", "4x", "5x", "6x"), "off", Engine("LARP_FRAME_GENERATION");
        LatencyMode, "graphics", "latency_mode", "Latency Mode", Live, Quality, choices!("off", "reflex", "reflex_boost", "frame_warp"), "reflex", Engine("LARP_REFLEX");
        Sharpening, "graphics", "sharpening", "Sharpening", Live, Quality, floats(&[0.0, 0.1, 0.2, 0.3, 0.4, 0.5, 0.6, 0.7, 0.8, 0.9, 1.0]), "0", Engine("LARP_SHARPENING");
        SharpenMode, "graphics", "sharpen_mode", "Sharpening Mode", Live, Quality, choices!("nis", "cas"), "cas", Engine("LARP_SHARPEN_MODE");
        TextureDetail, "graphics", "texture_detail", "Texture Detail", Live, Quality, choices!("full", "1 level down", "2 levels down"), "full", Engine("LARP_TEXTURE_DETAIL");
        TextureBias, "graphics", "texture_bias", "Texture LOD Bias", Live, Quality, choices!("auto", "0", "0.25", "0.5", "0.75", "1", "1.25", "1.5", "2"), "auto", Engine("LARP_TEXTURE_BIAS");
        RtUltra, "graphics", "rt_ultra", "Ray Tracing Quality", Restart, Quality, choices!("off", "auto", "crisp", "max", "raw", "rr"), "off", Engine("LARP_RT_ULTRA");
        MotionBlur, "graphics", "motion_blur", "Motion Blur", FrameReset, UserPersonal, Kind::Bool, "on", block(0x56C, BlockKind::Bool);
        DepthOfField, "graphics", "depth_of_field", "Depth of Field", Live, UserPersonal, Kind::Bool, "on", Engine("LARP_DOF");
        Vignette, "graphics", "vignette", "Screen Vignette", Live, UserPersonal, Kind::Bool, "on", Engine("LARP_VIGNETTE");
        AimVignette, "graphics", "aim_vignette", "Aim Vignette", Restart, UserPersonal, Kind::Bool, "on", Engine("LARP_AIM_VIGNETTE");
        Heatwave, "graphics", "heatwave", "Heatwave", Restart, Quality, Kind::Bool, "on", Engine("LARP_SKIP_PIPELINES");
        ViewDistance, "graphics", "view_distance", "View Distance", Live, Quality, floats(&[0.75, 1.0, 1.25, 1.5]), "1", Engine("LARP_LOD_SCALE_DEFAULT");
        DrawScale, "graphics", "draw_scale", "Draw Distance", Live, UserPersonal, choices!("20%", "30%", "40%", "50%", "60%", "70%", "80%", "90%", "100%", "125%", "150%"), "100%", Engine("LARP_DRAW_SCALE");
        CrowdDensity, "graphics", "crowd_density", "Crowd Density", Live, UserPersonal, choices!("0%", "10%", "25%", "40%", "50%", "65%", "75%", "85%", "100%", "125%", "150%"), "100%", Engine("LARP_CROWD_DENSITY");
        TrafficDensity, "graphics", "traffic_density", "Traffic Density", Live, UserPersonal, choices!("0%", "10%", "25%", "40%", "50%", "65%", "75%", "85%", "100%", "125%", "150%"), "100%", Engine("LARP_TRAFFIC_DENSITY");
        SoftShadows, "graphics", "soft_shadows", "Soft Shadows", FrameReset, Quality, INHERITED_QUALITY, "default", block(0x5AC, I32);
        LodScale, "graphics", "lod_scale", "Object Detail Distance", Live, Quality, LOD_SCALE, "default", block(0x524, F32);
        Aniso16, "graphics", "aniso_16", "16× Anisotropic Filtering", Restart, Quality, Kind::Bool, "on", Engine("LARP_ANISO_16");
        FullReflections, "graphics", "full_reflections", "Full-Detail Reflections", Restart, Quality, Kind::Bool, "off", Engine("LARP_FULL_REFLECTIONS");
        HairTileShadows, "graphics", "hair_tile_shadows", "Hair Tile Shadows", Restart, Quality, Kind::Bool, "on", Engine("LARP_HAIR_TILE_SHADOWS");
        TreeTessellation, "graphics", "tree_tessellation", "Tree Tessellation", Restart, Quality, Kind::Bool, "off", block(0x5CC, BlockKind::Bool);
        RrRtBlend, "graphics", "rr_rt_blend", "RR Ray Tracing Blend", Restart, Quality, choices!("off"), "off", Engine("LARP_RR_RT_BLEND");
        DirectionalShadowQuality, "graphics", "directional_shadow_quality", "Sun Shadow Quality", FrameReset, Quality, INHERITED_QUALITY, "default", block(0x4A0, I32);
        LocalShadowQuality, "graphics", "local_shadow_quality", "Local Shadow Quality", FrameReset, Quality, INHERITED_QUALITY, "default", block(0x4B8, I32);
        VolumetricsQuality, "graphics", "volumetrics_quality", "Volumetrics Quality", Restart, Quality, INHERITED_QUALITY, "default", block(0x4D8, I32);
        ReflectionQuality, "graphics", "reflection_quality", "Reflection Quality", FrameReset, Quality, INHERITED_QUALITY, "default", block(0x4C4, I32);
        WaterQuality, "graphics", "water_quality", "Water Quality", Restart, Quality, INHERITED_QUALITY, "default", block(0x4DC, I32);
        CardBudget, "graphics", "card_budget", "Video Memory Budget", Restart, UserPersonal, int(0, 65536, 1, "MB"), "0", Engine("--card-budget");
        ScalingMode, "graphics", "scaling_mode", "Title Render Scale", FrameReset, Quality, Kind::Enum(&[c("default", -1.0), c("1/1", 0.0), c("1/2", 1.0), c("2/3", 2.0), c("3/4", 3.0), c("4/5", 4.0), c("5/6", 5.0), c("7/8", 6.0), c("9/10", 7.0), c("11/12", 8.0), c("14/15", 9.0), c("29/30", 10.0)]), "default", block(0x594, I32);
        Taa, "graphics", "taa", "Temporal Anti-Aliasing", FrameReset, Quality, Kind::Enum(&[c("default", -1.0), c("0", 0.0), c("1", 1.0), c("2", 2.0)]), "default", block(0x4CC, I32);
        Gamma, "display", "gamma", "Gamma", Live, UserPersonal, int(0, 30, 1, ""), "15", block(0x490, U32);
        StreamBudget, "graphics", "stream_budget", "Texture Streaming Budget", Restart, Quality, int(0, 65536, 1, "MB"), "0", Engine("--stream-budget");
        MotionBlurScale, "graphics", "motion_blur_scale", "Motion Blur Strength", Live, UserPersonal, floats(&[0.25, 0.5, 0.75, 1.0, 1.5, 2.0]), "1", block(0x574, F32);
        MotionBlurLimit, "graphics", "motion_blur_limit", "Motion Blur Limit", Live, Quality, floats(&[4.0, 8.0, 12.0, 16.0, 24.0, 32.0]), "16", block(0x570, F32);
    }
    DisplayHdr / Standard / Both {
        Resolution, "display", "resolution", "Resolution", Restart, UserPersonal, Kind::Enum(&[c("match_monitor", -1.0), output_size("5120x2160", 5120, 2160), output_size("3840x2160", 3840, 2160), output_size("5120x1440", 5120, 1440), output_size("3840x1600", 3840, 1600), output_size("3440x1440", 3440, 1440), output_size("2560x1600", 2560, 1600), output_size("2560x1440", 2560, 1440), output_size("2560x1080", 2560, 1080), output_size("1920x1200", 1920, 1200), output_size("1920x1080", 1920, 1080), output_size("1664x936", 1664, 936), output_size("1280x720", 1280, 720)]), "match_monitor", block(0x654, BlockKind::Resolution);
        WindowMode, "display", "window_mode", "Window Mode", Live, UserPersonal, choices!("borderless", "fullscreen", "windowed"), "borderless", Engine("LARP_DISPLAY_MODE");
        FramePacing, "display", "frame_pacing", "Frame Pacing", Restart, UserPersonal, choices!("manual", "auto_vrr"), "manual", Engine("LARP_FRAME_PACING");
        FrameRate, "display", "frame_rate", "Frame Rate Cap", Live, UserPersonal, int(0, 1000, 1, "fps"), "0", block(0x660, U32);
        Vsync, "display", "vsync", "VSync", Live, UserPersonal, Kind::Bool, "off", Engine("LARP_VSYNC");
        NoTearing, "display", "no_tearing", "Disable Tearing", Restart, UserPersonal, Kind::Bool, "off", Engine("LARP_NO_TEARING");
        SyncInterval, "display", "sync_interval", "Sync Interval", FrameReset, UserPersonal, int(0, 4, 1, "refreshes"), "0", block(0x664, U32);
        BackgroundFps, "display", "background_fps", "Background FPS", Live, UserPersonal, int(0, 240, 1, "fps"), "30", Engine("LARP_UNFOCUSED_FPS");
        Hdr, "display", "hdr", "HDR Output", Restart, UserPersonal, Kind::Bool, "off", Engine("LARP_HDR");
        HdrAuto, "display", "hdr_auto", "Automatic HDR Detection", Restart, UserPersonal, Kind::Bool, "on", Engine("LARP_HDR_AUTO");
        HdrTonemap, "display", "hdr_tonemap", "HDR Tone Mapping", Live, UserPersonal, choices!("vanilla", "off", "renodrt", "renodx", "psychov", "aces", "dice", "reinhard"), "vanilla", Engine("LARP_HDR_TONEMAP");
        HdrPeakNits, "display", "hdr_peak_nits", "HDR Peak Brightness", Live, UserPersonal, int(0, 10000, 1, "nits"), "0", Engine("LARP_HDR_PEAK_NITS");
        HdrPaperWhite, "display", "hdr_paper_white", "HDR Paper White", Live, UserPersonal, int(80, 500, 1, "nits"), "203", Engine("LARP_HDR_PAPER_WHITE");
        HdrBrightness, "display", "hdr_brightness", "HDR Brightness", Live, UserPersonal, floats(&[0.25, 0.5, 0.55, 0.60, 0.65, 0.70, 0.75, 0.80, 0.85, 0.90, 0.95, 1.0, 1.05, 1.10, 1.15, 1.20, 1.25, 1.30, 1.35, 1.40, 1.45, 1.50, 1.55, 1.60, 1.65, 1.70, 1.75, 1.80, 1.85, 1.90, 1.95, 2.0, 2.5, 3.0, 4.0]), "1", Engine("LARP_HDR_BRIGHTNESS");
    }
    Controls / Standard / Both {
        KbmEnabled, "controls", "kbm_enabled", "Keyboard and Mouse", Live, UserPersonal, Kind::Bool, "on", Engine("LARP_CONTROLS");
        KeyboardDriving, "controls", "keyboard_driving", "Keyboard Driving", Live, UserPersonal, Kind::Bool, "off", Engine("keyboard_driving");
        MixedInput, "controls", "mixed_input", "Mixed Input", Restart, UserPersonal, Kind::Bool, "on", Engine("LARP_MIXED_INPUT");
        Prompts, "controls", "prompts", "Button Prompts", Live, UserPersonal, choices!("auto", "xbox", "playstation", "steam", "keys"), "auto", Engine("LARP_PROMPTS");
        ControlPreset, "controls", "preset", "Keyboard and Mouse Preset", Live, UserPersonal, choices!("default", "classic", "vodka", "custom"), "default", Engine("control_preset");
        FirstPerson, "controls", "first_person", "First Person", Live, UserPersonal, Kind::Bool, "off", Engine("first_person");
        PadFirstPerson, "controls", "pad_first_person", "First-Person Shortcut", Live, UserPersonal, choices!("square_dpad_down", "off", "stick_clicks", "steam_grip"), "off", Engine("LARP_PAD_FIRST_PERSON");
        DsHaptics, "controls", "ds_haptics", "DualSense Haptics", Live, UserPersonal, Kind::Bool, "on", Engine("LARP_DS_HAPTICS");
        DsPs5Feel, "controls", "ds_ps5_feel", "DualSense PS5 Feel", Restart, UserPersonal, choices!("auto", "on", "off"), "auto", Engine("LARP_DS_PS5_FEEL");
        DsHapticsGain, "controls", "ds_haptics_gain", "DualSense Haptics Gain", Live, UserPersonal, int(-12, 12, 1, "dB"), "0", Engine("LARP_HAPTICS_GAIN_DB");
        DsTriggers, "controls", "ds_triggers", "DualSense Adaptive Triggers", Live, UserPersonal, Kind::Bool, "on", Engine("LARP_DS_TRIGGERS");
        DsTriggerStrength, "controls", "ds_trigger_strength", "DualSense Trigger Strength", Live, UserPersonal, int(0, 100, 1, "%"), "100", Engine("LARP_DS_TRIGGER_STRENGTH");
        DsTriggerRumble, "controls", "ds_trigger_rumble", "DualSense Trigger Rumble", Live, UserPersonal, Kind::Bool, "on", Engine("LARP_DS_TRIGGER_RUMBLE");
        DsSpeaker, "controls", "ds_speaker", "DualSense Speaker", Restart, UserPersonal, Kind::Bool, "on", Engine("LARP_DS_SPEAKER");
        DsSpeakerGain, "controls", "ds_speaker_gain", "DualSense Speaker Gain", Live, UserPersonal, int(-12, 12, 1, "dB"), "0", Engine("LARP_DS_SPEAKER_GAIN_DB");
        DsPoliceRadio, "controls", "ds_police_radio", "DualSense Police Radio", Live, UserPersonal, Kind::Bool, "on", Engine("LARP_DS_POLICE_RADIO");
        DsLightbar, "controls", "ds_lightbar", "DualSense Lightbar", Live, UserPersonal, Kind::Bool, "on", Engine("LARP_DS_LIGHTBAR");
        DsTouchpadMap, "controls", "ds_touchpad_map", "DualSense Touchpad Map", Live, UserPersonal, Kind::Bool, "on", Engine("LARP_DS_TOUCHPAD_MAP");
    }
    OverlayHud / Standard / Both {
        PerfOverlay, "ui", "perf_overlay", "Performance HUD", Live, UserPersonal, choices!("off", "mini", "medium"), "mini", Engine("LARP_PERF_OVERLAY");
        PerfOverlayStyle, "ui", "perf_overlay_style", "FPS Monitor Style", Live, UserPersonal, choices!("modern", "classic"), "modern", Engine("LARP_PERF_OVERLAY_STYLE");
        PanelCorner, "ui", "panel_corner", "HUD Corner", Live, UserPersonal, choices!("top-left", "top-center", "top-right", "bottom-left", "bottom-right"), "top-right", Engine("LARP_PANEL_CORNER");
        HudSpecs, "ui", "hud_specs", "HUD Hardware Specs", Live, UserPersonal, Kind::Bool, "off", Engine("LARP_HUD_SPECS");
        ShaderToast, "ui", "shader_toast", "Shader Notification", Live, UserPersonal, Kind::Bool, "on", Engine("LARP_SHADER_TOAST");
        ReduceMotion, "ui", "reduce_motion", "Reduce Motion", Live, UserPersonal, Kind::Bool, "off", Engine("reduce_motion");
        BootHint, "ui", "boot_hint", "Startup Shortcut Hint", Live, UserPersonal, Kind::Bool, "on", Engine("boot_hint");
        PadChord, "ui", "pad_chord", "Controller Overlay Shortcut", Live, UserPersonal, Kind::Bool, "on", Engine("LARP_OVERLAY_PAD_CHORD");
        AchievementsEnabled, "achievements", "enabled", "Achievements", Live, UserPersonal, Kind::Bool, "on", Engine("achievements_enabled");
    }
    Experimental / Experimental / Both {
        DlssNr, "graphics", "dlss_nr", "DLSS 5 Neural Rendering", Restart, Quality, Kind::Bool, "off", Engine("LARP_DLSS_NR");
        DlssNrIntensity, "graphics", "dlss_nr_intensity", "DLSS 5 Strength", Live, Quality, int(0, 100, 1, "%"), "100", Engine("LARP_DLSS_NR_INTENSITY");
        DlssNrStructure, "graphics", "dlss_nr_structure", "DLSS 5 Detail", Live, Quality, int(0, 100, 1, "%"), "50", Engine("LARP_DLSS_NR_STRUCTURE");
        DlssNrTone, "graphics", "dlss_nr_tone", "DLSS 5 Local Tone", Live, Quality, int(0, 100, 1, "%"), "50", Engine("LARP_DLSS_NR_TONE");
        DlssNrSkin, "graphics", "dlss_nr_skin", "DLSS 5 Skin Detail", Live, Quality, int(0, 100, 1, "%"), "50", Engine("LARP_DLSS_NR_SKIN");
        DlssNrBuild, "graphics", "dlss_nr_build", "DLSS 5 Model Build", Restart, Quality, choices!("auto", "fp8", "fp16"), "auto", Engine("LARP_DLSS_NR_BUILD");
        DlssNrScale, "graphics", "dlss_nr_scale", "DLSS 5 Resolution", Restart, UserPersonal, choices!("100", "75", "50", "25"), "100", Engine("LARP_DLSS_NR_SCALE");
        DlssNrPasses, "graphics", "dlss_nr_passes", "DLSS 5 Passes", Restart, UserPersonal, choices!("1x", "2x", "3x"), "1x", Engine("LARP_DLSS_NR_PASSES");
        DlssNrStyle, "graphics", "dlss_nr_style", "DLSS 5 Style", Live, UserPersonal, choices!("natural", "standard", "cinematic"), "cinematic", Engine("LARP_DLSS_NR_MODEL");
        DlssNrAutoMask, "graphics", "dlss_nr_auto_mask", "DLSS 5 Auto Mask", Live, UserPersonal, Kind::Bool, "on", Engine("LARP_DLSS_NR_AUTOMASK");
        DlssNrPreset, "graphics", "dlss_nr_preset", "DLSS 5 Preset", Restart, UserPersonal, choices!("auto", "a", "b"), "b", Engine("LARP_DLSS_NR_PRESET");
        RtMinimize, "graphics", "rt_minimize", "RT Memory Saver", Restart, UserPersonal, choices!("auto", "on", "off"), "auto", Engine("LARP_RT_MINIMIZE");
        RrShimmerFilter, "graphics", "rr_shimmer_filter", "Shiny Surface Shimmer Filter", Restart, UserPersonal, Kind::Bool, "on", Engine("LARP_RR_TOKSVIG");
        GiSteady, "graphics", "gi_steady", "Steady Vehicle Shadows", Restart, UserPersonal, Kind::Bool, "off", Engine("LARP_GI_STEADY");
        RtGiUltra, "graphics", "rt_gi_ultra", "Ultra Ray-Traced GI", Restart, Quality, Kind::Bool, "off", Engine("LARP_RT_GI_ULTRA");
        RrRaw, "graphics", "rr_raw", "Beer RR (Raw Reflections)", Restart, Quality, Kind::Bool, "off", Engine("LARP_RR_RAW");
        FrameWarpWithFg, "graphics", "frame_warp_with_fg", "Allow Frame Warp with Frame Generation", Restart, Quality, Kind::Bool, "off", Engine("LARP_FRAME_WARP_WITH_FG");
        MfgUnlocker, "graphics", "mfg_unlocker", "MFG Unlocker", Restart, Quality, choices!("auto", "off"), "auto", Engine("LARP_MFG_UNLOCKER");
        FirstPersonFov, "controls", "first_person_fov", "First-Person FOV (Experimental)", Live, UserPersonal, int(60, 120, 1, "°"), "0", Engine("first_person_fov");
        WeatherFix, "graphics", "weather_fix", "Weather Fix", Restart, Quality, Kind::Bool, "on", Engine("LARP_WEATHER_FIX");
        RainFix, "graphics", "rain_fix", "Rain Fix", Live, Quality, Kind::Bool, "on", Engine("LARP_RAIN_FIX");
        WaterDisturberOrder, "graphics", "water_disturber_order", "Water Disturber Order", Restart, Quality, Kind::Bool, "on", Engine("LARP_WATER_DISTURBER_ORDER");
    }
    PreLaunch / Standard / LauncherOnly {
        Console, "meta", "console", "Console Base Profile", Restart, Quality, choices!("series-x", "series-s"), "series-x", Backend::LauncherOnly;
        Monitor, "display", "monitor", "Monitor", Restart, UserPersonal, Kind::Text, "primary", Backend::LauncherOnly;
        Movies, "graphics", "movies", "Startup Movies", Restart, UserPersonal, choices!("intro", "all", "off"), "intro", Backend::LauncherOnly;
        UltimateEdition, "addons", "ultimate_edition", "Ultimate Edition", Restart, UserPersonal, Kind::Bool, "off", Backend::LauncherOnly;
        ViceCityPack, "addons", "vice_city_pack", "Vice City Pack", Restart, UserPersonal, Kind::Bool, "off", Backend::LauncherOnly;
        ExtraIds, "addons", "extra_ids", "Other Add-on IDs", Restart, UserPersonal, Kind::Text, "", Backend::LauncherOnly;
        LowMemory, "graphics", "low_memory", "Memory Mode", Restart, Quality, choices!("auto", "on", "off"), "auto", Backend::LauncherOnly;
        PrewarmTier, "graphics", "prewarm_tier", "Shader Prewarm", Restart, UserPersonal, choices!("full", "essential", "fast", "off"), "full", Backend::LauncherOnly;
        VramLimit, "graphics", "vram_limit", "VRAM Cap", Live, Quality, choices!("off", "50", "55", "60", "65", "70", "75", "80", "85", "90", "95"), "off", Engine("LARP_CARD_BUDGET_PERCENT");
        ShaderReplace, "graphics", "shader_replace", "Shader Replacements", Restart, UserPersonal, choices!("auto", "on", "off"), "auto", Backend::LauncherOnly;
        UiHalf, "graphics", "ui_half", "HUD and UI Resolution", Restart, Quality, choices!("default", "off"), "default", Backend::LauncherOnly;
        CheckUpdates, "updates", "check_on_startup", "Check for Updates", Restart, UserPersonal, Kind::Bool, "on", Backend::LauncherOnly;
        UpdateChannel, "updates", "channel", "Update Channel", Restart, UserPersonal, choices!("auto", "stable", "experimental"), "auto", Backend::LauncherOnly;
    }
}

/// A field that waits for the next start: its effect while the title runs is not established.
const fn raw(
    key: &'static str,
    label: &'static str,
    offset: usize,
    kind: BlockKind,
    choices: &'static [Choice],
) -> RawBlockDef {
    RawBlockDef {
        key,
        label,
        offset,
        kind,
        choices,
        when: When::Restart,
    }
}

/// A distance scale the title reads as it draws; no pool is made at its size.
const fn raw_live(
    key: &'static str,
    label: &'static str,
    offset: usize,
    kind: BlockKind,
    choices: &'static [Choice],
) -> RawBlockDef {
    RawBlockDef {
        key,
        label,
        offset,
        kind,
        choices,
        when: When::Live,
    }
}

/// A field of the title's own restart list: its frame reset makes the pools and targets again.
const fn raw_reset(
    key: &'static str,
    label: &'static str,
    offset: usize,
    kind: BlockKind,
    choices: &'static [Choice],
) -> RawBlockDef {
    RawBlockDef {
        key,
        label,
        offset,
        kind,
        choices,
        when: When::FrameReset,
    }
}

/// The remaining untested title fields, in title block order.
#[rustfmt::skip]
pub const RAW_BLOCK_REGISTRY: &[RawBlockDef] = &[
    raw_reset("ambient_lighting_quality", "Ambient Lighting Quality", 0x494, I32, QUALITY),
    raw("desired_fps", "Desired Frame Rate", 0x49c, U32, &[c("30", 30.0), c("40", 40.0), c("60", 60.0)]),
    raw("global_illumination_quality", "Global Illumination Quality", 0x4a8, I32, QUALITY),
    raw("graphics_quality_preset", "Graphics Quality Preset", 0x4ac, F32, &[c("0", 0.0), c("1", 1.0), c("2", 2.0), c("3", 3.0)]),
    raw("lighting_quality", "Lighting Quality", 0x4b4, I32, QUALITY),
    raw_reset("mirror_quality", "Mirror Quality", 0x4bc, I32, QUALITY),
    raw("particle_quality", "Particle Quality", 0x4c0, I32, QUALITY),
    raw_reset("subsurface_scatter_quality", "Subsurface Scattering", 0x4c8, I32, QUALITY),
    raw("tessellation", "Tessellation", 0x4d0, I32, QUALITY),
    raw("texture_quality", "Texture Quality", 0x4d4, I32, QUALITY),
    raw("async_compute_enabled", "Asynchronous Compute", 0x4f0, BlockKind::Bool, SWITCH),
    raw("alpha_transmission", "Light Through Thin Surfaces", 0x4f4, I32, QUALITY),
    raw("bvh_quality", "Ray-Tracing Structure Quality", 0x4f8, I32, QUALITY_BVH),
    raw("damage_models_enabled", "Damage Models", 0x4fc, BlockKind::Bool, SWITCH),
    raw("decal_quality", "Decal Quality", 0x500, I32, QUALITY),
    raw_reset("decoration_resolution_shift", "Decoration Texture Shift", 0x504, I32, &[c("0", 0.0), c("1", 1.0), c("2", 2.0), c("3", 3.0)]),
    raw_reset("deepsurface_quality", "Deep Surface Quality", 0x508, I32, QUALITY),
    raw("directional_screen_space_shadow_quality", "Sun Screen-Space Shadows", 0x50c, F32, &[c("0", 0.0), c("1", 1.0), c("2", 2.0), c("3", 3.0)]),
    raw("fur_display_quality", "Fur Display Quality", 0x514, I32, QUALITY),
    raw_live("grass_lod", "Grass Detail Distance", 0x518, F32, &[c("0.25", 0.25), c("0.5", 0.5), c("0.75", 0.75), c("1", 1.0), c("1.5", 1.5), c("2", 2.0), c("4", 4.0)]),
    raw("hair_gpu_memory_budget", "Hair Memory Budget", 0x51c, I32, QUALITY),
    raw("hair_simulation_quality", "Hair Simulation Quality", 0x520, I32, QUALITY),
    raw_live("tex_lod_scale_global", "Texture Distance, All", 0x528, F32, &[c("0.25", 0.25), c("0.5", 0.5), c("0.75", 0.75), c("1", 1.0), c("1.5", 1.5), c("2", 2.0), c("4", 4.0)]),
    raw_live("tex_lod_scale_mat_high", "Texture Distance, High Mat.", 0x52c, F32, &[c("0.0625", 0.0625), c("0.125", 0.125), c("0.1875", 0.1875), c("0.25", 0.25), c("0.375", 0.375), c("0.5", 0.5), c("1", 1.0)]),
    raw_live("tex_lod_scale_mat_med", "Texture Distance, Medium Mat.", 0x530, F32, &[c("0.125", 0.125), c("0.25", 0.25), c("0.375", 0.375), c("0.5", 0.5), c("0.75", 0.75), c("1", 1.0), c("2", 2.0)]),
    raw_live("tex_lod_scale_mat_low", "Texture Distance, Low Mat.", 0x534, F32, &[c("0.25", 0.25), c("0.5", 0.5), c("0.75", 0.75), c("1", 1.0), c("1.5", 1.5), c("2", 2.0), c("4", 4.0)]),
    raw_live("tex_lod_scale_buildings", "Texture Distance, Buildings", 0x538, F32, &[c("0.25", 0.25), c("0.5", 0.5), c("0.75", 0.75), c("1", 1.0), c("1.5", 1.5), c("2", 2.0), c("4", 4.0)]),
    raw_live("tex_lod_scale_objects", "Texture Distance, Objects", 0x53c, F32, &[c("0.25", 0.25), c("0.5", 0.5), c("0.75", 0.75), c("1", 1.0), c("1.5", 1.5), c("2", 2.0), c("4", 4.0)]),
    raw_live("tex_lod_scale_hd", "Texture Distance, HD Models", 0x540, F32, &[c("0.25", 0.25), c("0.5", 0.5), c("0.75", 0.75), c("1", 1.0), c("1.5", 1.5), c("2", 2.0), c("4", 4.0)]),
    raw_live("tex_lod_scale_orphan_hd", "Texture Distance, Lone HD", 0x544, F32, &[c("0.25", 0.25), c("0.5", 0.5), c("0.75", 0.75), c("1", 1.0), c("1.5", 1.5), c("2", 2.0), c("4", 4.0)]),
    raw_live("tex_lod_scale_lod", "Texture Distance, Distant", 0x548, F32, &[c("0.5", 0.5), c("1", 1.0), c("1.5", 1.5), c("2", 2.0), c("3", 3.0), c("4", 4.0), c("8", 8.0)]),
    raw_live("tex_lod_scale_slod1", "Texture Distance, Far 1", 0x54c, F32, &[c("1", 1.0), c("2", 2.0), c("3", 3.0), c("4", 4.0), c("6", 6.0), c("8", 8.0), c("16", 16.0)]),
    raw_live("tex_lod_scale_slod2", "Texture Distance, Far 2", 0x550, F32, &[c("2", 2.0), c("4", 4.0), c("6", 6.0), c("8", 8.0), c("12", 12.0), c("16", 16.0), c("32", 32.0)]),
    raw_live("tex_lod_scale_slod3", "Texture Distance, Far 3", 0x554, F32, &[c("4", 4.0), c("8", 8.0), c("12", 12.0), c("16", 16.0), c("24", 24.0), c("32", 32.0), c("64", 64.0)]),
    raw_live("tex_lod_scale_slod4", "Texture Distance, Far 4", 0x558, F32, &[c("8", 8.0), c("16", 16.0), c("24", 24.0), c("32", 32.0), c("48", 48.0), c("64", 64.0), c("128", 128.0)]),
    raw_live("small_cull_threshold", "Small Object Cull Size", 0x55c, F32, &[c("0", 0.0), c("0.5", 0.5), c("1", 1.0), c("2", 2.0), c("4", 4.0)]),
    raw("max_tex_upgrades_per_frame", "Texture Upgrades a Frame", 0x560, I32, &[c("1", 1.0), c("2", 2.0), c("5", 5.0), c("10", 10.0), c("20", 20.0), c("40", 40.0)]),
    raw("texture_streaming_quality", "Texture Streaming Quality", 0x564, I32, QUALITY),
    raw("lens_flares_screen_res_div_exponent", "Lens Flare Resolution Shift", 0x568, I32, &[c("0", 0.0), c("1", 1.0), c("2", 2.0), c("3", 3.0), c("4", 4.0)]),
    raw_reset("particle_lighting_quality", "Particle Lighting Quality", 0x578, I32, QUALITY),
    raw("ped_max_texture_quality", "People Texture Limit", 0x57c, I32, QUALITY),
    raw("ped_prop_max_texture_quality", "People Props Texture Limit", 0x580, I32, QUALITY),
    raw("pom_quality", "Parallax Occlusion Quality", 0x584, I32, QUALITY),
    raw("rt_directional_shadows", "Ray-Traced Sun Shadows", 0x588, I32, QUALITY),
    raw("rt_local_shadows", "Ray-Traced Local Shadows", 0x58c, I32, QUALITY),
    raw("rt_lod_light_shadows", "Ray-Traced Distant Lights", 0x590, BlockKind::Bool, SWITCH),
    raw("rt_dynamic_shadows", "Ray-Traced Moving Shadows", 0x591, BlockKind::Bool, SWITCH),
    raw("shadow_alpha_shadow_quality", "See-Through Shadow Quality", 0x59c, I32, QUALITY),
    raw("shadow_alpha_tinted_shadows", "Tinted See-Through Shadows", 0x5a0, BlockKind::Bool, SWITCH),
    raw("shadow_grass_shadows", "Grass Shadows", 0x5a4, I32, QUALITY),
    raw("shadow_long_shadows", "Long Shadows", 0x5a8, BlockKind::Bool, SWITCH),
    raw("shadow_particle_shadows", "Particle Shadows", 0x5a9, BlockKind::Bool, SWITCH),
    raw("sharpen_intensity", "Sharpening Strength (Adv.)", 0x5b4, F32, &[c("0", 0.0), c("0.25", 0.25), c("0.5", 0.5), c("0.75", 0.75), c("1", 1.0), c("1.25", 1.25), c("1.5", 1.5), c("2", 2.0)]),
    raw("ssro_sample_count", "Screen-Space Samples", 0x5b8, I32, &[c("1", 1.0), c("2", 2.0), c("4", 4.0), c("8", 8.0)]),
    raw("transfer_queues_enabled", "Transfer Queues", 0x5c4, BlockKind::Bool, SWITCH),
    raw("tree_quality", "Tree Quality", 0x5c8, I32, QUALITY),
    raw("imposter_quality", "Imposter Quality", 0x5d0, I32, QUALITY),
    raw_live("vehicle_lod_bias", "Vehicle Detail Bias", 0x5d4, F32, &[c("-1", -1.0), c("-0.5", -0.5), c("0", 0.0), c("0.5", 0.5), c("1", 1.0)]),
    raw("vehicle_max_texture_quality", "Vehicle Texture Limit", 0x5d8, I32, QUALITY),
    raw("vehicle_hd_count", "High-Detail Vehicles", 0x5dc, I32, &[c("0", 0.0), c("1", 1.0), c("2", 2.0), c("3", 3.0), c("4", 4.0), c("6", 6.0), c("8", 8.0)]),
    raw_reset("volumetrics_lighting_quality", "Volumetric Lighting Quality", 0x5e0, I32, QUALITY),
    raw_reset("volumetrics_raymarch_quality", "Volumetric Ray-March Quality", 0x5e4, I32, QUALITY),
    raw_reset("volumetrics_raymarch_resolution_unclamped", "Volumetric Full Resolution", 0x5e8, BlockKind::Bool, SWITCH),
    raw_reset("water_lighting_quality", "Water Lighting Quality", 0x5ec, I32, QUALITY),
    raw("water_reflection_res_x", "Water Reflection Width", 0x5f0, I32, &[c("256", 256.0), c("512", 512.0), c("1024", 1024.0), c("2048", 2048.0)]),
    raw("water_reflection_res_y", "Water Reflection Height", 0x5f4, I32, &[c("128", 128.0), c("256", 256.0), c("512", 512.0), c("1024", 1024.0)]),
    raw("water_reflection_ssr", "Water Screen-Space Reflection", 0x5f8, BlockKind::Bool, SWITCH),
    raw_reset("water_simulation_quality", "Water Simulation Quality", 0x604, I32, QUALITY),
    raw("water_surface_wave_sim_quality", "Water Wave Simulation", 0x608, I32, QUALITY),
    raw("water_tessellation_quality", "Water Tessellation", 0x60c, I32, QUALITY),
    raw("weapon_max_texture_quality", "Weapon Texture Limit", 0x610, I32, QUALITY),
    raw("world_height_shadow_quality", "Height-Map Shadow Quality", 0x614, F32, &[c("0", 0.0), c("1", 1.0), c("2", 2.0), c("3", 3.0)]),
    raw("map_msaa", "Map Multisampling", 0x618, BlockKind::Bool, SWITCH),
    raw("vrs_enabled", "Variable-Rate Shading", 0x619, BlockKind::Bool, SWITCH),
    raw("timecycle_quality", "Time-of-Day Quality", 0x61c, I32, QUALITY),
    raw("manual_mip_bias", "Texture Level Bias", 0x620, F32, &[c("-2", -2.0), c("-1", -1.0), c("-0.5", -0.5), c("0", 0.0), c("0.5", 0.5), c("1", 1.0)]),
];

impl SettingDef {
    /// Accepts the textual form of a TOML scalar. A zero FOV inherits the title's camera.
    pub fn accepts(&self, value: &str) -> bool {
        if self.id == SettingId::FirstPersonFov && value == "0" {
            return true;
        }
        self.kind.accepts(value)
    }
}

impl Kind {
    pub fn accepts(self, value: &str) -> bool {
        match self {
            Self::Bool => crate::toml::parse_tolerant_bool(value).is_some(),
            Self::Enum(choices) => matches_choice(choices, value),
            Self::IntRange { min, max, step, .. } => value
                .parse::<i64>()
                .is_ok_and(|number| (min..=max).contains(&number) && (number - min) % step == 0),
            Self::FloatStep { values } => value
                .parse::<f64>()
                .is_ok_and(|number| values.iter().any(|allowed| (number - allowed).abs() < 1e-6)),
            Self::Text => true,
        }
    }
}

impl RawBlockDef {
    pub fn accepts(&self, value: &str) -> bool {
        if self.kind == BlockKind::Bool {
            return Kind::Bool.accepts(value);
        }
        matches_choice(self.choices, value)
    }
}

fn matches_choice(choices: &[Choice], value: &str) -> bool {
    choices.iter().any(|choice| {
        choice.text.eq_ignore_ascii_case(value)
            || choice
                .text
                .parse::<f64>()
                .ok()
                .is_some_and(|choice| value.parse::<f64>().is_ok_and(|value| value == choice))
    })
}

pub fn setting(id: SettingId) -> &'static SettingDef {
    &REGISTRY[id as usize]
}

#[derive(Clone, Copy, Debug)]
pub enum SearchHit {
    Setting(&'static SettingDef),
    RawBlock(&'static RawBlockDef),
}

impl SearchHit {
    pub fn key(self) -> &'static str {
        match self {
            Self::Setting(def) => def.key,
            Self::RawBlock(def) => def.key,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Setting(def) => def.label,
            Self::RawBlock(def) => def.label,
        }
    }

    pub fn tier(self) -> Tier {
        match self {
            Self::Setting(def) => def.tier,
            Self::RawBlock(_) => Tier::RawBlock,
        }
    }
}

/// Match all query words against the setting's name, canonical key and label.
pub fn search_settings(query: &str, include_raw: bool, surface: SurfaceFilter) -> Vec<SearchHit> {
    let query = query
        .trim()
        .trim_start_matches('/')
        .replace(['_', '-'], " ")
        .to_lowercase();
    let standard = REGISTRY
        .iter()
        .filter(|def| surface != SurfaceFilter::F10 || def.surface == Surface::Both)
        .map(SearchHit::Setting);
    let raw = RAW_BLOCK_REGISTRY
        .iter()
        .filter(|_| include_raw)
        .map(SearchHit::RawBlock);
    standard
        .chain(raw)
        .filter(|hit| {
            let searchable = match hit {
                SearchHit::Setting(def) => {
                    format!("{:?} {} {} {}", def.id, def.key, def.label, def.section)
                }
                SearchHit::RawBlock(def) => format!("{} {} raw_block", def.key, def.label),
            }
            .replace(['_', '-'], " ")
            .to_lowercase();
            query
                .split_whitespace()
                .all(|term| searchable.contains(term))
        })
        .collect()
}
