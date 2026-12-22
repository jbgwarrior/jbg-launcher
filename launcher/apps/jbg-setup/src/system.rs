//! The few things only Windows can answer or do. None needs administrator
//! rights. On other systems they answer "unknown" and do nothing.

#[cfg(not(windows))]
pub use other::*;
#[cfg(windows)]
pub use win::*;

pub const LINK: &str = "JBG Launcher.lnk";

#[cfg(not(windows))]
mod other {
    use crate::{drives::Drive, pc::Os};
    use anyhow::Result;
    use std::path::{Path, PathBuf};

    pub fn os() -> Option<Os> {
        None
    }
    pub fn driver_version() -> Option<String> {
        None
    }
    pub fn drives() -> Vec<Drive> {
        Vec::new()
    }
    pub fn desktop() -> Result<PathBuf> {
        anyhow::bail!("There is no Windows desktop here")
    }
    pub fn create_shortcut(_: &Path, _: &Path) -> Result<bool> {
        Ok(false)
    }
    pub fn remove_shortcut(_: &Path, _: &str) -> Result<()> {
        Ok(())
    }
    pub fn register(_: &Path, _: &str, _: u64) -> Result<()> {
        Ok(())
    }
    pub fn unregister(_: &Path) {}
    pub fn registered() -> Vec<PathBuf> {
        Vec::new()
    }
}

#[cfg(windows)]
mod win {
    use super::LINK;
    use crate::{
        drives::{Drive, Kind},
        manifest::SETUP_EXE,
        pc::Os,
    };
    use anyhow::{Context, Result};
    use std::{
        ffi::OsString,
        os::windows::ffi::{OsStrExt, OsStringExt},
        path::{Path, PathBuf},
    };
    use windows::{
        Wdk::System::SystemServices::RtlGetVersion,
        Win32::{
            Foundation::CloseHandle,
            Graphics::Dxgi::{CreateDXGIFactory1, IDXGIDevice, IDXGIFactory1},
            Storage::FileSystem::*,
            System::{
                Com::{
                    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance,
                    CoInitializeEx, CoTaskMemFree, CoUninitialize, IPersistFile, STGM_READ,
                },
                IO::DeviceIoControl,
                Ioctl::*,
                Registry::*,
                SystemInformation::*,
                Threading::{GetCurrentProcess, IsWow64Process2},
            },
            UI::Shell::{
                FOLDERID_Desktop, GPFIDL_DEFAULT, IShellLinkW, KF_FLAG_DEFAULT,
                SHGetKnownFolderPath, SHGetPathFromIDListEx, ShellLink,
            },
        },
        core::{HSTRING, Interface, PCWSTR, w},
    };

    pub fn os() -> Option<Os> {
        let mut v = OSVERSIONINFOW {
            dwOSVersionInfoSize: size_of::<OSVERSIONINFOW>() as u32,
            ..Default::default()
        };
        let (mut process, mut native) = Default::default();
        unsafe {
            RtlGetVersion(&mut v).ok().ok()?;
            // Missing before Windows 10 1511, where only x64 can run this program.
            let x64 = IsWow64Process2(GetCurrentProcess(), &mut process, Some(&mut native))
                .map_or(true, |()| native == IMAGE_FILE_MACHINE_AMD64);
            Some(Os {
                major: v.dwMajorVersion,
                build: v.dwBuildNumber,
                x64,
            })
        }
    }

    /// Driver version of the first card, in the form the driver uses.
    pub fn driver_version() -> Option<String> {
        unsafe {
            let factory: IDXGIFactory1 = CreateDXGIFactory1().ok()?;
            let adapter = factory.EnumAdapters1(0).ok()?;
            let v = adapter.CheckInterfaceSupport(&IDXGIDevice::IID).ok()? as u64;
            Some(format!(
                "{}.{}.{}.{}",
                v >> 48,
                (v >> 32) & 0xffff,
                (v >> 16) & 0xffff,
                v & 0xffff
            ))
        }
    }

