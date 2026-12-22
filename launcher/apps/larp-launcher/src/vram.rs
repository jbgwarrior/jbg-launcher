//! VRAM usage estimator and "Trim to Fit" planner for `lmb.toml`.
//!
//! Originally reconstructed from the private patched `larp-launcher.exe` binary
//! (`apps/larp-launcher/src/vram.rs`), then recalibrated against recorded RTX 4070 Ti
//! (`11996 MiB`) sessions from Dec 21, 2026 (`logs\play.log.err`,
//! `play.log.err.prev`, and the bug-report archives in `reports\`).
//!
//! Provenance labels used in comments below:
//! - **[Measured]**: directly observed in `vram_minute_summary`, 5-second card-memory
//!   telemetry, `alias_pool_layout`, or `nr::present` logs on Dec 21, 2026.
//! - **[Fitted]**: calibrated to match the recorded Dec 21, 2026 RTX 4070 Ti 1440p
//!   sessions (not an independent out-of-sample test).
//! - **[Estimated]**: engineering estimate / unmeasured split (in particular, the
//!   split between `local_shadow_quality` and `volumetrics_lighting_quality` is NOT
//!   measured; only their combined ultra delta of ~2000 MiB was observed alongside a
//!   newer engine build and mods).
//! - **[VODKA v0.9]**: verified against or adopted from VODKA v0.9's multi-GPU
//!   calibrated model (`vodka-src/launcher/src/vram-model.json`,
//!   `vodka-src/crates/larp-gpu/src/vram.rs`, and `vodka-src/launcher/src/budget.ts`),
//!   tested across 8–24 GiB NVIDIA and AMD GPUs.
//! - **[Recovered]**: carried over from the patched `larp-launcher.exe` binary where
//!   no new measurements contradicted it (resolution/upscaling slopes, Series S and
//!   <10 GiB bases, Ray Reconstruction / DLSS 5 NR / FG / Frame Warp formulas, Fit
//!   thresholds, and `±0.3 GiB` display spread).
//!
//! Omissions relative to the patched binary (no file I/O, pure function of
//! `(doc, dedicated_mib, is_amd)`):
//! - No `logs/vram-run.json` runtime calibration offset (`0 MiB`).
//! - `rt_minimize`, `crowd_density`, and `traffic_density` are read safely with defaults
//!   and contribute `0 MiB` (not measured; `rt_minimize = "auto"` resolved to off in logs).

use larp_settings_core::registry::REGISTRY;
use larp_settings_core::toml::{LmbDoc, LmbValue, parse_tolerant_bool};

/// Minimum dedicated VRAM (MiB) required to produce an estimate.
/// [Recovered] `0x140183817` (`< 2048 MiB`, including `0`, returns `None`).
const MIN_KNOWN_VRAM_MIB: i64 = 2048;

/// Threshold separating low-VRAM (< 10 GiB) and high-VRAM (>= 10 GiB) pools.
/// [Recovered] `0x14017BDB3` / `0x140183941` (`0x2800` = `10240 MiB`).
const HIGH_VRAM_THRESHOLD_MIB: i64 = 10_240;

/// Minimum card VRAM (MiB) at which `dlss_nr_passes` > 1x is considered.
/// [VODKA v0.9] `allows_neural_stacking` (`dedicated_bytes > 8 << 30`, i.e. > 8192 MiB):
/// 8 GiB cards stay at 1x while 10+ GiB cards allow 2x/3x stacking.
const NR_MULTI_PASS_MIN_CARD_MIB: i64 = 8_193;

/// Default output pixel count when `[display].resolution` is missing or `"match_monitor"`.
/// [Recovered] `0x1401838EA` (`2_073_600.0` = 1920 × 1080).
const DEFAULT_PIXELS: f64 = 2_073_600.0;

/// 1080p reference megapixels (`1920 * 1080 / 1_000_000`).
/// [Recovered] `0x140779B78` (`-2.0736`) and `0x140779BB0` (`2.0736`).
const REF_1080P_MP: f64 = 2.0736;

/// 720p reference megapixels (`1280 * 720 / 1_000_000`).
/// [Recovered] `0x140779B90` (`-0.9216`).
const REF_720P_MP: f64 = 0.9216;

/// Display half-spread around the point estimate (`±0.3 GiB`).
/// [Recovered] `0x140779BE0` (`-0.3`) and `0x140779BE8` (`0.3`).
const HALF_SPREAD_GIB: f32 = 0.3;

/// Over-budget tolerance (`150 MiB`). [Recovered] `0x140183E05` (`0x96`).
const OVER_TOLERANCE_MIB: i64 = 150;
const OVER_TOLERANCE_GIB: f32 = OVER_TOLERANCE_MIB as f32 / 1024.0;

/// Minimum tight-fit headroom (`384 MiB`). [Recovered] `0x140183E29` (`0x180`).
const TIGHT_MIN_MARGIN_MIB: i64 = 384;
const TIGHT_MIN_MARGIN_GIB: f32 = TIGHT_MIN_MARGIN_MIB as f32 / 1024.0;

/// Ordered "Trim to Fit" candidate changes (least visible loss first).
///
/// Base ladder [Recovered] from `.rdata` at `0x1407822A8`, extended to try
/// `raw_block.volumetrics_lighting_quality = "high"` and
/// `graphics.local_shadow_quality = "high"` before lowering `dlss_nr_scale` to 50,
/// `texture_detail`, or `upscaler_mode`. Every value is accepted by the launcher
/// settings registry (`larp-settings-core/src/registry.rs`).
const TRIM_LADDER: &[(&str, &str, &str)] = &[
    ("graphics", "dlss_nr_passes", "2x"),
    ("graphics", "dlss_nr_passes", "1x"),
    ("graphics", "dlss_nr_scale", "75"),
    ("raw_block", "volumetrics_lighting_quality", "high"),
    ("graphics", "local_shadow_quality", "high"),
    ("graphics", "dlss_nr_scale", "50"),
    ("graphics", "texture_detail", "1 level down"),
    ("graphics", "texture_detail", "2 levels down"),
    ("graphics", "upscaler_mode", "balanced"),
    ("graphics", "upscaler_mode", "perf"),
    ("graphics", "dlss_nr", "off"),
    ("graphics", "ray_reconstruction", "off"),
    ("graphics", "fg_multiplier", "off"),
];

