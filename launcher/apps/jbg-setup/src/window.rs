//! The window of the setup program. It draws with Direct3D 12, then with
//! Windows' software Direct3D, and at last without Direct3D at all, so setup
//! also opens on a PC whose graphics driver is broken.

use crate::ui::{Action, App, Input, Place};
use anyhow::{Context, Result, ensure};
use jbg_setup::extras::Part;
use larp_ui::{
    primitives::{OutputSpec, SLOT_MIDDLE},
    resolve::OutputMode,
};
use larp_ui_d3d12::{
    device::{AdapterKind, Gpu},
    renderer::{Background, ExternalTarget, OneShot, UiRenderer},
};
use std::{
    cell::RefCell,
    collections::VecDeque,
    ffi::OsString,
    os::windows::ffi::OsStringExt,
    path::PathBuf,
    rc::{Rc, Weak},
};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::{
            Direct3D12::*,
            Dwm::*,
            Dxgi::{Common::*, *},
            Gdi::*,
        },
        System::{Com::*, Console::*, LibraryLoader::GetModuleHandleW, Power::*, Threading::*},
        UI::{
            HiDpi::*,
            Input::KeyboardAndMouse::*,
            Shell::{Common::COMDLG_FILTERSPEC, *},
            WindowsAndMessaging::*,
        },
    },
    core::{HSTRING, Interface, PCWSTR, w},
};

const WM_MOUSELEAVE: u32 = 0x02a3;
const FORMAT: DXGI_FORMAT = DXGI_FORMAT_R8G8B8A8_UNORM;
const RTV: DXGI_FORMAT = DXGI_FORMAT_R8G8B8A8_UNORM_SRGB;
const TITLE: PCWSTR = w!("JBG Launcher Setup");

