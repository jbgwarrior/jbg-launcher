//! Direct loader for the unsigned openNR model (RTX 20/30/40).
//!
//! Signed NGX refuses `nvngx_dlssnr.dll` without NVIDIA's signature (`0xbad00004`), so the one
//! pinned openNR build is loaded here and called through its own D3D12 exports. NGX still owns the
//! parameter maps. Any other file stays on the NGX path, where NVIDIA's signature check applies.
//!
//! Ported from vodka (`crates/larp-gpu/src/dlss/nr/runtime`, GPL-3.0-or-later), which adapted the
//! direct ABI from larpcity/larp#3157 by @Git-Uzair and @morphberry for @clshortfuse's openNR.

use std::cell::Cell;
use std::ffi::{CStr, c_void};
use std::fs::File;
use std::io::Read;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};

use windows::Win32::Graphics::Direct3D12::ID3D12Device;
use windows::core::Interface;
use windows_sys::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, HMODULE, SetLastError};
use windows_sys::Win32::System::Diagnostics::Debug::{
    IMAGE_DIRECTORY_ENTRY_IAT, IMAGE_NT_HEADERS64, IMAGE_NT_OPTIONAL_HDR64_MAGIC,
};
use windows_sys::Win32::System::LibraryLoader::{
    GetModuleFileNameA, GetModuleFileNameW, GetModuleHandleW, GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32,
    LoadLibraryExW,
};
use windows_sys::Win32::System::Memory::{PAGE_READWRITE, VirtualProtect};
use windows_sys::Win32::System::ProcessStatus::{GetModuleInformation, MODULEINFO};
use windows_sys::Win32::System::Threading::GetCurrentProcess;

use crate::dlss::{CreateFeature, EvaluateFeature, Map, Ngx, Params, ReleaseFeature, result_text, succeeded};

/// openNR 310.9.16.0, the FP16 entry of `packaging/frontier-launcher/bin/graphicsmods.sha256`.
const MODEL_SHA256: &str = "cdfa6c1ec784867182164c7836f324f087b5c9f374d0c9fe46f54999feabf3ed";
const MODEL_BYTES: u64 = 276_162_560;
/// Drivers before 610.88 have no Neural Rendering support, and calling the model there can hang the GPU.
const MIN_DRIVER: u32 = 610_88;
const APP_ID: u64 = 0x2448_0451;

type Init = unsafe extern "C" fn(u64, *const u16, *mut c_void, u32, *mut Params) -> u32;

/// The pinned model file, held open without write or delete sharing so it cannot change after its check.
pub(super) struct Model {
    path: PathBuf,
    _pin: File,
}

impl Model {
    /// The model at `path` if it is the pinned openNR build, else `None`.
    pub(super) fn open(path: &Path) -> Option<Self> {
        const FILE_SHARE_READ: u32 = 1;
        let path = std::path::absolute(path).ok()?;
        let pin = std::fs::OpenOptions::new().read(true).share_mode(FILE_SHARE_READ).open(&path).ok()?;
        if pin.metadata().ok()?.len() != MODEL_BYTES || sha256(&pin)? != MODEL_SHA256 {
            return None;
        }
        Some(Self { path, _pin: pin })
    }
}

/// Whether `arch` runs the openNR model. RTX 50 has NVIDIA's own signed one.
pub(super) fn supports(arch: crate::mfg::Arch) -> bool {
    matches!(arch, crate::mfg::Arch::Ada | crate::mfg::Arch::AmpereTuring)
}

/// Why the installed driver cannot run the model directly.
pub(super) fn driver_block(version: Option<u32>) -> Option<String> {
    match version {
        Some(v) if v >= MIN_DRIVER => None,
        Some(v) => Some(format!("openNR needs NVIDIA driver 610.88 or newer (installed {}.{:02})", v / 100, v % 100)),
        None => Some("the NVIDIA driver version openNR needs could not be read".to_owned()),
    }
}

/// Whether openNR has to pause: DLSS frames that only an unlocker allows hang the GPU beside it
/// (skuza-oss/vodka#2435, #3756). RTX 40 generates one frame natively, RTX 20/30 none.
pub(super) fn paused(arch: crate::mfg::Arch, unlocked: bool, generated: u32) -> bool {
    unlocked
        && match arch {
            crate::mfg::Arch::Ada => generated > 1,
            crate::mfg::Arch::AmpereTuring => generated > 0,
            _ => false,
        }
}

