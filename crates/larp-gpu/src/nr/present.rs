//! openNR on the title's finished picture.
//!
//! The model takes an 8-bit, display-encoded picture. At the upscaler's dispatch the title's picture
//! is still scene light before exposure and tone mapping, which the model answers with shifting
//! tints. So it runs at the title's present, ahead of frame generation and of the planes laid over
//! the picture: a pass encodes the picture for the model, the model runs, and a second pass lays its
//! change on the picture in the picture's own encoding (`shader.hlsl`). The depth and motion vectors
//! are the copies frame generation gathers at the upscaler's dispatch. A present without new ones (a
//! menu, a film) is shown as it is. The title's own texture is never written.
//!
//! Ported from vodka (`crates/larp-gpu/src/dlss/nr.rs`, GPL-3.0-or-later), by bangforyourbuck-sudo,
//! somacoder, Git-Uzair and morphberry, HDR by Giuseppe Barchetta, working size by Jx275, stacked
//! passes from v0.9.0-rc.4.

use std::any::Any;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT, DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::core::Interface;

use super::{Feature, Guides, PassReason, Settings, give_up};
use crate::cardmem::Figures;
use crate::dlss::{Map, Ngx, Params, result_text, succeeded};
use crate::host::{Host, OwnRun, transition};
use crate::resource::HostTexture;

/// The model's picture formats, and the states our textures rest in between lists.
const PROXY_FORMAT: DXGI_FORMAT = DXGI_FORMAT_R8G8B8A8_UNORM;
const PROXY_REST: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE;
const OUTPUT_REST: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_UNORDERED_ACCESS;
/// HDR10: the most a pixel's light is raised by the model's change.
const MAX_RATIO: f32 = 2.0;
/// Evaluations refused in a row before neural rendering is given up.
const GIVE_UP_AFTER: u32 = 8;
/// Lists of ours a replaced texture outlives: the present's and frame generation's lists that read
/// it run behind ours, on fences of their own.
const LINGER: u64 = 16;

/// The part of each side of the picture the model works at (`LARP_DLSS_NR_SCALE`, in percent).
pub(super) fn parse_scale(value: Option<&str>) -> f32 {
    match value.map(|v| v.trim().trim_end_matches('%')) {
        Some("75") => 0.75,
        Some("50") => 0.5,
        Some("25") => 0.25,
        _ => 1.0,
    }
}

fn scale() -> f32 {
    static SCALE: OnceLock<f32> = OnceLock::new();
    *SCALE.get_or_init(|| parse_scale(std::env::var("LARP_DLSS_NR_SCALE").ok().as_deref()))
}

/// How many times the model runs a frame, each time on what it gave before (`LARP_DLSS_NR_PASSES`).
pub(super) fn parse_passes(value: Option<&str>) -> u32 {
    match value.map(|v| v.trim().trim_end_matches(['x', 'X', '×'])) {
        Some("2") => 2,
        Some("3") => 3,
        _ => 1,
    }
}

fn passes() -> u32 {
    static PASSES: OnceLock<u32> = OnceLock::new();
    *PASSES.get_or_init(|| parse_passes(std::env::var("LARP_DLSS_NR_PASSES").ok().as_deref()))
}

/// Headroom kept below the DXGI budget when creating an extra pass.
const EXTRA_HEADROOM: u64 = 256 << 20;
/// Additional headroom required when re-adding a pass after an over-budget drop,
/// so the pass count does not flap around the budget boundary.
const RETRY_HYSTERESIS: u64 = 256 << 20;
/// Reference picture size for reserving extra-pass VRAM at startup before the
/// first presented frame reveals the actual working size.
const DEFAULT_RESERVE_SIZE: [u32; 2] = [2560, 1440];

/// The most passes a card of `dedicated` bytes is asked for: one up to 8 GB.
fn pass_limit(dedicated: u64, asked: u32) -> u32 {
    if dedicated > 9 << 30 { asked } else { 1 }
}

/// Estimated VRAM needed by one openNR pass model at `work` (vodka's measured formula).
fn model_bytes(work: [u32; 2]) -> u64 {
    let pixels = u64::from(work[0]) * u64::from(work[1]);
    (260 << 20) + (160 << 20) * pixels / (1920 * 1080)
}

/// VRAM needed for the shared ping texture used by passes 2 and 3.
fn ping_bytes(work: [u32; 2]) -> u64 {
    u64::from(work[0]) * u64::from(work[1]) * 4
}

/// Estimated VRAM needed to build from `built` passes up to `target` passes.
fn extra_pass_bytes(work: [u32; 2], built: u32, target: u32) -> u64 {
    if target <= built {
        return 0;
    }
    let shared = if built < 2 && target >= 2 { ping_bytes(work) } else { 0 };
    model_bytes(work).saturating_mul(u64::from(target - built)).saturating_add(shared)
}

/// Reserves VRAM in `cardmem`'s streaming target before the world fills the card,
/// when extra passes are asked for on a >8 GB card. No-op for 1x or <= 8 GB cards.
pub(super) fn arm_reserve() {
    let asked = passes();
    if asked <= 1 || super::GIVEN_UP.get().is_some() {
        return;
    }
    let Some(dedicated) = crate::host::host_if_initialized().map(Host::adapter_memory) else {
        return;
    };
    let cap = pass_limit(dedicated, asked);
    if cap <= 1 {
        crate::cardmem::set_nr_reserve(0);
        return;
    }
    let work = work_size(DEFAULT_RESERVE_SIZE, scale());
    crate::cardmem::set_nr_reserve(extra_pass_bytes(work, 1, cap));
}

/// Passes that fit beside the `built` ones without crossing `budget - headroom`:
/// each extra pass has a model of its own, and the second also takes the texture
/// it shares with the third. `retry` adds [`RETRY_HYSTERESIS`] so passes dropped
/// for going over budget do not flap back in until real headroom returns.
fn affordable(memory: Option<Figures>, work: [u32; 2], built: u32, asked: u32, retry: bool) -> u32 {
    let Some(f) = memory.filter(|f| f.budget != 0) else { return built };
    let margin = EXTRA_HEADROOM + if retry { RETRY_HYSTERESIS } else { 0 };
    let room = f.budget.saturating_sub(margin).saturating_sub(f.used);
    (built + 1..=asked)
        .rev()
        .find(|&n| extra_pass_bytes(work, built, n) <= room)
        .unwrap_or(built)
}

/// How many passes are allowed for now, and why fewer than requested are active.
///
/// Extra passes stay running while usage is within the DXGI budget (including at
/// `Tier::Critical` / 88-99% usage). They step down one pass at a time only after
/// sustained over-budget usage, and wait with exponential backoff plus headroom
/// hysteresis before retrying so pass count does not flap.
struct PassBudget {
    /// Passes requested by the user (`LARP_DLSS_NR_PASSES`, 1..=3).
    requested: u32,
    /// Hard cap for this card/driver (1 on <= 8 GB cards, or after driver refusal).
    cap: u32,
    /// Currently permitted passes (`1..=cap`).
    allowed: u32,
    /// Reason `allowed < requested` (or `cap < requested`).
    reason: PassReason,
    /// Consecutive presents with `used > budget`.
    over_presents: u32,
    /// When the current continuous over-budget streak started.
    over_since: Option<Instant>,
    /// Current exponential backoff duration.
    wait: Duration,
    /// Earliest instant to retry adding a pass after backoff.
    retry: Option<Instant>,
    /// Whether an over-budget drop happened (enables extra retry hysteresis).
    had_over_budget: bool,
    /// When initial settle waiting began (while `cardmem` trims to `NR_RESERVE`).
    settle_since: Option<Instant>,
    /// Next instant to re-check `affordable` during the settle window.
    next_check: Option<Instant>,
}

impl PassBudget {
    /// Minimum consecutive over-budget presents and duration before dropping a pass:
    /// short spikes pass, while real over-budget stalls drop promptly even at low fps.
    const OVER_MIN_PRESENTS: u32 = 30;
    const OVER_HOLD: Duration = Duration::from_secs(2);
    const OVER_STALL_PRESENTS: u32 = 10;
    const OVER_STALL_HOLD: Duration = Duration::from_secs(3);
    const INITIAL_WAIT: Duration = Duration::from_secs(60);
    const MAX_WAIT: Duration = Duration::from_secs(600);
    const SETTLE_WINDOW: Duration = Duration::from_secs(15);
    const SETTLE_RECHECK: Duration = Duration::from_secs(2);

    fn new(dedicated: u64, requested: u32) -> Self {
        let cap = pass_limit(dedicated, requested);
        let reason = if cap < requested { PassReason::CardLimit } else { PassReason::None };
        Self {
            requested,
            cap,
            allowed: cap,
            reason,
            over_presents: 0,
            over_since: None,
            wait: Self::INITIAL_WAIT,
            retry: None,
            had_over_budget: false,
            settle_since: None,
            next_check: None,
        }
    }

    fn requested(&self) -> u32 {
        self.requested
    }

    fn retry_hysteresis(&self) -> bool {
        self.had_over_budget
    }

    fn limit(&mut self, passes: u32, reason: PassReason, now: Instant) {
        self.allowed = passes.clamp(1, self.cap);
        self.reason = if self.allowed < self.requested { reason } else { PassReason::None };
        self.over_presents = 0;
        self.over_since = None;
        self.settle_since = None;
        self.next_check = None;
        self.retry = Some(now + self.wait);
        self.wait = (self.wait * 2).min(Self::MAX_WAIT);
    }