/// Shows text output in the console that started this program.
pub fn console() {
    unsafe {
        let _ = AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

pub fn sorry(text: &str) {
    unsafe {
        MessageBoxW(None, &HSTRING::from(text), TITLE, MB_OK | MB_ICONWARNING);
    }
}

/// Waits until the program that started this one has closed.
pub fn wait_for(pid: u32) {
    unsafe {
        if let Ok(process) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) {
            WaitForSingleObject(process, 30_000);
            let _ = CloseHandle(process);
        }
    }
}

struct Chain {
    gpu: Gpu,
    ui: UiRenderer,
    swap: IDXGISwapChain3,
    heap: ID3D12DescriptorHeap,
    cmd: OneShot,
    background: Option<Background>,
    background_revision: u64,
    atlas: u64,
}

impl Drop for Chain {
    fn drop(&mut self) {
        let _ = self.gpu.idle();
    }
}

impl Chain {
    fn new(hwnd: HWND, spec: OutputSpec, kind: AdapterKind) -> Result<Self> {
        unsafe {
            let mut gpu = Gpu::new(kind, false)?;
            let ui = UiRenderer::new(&mut gpu, spec, Default::default(), OutputMode::SdrUnorm)?;
            ui.gate().publish(SLOT_MIDDLE);
            let heap = gpu.device.CreateDescriptorHeap::<ID3D12DescriptorHeap>(
                &D3D12_DESCRIPTOR_HEAP_DESC {
                    Type: D3D12_DESCRIPTOR_HEAP_TYPE_RTV,
                    NumDescriptors: 1,
                    ..Default::default()
                },
            )?;
            let cmd = OneShot::new(&gpu.device)?;
            cmd.list.Close()?;
            let factory: IDXGIFactory5 = CreateDXGIFactory1()?;
            let desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: spec.width,
                Height: spec.height,
                Format: FORMAT,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
                ..Default::default()
            };
            let swap = factory
                .CreateSwapChainForHwnd(&gpu.queue, hwnd, &desc, None, None)?
                .cast()?;
            factory.MakeWindowAssociation(hwnd, DXGI_MWA_NO_ALT_ENTER)?;
            Ok(Self {
                gpu,
                ui,
                swap,
                heap,
                cmd,
                background: None,
                background_revision: 0,
                atlas: 0,
            })
        }
    }

    fn draw(&mut self, app: &App) -> Result<()> {
        let packet = app.packet();
        let spec = packet.spec();
        unsafe {
            if spec != self.ui.spec() {
                self.gpu.idle()?;
                self.swap.ResizeBuffers(
                    2,
                    spec.width,
                    spec.height,
                    FORMAT,
                    DXGI_SWAP_CHAIN_FLAG(0),
                )?;
                ensure!(self.ui.resize(&mut self.gpu, spec.width, spec.height)? == spec);
                self.atlas = 0;
            }
            if self.background.is_none() || self.background_revision != app.backdrop_revision {
                self.background = Some(Background::upload(&mut self.gpu, app.backdrop())?);
                self.background_revision = app.backdrop_revision;
            }
            let atlas = app.text().atlas();
            if self.atlas != atlas.revision() {
                self.ui.upload_atlas(&mut self.gpu, atlas)?;
                self.atlas = atlas.revision();
            }
            let buffer: ID3D12Resource =
                self.swap.GetBuffer(self.swap.GetCurrentBackBufferIndex())?;
            let rtv = self.heap.GetCPUDescriptorHandleForHeapStart();
            self.gpu.device.CreateRenderTargetView(
                &buffer,
                Some(&D3D12_RENDER_TARGET_VIEW_DESC {
                    Format: RTV,
                    ViewDimension: D3D12_RTV_DIMENSION_TEXTURE2D,
                    ..Default::default()
                }),
                rtv,
            );
            let target = ExternalTarget {
                resource: &buffer,
                rtv,
                rtv_format: RTV,
                width: spec.width,
                height: spec.height,
                initial_state: D3D12_RESOURCE_STATE_PRESENT,
                final_state: D3D12_RESOURCE_STATE_PRESENT,
                supports_srv: false,
            };
            self.cmd.reset()?;
            let list = &self.cmd.list;
            if let Some(background) = &self.background {
                background.restore(list, &target)?;
            }
            let done = self.gpu.completed()?;
            let rec = self
                .ui
                .record_into_target(&self.gpu, list, packet, &target, done)?;
            if rec.stamp != Some(packet.stamp()) || rec.draws == 0 {
                if self.ui.frame().has_pending() {
                    self.ui.abandon()?;
                }
                anyhow::bail!("The picture was refused");
            }
            if let Err(e) = list.Close() {
                self.ui.abandon()?;
                return Err(e.into());
            }
            let fence = self.gpu.execute(list)?;
            self.ui.submitted(fence)?;
            self.gpu.wait(fence)?;
            self.swap.Present(1, DXGI_PRESENT(0)).ok()?;
        }
        Ok(())
    }
}

enum Event {
    Input(Input),
    Dirty,
    Close,
}

thread_local! {
    static VIEW: RefCell<Weak<RefCell<View>>> = const { RefCell::new(Weak::new()) };
    static QUEUE: RefCell<VecDeque<Event>> = const { RefCell::new(VecDeque::new()) };
}