#[derive(Clone, Debug, PartialEq)]
pub struct Estimate {
    pub low_gib: f32,
    pub high_gib: f32,
    pub budget_gib: f32,
    /// Largest positive contributors in GiB, sorted descending.
    pub parts: Vec<(&'static str, f32)>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Fit {
    Fits,
    Tight,
    Over,
}

impl Estimate {
    /// Classify whether the estimated usage fits within `budget_gib`.
    ///
    /// Thresholds [Recovered] from `0x140183DFE..0x140183E3B`:
    /// - `Over` when `mid >= budget + 150 MiB`
    /// - `Tight` when `mid + max(budget / 16, 384 MiB) >= budget`
    /// - `Fits` otherwise
    pub fn fit(&self) -> Fit {
        let mid_gib = if self.low_gib == 0.0 && self.high_gib < 2.0 * HALF_SPREAD_GIB {
            (self.high_gib - HALF_SPREAD_GIB).max(0.0)
        } else {
            0.5 * (self.low_gib + self.high_gib)
        };
        if mid_gib >= self.budget_gib + OVER_TOLERANCE_GIB {
            Fit::Over
        } else if mid_gib + (self.budget_gib / 16.0).max(TIGHT_MIN_MARGIN_GIB) >= self.budget_gib {
            Fit::Tight
        } else {
            Fit::Fits
        }
    }
}

/// Estimate VRAM demand ("wants") for `doc` on a GPU with `dedicated_mib` MiB of
/// dedicated VRAM (defaulting to non-AMD / NVIDIA vendor behavior).
///
/// Use [`estimate_for_gpu`] when GPU vendor identity is known so AMD cards include
/// the AMD driver overhead (`260`/`120 MiB`) and ignore NVIDIA-only features.
pub fn estimate(doc: &LmbDoc, dedicated_mib: usize) -> Option<Estimate> {
    estimate_for_gpu(doc, dedicated_mib, false)
}

/// Estimate VRAM demand ("wants") for `doc` on a GPU with `dedicated_mib` MiB of
/// dedicated VRAM and explicit AMD vendor flag `is_amd`. When demand exceeds budget,
/// the engine throttles streamed textures at runtime so live usage can read lower
/// than the unthrottled demand estimated here.
///
/// Parameter integer type matches `discover::Hardware::dedicated_mib: Option<usize>`
/// (callers pass `hw.dedicated_mib.unwrap_or(0)`). Returns `None` when VRAM is unknown
/// (`0` or `< 2048 MiB`).
pub fn estimate_for_gpu(doc: &LmbDoc, dedicated_mib: usize, is_amd: bool) -> Option<Estimate> {
    let card_mib = i64::try_from(dedicated_mib).ok()?;
    if card_mib < MIN_KNOWN_VRAM_MIB {
        return None;
    }

    let budget_mib = compute_budget_mib(doc, card_mib);
    let (total_mib, parts_mib) = estimate_mib(doc, card_mib, budget_mib, is_amd);

    let mid_gib = (total_mib.max(0) as f32) / 1024.0;
    let low_gib = (mid_gib - HALF_SPREAD_GIB).max(0.0);
    let high_gib = mid_gib + HALF_SPREAD_GIB;
    let budget_gib = (budget_mib.max(0) as f32) / 1024.0;
    let parts = parts_mib
        .into_iter()
        .map(|(label, mib)| (label, mib as f32 / 1024.0))
        .collect();

    Some(Estimate {
        low_gib,
        high_gib,
        budget_gib,
        parts,
    })
}

/// Suggest setting changes `(section, key, new_value)` in least-visible-loss order
/// to bring an over-budget configuration within VRAM budget (non-AMD / NVIDIA default).
///
/// Use [`trim_to_fit_for_gpu`] when GPU vendor identity is known.
pub fn trim_to_fit(
    doc: &LmbDoc,
    dedicated_mib: usize,
) -> Vec<(&'static str, &'static str, String)> {
    trim_to_fit_for_gpu(doc, dedicated_mib, false)
}

/// Suggest setting changes `(section, key, new_value)` in least-visible-loss order
/// to bring an over-budget configuration within VRAM budget for the detected GPU vendor.
///
/// Returns an empty `Vec` if VRAM is unknown, the configuration already fits (not `Fit::Over`),
/// or no candidate setting lowers the estimate.
pub fn trim_to_fit_for_gpu(
    doc: &LmbDoc,
    dedicated_mib: usize,
    is_amd: bool,
) -> Vec<(&'static str, &'static str, String)> {
    let Ok(card_mib) = i64::try_from(dedicated_mib) else {
        return Vec::new();
    };
    if card_mib < MIN_KNOWN_VRAM_MIB {
        return Vec::new();
    }

    let budget_mib = compute_budget_mib(doc, card_mib);
    let mut working = doc.clone();
    let (mut current_mib, _) = estimate_mib(&working, card_mib, budget_mib, is_amd);
    if current_mib < budget_mib + OVER_TOLERANCE_MIB {
        return Vec::new();
    }

    let mut changes: Vec<(&'static str, &'static str, String)> = Vec::new();
    for &(section, key, val) in TRIM_LADDER {
        if current_mib < budget_mib + OVER_TOLERANCE_MIB {
            break;
        }
        let mut candidate = working.clone();
        candidate.set(section, key, val);
        let (next_mib, _) = estimate_mib(&candidate, card_mib, budget_mib, is_amd);
        if next_mib < current_mib {
            // Deduplicate earlier steps on the same key [Recovered] (0x14018401C..0x14018413E).
            changes.retain(|&(s, k, _)| !(s == section && k == key));
            changes.push((section, key, val.to_owned()));
            working = candidate;
            current_mib = next_mib;
        }
    }

    changes
}

/// Compute usable VRAM budget in MiB from dedicated card VRAM and optional caps.
fn compute_budget_mib(doc: &LmbDoc, card_mib: i64) -> i64 {
    // [VODKA v0.9] Unified 12% WDDM/driver reserve clamped to 960..=1600 MiB across all
    // card tiers (source: `vodka-src/launcher/src/vram-model.json`: reserve_percent=12,
    // reserve_min=960, reserve_max=1600; same for NVIDIA and AMD, with AMD driver overhead
    // modeled separately on the base game footprint).
    // Replaces the prior split 12% / 11.5% formula, removing a 50 MiB discontinuity at
    // 10240 MiB, keeping 8/16/24 GiB budgets identical (7209 / 14776 / 22964 MiB), and
    // landing at 10557 MiB on the 11996 MiB RTX 4070 Ti (within 8 MiB of the Dec 21
    // 20:18 PST WDDM low of 10565 MiB and 65 MiB of its 10622 MiB median).
    let reserve = (card_mib.saturating_mul(12) / 100).clamp(960, 1600);
    let mut budget = card_mib.saturating_sub(reserve).max(0);

    // Optional percentage cap via [graphics].vram_limit [Recovered] (0x1401839D0..0x140183B92).
    let vram_limit = read_setting_lower(doc, "graphics", "vram_limit");
    if let Ok(pct) = vram_limit.trim_end_matches('%').parse::<i64>()
        && (1..=100).contains(&pct)
    {
        let cap = card_mib.saturating_mul(pct) / 100;
        if cap < budget {
            budget = cap;
        }
    }

    // Optional explicit MiB cap via [graphics].card_budget [Recovered] (0x140183BAB..0x140183D31).
    let card_budget = read_setting_lower(doc, "graphics", "card_budget");
    if let Ok(cb) = card_budget.parse::<i64>()
        && cb > 0
        && cb < budget
    {
        budget = cb;
    }

    budget
}

/// Core MiB estimator: structure [Recovered] from `0x14017B9D0..0x14017CD02`,
/// recalibrated against Dec 21, 2026 RTX 4070 Ti sessions and audited against
/// VODKA v0.9 (`vodka-src/launcher/src/vram-model.json` & `crates/larp-gpu/src/vram.rs`).
fn estimate_mib(
    doc: &LmbDoc,
    card_mib: i64,
    budget_mib: i64,
    is_amd: bool,
) -> (i64, Vec<(&'static str, i64)>) {
    let high_vram = budget_mib >= HIGH_VRAM_THRESHOLD_MIB;
    let is_series_x = read_setting_lower(doc, "meta", "console") != "series-s";

    let pixels = parse_resolution_pixels(doc);
    let mp = pixels / 1_000_000.0;
    let mp_delta = mp - REF_1080P_MP;

    // Determine render scale and whether Ray Reconstruction is active.
    // Accept both "dlss" (v0.8.1 TOML) and legacy "dlss-rr" (older bug-report TOMLs).
    // [VODKA v0.9] Ray Reconstruction is NVIDIA-only; ignore on AMD even if present in TOML.
    let upscaler = read_setting_lower(doc, "graphics", "upscaler");
    let (scale, rr_active) = if upscaler == "off" {
        let scaling = read_setting_lower(doc, "graphics", "scaling_mode");
        (parse_fraction(&scaling).unwrap_or(0.5), false)
    } else if !is_amd
        && matches!(upscaler.as_str(), "dlss" | "dlss-rr")
        && read_bool(doc, "graphics", "ray_reconstruction")
    {
        let rr_mode = read_setting_lower(doc, "graphics", "rr_mode");
        let s = upscaler_scale(&rr_mode)
            .or_else(|| upscaler_scale(&read_setting_lower(doc, "graphics", "upscaler_mode")))
            .unwrap_or(2.0 / 3.0);
        (s, true)
    } else {
        let mode = read_setting_lower(doc, "graphics", "upscaler_mode");
        (upscaler_scale(&mode).unwrap_or(2.0 / 3.0), false)
    };

    // Output resolution delta from 1080p [Recovered] (0x14017BCD5..0x14017BD30).
    let res_mib = clamp_i64((105.0 * mp_delta).round(), -120, 2000);

    // Internal render-resolution delta from 720p [Recovered] (0x14017BD34..0x14017BD8B).
    let internal_mp = mp * scale * scale;
    let scale_mib = clamp_i64(((internal_mp - REF_720P_MP) * 260.0).round(), -180, 3000);

    // Base game footprint by console profile and VRAM tier:
    // - (high_vram, series-x): 8000 MiB [Fitted] to Dec 21 RTX 4070 Ti sessions (9137/9327 MiB
    //   with LARP_ALIAS_SHARE=1 and 10747/10770 MiB without; was 8350 [Recovered]).
    //   NOTE: VODKA v0.9 (`vram-model.json`) uses `7200 MiB` without an alias-share offset,
    //   which under-predicts the JBG Dec 21 sessions by 550–810 MiB and would drop
    //   `high_vram + LARP_ALIAS_SHARE=1` below the 6100 MiB low-VRAM floor. Keep 8000 MiB
    //   until validated on 16/24 GiB hardware.
    // - Other three tiers (`6150`, `6100`, `5650`): [VODKA v0.9] exact match to
    //   `vram-model.json` (`series_s: [5650, 6150]`, `series_x[0]: 6100`).
    let mut game_mib: i64 = match (high_vram, is_series_x) {
        (true, true) => 8000,
        (true, false) => 6150,
        (false, true) => 6100,
        (false, false) => 5650,
    };

    // Fold any negative resolution or upscaling deltas into "Game" [Recovered].
    if res_mib < 0 {
        game_mib += res_mib;
    }
    if scale_mib < 0 {
        game_mib += scale_mib;
    }

    // [VODKA v0.9] AMD RDNA driver VRAM overhead (source: `vodka-src/launcher/src/vram-model.json`
    // `"amd": [260, 120]`, `crates/larp-gpu/src/vram.rs:289-291`): +260 MiB on <10 GiB budgets,
    // +120 MiB on >=10 GiB budgets.
    if is_amd {
        game_mib += if high_vram { 120 } else { 260 };
    }

    // Texture detail reduction [VODKA v0.9] exact match (`texture_one: [150, 320]`,
    // `texture_two: [250, 560]`).
    // [Measured] Switching 1 level down -> full in the 17:33 PST session added ~255 MiB
    // to streamed textures (close enough to -320 MiB to keep unchanged).
    let tex_detail = read_setting_lower(doc, "graphics", "texture_detail");
    let tex_delta = match tex_detail.as_str() {
        "1 level down" => {
            if high_vram {
                -320
            } else {
                -150
            }
        }
        "2 levels down" => {
            if high_vram {
                -560
            } else {
                -250
            }
        }
        _ => 0,
    };
    game_mib += tex_delta;

    // Heap alias sharing override on >= 10 GiB budgets [Recovered] (0x14017BEBF..0x14017BF56).
    // [Measured] `alias_pool_layout` logged `saved_mib=1364..1367` on Series X (fixed guest
    // alias pool of ~603 members; does NOT scale with host GPU VRAM size per `poolheap.rs`).
    // On <10 GiB budgets `cardmem::share_pool()` enables alias sharing automatically (already
    // baked into the low-VRAM bases). On Series S high-VRAM, cap savings at 500 MiB
    // (`series_s[1] - series_s[0]` = 6150 - 5650, matching `poolheap.rs`'s ~500–600 MiB Series S
    // savings) so high-VRAM Series S never undercuts low-VRAM Series S.
    if high_vram
        && doc
            .get("overrides", "LARP_ALIAS_SHARE")
            .and_then(LmbValue::scalar_text)
            .is_some_and(|v| v.trim() == "1")
    {
        game_mib -= if is_series_x { 1400 } else { 500 };
    }

    // Explicit texture streaming budget adjustment [VODKA v0.9] (`auto_stream_mib` in
    // `crates/larp-gpu/src/vram.rs:205-221`): physical >= 10 GiB keeps the console auto pool
    // (`6236` / `3977 MiB`) even under a lower `card_budget` cap; < 10 GiB uses `min(budget/2, 3600)`.
    let stream_budget_str = read_setting_lower(doc, "graphics", "stream_budget");
    if let Ok(sb) = stream_budget_str.parse::<i64>()
        && sb > 0
    {
        let default_sb = if card_mib >= HIGH_VRAM_THRESHOLD_MIB {
            if is_series_x { 6236 } else { 3977 }
        } else {
            (budget_mib / 2).min(3600)
        };
        let delta = ((sb.saturating_sub(default_sb)).saturating_mul(30) / 100).clamp(-500, 1200);
        game_mib += delta;
    }

    // Read other new keys safely with defaults; no measured VRAM weight (0 MiB).
    let _rt_minimize = read_setting_with_fallback(doc, "graphics", "rt_minimize", "auto");
    let _crowd_density = read_setting_with_fallback(doc, "graphics", "crowd_density", "100%");
    let _traffic_density = read_setting_with_fallback(doc, "graphics", "traffic_density", "100%");

    // Shared resolution bonus for Ray Reconstruction and Frame Generation [Recovered].
    let res_bonus = clamp_i64((45.0 * mp_delta).round(), 0, i64::MAX);

    let mut parts: Vec<(&'static str, i64)> = vec![
        ("Game", game_mib),
        ("Resolution", res_mib),
        ("Upscaling quality", scale_mib),
    ];

    // Local shadows & volumetric lighting:
    // - [Measured] Moving BOTH `local_shadow_quality` and `volumetrics_lighting_quality` from
    //   medium (17:33 PST) to ultra (20:18 PST) coincided with `textures_used_mib` jumping from
    //   1412–1454 MiB to 3285–3426 MiB (+~1900–2000 MiB). (Newer engine build and mods also
    //   differed between those two runs, so attribution is medium confidence.)
    // - [Estimated] The split between shadows and volumetrics is NOT measured:
    //   `local_shadow_quality`: low/medium/default = 0, high = +250, ultra = +1500 MiB
    //   `volumetrics_lighting_quality`: low/medium = 0, high = +75, ultra = +500 MiB
    //   Their high-tier sum (+325 MiB) also fits the 15:59 and 16:45 report sessions.
    let local_shadow_mib: i64 =
        match read_setting_lower(doc, "graphics", "local_shadow_quality").as_str() {
            "high" => 250,
            "ultra" => 1500,
            _ => 0,
        };
    if local_shadow_mib > 0 {
        parts.push(("Local shadows", local_shadow_mib));
    }

    let vol_lighting_mib: i64 =
        match read_setting_lower(doc, "raw_block", "volumetrics_lighting_quality").as_str() {
            "high" => 75,
            "ultra" => 500,
            _ => 0,
        };
    if vol_lighting_mib > 0 {
        parts.push(("Volumetric lighting", vol_lighting_mib));
    }

    // Draw distance (`[graphics].draw_scale`):
    // - [Measured / Fitted] Raising `draw_scale` from 100% to 150% at 04:22:21 UTC grew
    //   geometry from 1396–1416 to 1612–1844 MiB (~+430 MiB peak) and RT from 200–253 to
    //   221–350 MiB (~+100 MiB), with minute-summary total usage rising ~+400–500 MiB
    //   (location also changed). Fitted anchors: <=100% -> 0, 125% -> +150, 150% -> +450 MiB.
    let draw_scale_mib = draw_scale_extra_mib(doc);
    if draw_scale_mib > 0 {
        parts.push(("Draw distance", draw_scale_mib));
    }

    // Ray tracing & vehicles (formerly "Extra detail"):
    // Triggered by Series X + ultra/ultra+ BVH + ultra vehicle textures [VODKA v0.9].
    // `1100 / 950 MiB` matches `vodka-src/launcher/src/vram-model.json` `"pro": [950, 1100]`
    // identically and fits the Dec 21 recorded sessions (`rt_used_mib` alone is 200–356 MiB,
    // 440 MiB peak; the remainder covers ultra vehicle textures and detail pools).
    if is_series_x {
        let bvh = read_setting_lower(doc, "raw_block", "bvh_quality");
        let veh = read_setting_lower(doc, "raw_block", "vehicle_max_texture_quality");
        if bvh.starts_with("ultra") && veh == "ultra" {
            let extra_mib = if high_vram { 1100 } else { 950 };
            parts.push(("Ray tracing and vehicles", extra_mib));
        }
    }

    // Ray Reconstruction [VODKA v0.9] exact match (`"rr": [310, 490]`, `"feature_rate": 45`).
    // [Measured] `vram_feature_creation feature="ray_reconstruction"` delta was 468 MiB in the
    // 17:33 PST session (1264 MiB during world-start burst in 20:18 PST).
    if rr_active {
        let rr_base = if high_vram { 490 } else { 310 };
        parts.push(("Ray Reconstruction", rr_base + res_bonus));
    }

    // Frame generation [VODKA v0.9] exact match (`"fg": [290, 340, 390]`, `"alternate_generator": 45`).
    // [Measured] Engine-side `frame_gen_used_mib` was 98–102 MiB plus driver/SDK residual.
    // On AMD, an imported DLSS FG preference falls back to FSR 2x (`290 + 45`, per VODKA v0.9).
    let fg_mult = read_setting_lower(doc, "graphics", "fg_multiplier");
    let fg_backend = read_setting_lower(doc, "graphics", "fg_backend");
    let fg_active = !fg_mult.is_empty() && fg_mult != "off" && fg_backend != "off";
    if fg_active {
        let amd_dlss_fallback = is_amd && matches!(fg_backend.as_str(), "" | "auto" | "dlss");
        let fg_base: i64 = if amd_dlss_fallback {
            290
        } else {
            match fg_mult.as_str() {
                "2x" => 290,
                "3x" => 340,
                _ => 390,
            }
        };
        let backend_extra: i64 =
            if amd_dlss_fallback || matches!(fg_backend.as_str(), "fsr" | "xess" | "mvfg") {
                45
            } else {
                0
            };
        parts.push(("Frame generation", fg_base + backend_extra + res_bonus));
    }

    // Frame Warp [VODKA v0.9] exact match (`"warp": 310`, `"warp_with_fg": 90`, `"warp_rate": 25`).
    // NVIDIA-only; skipped on AMD even if present in `lmb.toml`.
    if !is_amd && read_setting_lower(doc, "graphics", "latency_mode") == "frame_warp" {
        let fw_base: i64 = if fg_active { 90 } else { 310 };
        let fw_res = clamp_i64((25.0 * mp_delta).round(), 0, i64::MAX);
        parts.push(("Frame Warp", fw_base + fw_res));
    }

    // DLSS 5 Neural Rendering: per-pass formula [VODKA v0.9] exact match
    // (`neural_base=260`, `neural_rate=160`, `output_pixels=2073600` in `vram-model.json` and
    // `crates/larp-gpu/src/vram.rs:179`). Multi-pass stacking (2x/3x) adds one shared RGBA8
    // working ping surface (`ceil(work_pixels * 4 / 1048576)` MiB, per `vram.rs:339-342` and
    // `dlss/nr.rs:902-907`). NVIDIA-only; skipped on AMD.
    // [Measured] In the 20:18 PST session, `asked=2` was refused down to `passes=1` for
    // insufficient free card memory (`larp_gpu::nr::present`). We therefore always count the
    // first pass when enabled, and only count extra passes (2nd / 3rd) when each additional
    // pass (plus the shared ping buffer on pass 2) fits within `budget_mib`.
    if !is_amd && read_bool(doc, "graphics", "dlss_nr") {
        let scale_str = read_setting_with_fallback(doc, "graphics", "dlss_nr_scale", "100");
        let nr_scale = scale_str
            .trim_end_matches('%')
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite() && *v > 0.0)
            .map_or(1.0, |v| (v / 100.0).clamp(0.1, 2.0));

        let asked_passes: i64 =
            match read_setting_with_fallback(doc, "graphics", "dlss_nr_passes", "1x").as_str() {
                "2x" if card_mib >= NR_MULTI_PASS_MIN_CARD_MIB => 2,
                "3x" if card_mib >= NR_MULTI_PASS_MIN_CARD_MIB => 3,
                _ => 1,
            };

        let work_pixels = pixels * nr_scale * nr_scale;
        let scaled_mp = (mp * 160.0 / REF_1080P_MP * nr_scale * nr_scale).round();
        let per_pass = 260 + clamp_i64(scaled_mp, 0, i64::MAX);
        let ping_mib = clamp_i64((work_pixels * 4.0 / 1_048_576.0).ceil(), 0, i64::MAX);

        let other_positive: i64 = parts.iter().filter(|&&(_, m)| m > 0).map(|&(_, m)| m).sum();
        let mut running = other_positive.saturating_add(per_pass);
        let mut effective_passes = 1i64;
        while effective_passes < asked_passes {
            let extra = if effective_passes == 1 {
                per_pass.saturating_add(ping_mib)
            } else {
                per_pass
            };
            if running.saturating_add(extra) <= budget_mib {
                running = running.saturating_add(extra);
                effective_passes += 1;
            } else {
                break;
            }
        }
        let nr_total = effective_passes
            .saturating_mul(per_pass)
            .saturating_add(if effective_passes > 1 { ping_mib } else { 0 });
        parts.push(("DLSS 5 NR", nr_total));
    }

    // Retain strictly positive parts, sort largest-first, and sum [Recovered].
    parts.retain(|&(_, mib)| mib > 0);
    parts.sort_by(|a, b| b.1.cmp(&a.1));
    let total_mib = parts.iter().map(|&(_, mib)| mib).sum();

    (total_mib, parts)
}

/// Extra MiB for `[graphics].draw_scale` above 100%.
/// [Measured / Fitted] Anchors: <=100% -> 0, 125% -> 150, 150% -> 450 MiB.
fn draw_scale_extra_mib(doc: &LmbDoc) -> i64 {
    let raw = read_setting_with_fallback(doc, "graphics", "draw_scale", "100%");
    let pct = raw
        .trim_end_matches('%')
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite() && *v > 0.0)
        .unwrap_or(100.0)
        .clamp(0.0, 200.0);
    if pct <= 100.0 {
        0
    } else if pct <= 125.0 {
        clamp_i64(((pct - 100.0) * 6.0).round(), 0, 150)
    } else {
        clamp_i64((150.0 + (pct - 125.0) * 12.0).round(), 150, 1050)
    }
}