    /// The card or the driver refused an extra pass: not asked for again.
    fn settle(&mut self, passes: u32, reason: PassReason) {
        self.cap = passes.clamp(1, self.cap);
        self.allowed = self.cap;
        self.reason = if self.cap < self.requested { reason } else { PassReason::None };
        self.over_presents = 0;
        self.over_since = None;
        self.retry = None;
        self.settle_since = None;
        self.next_check = None;
    }

    /// The passes allowed at this present, of which `built` are made.
    /// `over_budget` is `Some(true)` only when DXGI usage exceeds the active budget.
    fn update(&mut self, over_budget: Option<bool>, built: u32, now: Instant) -> u32 {
        match over_budget {
            Some(true) => {
                self.over_presents = self.over_presents.saturating_add(1);
                let since = *self.over_since.get_or_insert(now);
                let elapsed = now.saturating_duration_since(since);
                let sustained = (self.over_presents >= Self::OVER_MIN_PRESENTS && elapsed >= Self::OVER_HOLD)
                    || (self.over_presents >= Self::OVER_STALL_PRESENTS && elapsed >= Self::OVER_STALL_HOLD);
                if sustained && self.allowed > 1 && built > 1 {
                    self.had_over_budget = true;
                    self.limit(built.saturating_sub(1).max(1), PassReason::OverBudget, now);
                }
            }
            Some(false) => {
                self.over_presents = 0;
                self.over_since = None;
                if self.allowed < self.cap && self.retry.is_some_and(|at| now >= at) {
                    self.retry = None;
                    self.allowed = (self.allowed + 1).min(self.cap);
                    self.settle_since = None;
                    self.next_check = None;
                }
            }
            None => {}
        }
        self.allowed
    }

    /// Whether `present` should attempt to build another pass now.
    fn should_try_add(&self, built: u32, over_budget: bool, now: Instant) -> bool {
        built < self.allowed && !over_budget && self.next_check.is_none_or(|at| now >= at)
    }

    /// Called when `affordable` says another pass does not fit right now.
    /// Returns `true` while still inside the initial settle window (keep `NR_RESERVE`
    /// and wake trimming), or `false` once entering exponential backoff.
    fn on_unaffordable(&mut self, built: u32, now: Instant) -> bool {
        if self.had_over_budget {
            self.limit(built, PassReason::LowMemory, now);
            return false;
        }
        let since = *self.settle_since.get_or_insert(now);
        if now.saturating_duration_since(since) < Self::SETTLE_WINDOW {
            self.next_check = Some(now + Self::SETTLE_RECHECK);
            self.reason = PassReason::LowMemory;
            true
        } else {
            self.limit(built, PassReason::LowMemory, now);
            false
        }
    }

    /// Called after an extra pass model was successfully created.
    fn on_added(&mut self, built: u32) {
        self.settle_since = None;
        self.next_check = None;
        if built >= self.cap {
            self.reason = if self.cap < self.requested { PassReason::CardLimit } else { PassReason::None };
            self.wait = Self::INITIAL_WAIT;
        }
    }

    /// Bytes to reserve in `cardmem::Figures::target()` for unbuilt extra passes.
    /// Zero for 1x, <= 8 GB cards, once all allowed passes are built, or during backoff.
    fn reserve_bytes(&self, work: [u32; 2], built: u32) -> u64 {
        if self.cap <= 1 || built >= self.allowed || self.retry.is_some() || self.had_over_budget {
            return 0;
        }
        extra_pass_bytes(work, built.max(1), self.allowed)
    }

    /// Honest reason for `nr::status()` and the one-line-per-change log.
    fn status_reason(&self, running: u32) -> PassReason {
        if running >= self.requested {
            return PassReason::None;
        }
        if self.cap < self.requested && running >= self.cap {
            return self.reason;
        }
        if running < self.allowed && self.settle_since.is_none() {
            return PassReason::Preparing;
        }
        if self.reason != PassReason::None { self.reason } else { PassReason::LowMemory }
    }
}

fn work_size(size: [u32; 2], scale: f32) -> [u32; 2] {
    if scale >= 1.0 {
        return size;
    }
    let side = |v: u32| (((v as f32 * scale).round() as u32) & !1).clamp(64.min(v), v);
    size.map(side)
}

/// How our passes read and write the title's picture.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Picture {
    /// HDR10: PQ over BT.2020.
    hdr: bool,
    /// The format our passes view the picture in.
    view: DXGI_FORMAT,
    /// That view decodes sRGB itself.
    srgb_view: bool,
    /// The resolved picture's format: the view's without sRGB (an
    /// unordered access view cannot be sRGB), and one a copy takes to the
    /// picture.
    store: DXGI_FORMAT,
}

/// The picture's resource format as our passes take it, where they can:
/// 8 or 10 bits a channel, and HDR10 (`hdr`, the swap chain's colour
/// space) only in 10 bits.
fn picture(resource: DXGI_FORMAT, hdr: bool) -> Option<Picture> {
    let (view, srgb_view) = match resource.0 {
        27 | 28 => (28, false),
        29 => (29, true),
        87 | 90 => (87, false),
        91 => (91, true),
        23 | 24 => (24, false),
        _ => return None,
    };
    if hdr && view != 24 {
        return None;
    }
    let store = match view {
        29 => 28,
        91 => 87,
        v => v,
    };
    Some(Picture {
        hdr,
        view: DXGI_FORMAT(view),
        srgb_view,
        store: DXGI_FORMAT(store),
    })
}

fn valid_surface(desc: &D3D12_RESOURCE_DESC) -> bool {
    desc.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE2D
        && desc.Width >= 64
        && desc.Height >= 64
        && desc.MipLevels == 1
        && desc.DepthOrArraySize == 1
        && desc.SampleDesc.Count == 1
        && desc.SampleDesc.Quality == 0
        && desc.Flags.0 & D3D12_RESOURCE_FLAG_DENY_SHADER_RESOURCE.0 == 0
}

fn usable(device: &ID3D12Device, format: DXGI_FORMAT, store: bool, sample: bool) -> bool {
    let mut support = D3D12_FEATURE_DATA_FORMAT_SUPPORT {
        Format: format,
        ..Default::default()
    };
    // SAFETY: a plain query into a struct of its size.
    let asked = unsafe {
        device.CheckFeatureSupport(
            D3D12_FEATURE_FORMAT_SUPPORT,
            (&raw mut support).cast(),
            size_of_val(&support) as u32,
        )
    };
    asked.is_ok()
        && support.Support1.0 & D3D12_FORMAT_SUPPORT1_SHADER_LOAD.0 != 0
        && (!sample || support.Support1.0 & D3D12_FORMAT_SUPPORT1_SHADER_SAMPLE.0 != 0)
        && (!store
            || (support.Support1.0 & D3D12_FORMAT_SUPPORT1_TYPED_UNORDERED_ACCESS_VIEW.0 != 0
                && support.Support2.0 & D3D12_FORMAT_SUPPORT2_UAV_TYPED_STORE.0 != 0))
}

/// Our compute passes (`nr/shader.hlsl`): the root signature, the
/// pipeline and a ring of descriptors.
#[derive(Clone)]
struct Pass {
    device: ID3D12Device,
    root: ID3D12RootSignature,
    pipeline: ID3D12PipelineState,
    views: ID3D12DescriptorHeap,
    cpu: usize,
    gpu: u64,
    step: u32,
}

const SHADER: &str = include_str!("shader.hlsl");

/// The shader's constants, as its `Params`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
struct Constants {
    mode: u32,
    hdr: u32,
    src_srgb: u32,
    same_size: u32,
    src: [u32; 2],
    work: [u32; 2],
    white: f32,
    max_ratio: f32,
    pad: [f32; 2],
}

const CONSTANT_WORDS: u32 = (size_of::<Constants>() / 4) as u32;
const _: () = assert!(CONSTANT_WORDS == 12);

/// Descriptors a frame takes: three views read and one written, for each
/// of the two passes.
const VIEWS_PER_FRAME: u32 = 8;
/// Frames whose descriptors are kept before they are written again: more
/// than lists of ours are ever in flight.
const VIEW_RING: u32 = 16;