fn send(event: Event) {
    QUEUE.with_borrow_mut(|q| q.push_back(event));
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_SIZE | WM_PAINT | WM_DISPLAYCHANGE => {
                send(Event::Dirty);
                // Dragging the edge runs its own message loop, so draw here.
                if msg == WM_SIZE
                    && let Some(view) = VIEW.with_borrow(Weak::upgrade)
                    && let Ok(mut view) = view.try_borrow_mut()
                {
                    view.render();
                }
                DefWindowProcW(hwnd, msg, w, l)
            }
            WM_MOUSELEAVE => {
                send(Event::Input(Input::Leave));
                LRESULT(0)
            }
            WM_KEYDOWN => {
                let input = match VIRTUAL_KEY(w.0 as u16) {
                    VK_TAB => Input::Tab {
                        back: GetKeyState(VK_SHIFT.0.into()) < 0,
                    },
                    VK_DOWN | VK_RIGHT => Input::Tab { back: false },
                    VK_UP | VK_LEFT => Input::Tab { back: true },
                    // Holding the key must not press the next page's button too.
                    VK_RETURN | VK_SPACE if l.0 & (1 << 30) == 0 => Input::Enter,
                    VK_ESCAPE if l.0 & (1 << 30) == 0 => Input::Escape,
                    _ => return LRESULT(0),
                };
                send(Event::Input(input));
                LRESULT(0)
            }
            WM_MOUSEMOVE => {
                let _ = TrackMouseEvent(&mut TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    ..Default::default()
                });
                let (x, y) = point(l);
                send(Event::Input(Input::Move(x, y)));
                LRESULT(0)
            }
            WM_LBUTTONDOWN => {
                SetCapture(hwnd);
                let (x, y) = point(l);
                send(Event::Input(Input::Down(x, y)));
                LRESULT(0)
            }
            WM_LBUTTONUP => {
                let (x, y) = point(l);
                send(Event::Input(Input::Up(x, y)));
                let _ = ReleaseCapture();
                LRESULT(0)
            }
            WM_GETMINMAXINFO => {
                let info = &mut *(l.0 as *mut MINMAXINFO);
                let dpi = GetDpiForWindow(hwnd).max(96);
                let area = work_area(Some(hwnd));
                let size = outer(1024, 680, dpi);
                info.ptMinTrackSize = POINT {
                    x: size.0.min(area.right - area.left),
                    y: size.1.min(area.bottom - area.top),
                };
                LRESULT(0)
            }
            WM_DPICHANGED => {
                let r = *(l.0 as *const RECT);
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    r.left,
                    r.top,
                    r.right - r.left,
                    r.bottom - r.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
                LRESULT(0)
            }
            WM_ERASEBKGND => LRESULT(1),
            WM_CLOSE => {
                send(Event::Close);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, w, l),
        }
    }
}

fn point(l: LPARAM) -> (f32, f32) {
    (l.0 as i16 as f32, (l.0 >> 16) as i16 as f32)
}

/// Window size around a client area given for 96 dpi.
fn outer(w: i32, h: i32, dpi: u32) -> (i32, i32) {
    let mut r = RECT {
        right: w * dpi as i32 / 96,
        bottom: h * dpi as i32 / 96,
        ..Default::default()
    };
    unsafe {
        let _ =
            AdjustWindowRectExForDpi(&mut r, WS_OVERLAPPEDWINDOW, false, WINDOW_EX_STYLE(0), dpi);
    }
    (r.right - r.left, r.bottom - r.top)
}

fn work_area(hwnd: Option<HWND>) -> RECT {
    unsafe {
        let monitor = match hwnd {
            Some(hwnd) => MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST),
            None => MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY),
        };
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(monitor, &mut info).as_bool() {
            return info.rcWork;
        }
        RECT {
            right: 1280,
            bottom: 720,
            ..Default::default()
        }
    }
}

struct View {
    app: App,
    hwnd: HWND,
    chain: Option<Chain>,
    /// 0 graphics card, 1 Windows' software Direct3D, 2 no Direct3D.
    tier: u8,
    failures: u8,
    spec: OutputSpec,
}

impl Drop for View {
    fn drop(&mut self) {
        self.chain.take();
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

impl View {
    fn new(app: App) -> Result<Self> {
        unsafe {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let class = w!("JbgSetupWindow");
            let instance: HINSTANCE = GetModuleHandleW(None)?.into();
            RegisterClassW(&WNDCLASSW {
                hInstance: instance,
                lpszClassName: class,
                lpfnWndProc: Some(proc),
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                // Resource 1, embedded by build.rs.
                hIcon: LoadIconW(Some(instance), PCWSTR(1 as _)).unwrap_or_default(),
                ..Default::default()
            });
            let area = work_area(None);
            let (width, height) = outer(1024, 680, GetDpiForSystem());
            let width = width.min(area.right - area.left);
            let height = height.min(area.bottom - area.top);
            let hwnd = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                class,
                TITLE,
                WS_OVERLAPPEDWINDOW,
                area.left + (area.right - area.left - width) / 2,
                area.top + (area.bottom - area.top - height) / 2,
                width,
                height,
                None,
                None,
                Some(instance),
                None,
            )?;
            let dark = 1i32;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                (&raw const dark).cast(),
                4,
            );
            Ok(Self {
                app,
                hwnd,
                chain: None,
                // The launcher reads the same variable.
                tier: match std::env::var("LARP_GUI_RENDERER").as_deref() {
                    Ok("warp") => 1,
                    Ok("soft") => 2,
                    _ => 0,
                },
                failures: 0,
                spec: OutputSpec::new(0, 0, 0),
            })
        }
    }

