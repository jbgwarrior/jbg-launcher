//! Raw reflections beside a shared alias pool (`LARP_RR_RAW_SHARED=1`, default off).
//!
//! The raw passes read and write title textures outside the passes the title keeps them for: the ray words from
//! the prepass to the cull, the trace, water and glass surfaces and the depth up to the upscaler's evaluate. A member
//! of the shared pool (`crate::poolheap`) is only its own until the title takes a member on the same pages into
//! use, so [`super::require_own`] refuses every binding that lies there.
//!
//! With the switch on a refusal names its texture. Once no new one was named for [`SETTLE`] presents the title is
//! asked for its own frame reset, in which it frees and places its pool again, and the new layout leaves the named
//! members out: those have memory of their own, as every member has while nothing is shared. A member is known
//! across the reset by its description and its place among the members of that description. The refusal stays: a
//! texture that is shared all the same is never read.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, MutexGuard, OnceLock};
use windows::Win32::Graphics::Direct3D12::D3D12_RESOURCE_DESC;

pub(crate) const SWITCH: &str = "LARP_RR_RAW_SHARED";

/// Whether raw reflections may arm beside a shared alias pool.
pub fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    crate::perf_flags::env_bool_default_off(&ON, SWITCH, "raw reflections beside a shared alias pool")
}

const SETTLE: u64 = 60;
const RESETS: u32 = 4;
const UNANSWERED: u64 = 600;
/// More than this is not left out of the pool: the card shares because it has no room.
pub(crate) const MOST_BYTES: u64 = 512 << 20;
const PENDING_MOST: usize = 64;

/// A texture of the pool as it is found again in the next placement.
#[derive(Clone, Copy)]
pub(crate) struct Key {
    pub desc: D3D12_RESOURCE_DESC,
    /// Its place, by address, among the `of` members of this description.
    pub nth: usize,
    pub of: usize,
}

struct Named {
    key: Key,
    /// Every member of the description: its place did not find it again.
    whole: bool,
    /// A layout was made with it left out.
    applied: bool,
}

struct Learned {
    named: Vec<Named>,
    render: Option<[u32; 2]>,
    changed: Option<u64>,
    asked: Option<u64>,
    resets: u32,
    gave_up: Option<&'static str>,
}

impl Learned {
    const fn new() -> Self {
        Self { named: Vec::new(), render: None, changed: None, asked: None, resets: 0, gave_up: None }
    }

    /// Another render size makes other textures, with tries of their own.
    fn sized(&mut self, render: Option<[u32; 2]>) {
        if render.is_some() && self.render != render {
            self.render = render;
            self.resets = 0;
            self.gave_up = None;
        }
    }

    fn name(&mut self, key: Key, now: u64) {
        if self.gave_up.is_some() {
            return;
        }
        let known = self.named.iter_mut().find(|n| {
            crate::poolheap::same(&n.key.desc, &key.desc) && (n.whole || (n.key.nth, n.key.of) == (key.nth, key.of))
        });
        match known {
            None => self.named.push(Named { key, whole: false, applied: false }),
            // The reset that leaves it out has not come yet.
            Some(n) if !n.applied => {
                if self.asked.is_some_and(|at| now.saturating_sub(at) > UNANSWERED) {
                    self.gave_up = Some("the title did not place its pool again");
                }
                return;
            }
            Some(n) if !n.whole => (n.whole, n.applied) = (true, false),
            Some(_) => {
                self.gave_up = Some("a texture left out of the shared pool still lies in it");
                return;
            }
        }
        self.changed = Some(now);
    }

    /// Whether the title is to be asked for a frame reset now.
    fn due(&mut self, now: u64) -> bool {
        if self.gave_up.is_some() || self.changed.is_none_or(|at| now.saturating_sub(at) < SETTLE) {
            return false;
        }
        self.changed = None;
        if self.resets >= RESETS {
            self.gave_up = Some("too many frame resets");
            return false;
        }
        self.resets += 1;
        self.asked = Some(now);
        true
    }