impl Pass {
    fn new(device: &ID3D12Device) -> Result<Pass, String> {
        let ranges = [
            D3D12_DESCRIPTOR_RANGE {
                RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_SRV,
                NumDescriptors: 3,
                BaseShaderRegister: 0,
                RegisterSpace: 0,
                OffsetInDescriptorsFromTableStart: 0,
            },
            D3D12_DESCRIPTOR_RANGE {
                RangeType: D3D12_DESCRIPTOR_RANGE_TYPE_UAV,
                NumDescriptors: 1,
                BaseShaderRegister: 0,
                RegisterSpace: 0,
                OffsetInDescriptorsFromTableStart: 3,
            },
        ];
        let params = [
            D3D12_ROOT_PARAMETER {
                ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
                Anonymous: D3D12_ROOT_PARAMETER_0 {
                    Constants: D3D12_ROOT_CONSTANTS {
                        ShaderRegister: 0,
                        RegisterSpace: 0,
                        Num32BitValues: CONSTANT_WORDS,
                    },
                },
                ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
            },
            D3D12_ROOT_PARAMETER {
                ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
                Anonymous: D3D12_ROOT_PARAMETER_0 {
                    DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE {
                        NumDescriptorRanges: ranges.len() as u32,
                        pDescriptorRanges: ranges.as_ptr(),
                    },
                },
                ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
            },
        ];
        let sampler = D3D12_STATIC_SAMPLER_DESC {
            Filter: D3D12_FILTER_MIN_MAG_MIP_LINEAR,
            AddressU: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
            AddressV: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
            AddressW: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
            MaxLOD: f32::MAX,
            ShaderRegister: 0,
            RegisterSpace: 0,
            ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
            ..Default::default()
        };
        let desc = D3D12_ROOT_SIGNATURE_DESC {
            NumParameters: params.len() as u32,
            pParameters: params.as_ptr(),
            NumStaticSamplers: 1,
            pStaticSamplers: &sampler,
            Flags: D3D12_ROOT_SIGNATURE_FLAG_NONE,
        };
        let code = crate::host::compile(
            SHADER,
            windows::core::s!("main"),
            windows::core::s!("cs_5_1"),
        )
        .map_err(|e| format!("its shader did not compile ({e})"))?;
        let kind = D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV;
        // SAFETY: the descriptions point at live parameters, ranges, sampler
        // and code; the blob's bytes are used before it is dropped.
        unsafe {
            let mut blob: Option<windows::Win32::Graphics::Direct3D::ID3DBlob> = None;
            D3D12SerializeRootSignature(&desc, D3D_ROOT_SIGNATURE_VERSION_1, &mut blob, None)
                .map_err(|e| format!("its root signature was refused ({e})"))?;
            let blob = blob.ok_or("no root signature blob")?;
            let bytes = std::slice::from_raw_parts(
                blob.GetBufferPointer().cast::<u8>(),
                blob.GetBufferSize(),
            );
            let root: ID3D12RootSignature = device
                .CreateRootSignature(0, bytes)
                .map_err(|e| format!("its root signature was not made ({e})"))?;
            let pipeline: ID3D12PipelineState = device
                .CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
                    pRootSignature: std::mem::transmute_copy(&root),
                    CS: D3D12_SHADER_BYTECODE {
                        pShaderBytecode: code.as_ptr().cast(),
                        BytecodeLength: code.len(),
                    },
                    ..Default::default()
                })
                .map_err(|e| format!("its pipeline was not made ({e})"))?;
            let views: ID3D12DescriptorHeap = device
                .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                    Type: kind,
                    NumDescriptors: VIEWS_PER_FRAME * VIEW_RING,
                    Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                    NodeMask: 0,
                })
                .map_err(|e| format!("its descriptor heap was not made ({e})"))?;
            Ok(Pass {
                device: device.clone(),
                cpu: views.GetCPUDescriptorHandleForHeapStart().ptr,
                gpu: views.GetGPUDescriptorHandleForHeapStart().ptr,
                step: device.GetDescriptorHandleIncrementSize(kind),
                root,
                pipeline,
                views,
            })
        }
    }

    /// Records one dispatch over `groups_of` pixels into `list`: `read` as
    /// t0 to t2 (none: a null view), `target` as u0, with `constants`.
    /// Descriptors from `slot` on are written: no list still to run may
    /// use them.
    ///
    /// # Safety
    /// An open list of ours; the resources live and in the states the
    /// views ask for until the list has run.
    unsafe fn dispatch(
        &self,
        list: &ID3D12GraphicsCommandList,
        slot: u32,
        read: [Option<(&ID3D12Resource, DXGI_FORMAT)>; 3],
        target: (&ID3D12Resource, DXGI_FORMAT),
        constants: &Constants,
        groups_of: [u32; 2],
    ) {
        let cpu = |at: u32| D3D12_CPU_DESCRIPTOR_HANDLE {
            ptr: self.cpu + ((slot + at) * self.step) as usize,
        };
        let srv = |format: DXGI_FORMAT| D3D12_SHADER_RESOURCE_VIEW_DESC {
            Format: format,
            ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
            Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
            Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                Texture2D: D3D12_TEX2D_SRV {
                    MostDetailedMip: 0,
                    MipLevels: 1,
                    ..Default::default()
                },
            },
        };
        // SAFETY: the caller's.
        unsafe {
            for (at, view) in read.iter().enumerate() {
                let at = cpu(at as u32);
                match view {
                    Some((resource, format)) => {
                        self.device
                            .CreateShaderResourceView(*resource, Some(&srv(*format)), at)
                    }
                    None => self.device.CreateShaderResourceView(
                        None::<&ID3D12Resource>,
                        Some(&srv(PROXY_FORMAT)),
                        at,
                    ),
                }
                crate::shows::wrote(
                    at,
                    view.map(|(r, _)| r),
                    "as a view of neural rendering's passes",
                );
            }
            let uav = D3D12_UNORDERED_ACCESS_VIEW_DESC {
                Format: target.1,
                ViewDimension: D3D12_UAV_DIMENSION_TEXTURE2D,
                Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 {
                    Texture2D: D3D12_TEX2D_UAV {
                        MipSlice: 0,
                        PlaneSlice: 0,
                    },
                },
            };
            self.device.CreateUnorderedAccessView(
                target.0,
                None::<&ID3D12Resource>,
                Some(&uav),
                cpu(3),
            );
            crate::shows::wrote(
                cpu(3),
                Some(target.0),
                "as the target of neural rendering's passes",
            );
            list.SetDescriptorHeaps(&[Some(self.views.clone())]);
            list.SetComputeRootSignature(&self.root);
            list.SetPipelineState(&self.pipeline);
            list.SetComputeRoot32BitConstants(0, CONSTANT_WORDS, (&raw const *constants).cast(), 0);
            list.SetComputeRootDescriptorTable(
                1,
                D3D12_GPU_DESCRIPTOR_HANDLE {
                    ptr: self.gpu + u64::from(slot * self.step),
                },
            );
            list.Dispatch(groups_of[0].div_ceil(8), groups_of[1].div_ceil(8), 1);
        }
    }
}


/// The proxy the model is shown and what it gives, at its working size, and the resolved picture.
struct Textures {
    proxy: ID3D12Resource,
    model: ID3D12Resource,
    /// What the second pass gives and the third is shown, made with the second pass.
    ping: Option<ID3D12Resource>,
    resolved: Arc<HostTexture>,
}

/// What the textures and the feature are made for.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Made {
    size: [u32; 2],
    work: [u32; 2],
    picture: Picture,
}

/// One pass's model, with a history of its own.
struct PassModel {
    feature: Arc<Feature>,
    /// Our fence's value behind the list that made it.
    made_at: u64,
    /// Nothing was evaluated with it yet.
    fresh: bool,
}

struct OwnList {
    allocator: ID3D12CommandAllocator,
    list: ID3D12GraphicsCommandList,
    sent: u64,
}

struct State {
    fence: ID3D12Fence,
    sent: u64,
    lists: Vec<OwnList>,
    pass: Pass,
    made: Option<(Made, Textures)>,
    /// One model for each pass, in order.
    models: Vec<PassModel>,
    budget: PassBudget,
    /// Things lists of ours name, each until our fence passes its value.
    retiring: Vec<(u64, Box<dyn Any + Send>)>,
    last_serial: u64,
    /// The last present was not evaluated, so the model's history is stale.
    gap: bool,
    failures: u32,
}

// SAFETY: free-threaded host objects, used under [`STATE`].
unsafe impl Send for State {}

static STATE: Mutex<Option<State>> = Mutex::new(None);

fn texture(host: &Host, [width, height]: [u32; 2], format: DXGI_FORMAT, state: D3D12_RESOURCE_STATES) -> Result<ID3D12Resource, String> {
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
        Width: u64::from(width),
        Height: height,
        DepthOrArraySize: 1,
        MipLevels: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
        ..Default::default()
    };
    let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
    let mut made: Option<ID3D12Resource> = None;
    // SAFETY: plain creation of a texture.
    let result = unsafe { host.device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, state, None, &mut made) };
    match (result, made) {
        (Ok(()), Some(texture)) => {
            crate::hostmem::committed(crate::hostmem::Pool::Sharpen, &heap, &texture);
            Ok(texture)
        }
        (result, _) => Err(format!("a {width}x{height} texture could not be made ({result:?})")),
    }
}

impl State {
    fn new(host: &Host) -> Result<Self, String> {
        // SAFETY: plain object creation.
        let fence = unsafe { host.device.CreateFence::<ID3D12Fence>(0, D3D12_FENCE_FLAG_NONE) }
            .map_err(|e| format!("no fence ({e})"))?;
        Ok(Self {
            fence,
            sent: 0,
            lists: Vec::new(),
            pass: Pass::new(&host.device)?,
            made: None,
            models: Vec::new(),
            budget: PassBudget::new(host.adapter_memory(), passes()),
            retiring: Vec::new(),
            last_serial: 0,
            gap: true,
            failures: 0,
        })
    }

    /// Lets go of what finished lists named. Our fence's value, or none on a removed device.
    fn reap(&mut self) -> Option<u64> {
        // SAFETY: our fence.
        let finished = unsafe { self.fence.GetCompletedValue() };
        if finished == u64::MAX {
            return None;
        }
        self.retiring.retain(|(value, _)| *value > finished);
        Some(finished)
    }

    fn retire_made(&mut self) {
        self.keep_models(0);
        if let Some((_, textures)) = self.made.take() {
            self.retiring.push((self.sent + LINGER, Box::new(textures)));
        }
        self.gap = true;
    }

    /// Lets go of the models past the first `count`, and of the texture only they use.
    fn keep_models(&mut self, count: usize) {
        for model in self.models.drain(count.min(self.models.len())..) {
            self.retiring.push((self.sent, Box::new(model.feature)));
        }
        if self.models.len() < 2
            && let Some(ping) = self.made.as_mut().and_then(|(_, t)| t.ping.take())
        {
            self.retiring.push((self.sent, Box::new(ping)));
        }
    }