    /// Returns whether the window can be seen.
    fn render(&mut self) -> bool {
        unsafe {
            let mut r = RECT::default();
            if IsIconic(self.hwnd).as_bool()
                || GetClientRect(self.hwnd, &mut r).is_err()
                || r.right <= 0
                || r.bottom <= 0
            {
                return false;
            }
            let size = (r.right as u32, r.bottom as u32);
            if size != (self.spec.width, self.spec.height) {
                self.spec = self.spec.resized(size.0, size.1);
            }
        }
        if self.app.paint(self.spec).is_err() {
            return true;
        }
        while self.tier < 2 {
            let kind = if self.tier == 0 {
                AdapterKind::Hardware
            } else {
                AdapterKind::Warp
            };
            let drawn = match &mut self.chain {
                Some(chain) => chain.draw(&self.app),
                None => Chain::new(self.hwnd, self.spec, kind).and_then(|mut chain| {
                    chain.draw(&self.app)?;
                    self.chain = Some(chain);
                    Ok(())
                }),
            };
            if drawn.is_ok() {
                self.app.shown();
                return true;
            }
            // A driver update resets the card; once more, then the next way.
            let had = self.chain.take().is_some();
            if had && self.failures == 0 {
                self.failures = 1;
            } else {
                self.failures = 0;
                self.tier += 1;
            }
        }
        if self.blit().is_ok() {
            self.app.shown();
        }
        true
    }

    fn blit(&self) -> Result<()> {
        let mut img = self.app.software();
        for pixel in img.rgba.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
        }
        let (w, h) = (img.width as i32, img.height as i32);
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        unsafe {
            let dc = GetDC(Some(self.hwnd));
            let copied = StretchDIBits(
                dc,
                0,
                0,
                w,
                h,
                0,
                0,
                w,
                h,
                Some(img.rgba.as_ptr().cast()),
                &info,
                DIB_RGB_COLORS,
                SRCCOPY,
            );
            ReleaseDC(Some(self.hwnd), dc);
            ensure!(copied > 0, "The window could not be drawn");
        }
        Ok(())
    }
}

fn dialog(hwnd: HWND, title: PCWSTR, folder: bool, filters: &[COMDLG_FILTERSPEC]) -> Vec<PathBuf> {
    let pick = || -> Result<Vec<PathBuf>> {
        unsafe {
            let dialog: IFileOpenDialog =
                CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
            let kind = if folder {
                FOS_PICKFOLDERS | FOS_PATHMUSTEXIST
            } else {
                FOS_FILEMUSTEXIST | FOS_ALLOWMULTISELECT
            };
            dialog.SetOptions(FOS_FORCEFILESYSTEM | kind)?;
            dialog.SetTitle(title)?;
            if !filters.is_empty() {
                dialog.SetFileTypes(filters)?;
            }
            dialog.Show(Some(hwnd))?;
            let results = dialog.GetResults()?;
            let mut out = Vec::new();
            for i in 0..results.GetCount()? {
                let name = results.GetItemAt(i)?.GetDisplayName(SIGDN_FILESYSPATH)?;
                let path = OsString::from_wide(name.as_wide());
                CoTaskMemFree(Some(name.0.cast()));
                out.push(path.into());
            }
            Ok(out)
        }
    };
    pick().unwrap_or_default()
}

