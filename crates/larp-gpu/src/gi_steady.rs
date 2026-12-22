//! Steady lighting history near vehicles (`LARP_GI_STEADY`, off by default): our own code for the
//! title's temporal GI resolve ([`HASH`]), which keeps a few frames of history where the title drops
//! it. Off because the kept history holds the dark under a car after the car has left, a trail behind
//! it when driving in the shade. From Pina Colada, whose steady history is Beer
//! 0.13.1's; `gi_steady/resolve.hlsl` is the source of the embedded `resolve.dxil`.
//!
//! The code is written against the exact interface of our translation of that program, so it is
//! used only where a run's translation has that interface, and the translation stays anywhere else.
//! A file for this program in the replacement folder (`shader_replace`) wins over it.

use larp_shader::emit::HostShader;
use std::sync::{Arc, OnceLock};

const HASH: &str = "34fb51b8a0312e82";
static CODE: &[u8] = include_bytes!("gi_steady/resolve.dxil");

/// (root parameter, entry) of `t<n>, space4`, and what the program reads there.
const VIEWS: [(u8, u16, Kind); 23] = {
    use Kind::*;
    [
        (0, 86, Float), (1, 0, Raw), (0, 56, Uint), (1, 2, Float), (1, 6, Uint), (0, 23, Raw), (0, 58, Uint), (1, 15, Float),
        (0, 65, Float), (1, 1, Float), (1, 14, Float), (1, 4, Float), (0, 38, Raw), (1, 9, Float), (1, 7, Float), (1, 8, Uint),
        (1, 11, Float), (0, 80, Float), (1, 5, Float), (1, 3, Float), (1, 13, Float), (1, 12, Uint), (1, 10, Uint),
    ]
};
/// The entry of table 1 at `u<n>, space4`.
const STORES: [u16; 11] = [23, 20, 22, 21, 16, 18, 17, 19, 25, 24, 26];
/// (root parameter, entry, bytes read) of `b<n>, space2`.
const CONSTANTS: [(u8, u16, u32); 4] = [(1, 28, 528), (0, 120, 676), (1, 27, 480), (0, 123, 2528)];
/// The title's samplers at `s2` and `s3`.
const SAMPLERS: [[u32; 4]; 2] = [[146, 12_582_912, 335_544_320, 0], [146, 12_582_912, 340_787_200, 0]];

#[derive(Clone, Copy)]
enum Kind {
    Float,
    Uint,
    Raw,
}

fn parse(raw: Option<&str>) -> bool {
    matches!(raw.map(|v| v.trim().to_ascii_lowercase()).as_deref(), Some("1" | "on" | "yes" | "true"))
}

fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| parse(std::env::var("LARP_GI_STEADY").ok().as_deref()))
}

/// Added to the identity kept pipelines are filed under.
pub(crate) fn identity(hash: &mut blake3::Hasher) {
    if on() {
        hash.update(b"gi-steady\0");
        hash.update(blake3::hash(CODE).as_bytes());
    }
}

/// The wave sizes and the thread group of a compute program (`PSV0`).
fn group(dxil: &[u8]) -> Option<[u32; 5]> {
    let container = larp_shader::Container::parse(dxil).ok()?;
    let psv = container.part(larp_shader::FourCC::PSV0)?.data;
    let word = |at: usize| Some(u32::from_le_bytes(psv.get(at..at + 4)?.try_into().ok()?));
    // The thread group is in the 48 bytes of version 2 and after it.
    (word(0)? >= 48).then_some(())?;
    Some([word(4 + 16)?, word(4 + 20)?, word(4 + 36)?, word(4 + 40)?, word(4 + 44)?])
}