    /// Whether the drive has moving parts. Asking needs no rights on the drive.
    fn spins(letter: char) -> Option<bool> {
        unsafe {
            let file = CreateFileW(
                &HSTRING::from(format!(r"\\.\{letter}:")),
                0,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                None,
                OPEN_EXISTING,
                FILE_FLAGS_AND_ATTRIBUTES(0),
                None,
            )
            .ok()?;
            let query = STORAGE_PROPERTY_QUERY {
                PropertyId: StorageDeviceSeekPenaltyProperty,
                QueryType: PropertyStandardQuery,
                ..Default::default()
            };
            let mut answer = DEVICE_SEEK_PENALTY_DESCRIPTOR::default();
            let mut size = 0;
            let result = DeviceIoControl(
                file,
                IOCTL_STORAGE_QUERY_PROPERTY,
                Some((&raw const query).cast()),
                size_of_val(&query) as u32,
                Some((&raw mut answer).cast()),
                size_of_val(&answer) as u32,
                Some(&mut size),
                None,
            );
            let _ = CloseHandle(file);
            (result.is_ok() && size as usize >= size_of_val(&answer))
                .then_some(answer.IncursSeekPenalty)
        }
    }

    pub fn drives() -> Vec<Drive> {
        const REMOVABLE: u32 = 2;
        const FIXED: u32 = 3;
        let mask = unsafe { GetLogicalDrives() };
        (0..26u8)
            .filter(|i| mask & (1 << i) != 0)
            .filter_map(|i| {
                let letter = (b'A' + i) as char;
                let root = PathBuf::from(format!("{letter}:\\"));
                let kind = match unsafe { GetDriveTypeW(&HSTRING::from(root.as_os_str())) } {
                    REMOVABLE => Kind::Removable,
                    FIXED => match spins(letter) {
                        Some(true) => Kind::HardDisk,
                        Some(false) => Kind::Ssd,
                        None => Kind::Unknown,
                    },
                    _ => return None,
                };
                let free = fs2::available_space(&root).ok()?;
                let total = fs2::total_space(&root).ok()?;
                (total > 0).then_some(Drive {
                    root,
                    kind,
                    free,
                    total,
                })
            })
            .collect()
    }

    pub fn desktop() -> Result<PathBuf> {
        unsafe {
            let path = SHGetKnownFolderPath(&FOLDERID_Desktop, KF_FLAG_DEFAULT, None)?;
            let dir = OsString::from_wide(path.as_wide());
            CoTaskMemFree(Some(path.0.cast()));
            Ok(dir.into())
        }
    }