/// Map upscaler quality token to linear resolution scale factor.
/// [Recovered] `0x140183320..0x14018341A`.
fn upscaler_scale(mode: &str) -> Option<f64> {
    match mode {
        "native" => Some(1.0),
        "ultra-quality" => Some(0.77),
        "quality" => Some(2.0 / 3.0),
        "balanced" => Some(0.58),
        "perf" => Some(0.5),
        "ultra-perf" => Some(1.0 / 3.0),
        _ => None,
    }
}

fn parse_fraction(s: &str) -> Option<f64> {
    let (num, den) = s.split_once('/')?;
    let n = num.trim().parse::<f64>().ok()?;
    let d = den.trim().parse::<f64>().ok()?;
    if n.is_finite() && d.is_finite() && n > 0.0 && d > 0.0 {
        Some(n / d)
    } else {
        None
    }
}

fn parse_resolution_pixels(doc: &LmbDoc) -> f64 {
    let res = read_setting_lower(doc, "display", "resolution");
    if let Some((w_str, h_str)) = res.split_once('x')
        && let (Ok(w), Ok(h)) = (w_str.trim().parse::<u32>(), h_str.trim().parse::<u32>())
        && w > 0
        && h > 0
    {
        return (w as f64) * (h as f64);
    }
    DEFAULT_PIXELS
}