/// What of the translation is not as the code expects; none where all is.
fn differs(host: &HostShader) -> Option<&'static str> {
    use larp_shader::RootType::{Other, Table};
    let deltas = larp_shader::emit::USER_PROMO_DELTAS_WIDE;
    let user = host.user_data.iter().map(|u| (u.index, u.slot, u.root, u.dword));
    if !user.eq([(5, 1, Table, 0), (6, 0, Other(deltas), 0), (7, 0, Other(deltas), 1)]) {
        return Some("user data");
    }
    if !(host.root_cbvs.is_empty() && host.root_srvs.is_empty() && host.root_uavs.is_empty() && host.root_indexed_views.is_empty())
    {
        return Some("root views");
    }
    if host.flat_tables != [(0, 39), (1, 24)] {
        return Some("tables");
    }
    let constants = host.promo_cbvs.iter().map(|c| (c.reg, (c.table_slot, c.entry_idx, c.max_bytes)));
    if !constants.eq((0..).zip(CONSTANTS)) {
        return Some("constant buffers");
    }
    let reads = (0..).zip(VIEWS).map(|(reg, (table, entry, kind))| {
        let (shape, comp_ty, comp_count) = match kind {
            Kind::Float => (2, 9, 4),
            Kind::Uint => (2, 5, 4),
            Kind::Raw => (11, 0, 0),
        };
        (reg, table, entry, false, shape, comp_ty, comp_count)
    });
    let stores = (0..).zip(STORES).map(|(reg, entry)| (reg, 1, entry, true, 2, 9, 4));
    let views =
        host.static_views.iter().map(|v| (v.reg, v.table_slot, v.entry_idx, v.uav, v.shape, v.comp_ty, v.comp_count));
    if !views.eq(reads.chain(stores)) || !host.half_views.is_empty() {
        return Some("views");
    }
    let registers = crate::shader_replace::sampler_registers(&host.dxil);
    if !host.global_sampler_regs || host.samplers != SAMPLERS || !registers.is_some_and(|r| [2, 3].iter().all(|s| r.contains(s))) {
        return Some("samplers");
    }
    if group(&host.dxil).is_none_or(|g| Some(g) != group(CODE)) {
        return Some("thread group");
    }
    None
}

/// The code to run in place of the translation `host` of program `hash`.
pub(crate) fn code(hash: &str, stage: &str, host: &HostShader) -> Option<Arc<[u8]>> {
    if hash != HASH || stage != "compute" || !on() {
        return None;
    }
    if let Some(what) = differs(host) {
        tracing::warn!(hash, "steady lighting near vehicles: off, this translation's {what} are not the expected ones");
        return None;
    }
    tracing::info!(hash, "steady lighting near vehicles: on");
    Some(CODE.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The title's program as the host translates it (`LARP_TEST_GI_RESOLVE`, not in the tree).
    #[test]
    fn the_translation_has_the_interface_the_code_binds() {
        let Ok(path) = std::env::var("LARP_TEST_GI_RESOLVE") else { return };
        let program = std::fs::read(path).unwrap();
        assert!(blake3::hash(&program).to_hex().starts_with(HASH));
        use larp_shader::emit;
        emit::set_host_nvidia(true);
        emit::set_host_nvidia_windows(true);
        emit::set_host_max_wave(32);
        emit::set_host_native_16bit(true);
        let mut host = emit::with_cs_bank0(emit::CsBank0::resolve(true, true), || emit::translate(&program)).unwrap();
        assert_eq!(differs(&host), None);
        assert_eq!(code(HASH, "compute", &host).as_deref(), Some(CODE));
        assert!(code("34fb51b8a0312e83", "compute", &host).is_none());
        host.static_views[4].comp_ty = 9;
        assert_eq!(differs(&host), Some("views"));
        assert!(code(HASH, "compute", &host).is_none());
    }

    #[test]
    fn the_embedded_code_is_one_wave_of_32_a_group() {
        assert_eq!(group(CODE), Some([32, 32, 32, 1, 1]));
        assert!(crate::shader_replace::sampler_registers(CODE).is_some_and(|r| r == [2, 3]));
    }

    #[test]
    fn it_is_off_unless_asked_for() {
        assert!([None, Some(""), Some("0"), Some("off")].into_iter().all(|v| !parse(v)));
        assert!(["1", "on", " True "].into_iter().all(|v| parse(Some(v))));
    }
}