    /// Makes the next pass's model on a list of its own; it is used once that has run.
    fn make_model(&mut self, host: &Host, ngx: &'static Ngx, settings: &Settings, work: [u32; 2]) -> Result<(), String> {
        let mut made = Err("the list that makes the feature did not run".to_owned());
        let ran = self.run(host, |list| {
            let _held = crate::dlss::lock();
            made = super::make(ngx, settings, list.as_raw(), work);
        });
        let feature = Arc::new(made?);
        if !ran {
            self.retiring.push((self.sent, Box::new(feature)));
            return Err("the list that makes the feature did not run".to_owned());
        }
        self.models.push(PassModel { feature, made_at: self.sent, fresh: true });
        Ok(())
    }

    /// Creates the shared ping texture if needed and builds the next pass's model.
    fn build_extra_pass(&mut self, host: &Host, ngx: &'static Ngx, settings: &Settings, work: [u32; 2]) -> bool {
        let built = self.models.len() as u32;
        let ping = match self.made.as_mut() {
            Some((_, textures)) if textures.ping.is_none() => {
                texture(host, work, PROXY_FORMAT, OUTPUT_REST).map(|ping| textures.ping = Some(ping))
            }
            _ => Ok(()),
        };
        match ping.and_then(|()| self.make_model(host, ngx, settings, work)) {
            Ok(()) => {
                tracing::info!(
                    passes = built + 1,
                    asked = self.budget.requested(),
                    "DLSS 5 neural rendering: a pass was added"
                );
                true
            }
            Err(why) => {
                tracing::warn!(passes = built, "DLSS 5 neural rendering: no further pass ({why})");
                self.budget.settle(built, PassReason::Refused);
                self.keep_models(built as usize);
                false
            }
        }
    }

    /// Adds one pass if the card's memory has room for it. The passes there are go on meanwhile.
    fn add_pass(&mut self, host: &Host, ngx: &'static Ngx, settings: &Settings, work: [u32; 2], now: Instant) {
        let built = self.models.len() as u32;
        let memory = crate::cardmem::figures_readonly(true);
        if affordable(memory, work, built, built + 1, self.budget.retry_hysteresis()) == built {
            if self.budget.on_unaffordable(built, now) {
                crate::cardmem::trim::wake();
            }
            return;
        }
        if self.build_extra_pass(host, ngx, settings, work) {
            self.budget.on_added(self.models.len() as u32);
        }
    }

    /// Records into a list of ours and runs it on the graphics queue behind the title's work.
    fn run(&mut self, host: &Host, record: impl FnOnce(&ID3D12GraphicsCommandList)) -> bool {
        let Some(finished) = self.reap() else { return false };
        let index = match self.lists.iter().position(|l| l.sent <= finished) {
            Some(i) => i,
            None => {
                // SAFETY: plain object creation.
                let made = unsafe {
                    (|| -> windows::core::Result<OwnList> {
                        let allocator: ID3D12CommandAllocator =
                            host.device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT)?;
                        let list: ID3D12GraphicsCommandList =
                            host.device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None)?;
                        list.Close()?;
                        Ok(OwnList { allocator, list, sent: 0 })
                    })()
                };
                match made {
                    Ok(list) => {
                        self.lists.push(list);
                        self.lists.len() - 1
                    }
                    Err(_) => return false,
                }
            }
        };
        let own = &mut self.lists[index];
        // SAFETY: the list's last run has finished, and `record` records into an open list.
        let recorded = unsafe {
            (|| -> windows::core::Result<()> {
                own.allocator.Reset()?;
                own.list.Reset(&own.allocator, None)?;
                record(&own.list);
                own.list.Close()
            })()
        };
        if recorded.is_err() {
            return false;
        }
        let next = self.sent + 1;
        match host.run_own_over_picture(&own.list, &self.fence, next) {
            OwnRun::Submitted => {
                own.sent = next;
                self.sent = next;
                true
            }
            OwnRun::NotSubmitted(_) => false,
            OwnRun::SignalFailed(error) => {
                // The list may run, and nothing tells when it has finished: what it names is kept.
                give_up(format!("a submitted list could not be tracked ({error})"));
                own.sent = u64::MAX;
                false
            }
        }
    }
}