    fn link() -> Result<IShellLinkW> {
        Ok(unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)? })
    }

    fn target(path: &Path) -> Option<PathBuf> {
        let link = link().ok()?;
        let mut buf = [0u16; 1024];
        unsafe {
            link.cast::<IPersistFile>()
                .ok()?
                .Load(&HSTRING::from(path.as_os_str()), STGM_READ)
                .ok()?;
            // The item list keeps every letter; the plain path in the file can
            // lose those outside the system's code page.
            let items = link.GetIDList().ok()?;
            let found = SHGetPathFromIDListEx(items, &mut buf, GPFIDL_DEFAULT).as_bool();
            CoTaskMemFree(Some(items.cast()));
            if !found {
                link.GetPath(&mut buf, std::ptr::null_mut(), 0).ok()?;
            }
        }
        let end = buf.iter().position(|c| *c == 0)?;
        Some(OsString::from_wide(&buf[..end]).into())
    }

    /// The links need COM on the thread that reads them.
    struct Com(bool);
    impl Com {
        fn start() -> Self {
            Self(unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok())
        }
    }
    impl Drop for Com {
        fn drop(&mut self) {
            if self.0 {
                unsafe { CoUninitialize() }
            }
        }
    }

    fn plain(p: &Path) -> String {
        let s = p.to_string_lossy().replace('/', "\\");
        let s = s.strip_prefix(r"\\?\").unwrap_or(&s);
        s.trim_end_matches('\\').to_lowercase()
    }

    fn same(a: &Path, b: &Path) -> bool {
        // Sees through short names such as PROGRA~1, also once the program
        // itself is gone.
        let whole = |p: &Path| Some(p.parent()?.canonicalize().ok()?.join(p.file_name()?));
        let (a, b) = (whole(a).unwrap_or(a.into()), whole(b).unwrap_or(b.into()));
        plain(&a) == plain(&b)
    }

    /// Puts a shortcut to the launcher on `desktop`. Leaves a shortcut of that
    /// name alone if it leads elsewhere, and then returns false.
    pub fn create_shortcut(root: &Path, desktop: &Path) -> Result<bool> {
        let _com = Com::start();
        let exe = root.join("larp-launcher.exe");
        let path = desktop.join(LINK);
        if path.exists() {
            return Ok(target(&path).is_some_and(|t| same(&t, &exe)));
        }
        let temp = tempfile::Builder::new()
            .suffix(".lnk")
            .tempfile_in(desktop)?
            .into_temp_path();
        unsafe {
            let link = link()?;
            link.SetPath(&HSTRING::from(exe.as_os_str()))?;
            link.SetWorkingDirectory(&HSTRING::from(root.as_os_str()))?;
            link.cast::<IPersistFile>()?
                .Save(&HSTRING::from(temp.as_os_str()), true)?;
        }
        temp.persist_noclobber(path)?;
        Ok(true)
    }

    /// Removes the shortcut if it still leads to this install.
    pub fn remove_shortcut(root: &Path, name: &str) -> Result<()> {
        remove_link(
            root,
            &desktop()?.join(larp_launcher::mods::safe_name(name)?),
        )
    }

    fn remove_link(root: &Path, path: &Path) -> Result<()> {
        let _com = Com::start();
        if target(path).is_some_and(|t| same(&t, &root.join("larp-launcher.exe"))) {
            std::fs::remove_file(path)?;
        }
        Ok(())
    }

    const APPS: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall";
    const GPU: &str = r"Software\Microsoft\DirectX\UserGpuPreferences";
    const GAMES: &str = r"System\GameConfigStore\Children";

    fn canonical_root(root: &Path) -> PathBuf {
        larp_launcher::resolved_root(root).unwrap_or_else(|_| root.to_owned())
    }

    /// One entry per install folder.
    fn key(root: &Path) -> String {
        let root = canonical_root(root);
        let id = larp_settings::digest(plain(&root).as_bytes());
        format!(r"{APPS}\JBGLauncher-{}", &id[..12])
    }

    fn wide(text: &std::ffi::OsStr) -> Vec<u8> {
        text.encode_wide()
            .chain(Some(0))
            .flat_map(u16::to_le_bytes)
            .collect()
    }

    /// Lists the launcher under "Installed apps", for this user only.
    pub fn register(root: &Path, version: &str, bytes: u64) -> Result<()> {
        let root = canonical_root(root);
        let setup = root.join(SETUP_EXE);
        let mut quoted = OsString::from("\"");
        quoted.push(&setup);
        quoted.push("\" --uninstall");
        let mut hkey = HKEY::default();
        unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                &HSTRING::from(key(&root)),
                Some(0),
                None,
                REG_OPTION_NON_VOLATILE,
                KEY_SET_VALUE,
                None,
                &mut hkey,
                None,
            )
            .ok()
            .context("Cannot add the entry to Installed apps")?;
            let result = (|| {
                for (name, value) in [
                    (w!("DisplayName"), "JBG Launcher".as_ref()),
                    (w!("DisplayVersion"), version.as_ref()),
                    (
                        w!("DisplayIcon"),
                        root.join("larp-launcher.exe").as_os_str(),
                    ),
                    (w!("InstallLocation"), root.as_os_str()),
                    (w!("UninstallString"), quoted.as_os_str()),
                ] {
                    RegSetValueExW(hkey, name, Some(0), REG_SZ, Some(&wide(value))).ok()?;
                }
                for (name, value) in [
                    (w!("NoModify"), 1),
                    (w!("NoRepair"), 1),
                    (w!("EstimatedSize"), (bytes >> 10) as u32),
                ] {
                    RegSetValueExW(hkey, name, Some(0), REG_DWORD, Some(&value.to_le_bytes()))
                        .ok()?;
                }
                windows::core::Result::Ok(())
            })();
            let _ = RegCloseKey(hkey);
            result.context("Cannot fill the entry in Installed apps")
        }
    }

    /// Folders that setup listed under "Installed apps" and that still exist.
    pub fn registered() -> Vec<PathBuf> {
        let mut out = Vec::new();
        unsafe {
            let mut hkey = HKEY::default();
            if RegOpenKeyExW(
                HKEY_CURRENT_USER,
                &HSTRING::from(APPS),
                None,
                KEY_ENUMERATE_SUB_KEYS,
                &mut hkey,
            )
            .is_err()
            {
                return out;
            }
            for i in 0.. {
                let mut name = [0u16; 256];
                let mut len = name.len() as u32;
                let status = RegEnumKeyExW(
                    hkey,
                    i,
                    Some(windows::core::PWSTR(name.as_mut_ptr())),
                    &mut len,
                    None,
                    None,
                    None,
                    None,
                );
                if status.is_err() {
                    break;
                }
                let name = String::from_utf16_lossy(&name[..len as usize]);
                if name.starts_with("JBGLauncher-")
                    && let Some(dir) = read_text(&format!(r"{APPS}\{name}"), w!("InstallLocation"))
                    && crate::state::is_install(&dir)
                {
                    out.push(dir);
                }
            }
            let _ = RegCloseKey(hkey);
        }
        out
    }

    fn game_exe(sub: &str) -> Option<PathBuf> {
        read_text(sub, w!("MatchedExeFullPath"))
    }

    fn read_text(sub: &str, name: PCWSTR) -> Option<PathBuf> {
        let mut buf = [0u16; 1024];
        let mut size = size_of_val(&buf) as u32;
        unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                &HSTRING::from(sub),
                name,
                RRF_RT_REG_SZ,
                None,
                Some(buf.as_mut_ptr().cast()),
                Some(&mut size),
            )
            .ok()
            .ok()?;
        }
        let end = buf.iter().position(|c| *c == 0)?;
        Some(OsString::from_wide(&buf[..end]).into())
    }

    /// Takes back what [`register`] and the launcher's setup code wrote for
    /// this folder. The user's other entries stay.
    pub fn unregister(root: &Path) {
        let root = canonical_root(root);
        unsafe {
            let _ = RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(key(&root)));
            let gpu = HSTRING::from(GPU);
            for leaf in ["larp.exe", "larp-znver5.exe", "larp-alderlake.exe"] {
                let exe = root.join("bin").join(leaf);
                let exe_name = HSTRING::from(exe.as_os_str());
                let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, &gpu, &exe_name);
                let sub = format!(r"{GAMES}\LmbLauncher-{}", leaf.replace('.', "_"));
                if game_exe(&sub).is_some_and(|p| same(&p, &exe)) {
                    let _ = RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(sub));
                }
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        #[test]
        fn shortcut_is_made_once_and_never_replaced() -> Result<()> {
            let d = tempfile::tempdir()?;
            let desktop = d.path().join("Desktop");
            std::fs::create_dir(&desktop)?;
            let (one, two) = (d.path().join("Zażółć one"), d.path().join("two"));
            for root in [&one, &two] {
                std::fs::create_dir(root)?;
                std::fs::write(root.join("larp-launcher.exe"), b"x")?;
            }
            assert!(create_shortcut(&one, &desktop)?);
            assert!(create_shortcut(&one, &desktop)?);
            assert!(!create_shortcut(&two, &desktop)?);
            // Uninstalling removes it, after the program is gone, but only
            // from the install that it leads to.
            let path = desktop.join(LINK);
            for root in [&two, &one] {
                assert!(path.exists());
                std::fs::remove_file(root.join("larp-launcher.exe"))?;
                remove_link(root, &path)?;
            }
            assert!(!path.exists());
            Ok(())
        }

        #[test]
        fn installed_apps_entry_comes_and_goes() -> Result<()> {
            struct Guard(PathBuf);
            impl Drop for Guard {
                fn drop(&mut self) {
                    unregister(&self.0);
                }
            }
            let d = tempfile::tempdir()?;
            let root = canonical_root(d.path());
            let _guard = Guard(root.clone());
            let there = || {
                let mut size = 0;
                unsafe {
                    RegGetValueW(
                        HKEY_CURRENT_USER,
                        &HSTRING::from(key(&root)),
                        w!("UninstallString"),
                        RRF_RT_REG_SZ,
                        None,
                        None,
                        Some(&mut size),
                    )
                    .is_ok()
                }
            };
            std::fs::write(root.join("larp-launcher.exe"), b"x")?;
            crate::state::write(&root, &Default::default())?;
            register(&root, "1.2.3", 5 << 20)?;
            assert!(there() && registered().contains(&root));
            unregister(&root);
            assert!(!there());
            Ok(())
        }

        #[test]
        fn drives_and_version_can_be_read() {
            assert!(os().is_some_and(|os| os.major >= 6));
            assert!(drives().iter().any(|d| d.total > 0));
        }
    }
}