/// The initialized model. It stays loaded for the run, so no feature can outlive it.
pub(super) struct Session {
    create: CreateFeature,
    evaluate: EvaluateFeature,
    release: ReleaseFeature,
}

impl Session {
    /// The run's session, made at the first call. Call under the NGX lock.
    pub(super) fn get(model: &Model, device: &ID3D12Device, ngx: &Ngx) -> Result<&'static Self, String> {
        static SESSION: OnceLock<Result<Session, String>> = OnceLock::new();
        SESSION.get_or_init(|| Self::start(model, device, ngx)).as_ref().map_err(Clone::clone)
    }

    fn start(model: &Model, device: &ID3D12Device, ngx: &Ngx) -> Result<Self, String> {
        let path: Vec<u16> = model.path.as_os_str().encode_wide().chain(Some(0)).collect();
        // SAFETY: a terminated absolute path to the checked file, which `model` keeps unchanged.
        // Dependencies come from System32 only.
        let module = unsafe { LoadLibraryExW(path.as_ptr(), std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32) };
        if module.is_null() {
            return Err(format!("openNR did not load ({})", std::io::Error::last_os_error()));
        }
        let export = |name: &CStr| {
            // SAFETY: a live module and a terminated name.
            unsafe { GetProcAddress(module, name.as_ptr().cast()) }
                .map(|f| f as usize)
                .ok_or_else(|| format!("openNR has no {}", name.to_string_lossy()))
        };
        let init = export(c"NVSDK_NGX_D3D12_Init_Ext")?;
        let create = export(c"NVSDK_NGX_D3D12_CreateFeature")?;
        let evaluate = export(c"NVSDK_NGX_D3D12_EvaluateFeature")?;
        let release = export(c"NVSDK_NGX_D3D12_ReleaseFeature")?;
        // SAFETY: the D3D12 exports of the pinned x64 build, of these signatures.
        let (init, session) = unsafe {
            (
                std::mem::transmute::<usize, Init>(init),
                Self {
                    create: std::mem::transmute::<usize, CreateFeature>(create),
                    evaluate: std::mem::transmute::<usize, EvaluateFeature>(evaluate),
                    release: std::mem::transmute::<usize, ReleaseFeature>(release),
                },
            )
        };
        // SAFETY: a live module that is never unloaded.
        unsafe { redirect_module_name(module) }?;
        let mut caps = std::ptr::null_mut();
        // SAFETY: the core's export; it writes the map's pointer.
        let result = unsafe { (ngx.capability)(&mut caps) };
        if !succeeded(result) || caps.is_null() {
            return Err(format!("NGX gave no capability parameters ({})", result_text(result)));
        }
        let data: Vec<u16> = std::env::temp_dir().as_os_str().encode_wide().chain(Some(0)).collect();
        // SAFETY: the live host device and a terminated folder. The model keeps `caps`, so it is
        // left allocated once init succeeded.
        let result = as_ngx(|| unsafe {
            init(APP_ID, data.as_ptr(), device.as_raw(), crate::dlss::NGX_VERSION_API, caps)
        });
        if !succeeded(result) {
            // SAFETY: a map from `capability` that the failed init does not keep.
            unsafe { (ngx.destroy)(caps) };
            return Err(format!("openNR init failed ({})", result_text(result)));
        }
        tracing::info!(path = %model.path.display(), "DLSS 5 neural rendering: openNR model loaded directly");
        Ok(session)
    }

    /// # Safety
    /// An open host list and a live parameter map, under the NGX lock.
    pub(super) unsafe fn create(&self, list: *mut c_void, feature: i32, params: *mut Params, handle: &mut *mut c_void) -> u32 {
        // SAFETY: the caller's.
        as_ngx(|| unsafe { (self.create)(list, feature, params, handle) })
    }

    /// # Safety
    /// As [`Self::create`], with a handle this session created.
    pub(super) unsafe fn evaluate(&self, list: *mut c_void, handle: *const c_void, params: *const Params) -> u32 {
        // SAFETY: the caller's.
        as_ngx(|| unsafe { (self.evaluate)(list, handle, params, std::ptr::null()) })
    }

    /// # Safety
    /// A handle this session created that no list still to run uses, under the NGX lock.
    pub(super) unsafe fn release(&self, handle: *mut c_void) -> u32 {
        // SAFETY: the caller's.
        as_ngx(|| unsafe { (self.release)(handle) })
    }
}