fn registry_default(section: &str, key: &str) -> &'static str {
    REGISTRY
        .iter()
        .find(|def| def.section == section && def.key == key)
        .map_or("", |def| def.default)
}

fn read_setting_lower(doc: &LmbDoc, section: &str, key: &str) -> String {
    let raw = doc
        .get(section, key)
        .and_then(LmbValue::scalar_text)
        .unwrap_or_else(|| registry_default(section, key).to_owned());
    raw.trim().to_ascii_lowercase()
}

fn read_setting_with_fallback(doc: &LmbDoc, section: &str, key: &str, fallback: &str) -> String {
    let val = read_setting_lower(doc, section, key);
    if val.is_empty() {
        fallback.to_ascii_lowercase()
    } else {
        val
    }
}

fn read_bool(doc: &LmbDoc, section: &str, key: &str) -> bool {
    if let Some(val) = doc.get(section, key) {
        if let Some(b) = val.as_bool() {
            return b;
        }
    }
    parse_tolerant_bool(registry_default(section, key)).unwrap_or(false)
}

fn clamp_i64(val: f64, min: i64, max: i64) -> i64 {
    if !val.is_finite() {
        return 0;
    }
    let clamped = val.clamp(min as f64, max as f64);
    clamped as i64
}

#[cfg(test)]
mod tests {
    use super::*;
    use larp_settings_core::registry::RAW_BLOCK_REGISTRY;

