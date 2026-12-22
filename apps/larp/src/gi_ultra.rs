//! Full-detail reflections for quality tiers below Ultra GI.
//!
//! Adapted from VODKA v0.9.0 (`apps/larp/src/gi_ultra.rs`, GPL-3.0-or-later,
//! VODKA PR #5090; Ultra GI ranges originally adapted from aqu1nex VODKA #533,
//! Nerr/larp-nerr f73e22b, and sov87's larp-rt-ultra).
//!
//! The title's GI/reflection quality table at RVA `0x06b4_d760` (four `0x100`-byte
//! rows indexed by `global_illumination_quality` / `GI_TIER` at `0x06b4_def4`:
//! 0 = Low, 1 = Medium, 2 = High, 3 = Ultra) holds three `u32` half-grid switches
//! at `+0x20` of each row (one per surface kind). Rows 0..=2 ship with `[1, 1, 1]`
//! (half resolution) and row 3 ships with `[0, 0, 0]` (full resolution).
//!
//! Full-detail reflections (`full_reflections`, `LARP_FULL_REFLECTIONS`) writes
//! `FULL` (`[0; 12]`) over `HALF` (`[1,0,0,0, 1,0,0,0, 1,0,0,0]`) in rows 0..=2
//! after validating all four rows of the table, without taking on Ultra GI's
//! screen-probe or VRAM cost, without modifying any title code or shaders, and
//! while remaining fully compatible with `LARP_ALIAS_SHARE=1` and `rt_ultra`.
//!
//! The switches were found by Beer and came by way of larp-more-better and
//! `@freyandere` (VODKA #5090).

pub(super) const BUILD: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";
pub(super) const TABLE: u32 = 0x06b4_d760;
const ROW: usize = 0x100;
pub(super) const SIZE: usize = ROW * 4;

/// A level's three switches for the half grid, one for each kind of surface.
const HALF_GRID: usize = 0x20;
const HALF: [u8; 12] = [1, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0];
const FULL: [u8; 12] = [0; 12];

/// The places in `table` to write [`FULL`] over [`HALF`]: every level below Ultra.
/// Returns `None` if any of the four rows does not match the shipped layout.
pub(super) fn half_grids(table: &[u8]) -> Option<[usize; 3]> {
    if table.len() != SIZE {
        return None;
    }
    let at = |row: usize| row * ROW + HALF_GRID;
    let is = |row: usize, grid: [u8; 12]| {
        table.get(at(row)..at(row) + grid.len()) == Some(&grid[..])
    };
    ((0..3).all(|row| is(row, HALF)) && is(3, FULL)).then_some([at(0), at(1), at(2)])
}