    /// Which of `members` (address, description, bytes; by address) get memory of their own, and its bytes.
    fn leave_out(&mut self, members: &[(usize, D3D12_RESOURCE_DESC, u64)]) -> (Vec<usize>, u64) {
        if self.gave_up.is_some() {
            return (Vec::new(), 0);
        }
        self.asked = None;
        let mut out: Vec<(usize, u64)> = Vec::new();
        for named in &mut self.named {
            let alike: Vec<_> = members.iter().filter(|m| crate::poolheap::same(&m.1, &named.key.desc)).collect();
            named.applied |= !alike.is_empty();
            let every = named.whole || alike.len() != named.key.of;
            for (_, m) in alike.iter().enumerate().filter(|&(i, _)| every || i == named.key.nth) {
                if !out.iter().any(|o| o.0 == m.0) {
                    out.push((m.0, m.2));
                }
            }
        }
        let bytes = out.iter().map(|o| o.1).sum();
        if bytes > MOST_BYTES {
            self.gave_up = Some("the raw textures take too much memory of their own");
            return (Vec::new(), 0);
        }
        (out.into_iter().map(|o| o.0).collect(), bytes)
    }
}

static LEARNED: Mutex<Learned> = Mutex::new(Learned::new());
/// Title objects refused since the last present. A leaf lock: taken while lists are recorded.
static PENDING: Mutex<Vec<usize>> = Mutex::new(Vec::new());
static ANY: AtomicBool = AtomicBool::new(false);
/// Layouts made, counted under [`LEARNED`]. A refusal names its texture by its address, which a new
/// layout gives to another one: what was refused before it says nothing about it.
static LAYOUTS: AtomicU64 = AtomicU64::new(0);
static LEFT_OUT: AtomicBool = AtomicBool::new(false);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The raw passes refused `title`, whose host copy lies in the shared pool.
pub(super) fn refused(title: usize) {
    if title == 0 || !on() {
        return;
    }
    let mut pending = lock(&PENDING);
    if pending.len() < PENDING_MOST && !pending.contains(&title) {
        pending.push(title);
        ANY.store(true, Relaxed);
    }
}

/// At each present of an armed boot: names what was refused and asks for the frame reset when it is due.
pub(crate) fn poll(now: u64, render: Option<[u32; 2]>) {
    if !on() {
        return;
    }
    let layouts = LAYOUTS.load(Relaxed);
    let refused = if ANY.swap(false, Relaxed) { std::mem::take(&mut *lock(&PENDING)) } else { Vec::new() };
    // The pool's lock is not taken under ours: a layout takes ours under it.
    let keys: Vec<Key> = refused.iter().filter_map(|&object| crate::poolheap::key_of(object)).collect();
    let mut learned = lock(&LEARNED);
    learned.sized(render);
    let before = learned.gave_up;
    for key in keys.into_iter().filter(|_| LAYOUTS.load(Relaxed) == layouts) {
        learned.name(key, now);
    }
    if learned.due(now) {
        if crate::dlss::request_frame_reset() {
            tracing::info!(
                textures = learned.named.len(), reset = learned.resets,
                "LARP_RR_RAW_POOL asks for a frame reset to give the raw textures memory of their own"
            );
        } else {
            learned.gave_up = Some("the title's frame reset is not hooked");
        }
    }
    if let Some(why) = learned.gave_up && before.is_none() {
        tracing::warn!("LARP_RR_RAW_POOL ok=0 reason=\"{why}\": {SWITCH}=0 returns to stock reflections at the next start");
    }
}

/// For a new layout of the pool, under its lock.
pub(crate) fn leave_out(members: &[(usize, D3D12_RESOURCE_DESC, u64)]) -> Vec<usize> {
    if !on() {
        return Vec::new();
    }
    let mut learned = lock(&LEARNED);
    LAYOUTS.fetch_add(1, Relaxed);
    lock(&PENDING).clear();
    let (out, bytes) = learned.leave_out(members);
    if !out.is_empty() {
        LEFT_OUT.store(true, Relaxed);
    }
    if !learned.named.is_empty() {
        tracing::info!(
            "LARP_RR_RAW_POOL ok={} isolated={} own_mib={}",
            u8::from(!out.is_empty()), out.len(), bytes.div_ceil(1 << 20)
        );
    }
    out
}