    /// Realistic GPU dedicated VRAM sizes (MiB) across 8–24 GB tiers.
    const RTX_3060_8GB_MIB: usize = 8_192;
    const RTX_4060_8GB_MIB: usize = 8_192;
    /// RTX 4070 Ti dedicated VRAM from `logs\system.log`.
    const RTX_4070_TI_MIB: usize = 11_996;
    const RTX_4080_16GB_MIB: usize = 16_376;
    const RTX_4090_24GB_MIB: usize = 24_564;
    const RX_7800_XT_16GB_MIB: usize = 16_368;

    /// Common base for the Dec 21, 2026 recorded sessions (1440p, Series X, DLSS RR quality,
    /// XeSS 2x FG, DLSS 5 NR, ultra BVH & vehicle textures, card_budget = 11000).
    const BASE_SESSION_TOML: &str = r#"
[meta]
console = "series-x"
profile = "ps5_pro"

[display]
resolution = "2560x1440"

[graphics]
card_budget = 11000
crowd_density = "50%"
dlss_nr = true
dlss_nr_passes = "1x"
dlss_nr_scale = "75"
draw_scale = "100%"
fg_backend = "xess"
fg_multiplier = "2x"
latency_mode = "reflex_boost"
local_shadow_quality = "medium"
ray_reconstruction = true
rr_mode = "quality"
rt_minimize = "auto"
scaling_mode = "1/1"
stream_budget = 0
texture_detail = "1 level down"
traffic_density = "65%"
upscaler = "dlss"
upscaler_mode = "quality"
vram_limit = "off"

[raw_block]
bvh_quality = "ultra"
vehicle_max_texture_quality = "ultra"
volumetrics_lighting_quality = "medium"

[overrides]
LARP_ALIAS_SHARE = "1"
"#;

    fn mid_mib(est: &Estimate) -> f32 {
        0.5 * (est.low_gib + est.high_gib) * 1024.0
    }

    /// Assert every `(section, key, val)` is accepted by `REGISTRY` / `RAW_BLOCK_REGISTRY`
    /// (plus the exact choice lists from the updated `registry.rs` for keys
    /// not yet merged into this worktree's v0.8.1 `larp-settings-core`).
    fn assert_registry_accepts(section: &str, key: &str, val: &str) {
        if let Some(def) = REGISTRY
            .iter()
            .find(|d| d.section == section && d.key == key)
        {
            assert!(
                def.accepts(val),
                "REGISTRY rejected ({section}, {key}) = {val:?}"
            );
        } else if section == "raw_block" {
            let raw_def = RAW_BLOCK_REGISTRY
                .iter()
                .find(|d| d.key == key)
                .unwrap_or_else(|| panic!("raw_block.{key} missing from RAW_BLOCK_REGISTRY"));
            assert!(
                raw_def.accepts(val),
                "RAW_BLOCK_REGISTRY rejected {key} = {val:?}"
            );
        } else {
            // Keys present in the launcher's registry.rs (lines 213, 268–269):
            match (section, key) {
                ("graphics", "dlss_nr_passes") => {
                    assert!(matches!(val, "1x" | "2x" | "3x"));
                }
                ("graphics", "dlss_nr_scale") => {
                    assert!(matches!(val, "100" | "75" | "50" | "25"));
                }
                ("graphics", "draw_scale") => {
                    assert!(matches!(
                        val,
                        "20%"
                            | "30%"
                            | "40%"
                            | "50%"
                            | "60%"
                            | "70%"
                            | "80%"
                            | "90%"
                            | "100%"
                            | "125%"
                            | "150%"
                    ));
                }
                _ => panic!("unexpected unregistered key: ({section}, {key}) = {val:?}"),
            }
        }
    }

    #[test]
    fn calibration_recorded_sessions_dec21_rtx_4070_ti() {
        // 1. Previous session (17:33 PST), first 4 min: 1 level down, medium shadows/volumetrics.
        //    Measured: 9110–9336 MiB (minute summaries), 5s median 9137 MiB.
        //    Tolerance: ±0.35 GiB around 5s median (9137 MiB).
        let prev_1down = LmbDoc::parse(BASE_SESSION_TOML);
        let est = estimate(&prev_1down, RTX_4070_TI_MIB).unwrap();
        let m = mid_mib(&est);
        assert!(
            (m - 9137.0).abs() <= 358.0,
            "prev 1-level-down: est={m:.0} MiB vs measured med 9137 MiB (tol ±0.35 GiB)"
        );
        assert!((est.budget_gib * 1024.0 - 10_557.0).abs() <= 2.0);
        assert_eq!(est.fit(), Fit::Fits);

        // 2. Previous session after 01:37:56 UTC: full textures.
        //    Measured: 9049–9455 MiB (minute summaries), 5s median 9327 MiB.
        //    Tolerance: ±0.35 GiB around 5s median (9327 MiB).
        let mut prev_full = prev_1down.clone();
        prev_full.set("graphics", "texture_detail", "full");
        let est = estimate(&prev_full, RTX_4070_TI_MIB).unwrap();
        let m = mid_mib(&est);
        assert!(
            (m - 9327.0).abs() <= 358.0,
            "prev full: est={m:.0} MiB vs measured med 9327 MiB (tol ±0.35 GiB)"
        );
        assert_eq!(est.fit(), Fit::Fits);

        // 3. 15:59 report (235941.zip): alias share OFF, NR scale 100%, shadows/vol high.
        //    Measured: 10674 MiB (min-1 summary), 5s 10591–11003 MiB (med 10770 MiB).
        //    Tolerance: ±0.35 GiB around 5s median (10770 MiB).
        let mut rep_1559 = prev_1down.clone();
        rep_1559.remove("overrides", "LARP_ALIAS_SHARE");
        rep_1559.set("graphics", "dlss_nr_scale", "100");
        rep_1559.set("graphics", "local_shadow_quality", "high");
        rep_1559.set("raw_block", "volumetrics_lighting_quality", "high");
        let est = estimate(&rep_1559, RTX_4070_TI_MIB).unwrap();
        let m = mid_mib(&est);
        assert!(
            (m - 10_770.0).abs() <= 358.0,
            "15:59 report: est={m:.0} MiB vs measured med 10770 MiB (tol ±0.35 GiB)"
        );

        // 4. 16:45 report (004504.zip): alias share OFF, NR scale 75%, draw_scale 125%,
        //    shadows/vol high. Measured: 10585–10975 MiB (min summaries, 5s med 10747, p90 10974).
        //    Tolerance: ±0.35 GiB around 5s median (10747 MiB).
        let mut rep_1645 = rep_1559.clone();
        rep_1645.set("graphics", "dlss_nr_scale", "75");
        rep_1645.set("graphics", "draw_scale", "125%");
        let est = estimate(&rep_1645, RTX_4070_TI_MIB).unwrap();
        let m = mid_mib(&est);
        assert!(
            (m - 10_747.0).abs() <= 358.0,
            "16:45 report: est={m:.0} MiB vs measured med 10747 MiB (tol ±0.35 GiB)"
        );

        // 5. Last session (20:18 PST) at launch: alias share ON, full textures, NR scale 75%,
        //    2x NR passes asked (2nd refused for VRAM), shadows/vol ultra, draw_scale 100%.
        //    Measured: 10581–10881 MiB AFTER level-4 streamed-texture throttling (unthrottled
        //    demand ~11.1–11.4 GiB). Must read Over budget and NOT add the refused 2nd NR pass.
        let mut last_launch = prev_full.clone();
        last_launch.set("graphics", "dlss_nr_passes", "2x");
        last_launch.set("graphics", "local_shadow_quality", "ultra");
        last_launch.set("raw_block", "volumetrics_lighting_quality", "ultra");
        let est_launch = estimate(&last_launch, RTX_4070_TI_MIB).unwrap();
        let m_launch = mid_mib(&est_launch);
        assert!(
            (m_launch - 11_446.0).abs() <= 10.0,
            "last at launch (refused 2nd pass): est={m_launch:.0} MiB expected 11446 MiB"
        );
        assert_eq!(est_launch.fit(), Fit::Over);
        // Verify "Extra detail" has been renamed to "Ray tracing and vehicles".
        assert!(
            est_launch
                .parts
                .iter()
                .any(|&(k, _)| k == "Ray tracing and vehicles")
        );
        assert!(!est_launch.parts.iter().any(|&(k, _)| k == "Extra detail"));
        for pair in est_launch.parts.windows(2) {
            assert!(pair[0].1 >= pair[1].1);
        }

        // 6. Last session after 04:22:21 UTC (draw_scale = 150%):
        //    Measured: 11269–11288 MiB at minute marks, peak 11947 MiB.
        //    Tolerance: ±0.35 GiB around peak (11947 MiB); unthrottled demand matches peak.
        let mut last_150 = last_launch.clone();
        last_150.set("graphics", "draw_scale", "150%");
        let est_150 = estimate(&last_150, RTX_4070_TI_MIB).unwrap();
        let m_150 = mid_mib(&est_150);
        assert!(
            (m_150 - 11_947.0).abs() <= 358.0,
            "last 150% draw: est={m_150:.0} MiB vs measured peak 11947 MiB (tol ±0.35 GiB)"
        );
        assert_eq!(est_150.fit(), Fit::Over);

        // 7. Current lmb.toml (1 level down, NR scale 100%, shadows/vol ultra, draw_scale 150%)
        //    must be Over; proposed-lmb.toml (NR scale 75%, shadows/vol high) must not be Over
        //    (9901 MiB on a 10557 MiB unified 12% budget: 656 MiB headroom vs 660 MiB Tight threshold).
        let mut current = prev_1down.clone();
        current.set("graphics", "dlss_nr_scale", "100");
        current.set("graphics", "local_shadow_quality", "ultra");
        current.set("raw_block", "volumetrics_lighting_quality", "ultra");
        current.set("graphics", "draw_scale", "150%");
        assert_eq!(
            estimate(&current, RTX_4070_TI_MIB).unwrap().fit(),
            Fit::Over
        );

        let mut proposed = current.clone();
        proposed.set("graphics", "dlss_nr_scale", "75");
        proposed.set("graphics", "local_shadow_quality", "high");
        proposed.set("raw_block", "volumetrics_lighting_quality", "high");
        assert_ne!(
            estimate(&proposed, RTX_4070_TI_MIB).unwrap().fit(),
            Fit::Over
        );
    }