/// Opens the dialogs that a press asks for. Returns false to quit.
fn act(view: &Rc<RefCell<View>>, action: Action) -> bool {
    let hwnd = view.borrow().hwnd;
    match action {
        Action::None => {}
        Action::Quit => return false,
        // The view is not borrowed while the dialog runs its message loop.
        Action::PickFolder(place) => {
            let title = match place {
                Place::Game => w!("Choose the folder of your game"),
                Place::Install => w!("Choose where to install the launcher"),
                Place::Cache => w!("Choose where to keep the shader cache"),
            };
            if let Some(dir) = dialog(hwnd, title, true, &[]).pop() {
                view.borrow_mut().app.folder(place, dir);
            }
        }
        Action::PickFiles(part) => {
            let (title, name, spec) = match part {
                Part::Dlss5 => (
                    w!("Choose nvngx_dlssnr.dll"),
                    w!("DLSS 5 model"),
                    w!("nvngx_dlssnr.dll"),
                ),
                Part::Mfg => (
                    w!("Choose MFGUnlocker.dll"),
                    w!("MFG Unlocker"),
                    w!("*.dll"),
                ),
                Part::Mods => (
                    w!("Choose mod files"),
                    w!("Mods"),
                    w!("*.dll;*.zip;*.asi;*.ini"),
                ),
            };
            let all = COMDLG_FILTERSPEC {
                pszName: w!("All files"),
                pszSpec: w!("*.*"),
            };
            let filters = [
                COMDLG_FILTERSPEC {
                    pszName: name,
                    pszSpec: spec,
                },
                all,
            ];
            let files = dialog(hwnd, title, false, &filters);
            if !files.is_empty() {
                view.borrow_mut().app.files(part, files);
            }
        }
    }
    true
}

/// Shows the window and returns when it is closed.
pub fn run(app: impl FnOnce() -> App) -> Result<()> {
    unsafe {
        // Two setups at once would write over each other's files.
        let _only = CreateMutexW(None, false, w!("Local\\JbgLauncherSetup"))?;
        ensure!(
            GetLastError() != ERROR_ALREADY_EXISTS,
            "Setup is already open."
        );
        CoInitializeEx(None, COINIT_APARTMENTTHREADED)
            .ok()
            .context("Windows could not start its dialogs")?;
        let result = View::new(app()).map(|view| events(&Rc::new(RefCell::new(view))));
        CoUninitialize();
        result
    }
}

fn events(view: &Rc<RefCell<View>>) {
    VIEW.with_borrow_mut(|v| *v = Rc::downgrade(view));
    let mut dirty = true;
    let mut awake = false;
    unsafe {
        let _ = ShowWindow(view.borrow().hwnd, SW_SHOW);
        loop {
            let mut msg = MSG::default();
            for _ in 0..64 {
                if !PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    break;
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            while let Some(event) = QUEUE.with_borrow_mut(VecDeque::pop_front) {
                dirty = true;
                let action = {
                    let app = &mut view.borrow_mut().app;
                    match event {
                        Event::Input(input) => app.input(input),
                        Event::Close => app.close(),
                        Event::Dirty => Action::None,
                    }
                };
                if !act(view, action) {
                    return;
                }
            }
            let mut v = view.borrow_mut();
            let (changed, action) = v.app.poll();
            if action == Action::Quit {
                return;
            }
            let working = v.app.working();
            if working != awake {
                // The PC must not fall asleep while files or shaders are made.
                awake = working;
                SetThreadExecutionState(if awake {
                    ES_CONTINUOUS | ES_SYSTEM_REQUIRED
                } else {
                    ES_CONTINUOUS
                });
            }
            let visible = if dirty || changed || v.app.animate {
                dirty = false;
                v.render()
            } else {
                true
            };
            let wait = match (visible, v.app.animate, working) {
                (true, true, _) if v.tier < 2 => 16,
                (_, _, true) => 60,
                _ => INFINITE,
            };
            drop(v);
            if QUEUE.with_borrow(VecDeque::is_empty) {
                MsgWaitForMultipleObjectsEx(None, wait, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
            }
        }
    }
}