/// The optional inputs openNR reads at creation, set to "none".
pub(super) fn set_creation_defaults(map: &Map) {
    map.set_i32(c"DLSSNR.Enabled", 1);
    map.set_u32(c"DLSSNR.UICorrection", 1);
    for name in [c"DLSSNR.ControlMask", c"DLSSNR.UI", c"DLSSNR.UIAlpha", c"DLSSNR.Backbuffer"] {
        map.set_resource(name, std::ptr::null_mut());
    }
    for name in [
        c"DLSSNR.UISubrectBaseX",
        c"DLSSNR.UISubrectBaseY",
        c"DLSSNR.UISubrectWidth",
        c"DLSSNR.UISubrectHeight",
        c"DLSSNR.UIAlphaSubrectBaseX",
        c"DLSSNR.UIAlphaSubrectBaseY",
        c"DLSSNR.UIAlphaSubrectWidth",
        c"DLSSNR.UIAlphaSubrectHeight",
        c"DLSSNR.BackbufferSubrectBaseX",
        c"DLSSNR.BackbufferSubrectBaseY",
        c"DLSSNR.BackbufferSubrectWidth",
        c"DLSSNR.BackbufferSubrectHeight",
    ] {
        map.set_u32(name, 0);
    }
}

// The model expects NGX's core as its caller and asks for the host executable's file name to see
// it. Its own imports of the two name functions are answered with `nvngx.dll`, only for that
// question and only on a thread inside one of the calls above.
thread_local! {
    static CALLER: Cell<HMODULE> = const { Cell::new(std::ptr::null_mut()) };
}

fn as_ngx<T>(call: impl FnOnce() -> T) -> T {
    struct Reset(HMODULE);
    impl Drop for Reset {
        fn drop(&mut self) {
            CALLER.set(self.0);
        }
    }
    // SAFETY: null names the running executable; no reference is taken.
    let _reset = Reset(CALLER.replace(unsafe { GetModuleHandleW(std::ptr::null()) }));
    call()
}

fn asks_for_caller(module: HMODULE) -> bool {
    !module.is_null() && CALLER.get() == module
}

/// Writes the name with `GetModuleFileName`'s results: the length, or `size` when cut short.
unsafe fn ngx_name<T: From<u8>>(out: *mut T, size: u32) -> u32 {
    const NAME: &[u8] = b"nvngx.dll";
    let fits = if out.is_null() { 0 } else { size as usize };
    let copied = NAME.len().min(fits.saturating_sub(1));
    if fits != 0 {
        for (i, &byte) in NAME[..copied].iter().chain(Some(&0)).enumerate() {
            // SAFETY: at most `size` elements, which the caller gave room for.
            unsafe { out.add(i).write(T::from(byte)) };
        }
    }
    if copied == NAME.len() {
        return copied as u32;
    }
    // SAFETY: sets the thread's last error.
    unsafe { SetLastError(ERROR_INSUFFICIENT_BUFFER) };
    fits as u32
}

unsafe extern "system" fn module_name_w(module: HMODULE, out: *mut u16, size: u32) -> u32 {
    // SAFETY: `GetModuleFileNameW`'s own contract.
    unsafe { if asks_for_caller(module) { ngx_name(out, size) } else { GetModuleFileNameW(module, out, size) } }
}

unsafe extern "system" fn module_name_a(module: HMODULE, out: *mut u8, size: u32) -> u32 {
    // SAFETY: `GetModuleFileNameA`'s own contract.
    unsafe { if asks_for_caller(module) { ngx_name(out, size) } else { GetModuleFileNameA(module, out, size) } }
}