/// Traces reflections on the full grid at every GI quality level, if the option
/// asks (`full_reflections`, `LARP_FULL_REFLECTIONS`) and the title matches the
/// known retail build.
///
/// Must be called after `hooks::rt_ultra` (which arms `rrtitle` when Beer RR is
/// active) and before any title thread starts.
///
/// # Safety
/// `base` is the title's mapped image with original BLAKE3 `hash`; no title thread runs yet.
pub(super) unsafe fn full_reflections(hash: &str, base: usize) {
    if !larp_hle::settings::full_reflections() {
        return;
    }
    if larp_hle::rrtitle::armed() {
        larp_hle::settings::set_full_reflections_active(true);
        larp_gpu::rrhit::set_full_res_reflections(true);
        tracing::info!(
            "reflections: full detail already set by raw reflections (LARP_RR_RAW); LARP_FULL_REFLECTIONS yields"
        );
        return;
    }
    if hash != BUILD {
        tracing::warn!("reflections: full detail is not known for this game version");
        return;
    }
    let start = base + TABLE as usize;
    // SAFETY: the table lies inside the mapped title image for `BUILD`; no title threads run yet.
    let places = half_grids(unsafe { std::slice::from_raw_parts(start as *const u8, SIZE) });
    let Some(places) = places else {
        tracing::warn!("reflections: unrecognized quality table, left as it is");
        return;
    };
    // One level alone may change: each is whole by itself.
    // SAFETY: as above; `larp_loader::patch` re-checks `HALF` bytes before writing `FULL`.
    match places
        .iter()
        .try_for_each(|at| unsafe { larp_loader::patch(start + at, &HALF, &FULL) })
    {
        Ok(()) => {
            larp_hle::settings::set_full_reflections_active(true);
            larp_gpu::rrhit::set_full_res_reflections(true);
            tracing::info!("reflections: full detail at every quality level (LARP_FULL_REFLECTIONS)");
        }
        Err(e) => tracing::warn!("reflections: full detail not set at every level: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RANGES: [usize; 3] = [0x80, 0x90, 0xa0];
    const SHIPPED: [[f32; 4]; 4] = [
        [0.5, 1.0, 0.5, 0.5],
        [0.75, 1.0, 0.75, 0.75],
        [0.0, 0.25, 0.0, 0.0],
        [1.0; 4],
    ];
    const SAFE_REMAP: [f32; 4] = [0.0, 0.25, 0.0, 0.0];

    fn shipped_table() -> [u8; SIZE] {
        let mut table = [0xa5; SIZE];
        for (row, values) in SHIPPED.iter().enumerate() {
            let at = row * ROW + HALF_GRID;
            table[at..at + 12].copy_from_slice(if row < 3 { &HALF } else { &FULL });
            for range in RANGES {
                for (word, value) in values.iter().enumerate() {
                    let at = row * ROW + range + word * 4;
                    table[at..at + 4].copy_from_slice(&value.to_le_bytes());
                }
            }
        }
        table
    }

    #[test]
    fn full_detail_changes_only_the_half_grids_below_ultra() {
        let mut table = [0xa5; SIZE];
        assert_eq!(half_grids(&table), None, "not as shipped");

        table = shipped_table();
        assert_eq!(half_grids(&table), Some([0x20, 0x120, 0x220]));
        assert_eq!(half_grids(&table[..SIZE - ROW]), None);
        assert_eq!(half_grids(&table[..SIZE - 1]), None);

        for row in 0..4 {
            let mut other = table;
            other[row * ROW + HALF_GRID + 4] ^= 1;
            assert_eq!(half_grids(&other), None, "level {row}");
        }

        // LMB's `rtultra::guard_q3` repairs Q3's degenerate `[1.0; 4]` remap vectors at
        // `+0x80/+0x90/+0xa0` (and roughness at `+0x60/+0x70`) before `full_reflections` runs.
        // Those offsets are disjoint from `+0x20`, so `half_grids` still validates cleanly.
        for range in RANGES {
            for (word, value) in SAFE_REMAP.iter().enumerate() {
                let at = 3 * ROW + range + word * 4;
                table[at..at + 4].copy_from_slice(&value.to_le_bytes());
            }
        }
        assert_eq!(half_grids(&table), Some([0x20, 0x120, 0x220]));
    }

    #[test]
    fn patching_half_grids_touches_only_36_bytes_and_is_idempotent_on_refusal() {
        let mut table = shipped_table();
        let before = table;
        let places = half_grids(&table).expect("shipped table must validate");
        for at in places {
            assert_eq!(&table[at..at + 12], &HALF);
            table[at..at + 12].copy_from_slice(&FULL);
        }
        let mut changed = 0usize;
        for i in 0..SIZE {
            let in_patch = places.iter().any(|&at| (at..at + 12).contains(&i));
            if in_patch {
                assert_eq!(table[i], 0);
                if before[i] != table[i] {
                    changed += 1;
                }
            } else {
                assert_eq!(table[i], before[i], "byte {i:#x} must not change");
            }
        }
        // 3 rows * 3 non-zero LSBs = 9 changed bytes across the 36-byte patch footprint.
        assert_eq!(changed, 9);
        // Once patched, a second validation refuses rather than double-patching.
        assert_eq!(half_grids(&table), None);
    }
}
