//! Subheadings that split each settings page into short, named groups.

use super::rows::{Row, Section};

/// The group order on each page. Rows keep their own order inside a group.
fn names(section: Section) -> &'static [&'static str] {
    match section {
        Section::Core => &[
            "Image Quality",
            "Ray Tracing",
            "Frame Generation",
            "World Detail",
            "Shadows and Lighting",
            "Camera Effects",
            "Memory",
        ],
        Section::Display => &["Screen", "Frame Rate", "HDR"],
        Section::Controls => &["Input", "DualSense"],
        Section::Overlay => &["Performance HUD", "Interface"],
        Section::Advanced => &["DLSS 5 Neural Rendering", "Rendering", "Fixes"],
        Section::PreLaunch => &["Start-up", "Memory", "Add-ons", "Updates"],
        Section::Raw => &[],
    }
}

fn place(section: Section, key: &str) -> usize {
    match section {
        Section::Core => match key {
            "ray_reconstruction" | "rr_raw" | "rr_mode" | "rt_ultra" | "rr_rt_blend"
            | "rt_minimize" | "full_reflections" => 1,
            "latency_mode" => 2,
            _ if key.starts_with("fg_") => 2,
            "texture_detail" | "texture_bias" | "aniso_16" | "view_distance" | "lod_scale"
            | "draw_scale" | "tree_tessellation" | "crowd_density" | "traffic_density" => 3,
            "soft_shadows"
            | "hair_tile_shadows"
            | "directional_shadow_quality"
            | "local_shadow_quality"
            | "volumetrics_quality"
            | "reflection_quality"
            | "water_quality" => 4,
            "motion_blur" | "motion_blur_scale" | "motion_blur_limit" | "depth_of_field"
            | "vignette" | "aim_vignette" | "heatwave" | "gamma" => 5,
            "card_budget" => 6,
            _ => 0,
        },
        Section::Display => match key {
            _ if key.starts_with("hdr") => 2,
            "frame_pacing" | "frame_rate" | "vsync" | "no_tearing" | "sync_interval"
            | "background_fps" => 1,
            _ => 0,
        },
        Section::Controls => usize::from(key.starts_with("ds_")),
        Section::Overlay => match key {
            "perf_overlay" | "perf_overlay_style" | "panel_corner" | "hud_specs" => 0,
            _ => 1,
        },
        Section::Advanced => match key {
            _ if key.starts_with("dlss_nr") => 0,
            "weather_fix"
            | "rain_fix"
            | "water_disturber_order"
            | "rr_shimmer_filter"
            | "gi_steady" => 2,
            _ => 1,
        },
        Section::PreLaunch => match key {
            "stream_budget" | "low_memory" | "vram_limit" | "ui_half" => 1,
            "ultimate_edition" | "vice_city_pack" | "extra_ids" => 2,
            "check_on_startup" | "channel" => 3,
            _ => 0,
        },
        Section::Raw => 0,
    }
}

/// Position and heading of a row's group, or `None` on ungrouped pages.
pub(crate) fn of(row: &Row) -> Option<(usize, &'static str)> {
    let at = place(row.section, row.key);
    names(row.section).get(at).map(|name| (at, *name))
}