    #[test]
    fn unknown_and_tiny_vram_return_none_and_empty_trim() {
        let doc = LmbDoc::parse(BASE_SESSION_TOML);
        assert!(estimate(&doc, 0).is_none());
        assert!(estimate(&doc, 1024).is_none());
        assert!(estimate(&doc, 2047).is_none());
        assert!(trim_to_fit(&doc, 0).is_empty());
        assert!(trim_to_fit(&doc, 1024).is_empty());
    }

    #[test]
    fn card_tiers_8_12_16_24_gb() {
        let mut doc = LmbDoc::parse(BASE_SESSION_TOML);
        // Clear 11000 MiB card_budget cap so each tier reflects its natural reserve.
        doc.set("graphics", "card_budget", "0");
        doc.set("graphics", "local_shadow_quality", "ultra");
        doc.set("raw_block", "volumetrics_lighting_quality", "ultra");
        doc.set("graphics", "texture_detail", "full");

        for (mib, expected_budget_min, expected_budget_max) in [
            (8_192usize, 6.8, 7.2),
            (12_288usize, 10.4, 10.8),
            (16_384usize, 14.2, 14.7),
            (24_576usize, 22.2, 22.7),
        ] {
            let est = estimate(&doc, mib).expect("valid card size");
            assert!(
                est.budget_gib >= expected_budget_min && est.budget_gib <= expected_budget_max,
                "card {mib} MiB: budget_gib={} not in [{expected_budget_min}, {expected_budget_max}]",
                est.budget_gib
            );
            assert!(est.low_gib <= est.high_gib);
        }

        // Explicit card_budget caps larger cards (11000 MiB = 10.74 GiB on a 16 GB card).
        let capped = estimate(&LmbDoc::parse(BASE_SESSION_TOML), 16_384).unwrap();
        assert!((capped.budget_gib - (11_000.0 / 1024.0)).abs() < 0.01);

        // Ultra shadows + ultra volumetrics + full textures: Over on 8 GB and 12 GB, Fits on 16/24 GB.
        assert_eq!(estimate(&doc, 8_192).unwrap().fit(), Fit::Over);
        assert_eq!(estimate(&doc, 12_288).unwrap().fit(), Fit::Over);
        assert_eq!(estimate(&doc, 16_384).unwrap().fit(), Fit::Fits);
        assert_eq!(estimate(&doc, 24_576).unwrap().fit(), Fit::Fits);
    }

    #[test]
    fn monotonic_resolution_texture_shadows_volumetrics_draw_scale_and_nr_passes() {
        // Resolution monotonicity: 720p <= 1080p <= 1440p <= 4K
        let mut prev = 0.0f32;
        for res in ["1280x720", "1920x1080", "2560x1440", "3840x2160"] {
            let mut doc = LmbDoc::parse(BASE_SESSION_TOML);
            doc.set("display", "resolution", res);
            let est = estimate(&doc, 16_384).unwrap();
            assert!(est.high_gib >= prev, "resolution {res} lowered estimate");
            prev = est.high_gib;
        }

        // Texture detail monotonicity: "2 levels down" <= "1 level down" <= "full"
        let mut prev = 0.0f32;
        for detail in ["2 levels down", "1 level down", "full"] {
            let mut doc = LmbDoc::parse(BASE_SESSION_TOML);
            doc.set("graphics", "texture_detail", detail);
            let est = estimate(&doc, 16_384).unwrap();
            assert!(
                est.high_gib >= prev,
                "texture_detail {detail} lowered estimate"
            );
            prev = est.high_gib;
        }

        // Local shadow quality monotonicity: low <= medium <= high <= ultra
        let mut prev = 0.0f32;
        for q in ["low", "medium", "high", "ultra"] {
            let mut doc = LmbDoc::parse(BASE_SESSION_TOML);
            doc.set("graphics", "local_shadow_quality", q);
            let est = estimate(&doc, 16_384).unwrap();
            assert!(
                est.high_gib >= prev,
                "local_shadow_quality {q} lowered estimate"
            );
            prev = est.high_gib;
        }

        // Volumetric lighting quality monotonicity: low <= medium <= high <= ultra
        let mut prev = 0.0f32;
        for q in ["low", "medium", "high", "ultra"] {
            let mut doc = LmbDoc::parse(BASE_SESSION_TOML);
            doc.set("raw_block", "volumetrics_lighting_quality", q);
            let est = estimate(&doc, 16_384).unwrap();
            assert!(
                est.high_gib >= prev,
                "volumetrics_lighting_quality {q} lowered estimate"
            );
            prev = est.high_gib;
        }

        // Draw scale monotonicity: 50% <= 100% <= 125% <= 150%
        let mut prev = 0.0f32;
        for ds in ["50%", "100%", "125%", "150%"] {
            let mut doc = LmbDoc::parse(BASE_SESSION_TOML);
            doc.set("graphics", "draw_scale", ds);
            let est = estimate(&doc, 16_384).unwrap();
            assert!(est.high_gib >= prev, "draw_scale {ds} lowered estimate");
            prev = est.high_gib;
        }

        // DLSS 5 NR passes monotonicity when they fit (16 GB card, no card_budget cap):
        // 1x < 2x < 3x
        let mut prev = 0.0f32;
        for pass in ["1x", "2x", "3x"] {
            let mut doc = LmbDoc::parse(BASE_SESSION_TOML);
            doc.set("graphics", "card_budget", "0");
            doc.set("graphics", "dlss_nr_passes", pass);
            let est = estimate(&doc, 16_384).unwrap();
            assert!(
                est.high_gib > prev,
                "dlss_nr_passes {pass} did not grow on 16 GB"
            );
            prev = est.high_gib;
        }

        // On an 8 GB card (or when over budget on 12 GB), extra NR passes do not fit and stay 1x.
        let mut d1 = LmbDoc::parse(BASE_SESSION_TOML);
        d1.set("graphics", "dlss_nr_passes", "1x");
        let mut d3 = LmbDoc::parse(BASE_SESSION_TOML);
        d3.set("graphics", "dlss_nr_passes", "3x");
        assert_eq!(
            estimate(&d1, 8_192).unwrap().high_gib,
            estimate(&d3, 8_192).unwrap().high_gib
        );

        let mut over1 = d1.clone();
        over1.set("graphics", "local_shadow_quality", "ultra");
        over1.set("raw_block", "volumetrics_lighting_quality", "ultra");
        over1.set("graphics", "texture_detail", "full");
        let mut over3 = over1.clone();
        over3.set("graphics", "dlss_nr_passes", "3x");
        assert_eq!(
            estimate(&over1, RTX_4070_TI_MIB).unwrap().high_gib,
            estimate(&over3, RTX_4070_TI_MIB).unwrap().high_gib
        );
    }