/// Points the model's imports of `GetModuleFileNameW`/`A` at the two functions above.
///
/// # Safety
/// `module` is a loaded 64-bit DLL that is never unloaded.
unsafe fn redirect_module_name(module: HMODULE) -> Result<(), String> {
    let bad = || "openNR's import table is not the expected one".to_owned();
    let mut info = MODULEINFO::default();
    // SAFETY: a loaded module and an output of the size given.
    let ok = unsafe { GetModuleInformation(GetCurrentProcess(), module, &mut info, size_of::<MODULEINFO>() as u32) };
    let size = info.SizeOfImage as usize;
    if ok == 0 || size < 0x40 {
        return Err(bad());
    }
    let base = module.cast::<u8>();
    // SAFETY: the DOS header of a mapped image.
    let nt_at = unsafe { base.add(0x3c).cast::<u32>().read_unaligned() } as usize;
    if nt_at.saturating_add(size_of::<IMAGE_NT_HEADERS64>()) > size {
        return Err(bad());
    }
    // SAFETY: checked to lie in the image.
    let nt = unsafe { base.add(nt_at).cast::<IMAGE_NT_HEADERS64>().read_unaligned() };
    if nt.Signature != 0x4550
        || nt.OptionalHeader.Magic != IMAGE_NT_OPTIONAL_HDR64_MAGIC
        || nt.OptionalHeader.NumberOfRvaAndSizes <= u32::from(IMAGE_DIRECTORY_ENTRY_IAT)
    {
        return Err(bad());
    }
    let table = nt.OptionalHeader.DataDirectory[IMAGE_DIRECTORY_ENTRY_IAT as usize];
    let (start, step) = (table.VirtualAddress as usize, size_of::<usize>());
    let end = start + table.Size as usize;
    if start == 0 || end > size || start % step != 0 || end % step != 0 {
        return Err(bad());
    }
    // SAFETY: kernel32 is always loaded.
    let kernel32 = unsafe { GetModuleHandleW(windows_sys::w!("kernel32.dll")) };
    for (name, ours) in [
        (c"GetModuleFileNameW", module_name_w as *const () as usize),
        (c"GetModuleFileNameA", module_name_a as *const () as usize),
    ] {
        // SAFETY: a live module and a terminated name.
        let theirs = unsafe { GetProcAddress(kernel32, name.as_ptr().cast()) }.ok_or_else(bad)? as usize;
        let mut found = false;
        for at in (start..end).step_by(step) {
            // SAFETY: an aligned pointer the loader filled, inside the image.
            let slot = unsafe { base.add(at) }.cast::<usize>();
            // SAFETY: as above.
            if unsafe { slot.read() } == theirs {
                // SAFETY: as above; `ours` has the replaced function's signature.
                unsafe { write_slot(slot, ours) }?;
                found = true;
            }
        }
        if !found {
            return Err(bad());
        }
    }
    Ok(())
}

unsafe fn write_slot(slot: *mut usize, value: usize) -> Result<(), String> {
    let failed = || format!("openNR's import table could not be changed ({})", std::io::Error::last_os_error());
    let mut before = 0;
    // SAFETY: the page of a live slot.
    if unsafe { VirtualProtect(slot.cast(), size_of::<usize>(), PAGE_READWRITE, &mut before) } == 0 {
        return Err(failed());
    }
    // SAFETY: aligned and writable now.
    unsafe { AtomicUsize::from_ptr(slot) }.store(value, Ordering::SeqCst);
    // SAFETY: as above, back to the page's own protection.
    if unsafe { VirtualProtect(slot.cast(), size_of::<usize>(), before, &mut before) } == 0 {
        return Err(failed());
    }
    Ok(())
}