/// Whether any layout left a texture out in this run.
#[inline]
pub(crate) fn any_left_out() -> bool {
    LEFT_OUT.load(Relaxed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Graphics::Dxgi::Common::*;

    fn desc(format: DXGI_FORMAT, width: u64) -> D3D12_RESOURCE_DESC {
        D3D12_RESOURCE_DESC { Width: width, Height: 960, Format: format, ..Default::default() }
    }

    const MIB: u64 = 1 << 20;

    fn members(shift: usize, bytes: u64) -> Vec<(usize, D3D12_RESOURCE_DESC, u64)> {
        [DXGI_FORMAT_R32_UINT, DXGI_FORMAT_R11G11B10_FLOAT, DXGI_FORMAT_R32_UINT, DXGI_FORMAT_R32_UINT]
            .into_iter()
            .enumerate()
            .map(|(i, f)| (0x1000 * (i + 1) + shift, desc(f, 1712), bytes))
            .collect()
    }

    fn words(nth: usize) -> Key {
        Key { desc: desc(DXGI_FORMAT_R32_UINT, 1712), nth, of: 3 }
    }

    #[test]
    fn only_the_named_textures_leave_the_next_layout() {
        let mut l = Learned::new();
        assert!(l.leave_out(&members(0, MIB)).0.is_empty());
        l.name(words(1), 10);
        // The same refusal at every frame until the reset neither widens it nor puts the reset off.
        l.name(words(1), 40);
        assert!(!l.due(69) && l.due(70) && !l.due(71));
        l.name(words(1), 71);
        assert!(!l.due(500) && l.gave_up.is_none());
        assert_eq!(l.leave_out(&members(0x40, MIB)), (vec![0x3040], MIB));
    }

    #[test]
    fn a_texture_still_shared_takes_its_whole_description_out_and_then_ends_the_tries() {
        let mut l = Learned::new();
        l.name(words(0), 0);
        assert!(l.due(SETTLE));
        l.leave_out(&members(0, MIB));
        l.name(words(0), 100);
        assert!(l.due(100 + SETTLE));
        assert_eq!(l.leave_out(&members(0, MIB)), (vec![0x1000, 0x3000, 0x4000], 3 * MIB));
        l.name(words(2), 300);
        assert!(l.gave_up.is_some() && !l.due(1000));
        assert!(l.leave_out(&members(0, MIB)).0.is_empty(), "a failed isolation leaves the pool as it was");
    }

    #[test]
    fn a_reset_that_never_places_the_pool_again_ends_the_tries() {
        let mut l = Learned::new();
        l.name(words(0), 0);
        assert!(l.due(SETTLE));
        l.name(words(0), SETTLE + UNANSWERED);
        assert!(l.gave_up.is_none());
        l.name(words(0), SETTLE + UNANSWERED + 1);
        assert_eq!(l.gave_up, Some("the title did not place its pool again"));
    }

    #[test]
    fn another_count_of_members_takes_every_one_of_the_description() {
        let mut l = Learned::new();
        l.name(words(1), 0);
        assert_eq!(l.leave_out(&members(0, MIB)[..3]).0, [0x1000, 0x3000]);
    }

    #[test]
    fn too_much_memory_or_too_many_resets_end_the_tries_until_the_render_size_changes() {
        let mut l = Learned::new();
        l.sized(Some([1712, 960]));
        l.name(words(1), 0);
        assert!(l.leave_out(&members(0, MOST_BYTES + 1)).0.is_empty() && l.gave_up.is_some());
        l.sized(None);
        l.sized(Some([1712, 960]));
        assert!(l.gave_up.is_some());
        l.sized(Some([1280, 720]));
        assert!(l.gave_up.is_none());
        for i in 0..u64::from(RESETS) {
            l.name(Key { desc: desc(DXGI_FORMAT_R32_UINT, 100 + i), nth: 0, of: 1 }, i * 100);
            assert!(l.due(i * 100 + SETTLE));
        }
        l.name(Key { desc: desc(DXGI_FORMAT_R32_UINT, 200), nth: 0, of: 1 }, 1000);
        assert!(!l.due(2000) && l.gave_up == Some("too many frame resets"));
    }

    #[test]
    fn a_new_layout_forgets_the_refusals_from_before_it() {
        crate::perf_flags::with_forced(SWITCH, true, || {
            let layouts = LAYOUTS.load(Relaxed);
            refused(0x7357_0003);
            assert!(leave_out(&[]).is_empty());
            assert!(!lock(&PENDING).contains(&0x7357_0003));
            assert!(LAYOUTS.load(Relaxed) > layouts);
        });
    }

    #[test]
    fn the_switch_is_off_by_default_and_a_refusal_is_then_not_kept() {
        crate::perf_flags::with_forced(SWITCH, false, || {
            refused(0x7357_0001);
            assert!(!lock(&PENDING).contains(&0x7357_0001));
        });
        crate::perf_flags::with_forced(SWITCH, true, || {
            refused(0x7357_0002);
            refused(0x7357_0002);
            assert_eq!(lock(&PENDING).iter().filter(|&&o| o == 0x7357_0002).count(), 1);
        });
        lock(&PENDING).retain(|&o| o != 0x7357_0002);
    }
}