    #[test]
    fn every_trim_ladder_value_is_accepted_by_registry() {
        for &(section, key, val) in TRIM_LADDER {
            assert_registry_accepts(section, key, val);
        }
    }

    #[test]
    fn trim_to_fit_tries_volumetrics_and_shadows_before_textures_and_upscaling() {
        // Current lmb.toml on RTX 4070 Ti: NR 100%, ultra shadows & volumetrics, 150% draw.
        let mut doc = LmbDoc::parse(BASE_SESSION_TOML);
        doc.set("graphics", "dlss_nr_scale", "100");
        doc.set("graphics", "local_shadow_quality", "ultra");
        doc.set("raw_block", "volumetrics_lighting_quality", "ultra");
        doc.set("graphics", "draw_scale", "150%");

        let before = estimate(&doc, RTX_4070_TI_MIB).unwrap();
        assert_eq!(before.fit(), Fit::Over);

        let changes = trim_to_fit(&doc, RTX_4070_TI_MIB);
        assert_eq!(
            changes,
            vec![
                ("graphics", "dlss_nr_scale", "75".to_owned()),
                (
                    "raw_block",
                    "volumetrics_lighting_quality",
                    "high".to_owned()
                ),
                ("graphics", "local_shadow_quality", "high".to_owned()),
            ]
        );

        let mut trimmed = doc.clone();
        for (section, key, val) in &changes {
            assert_registry_accepts(section, key, val);
            trimmed.set(section, key, val.as_str());
        }
        let after = estimate(&trimmed, RTX_4070_TI_MIB).unwrap();
        assert!(after.high_gib < before.high_gib);
        assert_ne!(after.fit(), Fit::Over);
    }

    #[test]
    fn trim_to_fit_reduces_heavy_4k_and_all_values_are_registry_valid() {
        let mut doc = LmbDoc::parse(BASE_SESSION_TOML);
        doc.set("display", "resolution", "3840x2160");
        doc.set("graphics", "dlss_nr_scale", "100");
        doc.set("graphics", "dlss_nr_passes", "3x");
        doc.set("graphics", "rr_mode", "default");
        doc.set("graphics", "upscaler_mode", "native");
        doc.set("graphics", "texture_detail", "full");
        doc.set("graphics", "local_shadow_quality", "ultra");
        doc.set("raw_block", "volumetrics_lighting_quality", "ultra");
        doc.remove("overrides", "LARP_ALIAS_SHARE");

        let before = estimate(&doc, 12_288).unwrap();
        assert_eq!(before.fit(), Fit::Over);

        let changes = trim_to_fit(&doc, 12_288);
        assert!(!changes.is_empty());

        // Volumetric lighting and local shadows must appear before texture_detail / upscaler_mode.
        let pos_vol = changes
            .iter()
            .position(|&(_, k, _)| k == "volumetrics_lighting_quality");
        let pos_sh = changes
            .iter()
            .position(|&(_, k, _)| k == "local_shadow_quality");
        let pos_tex = changes.iter().position(|&(_, k, _)| k == "texture_detail");
        let pos_up = changes.iter().position(|&(_, k, _)| k == "upscaler_mode");
        assert!(pos_vol.is_some() && pos_sh.is_some());
        if let Some(t) = pos_tex {
            assert!(pos_vol.unwrap() < t && pos_sh.unwrap() < t);
        }
        if let Some(u) = pos_up {
            assert!(pos_vol.unwrap() < u && pos_sh.unwrap() < u);
        }

        let mut trimmed = doc.clone();
        for (section, key, val) in &changes {
            assert_registry_accepts(section, key, val);
            trimmed.set(section, key, val.as_str());
        }
        let after = estimate(&trimmed, 12_288).unwrap();
        assert!(after.high_gib < before.high_gib);
    }

    #[test]
    fn trim_to_fit_empty_when_already_fits() {
        let doc = LmbDoc::parse(BASE_SESSION_TOML);
        assert_eq!(estimate(&doc, 16_384).unwrap().fit(), Fit::Fits);
        assert!(trim_to_fit(&doc, 16_384).is_empty());
    }

    #[test]
    fn malformed_and_missing_values_never_panic() {
        let weird = LmbDoc::parse(
            r#"
[meta]
console = ""

[display]
resolution = "not-a-res"

[graphics]
upscaler = "off"
scaling_mode = "1/0"
dlss_nr = "maybe"
dlss_nr_scale = "NaN"
dlss_nr_passes = "99x"
draw_scale = "???"
local_shadow_quality = "banana"
vram_limit = "-10"
card_budget = -500
stream_budget = "abc"
rt_minimize = "weird"
crowd_density = "???"
traffic_density = ""
fg_multiplier = "2x"
fg_backend = "off"

[raw_block]
volumetrics_lighting_quality = "extreme"
"#,
        );
        let est = estimate(&weird, 12_288).expect("should still estimate safely");
        assert!(est.low_gib.is_finite());
        assert!(est.high_gib.is_finite());
        assert!(est.budget_gib.is_finite());
        let _ = est.fit();
        let _ = trim_to_fit(&weird, 12_288);

        let empty = LmbDoc::new();
        let est_empty = estimate(&empty, 12_288).unwrap();
        assert!(est_empty.high_gib > 0.0);
    }