/// The picture to show in place of `shown`: with the model's change, or none to show it as it is.
pub(crate) fn present(host: &Host, shown: &HostTexture) -> Option<Arc<HostTexture>> {
    if !super::at_present() {
        return None;
    }
    let ngx = crate::dlss::ngx()?;
    let settings = super::settings()?;
    let mut guard = STATE.lock().unwrap_or_else(|e| e.into_inner());
    if super::pause_for_generation() {
        crate::cardmem::set_nr_reserve(0);
        if let Some(state) = guard.as_mut() {
            state.gap = true;
        }
        return None;
    }
    let inputs = crate::dlssfg::peek_for_nr();
    if guard.is_none() {
        inputs.as_ref()?;
        match State::new(host) {
            Ok(state) => *guard = Some(state),
            Err(why) => {
                give_up(why);
                return None;
            }
        }
    }
    let state = guard.as_mut()?;
    let finished = state.reap()?;
    let Some(inputs) = inputs.filter(|i| i.serial != state.last_serial) else {
        state.gap = true;
        return None;
    };
    state.last_serial = inputs.serial;
    // SAFETY: a live resource.
    let desc = unsafe { shown.texture.GetDesc() };
    let size = [desc.Width as u32, desc.Height];
    let hdr = crate::hdr::hdr_active();
    let Some(kind) = picture(desc.Format, hdr).filter(|p| {
        valid_surface(&desc)
            && (state.made.as_ref().is_some_and(|(m, _)| m.picture == *p)
                || (usable(&host.device, p.view, false, false)
                    && usable(&host.device, p.store, true, false)
                    && usable(&host.device, PROXY_FORMAT, true, true)))
    }) else {
        static SAID: AtomicBool = AtomicBool::new(false);
        if !SAID.swap(true, Relaxed) {
            tracing::info!(format = desc.Format.0, hdr, "DLSS 5 neural rendering: a picture of this kind is shown as it is (said once)");
        }
        state.gap = true;
        return None;
    };
    let work = work_size(size, scale());
    let made = Made { size, work, picture: kind };
    if state.made.as_ref().is_none_or(|(m, _)| *m != made) {
        state.retire_made();
        let textures = (|| {
            Ok::<_, String>(Textures {
                proxy: texture(host, work, PROXY_FORMAT, PROXY_REST)?,
                model: texture(host, work, PROXY_FORMAT, OUTPUT_REST)?,
                ping: None,
                resolved: Arc::new(HostTexture::own(
                    texture(host, size, kind.store, D3D12_RESOURCE_STATE_COMMON)?,
                    D3D12_RESOURCE_STATE_COMMON.0 as u32,
                )),
            })
        })();
        match textures {
            Ok(textures) => state.made = Some((made, textures)),
            Err(why) => {
                give_up(why);
                return None;
            }
        }
    }
    let now = Instant::now();
    let memory = crate::cardmem::figures_readonly(false);
    let over_budget = memory.map(|f| f.over_budget());
    let allowed = state.budget.update(over_budget, state.models.len() as u32, now);
    if state.models.len() > allowed as usize {
        state.keep_models(allowed as usize);
    }
    let Some(first) = state.models.first() else {
        let before_used = memory.map_or(0, |f| f.used);
        match state.make_model(host, ngx, settings, work) {
            Ok(()) => {
                // Pre-build extra passes early before streaming fills the card, using a conservative
                // floor in case DXGI usage has not yet reflected the just-created feature.
                if allowed > 1 && over_budget != Some(true) {
                    let mut used_floor = before_used.saturating_add(model_bytes(work));
                    while state.models.len() < allowed as usize {
                        let built = state.models.len() as u32;
                        let fresh = crate::cardmem::figures_readonly(true).map(|mut f| {
                            f.used = f.used.max(used_floor);
                            f
                        });
                        if affordable(fresh, work, built, allowed, state.budget.retry_hysteresis()) <= built {
                            break;
                        }
                        let cost = extra_pass_bytes(work, built, built + 1);
                        if !state.build_extra_pass(host, ngx, settings, work) {
                            break;
                        }
                        state.budget.on_added(state.models.len() as u32);
                        used_floor = fresh.map_or(used_floor, |f| f.used).saturating_add(cost);
                    }
                }
                crate::cardmem::set_nr_reserve(state.budget.reserve_bytes(work, state.models.len() as u32));
                tracing::info!(
                    picture = format_args!("{}x{} format {}", size[0], size[1], desc.Format.0),
                    model = format_args!("{}x{}", work[0], work[1]),
                    hdr10 = kind.hdr,
                    built = state.models.len(),
                    asked = state.budget.requested(),
                    "DLSS 5 neural rendering: runs on the finished picture"
                );
            }
            Err(why) => give_up(why),
        }
        state.gap = true;
        return None;
    };
    let made_at = first.made_at;
    if made_at > finished || (state.sent + 1).saturating_sub(u64::from(VIEW_RING)) > finished {
        // The feature's list, or the last list that used this frame's descriptors, is still to run.
        state.gap = true;
        return None;
    }
    // Add any remaining passes once earlier ones finished initializing on the GPU.
    if state.budget.should_try_add(state.models.len() as u32, over_budget == Some(true), now)
        && state.models.iter().all(|m| m.made_at <= finished)
    {
        state.add_pass(host, ngx, settings, work, now);
    }
    crate::cardmem::set_nr_reserve(state.budget.reserve_bytes(work, state.models.len() as u32));
    let (proxy, model, ping, resolved) = {
        let (_, textures) = state.made.as_ref()?;
        (textures.proxy.clone(), textures.model.clone(), textures.ping.clone(), textures.resolved.clone())
    };
    let stale = inputs.reset || state.gap;
    let chain: Vec<(Arc<Feature>, bool)> = state
        .models
        .iter()
        .take_while(|m| m.made_at <= finished)
        .take(if ping.is_some() { 3 } else { 1 })
        .map(|m| (m.feature.clone(), stale || m.fresh))
        .collect();
    let constants = Constants {
        mode: 0,
        hdr: u32::from(kind.hdr),
        src_srgb: u32::from(kind.srgb_view),
        same_size: u32::from(work == size),
        src: size,
        work,
        white: crate::hdr::paper_white(),
        max_ratio: MAX_RATIO,
        pad: [0.0; 2],
    };
    let extent = |texture: &ID3D12Resource| {
        // SAFETY: a live resource.
        let desc = unsafe { texture.GetDesc() };
        [desc.Width as u32, desc.Height]
    };
    let guides = Guides {
        color: std::ptr::null_mut(),
        output: std::ptr::null_mut(),
        depth: inputs.depth.as_raw(),
        vectors: inputs.vectors.as_raw(),
        size: work,
        depth_size: guide_region(inputs.render, extent(&inputs.depth)),
        vectors_size: guide_region(inputs.vectors_size, extent(&inputs.vectors)),
        vectors_scale: inputs.vectors_scale,
        jitter: [0.0; 2],
        reset: stale,
        depth_inverted: inputs.depth_inverted,
    };
    let slot = ((state.sent + 1) % u64::from(VIEW_RING)) as u32 * VIEWS_PER_FRAME;
    let pass = state.pass.clone();
    let count = chain.len();
    let shown_view = Some((&shown.texture, kind.view));
    let mut result = None;
    let mut reached = 0;
    let ran = state.run(host, |list| {
        let (read, unread) = crate::barriers::bracket(shown, crate::barriers::ACCESS_SHADER_RESOURCE);
        // SAFETY: an open list of ours; the title's picture, bracketed to where a shader reads it;
        // our textures, at rest before and after.
        unsafe {
            crate::barriers::record_textures(list, &read);
            list.ResourceBarrier(&[transition(&proxy, PROXY_REST, D3D12_RESOURCE_STATE_UNORDERED_ACCESS)]);
            pass.dispatch(list, slot, [shown_view, None, None], (&proxy, PROXY_FORMAT), &constants, work);
            list.ResourceBarrier(&[transition(&proxy, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, PROXY_REST)]);
        }
        // The first pass reads the proxy, and the later ones what the one before wrote. The proxy
        // stays as it was: the resolve compares it with the last pass's picture.
        let surface = |s: Surface| match s {
            Surface::Proxy => &proxy,
            Surface::Model => &model,
            Surface::Ping => ping.as_ref().unwrap_or(&model),
        };
        const READ: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE;
        let mut last = Surface::Model;
        let mut code = 0;
        for (at, (feature, reset)) in chain.iter().enumerate() {
            let (color, output) = surfaces(at);
            // SAFETY: an open list of ours; the states follow the passes before.
            unsafe {
                if at > 0 {
                    list.ResourceBarrier(&[transition(surface(color), OUTPUT_REST, READ)]);
                }
                if at > 1 {
                    list.ResourceBarrier(&[transition(surface(output), READ, OUTPUT_REST)]);
                }
            }
            let _held = crate::dlss::lock();
            let map = Map { params: feature.params as *mut Params, layout: ngx.layout };
            let guides =
                Guides { color: surface(color).as_raw(), output: surface(output).as_raw(), reset: *reset, ..guides };
            super::set_evaluation(&map, settings, &guides);
            // SAFETY: an open list, and a live feature and map under the NGX lock.
            code = unsafe { feature.evaluate(ngx, list.as_raw() as *mut c_void) };
            (last, reached) = (output, at);
            if !succeeded(code) {
                break;
            }
        }
        result = Some(code);
        // SAFETY: as above; the dispatch sets again everything the model's evaluation changed.
        unsafe {
            if succeeded(code) {
                let last = surface(last);
                list.ResourceBarrier(&[
                    transition(last, OUTPUT_REST, READ),
                    transition(&resolved.texture, D3D12_RESOURCE_STATE_COMMON, OUTPUT_REST),
                ]);
                pass.dispatch(
                    list,
                    slot + 4,
                    [shown_view, Some((&proxy, PROXY_FORMAT)), Some((last, PROXY_FORMAT))],
                    (&resolved.texture, kind.store),
                    &Constants { mode: 1, ..constants },
                    size,
                );
                list.ResourceBarrier(&[
                    transition(last, READ, OUTPUT_REST),
                    transition(&resolved.texture, OUTPUT_REST, D3D12_RESOURCE_STATE_COMMON),
                ]);
            }
            if reached > 0 {
                // What the last pass read.
                list.ResourceBarrier(&[transition(surface(surfaces(reached).0), READ, OUTPUT_REST)]);
            }
            crate::barriers::record_textures(list, &unread);
        }
    });
    // The copies' share, and the picture's reference: kept until the list has run.
    state.retiring.push((state.sent, Box::new((inputs, shown.texture.clone(), chain))));
    match result {
        Some(code) if ran && succeeded(code) => {
            state.gap = false;
            state.failures = 0;
            state.models.iter_mut().take(count).for_each(|m| m.fresh = false);
            let running = count as u32;
            let reason = state.budget.status_reason(running);
            super::evaluated(size, work, running, state.budget.requested(), reason);
            Some(resolved)
        }
        refused => {
            state.gap = true;
            if ran && reached > 0 {
                let keep = reached as u32;
                tracing::warn!(pass = reached + 1, keep, "DLSS 5 neural rendering: an extra pass was refused");
                state.budget.settle(keep, PassReason::Refused);
                state.keep_models(reached);
                crate::cardmem::set_nr_reserve(0);
                super::report_passes(keep, state.budget.requested(), PassReason::Refused);
                return None;
            }
            state.failures += 1;
            if state.failures >= GIVE_UP_AFTER {
                give_up(match refused {
                    Some(code) if !succeeded(code) => format!("evaluation failed ({})", result_text(code)),
                    _ => "its lists did not run".to_owned(),
                });
            }
            None
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Surface {
    Proxy,
    Model,
    Ping,
}

/// What pass `at` (from 0) is shown, and where it writes.
const fn surfaces(at: usize) -> (Surface, Surface) {
    match at {
        0 => (Surface::Proxy, Surface::Model),
        1 => (Surface::Model, Surface::Ping),
        _ => (Surface::Ping, Surface::Model),
    }
}

/// The part of a guide texture the frame uses: the whole texture where the frame did not say.
fn guide_region(used: [u32; 2], texture: [u32; 2]) -> [u32; 2] {
    [0, 1].map(|i| if used[i] == 0 { texture[i] } else { used[i].min(texture[i]) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn working_size() {
        assert_eq!(parse_scale(None), 1.0);
        assert_eq!(parse_scale(Some("75%")), 0.75);
        assert_eq!(parse_scale(Some(" 50 ")), 0.5);
        assert_eq!(parse_scale(Some("40")), 1.0);
        assert_eq!(work_size([2560, 1440], 1.0), [2560, 1440]);
        assert_eq!(work_size([2560, 1440], 0.75), [1920, 1080]);
        assert_eq!(work_size([2560, 1440], 0.25), [640, 360]);
        assert_eq!(work_size([100, 100], 0.25), [64, 64]);
    }

    #[test]
    fn pass_counts() {
        for (text, count) in [("1x", 1), ("2x", 2), ("3×", 3), (" 3 ", 3), ("4", 1), ("", 1)] {
            assert_eq!(parse_passes(Some(text)), count, "{text}");
        }
        assert_eq!(parse_passes(None), 1);
        assert_eq!(pass_limit(8 << 30, 3), 1);
        assert_eq!(pass_limit(12 << 30, 3), 3);
        // Each pass reads what the one before wrote, never the texture it writes.
        for at in 1..3 {
            assert_eq!(surfaces(at).0, surfaces(at - 1).1);
            assert_ne!(surfaces(at).0, surfaces(at).1);
        }
    }

    #[test]
    fn passes_fit_the_free_memory() {
        let card = |budget: u64, used: u64| Some(Figures { budget: budget << 20, system: budget << 20, used: used << 20, non_local: [0; 2] });
        // At 1920x1080 a model takes 420 MiB and ping takes ~8 MiB; ceiling is budget - 256 MiB.
        assert_eq!(affordable(card(10_810, 9600), [1920, 1080], 1, 3, false), 3);
        assert_eq!(affordable(card(10_810, 10_000), [1920, 1080], 1, 3, false), 2);
        assert_eq!(affordable(card(10_810, 10_200), [1920, 1080], 1, 3, false), 1);
        assert_eq!(affordable(None, [1920, 1080], 1, 3, false), 1);

        // A 12 GB card (10919 MiB budget) at 2560x1440 scale 100: ~545 MiB/pass + 14 MiB ping.
        assert_eq!(model_bytes([2560, 1440]) >> 20, 544);
        assert_eq!(affordable(card(10_919, 9100), [2560, 1440], 1, 3, false), 3);
        assert_eq!(affordable(card(10_919, 10_016), [2560, 1440], 1, 3, false), 2);
        assert_eq!(affordable(card(10_919, 10_016), [2560, 1440], 2, 3, false), 3);
        assert_eq!(affordable(card(10_919, 10_200), [2560, 1440], 1, 3, false), 1);
        // Retry after an over-budget drop demands an extra 256 MiB hysteresis.
        assert_eq!(affordable(card(10_919, 10_016), [2560, 1440], 2, 3, true), 2);
        assert_eq!(affordable(card(10_919, 9800), [2560, 1440], 2, 3, true), 3);

        // Roomy 24 GB card at 4K easily fits 3x.
        assert_eq!(affordable(card(23_000, 11_000), [3840, 2160], 1, 3, false), 3);
    }

    #[test]
    fn sams_card_keeps_extra_passes_while_critical_within_budget_and_reserves_before_build() {
        let start = Instant::now();
        let mut b = PassBudget::new(12 << 30, 3);
        // Before passes 2 and 3 are built, their memory is reserved in cardmem's target.
        let reserve = b.reserve_bytes([2560, 1440], 1);
        assert_eq!(reserve, extra_pass_bytes([2560, 1440], 1, 3));
        assert!(reserve > (1000 << 20) && reserve < (1200 << 20));
        // Once all 3 passes are built, reservation drops to zero.
        b.on_added(3);
        assert_eq!(b.reserve_bytes([2560, 1440], 3), 0);
        assert_eq!(b.status_reason(3), PassReason::None);
        // Merely critical (87-94% used, within budget) never drops passes.
        for s in 0..300 {
            assert_eq!(b.update(Some(false), 3, start + Duration::from_secs(s)), 3);
        }
        // 1x reserves nothing and keeps identical behaviour.
        let one = PassBudget::new(12 << 30, 1);
        assert_eq!(one.reserve_bytes([2560, 1440], 1), 0);
        assert!(!one.should_try_add(1, false, start));
        assert_eq!(one.status_reason(1), PassReason::None);
    }

    #[test]
    fn eight_gb_card_stays_capped_to_one_pass_with_honest_reason() {
        let start = Instant::now();
        let mut b = PassBudget::new(8 << 30, 3);
        assert_eq!(b.update(Some(false), 1, start), 1);
        assert!(!b.should_try_add(1, false, start));
        assert_eq!(b.reserve_bytes([2560, 1440], 1), 0);
        assert_eq!(b.status_reason(1), PassReason::CardLimit);
    }

    #[test]
    fn over_budget_steps_down_after_sustained_spill_without_flapping() {
        let start = Instant::now();
        let mut b = PassBudget::new(12 << 30, 3);
        // A short 1-second spike over budget (60 presents) does not drop passes.
        for i in 0..60u64 {
            assert_eq!(b.update(Some(true), 3, start + Duration::from_millis(i * 16)), 3);
        }
        // Returning within budget resets the streak.
        assert_eq!(b.update(Some(false), 3, start + Duration::from_secs(2)), 3);

        // Sustained over budget (>= 30 presents and >= 2 s) drops 3 -> 2, not straight to 1.
        let t0 = start + Duration::from_secs(5);
        for i in 0..29u64 {
            assert_eq!(b.update(Some(true), 3, t0 + Duration::from_millis(i * 75)), 3);
        }
        assert_eq!(b.update(Some(true), 3, t0 + Duration::from_millis(29 * 75)), 2);
        assert_eq!(b.status_reason(2), PassReason::OverBudget);
        assert_eq!(b.reserve_bytes([2560, 1440], 2), 0, "no target reserve during backoff");

        // No retry before the 60 s cooldown.
        assert_eq!(b.update(Some(false), 2, t0 + Duration::from_secs(60)), 2);
        // Even after 60 s, if memory is still tight (fails retry hysteresis), backoff doubles without flapping.
        let t1 = t0 + Duration::from_secs(63);
        assert_eq!(b.update(Some(false), 2, t1), 3);
        assert!(b.retry_hysteresis());
        assert!(!b.on_unaffordable(2, t1));
        assert_eq!(b.status_reason(2), PassReason::LowMemory);
        assert_eq!(b.update(Some(false), 2, t1 + Duration::from_secs(119)), 2);
        assert_eq!(b.update(Some(false), 2, t1 + Duration::from_secs(121)), 3);

        // Low-fps paging stall (10 presents over 3 s) drops 2 -> 1 promptly.
        let t2 = t1 + Duration::from_secs(130);
        for i in 0..9u64 {
            assert_eq!(b.update(Some(true), 2, t2 + Duration::from_millis(i * 350)), 3);
        }
        assert_eq!(b.update(Some(true), 2, t2 + Duration::from_millis(9 * 350)), 1);

        // Driver refusal settles permanently.
        b.settle(1, PassReason::Refused);
        assert_eq!(b.status_reason(1), PassReason::Refused);
        assert_eq!(b.update(Some(false), 1, t2 + Duration::from_secs(9999)), 1);
    }

    #[test]
    fn initial_settle_window_releases_reserve_if_card_stays_full() {
        let start = Instant::now();
        let mut b = PassBudget::new(12 << 30, 3);
        assert!(b.on_unaffordable(1, start));
        assert!(b.reserve_bytes([2560, 1440], 1) > 0, "keeps reserve while streaming settles");
        assert!(!b.should_try_add(1, false, start + Duration::from_secs(1)));
        assert!(b.should_try_add(1, false, start + Duration::from_secs(2)));
        // Past SETTLE_WINDOW, release the reserve and enter backoff cleanly.
        assert!(!b.on_unaffordable(1, start + PassBudget::SETTLE_WINDOW));
        assert_eq!(b.reserve_bytes([2560, 1440], 1), 0);
        assert_eq!(b.status_reason(1), PassReason::LowMemory);
    }

    #[test]
    fn only_display_encoded_pictures_are_taken() {
        // R16G16B16A16_FLOAT and R11G11B10_FLOAT: scene light, never shown to the model.
        for format in [10, 26] {
            assert!(picture(DXGI_FORMAT(format), false).is_none());
        }
        let sdr = picture(DXGI_FORMAT(29), false).unwrap();
        assert!(sdr.srgb_view && !sdr.hdr && sdr.store == DXGI_FORMAT(28));
        assert!(picture(DXGI_FORMAT(24), true).unwrap().hdr);
        assert!(picture(DXGI_FORMAT(28), true).is_none());
    }

    #[test]
    fn the_shader_compiles() {
        crate::host::compile(SHADER, windows::core::s!("main"), windows::core::s!("cs_5_1")).unwrap();
    }

    #[test]
    fn guides_stay_inside_their_textures() {
        assert_eq!(guide_region([1712, 960], [1712, 960]), [1712, 960]);
        assert_eq!(guide_region([0, 0], [64, 32]), [64, 32]);
        assert_eq!(guide_region([100, 10], [64, 32]), [64, 10]);
    }

    /// Runs the real `nvngx_dlssnr.dll` model on the real GPU without the game, feeding a real
    /// screenshot through 1, 2, and 3 chained passes (using the exact `surfaces()` and HLSL
    /// encode/resolve path) to prove multi-pass visually changes the image and that resolve uses
    /// the last pass.
    ///
    /// Run with:
    /// `LARP_DLSS_NR=1 LARP_DLSS_NR_PATH=<dir>\nvngx_dlssnr.dll LARP_DLSS_PATH=<dir>\streamline LARP_TEST_NR_IMAGE=<image.png> cargo test --offline -p larp-gpu --lib nr::present::tests::real_gpu_multipass_chain_differs_and_resolves_last_pass -- --ignored --nocapture`
    #[test]
    #[ignore = "needs real NVIDIA GPU, D3D12 Agility SDK, and nvngx_dlssnr.dll"]
    fn real_gpu_multipass_chain_differs_and_resolves_last_pass() {
        use std::os::windows::ffi::OsStrExt;
        use std::path::Path;
        use windows::Win32::Foundation::{CloseHandle, GENERIC_READ};
        use windows::Win32::Graphics::Dxgi::Common::{
            DXGI_FORMAT_R16G16_FLOAT, DXGI_FORMAT_R32_FLOAT, DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_FORMAT_UNKNOWN,
        };
        use windows::Win32::Graphics::Imaging::{
            CLSID_WICImagingFactory, GUID_WICPixelFormat32bppRGBA, IWICImagingFactory,
            WICBitmapDitherTypeNone, WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnDemand,
        };
        use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx};
        use windows::Win32::System::Threading::{CreateEventW, INFINITE, WaitForSingleObject};
        use windows::core::PCWSTR;

        fn load_png_rgba(path: &Path) -> (u32, u32, Vec<u8>) {
            let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
            unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                let factory: IWICImagingFactory =
                    CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
                        .expect("WIC factory");
                let decoder = factory
                    .CreateDecoderFromFilename(
                        PCWSTR(wide.as_ptr()),
                        None,
                        GENERIC_READ,
                        WICDecodeMetadataCacheOnDemand,
                    )
                    .expect("open screenshot");
                let frame = decoder.GetFrame(0).expect("frame 0");
                let mut w = 0u32;
                let mut h = 0u32;
                frame.GetSize(&mut w, &mut h).expect("image size");
                let conv = factory.CreateFormatConverter().expect("format converter");
                conv.Initialize(
                    &frame,
                    &GUID_WICPixelFormat32bppRGBA,
                    WICBitmapDitherTypeNone,
                    None,
                    0.0,
                    WICBitmapPaletteTypeCustom,
                )
                .expect("convert to RGBA8");
                let stride = w * 4;
                let mut pixels = vec![0u8; (stride * h) as usize];
                conv.CopyPixels(std::ptr::null(), stride, &mut pixels).expect("copy pixels");
                (w, h, pixels)
            }
        }

        fn aligned_pitch(row_bytes: u32) -> u32 {
            (row_bytes + 255) & !255
        }

        fn make_buffer(device: &ID3D12Device, heap_type: D3D12_HEAP_TYPE, size: u64, state: D3D12_RESOURCE_STATES) -> ID3D12Resource {
            let heap = D3D12_HEAP_PROPERTIES { Type: heap_type, ..Default::default() };
            let desc = D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
                Width: size,
                Height: 1,
                DepthOrArraySize: 1,
                MipLevels: 1,
                Format: DXGI_FORMAT_UNKNOWN,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
                ..Default::default()
            };
            let mut out: Option<ID3D12Resource> = None;
            unsafe { device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, state, None, &mut out) }
                .expect("buffer");
            out.unwrap()
        }

        fn make_tex(device: &ID3D12Device, w: u32, h: u32, format: DXGI_FORMAT, flags: D3D12_RESOURCE_FLAGS, state: D3D12_RESOURCE_STATES) -> ID3D12Resource {
            let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
            let desc = D3D12_RESOURCE_DESC {
                Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
                Width: u64::from(w),
                Height: h,
                DepthOrArraySize: 1,
                MipLevels: 1,
                Format: format,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Flags: flags,
                ..Default::default()
            };
            let mut out: Option<ID3D12Resource> = None;
            unsafe { device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, state, None, &mut out) }
                .expect("texture");
            out.unwrap()
        }

        fn diff_stats(a: &[u8], b: &[u8]) -> (f64, u8) {
            assert_eq!(a.len(), b.len());
            let mut sum = 0u64;
            let mut max = 0u8;
            let mut channels = 0u64;
            for (pa, pb) in a.chunks_exact(4).zip(b.chunks_exact(4)) {
                for c in 0..3 {
                    let d = pa[c].abs_diff(pb[c]);
                    sum += u64::from(d);
                    if d > max {
                        max = d;
                    }
                    channels += 1;
                }
            }
            (sum as f64 / channels as f64, max)
        }

        let img_path = std::env::var("LARP_TEST_NR_IMAGE").expect("set LARP_TEST_NR_IMAGE to a PNG screenshot");
        let (w, h, input_rgba) = load_png_rgba(Path::new(&img_path));
        let size = [w, h];
        eprintln!("NR GPU proof: image {img_path} ({w}x{h})");

        let prep = crate::dlss::prepare().expect("dlss::prepare");
        eprintln!("NR GPU proof: dlss::prepare -> {prep}");
        let host = crate::host::host().expect("host device");
        let ngx = crate::dlss::ngx().expect("ngx");
        let settings = super::super::settings().expect("LARP_DLSS_NR=1 must be set");
        assert!(super::super::at_present(), "openNR direct_model must be active (check LARP_DLSS_NR_PATH)");

        let device = &host.device;
        let queue: ID3D12CommandQueue = unsafe {
            device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC {
                Type: D3D12_COMMAND_LIST_TYPE_DIRECT,
                ..Default::default()
            })
        }
        .expect("direct queue");
        let freq = unsafe { queue.GetTimestampFrequency() }.expect("timestamp freq");
        let alloc: ID3D12CommandAllocator =
            unsafe { device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT) }.expect("alloc");
        let list: ID3D12GraphicsCommandList =
            unsafe { device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &alloc, None) }.expect("list");
        unsafe { list.Close() }.expect("close");
        let fence: ID3D12Fence = unsafe { device.CreateFence(0, D3D12_FENCE_FLAG_NONE) }.expect("fence");
        let event = unsafe { CreateEventW(None, false, false, None) }.expect("event");
        let fence_val = std::cell::Cell::new(0u64);

        let submit_and_wait = |record: &mut dyn FnMut(&ID3D12GraphicsCommandList)| unsafe {
            alloc.Reset().expect("reset alloc");
            list.Reset(&alloc, None).expect("reset list");
            record(&list);
            list.Close().expect("close list");
            queue.ExecuteCommandLists(&[Some(list.clone().into())]);
            let next = fence_val.get() + 1;
            fence_val.set(next);
            queue.Signal(&fence, next).expect("signal");
            if fence.GetCompletedValue() < next {
                fence.SetEventOnCompletion(next, event).expect("set event");
                WaitForSingleObject(event, INFINITE);
            }
        };

        let shown = make_tex(device, w, h, DXGI_FORMAT_R8G8B8A8_UNORM, D3D12_RESOURCE_FLAG_NONE, D3D12_RESOURCE_STATE_COPY_DEST);
        let depth = make_tex(device, w, h, DXGI_FORMAT_R32_FLOAT, D3D12_RESOURCE_FLAG_NONE, D3D12_RESOURCE_STATE_COPY_DEST);
        let vectors = make_tex(device, w, h, DXGI_FORMAT_R16G16_FLOAT, D3D12_RESOURCE_FLAG_NONE, D3D12_RESOURCE_STATE_COPY_DEST);
        let proxy = make_tex(device, w, h, PROXY_FORMAT, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS, PROXY_REST);
        let model_tex = make_tex(device, w, h, PROXY_FORMAT, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS, OUTPUT_REST);
        let ping_tex = make_tex(device, w, h, PROXY_FORMAT, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS, OUTPUT_REST);
        let resolved = make_tex(device, w, h, PROXY_FORMAT, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_COMMON);

        let pitch4 = aligned_pitch(w * 4);
        let upload_rgba = make_buffer(device, D3D12_HEAP_TYPE_UPLOAD, u64::from(pitch4) * u64::from(h), D3D12_RESOURCE_STATE_GENERIC_READ);
        let upload_depth = make_buffer(device, D3D12_HEAP_TYPE_UPLOAD, u64::from(pitch4) * u64::from(h), D3D12_RESOURCE_STATE_GENERIC_READ);
        let upload_mvec = make_buffer(device, D3D12_HEAP_TYPE_UPLOAD, u64::from(pitch4) * u64::from(h), D3D12_RESOURCE_STATE_GENERIC_READ);
        let readback = make_buffer(device, D3D12_HEAP_TYPE_READBACK, u64::from(pitch4) * u64::from(h), D3D12_RESOURCE_STATE_COPY_DEST);

        unsafe {
            let mut ptr = std::ptr::null_mut();
            upload_rgba.Map(0, None, Some(&mut ptr)).expect("map rgba");
            for y in 0..h as usize {
                std::ptr::copy_nonoverlapping(
                    input_rgba.as_ptr().add(y * (w as usize) * 4),
                    ptr.cast::<u8>().add(y * pitch4 as usize),
                    (w as usize) * 4,
                );
            }
            upload_rgba.Unmap(0, None);

            let mut dptr = std::ptr::null_mut();
            upload_depth.Map(0, None, Some(&mut dptr)).expect("map depth");
            let depth_row: Vec<u8> = (0..w).flat_map(|_| 0.5f32.to_le_bytes()).collect();
            for y in 0..h as usize {
                std::ptr::copy_nonoverlapping(depth_row.as_ptr(), dptr.cast::<u8>().add(y * pitch4 as usize), depth_row.len());
            }
            upload_depth.Unmap(0, None);

            let mut mptr = std::ptr::null_mut();
            upload_mvec.Map(0, None, Some(&mut mptr)).expect("map mvec");
            std::ptr::write_bytes(mptr.cast::<u8>(), 0, (pitch4 * h) as usize);
            upload_mvec.Unmap(0, None);
        }

        let copy_buf_to_tex = |l: &ID3D12GraphicsCommandList, dst: &ID3D12Resource, src: &ID3D12Resource, format: DXGI_FORMAT| unsafe {
            let dst_loc = D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::transmute_copy(dst),
                Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
            };
            let src_loc = D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::transmute_copy(src),
                Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                    PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                        Offset: 0,
                        Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
                            Format: format,
                            Width: w,
                            Height: h,
                            Depth: 1,
                            RowPitch: pitch4,
                        },
                    },
                },
            };
            l.CopyTextureRegion(&dst_loc, 0, 0, 0, &src_loc, None);
        };

        submit_and_wait(&mut |l| unsafe {
            copy_buf_to_tex(l, &shown, &upload_rgba, DXGI_FORMAT_R8G8B8A8_UNORM);
            copy_buf_to_tex(l, &depth, &upload_depth, DXGI_FORMAT_R32_FLOAT);
            copy_buf_to_tex(l, &vectors, &upload_mvec, DXGI_FORMAT_R16G16_FLOAT);
            l.ResourceBarrier(&[
                transition(&shown, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE),
                transition(&depth, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE),
                transition(&vectors, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE),
            ]);
        });

        let ts_heap: ID3D12QueryHeap = unsafe {
            let mut out: Option<ID3D12QueryHeap> = None;
            device
                .CreateQueryHeap(
                    &D3D12_QUERY_HEAP_DESC {
                        Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP,
                        Count: 2,
                        NodeMask: 0,
                    },
                    &mut out,
                )
                .expect("timestamp heap");
            out.unwrap()
        };
        let ts_buf = make_buffer(device, D3D12_HEAP_TYPE_READBACK, 16, D3D12_RESOURCE_STATE_COPY_DEST);

        let pass = Pass::new(device).expect("Pass::new");

        // Build 3 independent pass features, matching State::models.
        let mut features = Vec::with_capacity(3);
        for idx in 0..3 {
            let mut made: Option<Result<Feature, String>> = None;
            submit_and_wait(&mut |l| {
                let _held = crate::dlss::lock();
                made = Some(super::super::make(ngx, settings, l.as_raw(), size));
            });
            features.push(made.unwrap().unwrap_or_else(|e| panic!("make pass {}: {e}", idx + 1)));
        }

        let constants = Constants {
            mode: 0,
            hdr: 0,
            src_srgb: 0,
            same_size: 1,
            src: size,
            work: size,
            white: 200.0,
            max_ratio: MAX_RATIO,
            pad: [0.0; 2],
        };
        let base_guides = Guides {
            color: std::ptr::null_mut(),
            output: std::ptr::null_mut(),
            depth: depth.as_raw(),
            vectors: vectors.as_raw(),
            size,
            depth_size: size,
            vectors_size: size,
            vectors_scale: [1.0, 1.0],
            jitter: [0.0, 0.0],
            reset: false,
            depth_inverted: false,
        };

        let read_tex = |tex: &ID3D12Resource, rest: D3D12_RESOURCE_STATES| -> Vec<u8> {
            submit_and_wait(&mut |l| unsafe {
                l.ResourceBarrier(&[transition(tex, rest, D3D12_RESOURCE_STATE_COPY_SOURCE)]);
                let dst_loc = D3D12_TEXTURE_COPY_LOCATION {
                    pResource: std::mem::transmute_copy(&readback),
                    Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                    Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                        PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                            Offset: 0,
                            Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
                                Format: PROXY_FORMAT,
                                Width: w,
                                Height: h,
                                Depth: 1,
                                RowPitch: pitch4,
                            },
                        },
                    },
                };
                let src_loc = D3D12_TEXTURE_COPY_LOCATION {
                    pResource: std::mem::transmute_copy(tex),
                    Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                    Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
                };
                l.CopyTextureRegion(&dst_loc, 0, 0, 0, &src_loc, None);
                l.ResourceBarrier(&[transition(tex, D3D12_RESOURCE_STATE_COPY_SOURCE, rest)]);
            });
            let mut out = vec![0u8; (w * h * 4) as usize];
            unsafe {
                let mut ptr = std::ptr::null_mut();
                readback.Map(0, None, Some(&mut ptr)).expect("map readback");
                for y in 0..h as usize {
                    std::ptr::copy_nonoverlapping(
                        ptr.cast::<u8>().add(y * pitch4 as usize),
                        out.as_mut_ptr().add(y * (w as usize) * 4),
                        (w as usize) * 4,
                    );
                }
                readback.Unmap(0, None);
            }
            out
        };

        let run_passes = |count: usize| -> (Vec<u8>, Vec<u8>, Vec<u8>, f64) {
            const FRAMES: usize = 16;
            const WARMUP: usize = 4;
            let mut ms_sum = 0.0f64;
            let mut last_surface = Surface::Model;
            for frame in 0..FRAMES {
                let reset = frame == 0;
                let slot = ((frame % VIEW_RING as usize) as u32) * VIEWS_PER_FRAME;
                let mut eval_code = 0u32;
                submit_and_wait(&mut |l| unsafe {
                    l.EndQuery(&ts_heap, D3D12_QUERY_TYPE_TIMESTAMP, 0);
                    l.ResourceBarrier(&[transition(&proxy, PROXY_REST, D3D12_RESOURCE_STATE_UNORDERED_ACCESS)]);
                    pass.dispatch(l, slot, [Some((&shown, PROXY_FORMAT)), None, None], (&proxy, PROXY_FORMAT), &constants, size);
                    l.ResourceBarrier(&[transition(&proxy, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, PROXY_REST)]);

                    let surface = |s: Surface| match s {
                        Surface::Proxy => &proxy,
                        Surface::Model => &model_tex,
                        Surface::Ping => &ping_tex,
                    };
                    const READ: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE;
                    let mut last = Surface::Model;
                    let mut reached = 0usize;
                    for (at, feature) in features.iter().take(count).enumerate() {
                        let (color, output) = surfaces(at);
                        if at > 0 {
                            l.ResourceBarrier(&[transition(surface(color), OUTPUT_REST, READ)]);
                        }
                        if at > 1 {
                            l.ResourceBarrier(&[transition(surface(output), READ, OUTPUT_REST)]);
                        }
                        let _held = crate::dlss::lock();
                        let map = Map { params: feature.params as *mut Params, layout: ngx.layout };
                        let guides = Guides {
                            color: surface(color).as_raw(),
                            output: surface(output).as_raw(),
                            reset,
                            ..base_guides
                        };
                        super::super::set_evaluation(&map, settings, &guides);
                        eval_code = feature.evaluate(ngx, l.as_raw() as *mut c_void);
                        (last, reached) = (output, at);
                        if !succeeded(eval_code) {
                            break;
                        }
                    }
                    last_surface = last;
                    if succeeded(eval_code) {
                        let last_tex = surface(last);
                        l.ResourceBarrier(&[
                            transition(last_tex, OUTPUT_REST, READ),
                            transition(&resolved, D3D12_RESOURCE_STATE_COMMON, OUTPUT_REST),
                        ]);
                        pass.dispatch(
                            l,
                            slot + 4,
                            [Some((&shown, PROXY_FORMAT)), Some((&proxy, PROXY_FORMAT)), Some((last_tex, PROXY_FORMAT))],
                            (&resolved, PROXY_FORMAT),
                            &Constants { mode: 1, ..constants },
                            size,
                        );
                        l.ResourceBarrier(&[
                            transition(last_tex, READ, OUTPUT_REST),
                            transition(&resolved, OUTPUT_REST, D3D12_RESOURCE_STATE_COMMON),
                        ]);
                    }
                    if reached > 0 {
                        l.ResourceBarrier(&[transition(surface(surfaces(reached).0), READ, OUTPUT_REST)]);
                    }
                    l.EndQuery(&ts_heap, D3D12_QUERY_TYPE_TIMESTAMP, 1);
                    l.ResolveQueryData(&ts_heap, D3D12_QUERY_TYPE_TIMESTAMP, 0, 2, &ts_buf, 0);
                });
                assert!(succeeded(eval_code), "pass count {count} frame {frame} failed: {}", result_text(eval_code));
                if frame >= WARMUP {
                    let mut ticks = [0u64; 2];
                    unsafe {
                        let mut ptr = std::ptr::null_mut();
                        ts_buf.Map(0, None, Some(&mut ptr)).expect("map ts");
                        std::ptr::copy_nonoverlapping(ptr.cast::<u64>(), ticks.as_mut_ptr(), 2);
                        ts_buf.Unmap(0, None);
                    }
                    ms_sum += (ticks[1].saturating_sub(ticks[0]) as f64) * 1000.0 / (freq as f64);
                }
            }
            let avg_ms = ms_sum / ((FRAMES - WARMUP) as f64);
            let resolved_px = read_tex(&resolved, D3D12_RESOURCE_STATE_COMMON);
            let last_tex = if last_surface == Surface::Ping { &ping_tex } else { &model_tex };
            let prev_tex = if last_surface == Surface::Ping { &model_tex } else { &ping_tex };
            let last_px = read_tex(last_tex, OUTPUT_REST);
            let prev_px = read_tex(prev_tex, OUTPUT_REST);
            (resolved_px, last_px, prev_px, avg_ms)
        };

        // Warm up GPU clocks before timing 1x/2x/3x so all three measure at boost clock.
        let _ = run_passes(1);
        let (out_1x, last_1x, _, ms_1x) = run_passes(1);
        let (out_2x, last_2x, prev_2x, ms_2x) = run_passes(2);
        let (out_3x, last_3x, prev_3x, ms_3x) = run_passes(3);

        let (m_in_1, x_in_1) = diff_stats(&input_rgba, &out_1x);
        let (m_1_2, x_1_2) = diff_stats(&out_1x, &out_2x);
        let (m_2_3, x_2_3) = diff_stats(&out_2x, &out_3x);
        let (m_1_3, x_1_3) = diff_stats(&out_1x, &out_3x);
        let (m_res1, x_res1) = diff_stats(&out_1x, &last_1x);
        let (m_res2, x_res2) = diff_stats(&out_2x, &last_2x);
        let (m_res2_prev, _) = diff_stats(&out_2x, &prev_2x);
        let (m_res3, x_res3) = diff_stats(&out_3x, &last_3x);
        let (m_res3_prev, _) = diff_stats(&out_3x, &prev_3x);

        eprintln!("NR GPU proof RESULTS ({w}x{h}, 16 frames settled):");
        eprintln!("  input vs 1x : mean={m_in_1:.4}/255, max={x_in_1}/255");
        eprintln!("  1x vs 2x    : mean={m_1_2:.4}/255, max={x_1_2}/255");
        eprintln!("  2x vs 3x    : mean={m_2_3:.4}/255, max={x_2_3}/255");
        eprintln!("  1x vs 3x    : mean={m_1_3:.4}/255, max={x_1_3}/255");
        eprintln!("  GPU time/fr : 1x={ms_1x:.3} ms, 2x={ms_2x:.3} ms, 3x={ms_3x:.3} ms");
        eprintln!("  resolve==last: 1x mean={m_res1:.4} (max={x_res1}), 2x mean={m_res2:.4} (max={x_res2}, vs pass1={m_res2_prev:.4}), 3x mean={m_res3:.4} (max={x_res3}, vs pass2={m_res3_prev:.4})");

        unsafe { let _ = CloseHandle(event); }
        drop(features);

        assert!(m_1_2 > 0.01, "2x must visibly differ from 1x (mean={m_1_2})");
        assert!(m_2_3 > 0.01, "3x must visibly differ from 2x (mean={m_2_3})");
        assert!(m_res2 < 1.0 && m_res2 < m_res2_prev, "2x resolve must use last pass (ping), not pass 1");
        assert!(m_res3 < 1.0 && m_res3 < m_res3_prev, "3x resolve must use last pass (model), not pass 2");
    }
}