/// SHA-256 in lower-case hex by Windows CNG, which uses the CPU's SHA instructions.
fn sha256(mut reader: impl Read) -> Option<String> {
    use windows_sys::Win32::Security::Cryptography::{
        BCRYPT_SHA256_ALG_HANDLE, BCryptCreateHash, BCryptDestroyHash, BCryptFinishHash, BCryptHashData,
    };
    struct Hash(*mut c_void);
    impl Drop for Hash {
        fn drop(&mut self) {
            // SAFETY: the one handle from BCryptCreateHash.
            unsafe { BCryptDestroyHash(self.0) };
        }
    }
    let mut raw = std::ptr::null_mut();
    // SAFETY: writes the handle; CNG owns the hash object.
    if unsafe {
        BCryptCreateHash(BCRYPT_SHA256_ALG_HANDLE, &mut raw, std::ptr::null_mut(), 0, std::ptr::null(), 0, 0)
    } < 0
    {
        return None;
    }
    let hash = Hash(raw);
    let mut buffer = vec![0u8; 1 << 20];
    loop {
        let read = reader.read(&mut buffer).ok()?;
        if read == 0 {
            break;
        }
        // SAFETY: the first `read` bytes were just filled.
        if unsafe { BCryptHashData(hash.0, buffer.as_ptr(), read as u32, 0) } < 0 {
            return None;
        }
    }
    let mut digest = [0u8; 32];
    // SAFETY: exactly SHA-256's 32 writable bytes.
    if unsafe { BCryptFinishHash(hash.0, digest.as_mut_ptr(), 32, 0) } < 0 {
        return None;
    }
    Some(digest.iter().map(|b| format!("{b:02x}")).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mfg::Arch;

    #[test]
    fn hashes_as_sha256() {
        assert_eq!(
            sha256(&b"abc"[..]).unwrap(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn only_the_pinned_model_is_taken() {
        let path = std::env::temp_dir().join(format!("larp-opennr-{}.dll", std::process::id()));
        std::fs::write(&path, b"MZ").unwrap();
        assert!(Model::open(&path).is_none());
        // The right size alone is not enough.
        File::create(&path).unwrap().set_len(MODEL_BYTES).unwrap();
        assert!(Model::open(&path).is_none());
        let _ = std::fs::remove_file(&path);
        assert!(Model::open(&path).is_none());
    }

    /// Checks a real model: `LARP_TEST_DLSSNR=<dll> cargo test -p larp-gpu -- --ignored real_model`.
    #[test]
    #[ignore = "needs the openNR model"]
    fn real_model_loads_and_sees_ngx_as_its_caller() {
        let model = Model::open(Path::new(&std::env::var_os("LARP_TEST_DLSSNR").unwrap())).expect("the pinned build");
        let path: Vec<u16> = model.path.as_os_str().encode_wide().chain(Some(0)).collect();
        // SAFETY: a terminated path to the checked model, which stays loaded.
        unsafe {
            let module = LoadLibraryExW(path.as_ptr(), std::ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
            assert!(!module.is_null(), "{}", std::io::Error::last_os_error());
            for name in [
                c"NVSDK_NGX_D3D12_Init_Ext",
                c"NVSDK_NGX_D3D12_CreateFeature",
                c"NVSDK_NGX_D3D12_EvaluateFeature",
                c"NVSDK_NGX_D3D12_ReleaseFeature",
            ] {
                assert!(GetProcAddress(module, name.as_ptr().cast()).is_some(), "{name:?}");
            }
            redirect_module_name(module).unwrap();
            // Both imports point here now, so there is nothing left to redirect.
            assert!(redirect_module_name(module).is_err());
        }
    }

    #[test]
    fn cards_and_drivers() {
        assert!(supports(Arch::Ada) && supports(Arch::AmpereTuring));
        assert!(!supports(Arch::Blackwell) && !supports(Arch::Other));
        assert_eq!(driver_block(Some(621_47)), None);
        assert_eq!(driver_block(Some(610_88)), None);
        assert!(driver_block(Some(610_87)).unwrap().contains("610.87"));
        assert!(driver_block(None).is_some());
    }

    #[test]
    fn pauses_only_for_frames_an_unlocker_makes() {
        for (arch, expected) in [
            (Arch::Ada, [false, false, true, true]),
            (Arch::AmpereTuring, [false, true, true, true]),
            (Arch::Blackwell, [false; 4]),
        ] {
            for (generated, expected) in (0..).zip(expected) {
                assert_eq!(paused(arch, true, generated), expected, "{arch:?} {generated}");
                assert!(!paused(arch, false, generated));
            }
        }
    }

    #[test]
    fn the_caller_name_is_answered_only_inside_a_call_on_its_thread() {
        // SAFETY: the running executable and buffers of the sizes given.
        unsafe {
            let exe = GetModuleHandleW(std::ptr::null());
            assert!(!asks_for_caller(exe));
            as_ngx(|| {
                assert!(asks_for_caller(exe));
                assert!(!asks_for_caller(std::ptr::null_mut()));
                assert!(!asks_for_caller(GetModuleHandleW(windows_sys::w!("kernel32.dll"))));
                std::thread::spawn(|| assert!(!asks_for_caller(GetModuleHandleW(std::ptr::null())))).join().unwrap();
                let mut whole = [1u8; 10];
                assert_eq!(module_name_a(exe, whole.as_mut_ptr(), 10), 9);
                assert_eq!(&whole, b"nvngx.dll\0");
                let mut cut = [1u16; 5];
                assert_eq!(module_name_w(exe, cut.as_mut_ptr(), 4), 4);
                assert_eq!(cut, [110, 118, 110, 0, 1]);
                assert_eq!(module_name_w(exe, std::ptr::null_mut(), 0), 0);
            });
            assert!(!asks_for_caller(exe));
        }
    }
}