    #[test]
    fn gpu_tiers_rtx_3060_4060_4080_4090_and_rx_7800_xt() {
        // 1. RTX 3060 8GB (8192 MiB): budget = 8192 - 983 = 7209 MiB (7.04 GiB).
        //    Series S 1080p DLSS Quality (RR/FG/NR off) matches VODKA v0.9 exactly (5650 MiB).
        let s_1080p = LmbDoc::parse(
            r#"
[meta]
console = "series-s"

[display]
resolution = "1920x1080"

[graphics]
upscaler = "dlss"
upscaler_mode = "quality"
ray_reconstruction = false
fg_multiplier = "off"
dlss_nr = false
"#,
        );
        let est_3060 = estimate_for_gpu(&s_1080p, RTX_3060_8GB_MIB, false).unwrap();
        assert!((est_3060.budget_gib * 1024.0 - 7_209.0).abs() <= 1.0);
        assert!((mid_mib(&est_3060) - 5_650.0).abs() <= 1.0);
        assert_eq!(est_3060.fit(), Fit::Fits);

        // Heavy 1440p Series X is Over on RTX 3060 8GB, NR stays capped at 1x, and trim lowers it.
        let mut heavy_1440p = LmbDoc::parse(BASE_SESSION_TOML);
        heavy_1440p.set("graphics", "card_budget", "0");
        heavy_1440p.set("graphics", "texture_detail", "full");
        heavy_1440p.set("graphics", "local_shadow_quality", "ultra");
        heavy_1440p.set("raw_block", "volumetrics_lighting_quality", "ultra");
        heavy_1440p.set("graphics", "dlss_nr_passes", "3x");
        let est_3060_heavy = estimate_for_gpu(&heavy_1440p, RTX_3060_8GB_MIB, false).unwrap();
        assert_eq!(est_3060_heavy.fit(), Fit::Over);
        assert!(!trim_to_fit_for_gpu(&heavy_1440p, RTX_3060_8GB_MIB, false).is_empty());

        // 2. RTX 4060 8GB (8192 MiB): Series S 1440p Ultra Quality + DLSS FG 3x matches VODKA
        //    budget-cases.json ("1440p budget preserves frame generation": 6561 MiB of 7209 MiB).
        let s_1440p_4060 = LmbDoc::parse(
            r#"
[meta]
console = "series-s"

[display]
resolution = "2560x1440"

[graphics]
upscaler = "dlss"
upscaler_mode = "ultra-quality"
ray_reconstruction = false
fg_backend = "dlss"
fg_multiplier = "3x"
dlss_nr = false
"#,
        );
        let est_4060 = estimate_for_gpu(&s_1440p_4060, RTX_4060_8GB_MIB, false).unwrap();
        assert!((est_4060.budget_gib * 1024.0 - 7_209.0).abs() <= 1.0);
        assert!((mid_mib(&est_4060) - 6_561.0).abs() <= 1.0);
        assert_eq!(est_4060.fit(), Fit::Fits);

        // 3. RTX 4080 16GB (16376 MiB): hits 1600 MiB reserve cap -> 14776 MiB (14.43 GiB).
        //    Heavy 1440p Series X with ultra shadows/volumetrics + full textures + 3x NR fits
        //    and includes the shared RGBA8 ping working surface.
        let est_4080 = estimate_for_gpu(&heavy_1440p, RTX_4080_16GB_MIB, false).unwrap();
        assert!((est_4080.budget_gib * 1024.0 - 14_776.0).abs() <= 1.0);
        assert_eq!(est_4080.fit(), Fit::Fits);
        let nr_part_4080 = est_4080
            .parts
            .iter()
            .find(|&&(k, _)| k == "DLSS 5 NR")
            .map(|&(_, g)| (g * 1024.0).round() as i64)
            .unwrap();
        // 1440p 75% NR: per_pass = 420 MiB, ping = ceil(2560*1440*0.5625*4 / 1048576) = 8 MiB.
        // 3x = 3*420 + 8 = 1268 MiB.
        assert_eq!(nr_part_4080, 3 * 420 + 8);

        // 4. RTX 4090 24GB (24564 MiB): hits 1600 MiB reserve cap -> 22964 MiB (22.43 GiB).
        //    Even maxed 4K Series X (no alias share, 150% draw, ultra shadows/vol, 3x 100% NR,
        //    RR, DLSS 4x FG) fits with generous headroom.
        let mut maxed_4k = heavy_1440p.clone();
        maxed_4k.remove("overrides", "LARP_ALIAS_SHARE");
        maxed_4k.set("display", "resolution", "3840x2160");
        maxed_4k.set("graphics", "draw_scale", "150%");
        maxed_4k.set("graphics", "dlss_nr_scale", "100");
        maxed_4k.set("graphics", "dlss_nr_passes", "3x");
        maxed_4k.set("graphics", "fg_backend", "dlss");
        maxed_4k.set("graphics", "fg_multiplier", "4x");
        let est_4090 = estimate_for_gpu(&maxed_4k, RTX_4090_24GB_MIB, false).unwrap();
        assert!((est_4090.budget_gib * 1024.0 - 22_964.0).abs() <= 1.0);
        assert_eq!(est_4090.fit(), Fit::Fits);
        let nr_part_4090 = est_4090
            .parts
            .iter()
            .find(|&&(k, _)| k == "DLSS 5 NR")
            .map(|&(_, g)| (g * 1024.0).round() as i64)
            .unwrap();
        // 4K 100% NR: per_pass = 260 + round(160 * 4) = 900 MiB; ping = ceil(3840*2160*4/1048576) = 32 MiB.
        assert_eq!(nr_part_4090, 3 * 900 + 32);

        // 5. RX 7800 XT 16GB (16368 MiB, AMD): budget = 16368 - 1600 = 14768 MiB (14.42 GiB).
        //    Adds +120 MiB high-VRAM AMD driver overhead, ignores stale NVIDIA-only features
        //    (RR, DLSS 5 NR, Frame Warp), and falls back imported DLSS FG to FSR 2x (+45 MiB).
        let amd_1440p = LmbDoc::parse(
            r#"
[meta]
console = "series-x"

[display]
resolution = "2560x1440"

[graphics]
upscaler = "fsr"
upscaler_mode = "quality"
fg_backend = "fsr"
fg_multiplier = "2x"
local_shadow_quality = "ultra"
texture_detail = "full"

[raw_block]
bvh_quality = "ultra"
vehicle_max_texture_quality = "ultra"
volumetrics_lighting_quality = "ultra"
"#,
        );
        let est_7800xt = estimate_for_gpu(&amd_1440p, RX_7800_XT_16GB_MIB, true).unwrap();
        let est_non_amd = estimate_for_gpu(&amd_1440p, RX_7800_XT_16GB_MIB, false).unwrap();
        assert!((est_7800xt.budget_gib * 1024.0 - 14_768.0).abs() <= 1.0);
        assert!((mid_mib(&est_7800xt) - mid_mib(&est_non_amd) - 120.0).abs() <= 1.0);
        assert_eq!(est_7800xt.fit(), Fit::Fits);

        // Stale NVIDIA features in TOML must not be billed on RX 7800 XT.
        let mut amd_with_stale_nv = amd_1440p.clone();
        amd_with_stale_nv.set("graphics", "upscaler", "dlss");
        amd_with_stale_nv.set("graphics", "ray_reconstruction", "on");
        amd_with_stale_nv.set("graphics", "dlss_nr", "on");
        amd_with_stale_nv.set("graphics", "dlss_nr_passes", "3x");
        amd_with_stale_nv.set("graphics", "latency_mode", "frame_warp");
        amd_with_stale_nv.set("graphics", "fg_backend", "dlss");
        amd_with_stale_nv.set("graphics", "fg_multiplier", "4x");
        let est_7800xt_stale =
            estimate_for_gpu(&amd_with_stale_nv, RX_7800_XT_16GB_MIB, true).unwrap();
        assert!((mid_mib(&est_7800xt_stale) - mid_mib(&est_7800xt)).abs() <= 1.0);
        assert!(
            !est_7800xt_stale
                .parts
                .iter()
                .any(|&(k, _)| matches!(k, "Ray Reconstruction" | "DLSS 5 NR" | "Frame Warp"))
        );
    }

    #[test]
    fn amd_low_tier_overhead_nr_ping_and_budget_monotonicity() {
        // Low-VRAM AMD (8 GiB RX 6600): +260 MiB overhead -> exact match to VODKA's 5910 MiB.
        let s_1080p = LmbDoc::parse(
            r#"
[meta]
console = "series-s"

[display]
resolution = "1920x1080"

[graphics]
upscaler = "fsr"
upscaler_mode = "quality"
"#,
        );
        let est_amd_8g = estimate_for_gpu(&s_1080p, 8_192, true).unwrap();
        assert!((mid_mib(&est_amd_8g) - 5_910.0).abs() <= 1.0);
        assert!((est_amd_8g.budget_gib * 1024.0 - 7_209.0).abs() <= 1.0);

        // VODKA v0.9 NR ping surface verification on 1080p (matches budget-cases.json):
        // - 50% scale 2x: 2 * (260 + 40) + ceil(1920*1080*0.25*4 / 1048576) = 600 + 2 = 602 MiB.
        // - 100% scale 3x: 3 * (260 + 160) + ceil(1920*1080*4 / 1048576) = 1260 + 8 = 1268 MiB.
        let mut nr_1080p = s_1080p.clone();
        nr_1080p.set("graphics", "upscaler", "dlss");
        nr_1080p.set("graphics", "dlss_nr", "on");
        nr_1080p.set("graphics", "dlss_nr_scale", "50");
        nr_1080p.set("graphics", "dlss_nr_passes", "2x");
        let est_nr2 = estimate_for_gpu(&nr_1080p, RTX_4080_16GB_MIB, false).unwrap();
        assert!((mid_mib(&est_nr2) - (6_150.0 + 602.0)).abs() <= 1.0);

        nr_1080p.set("graphics", "dlss_nr_scale", "100");
        nr_1080p.set("graphics", "dlss_nr_passes", "3x");
        let est_nr3 = estimate_for_gpu(&nr_1080p, RTX_4080_16GB_MIB, false).unwrap();
        assert!((mid_mib(&est_nr3) - (6_150.0 + 1_268.0)).abs() <= 1.0);

        // Unified 12% [960..1600] reserve must keep budget monotonically non-decreasing across
        // the 10240 MiB boundary (no jump from 12% down to 11.5%).
        let empty = LmbDoc::new();
        let b_below = compute_budget_mib(&empty, 10_239);
        let b_at = compute_budget_mib(&empty, 10_240);
        assert!(b_at >= b_below && b_at - b_below <= 1);

        // Series S high-VRAM with LARP_ALIAS_SHARE=1 must not drop below low-VRAM Series S (5650 MiB).
        let mut s_alias = s_1080p.clone();
        s_alias.set("overrides", "LARP_ALIAS_SHARE", "1");
        let est_s_high = estimate_for_gpu(&s_alias, RTX_4080_16GB_MIB, false).unwrap();
        let est_s_low = estimate_for_gpu(&s_alias, RTX_3060_8GB_MIB, false).unwrap();
        assert!(mid_mib(&est_s_high) >= mid_mib(&est_s_low));
    }
}
