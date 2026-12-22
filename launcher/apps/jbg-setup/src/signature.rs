//! Reads who signed a file. Windows does the check; nothing is changed,
//! bypassed or looked up on the internet.

use std::path::Path;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Signature {
    /// Valid, with the name of the signer.
    Signed(String),
    Unsigned,
    /// There is a signature, but it does not fit the file or is not trusted.
    Broken,
    /// Not a program file, or this system cannot check.
    NotChecked,
}

impl Signature {
    pub fn trusted(&self) -> bool {
        matches!(self, Self::Signed(_))
    }
    pub fn text(&self) -> String {
        match self {
            Self::Signed(name) => format!("Signed by {name}"),
            Self::Unsigned => "Not signed".into(),
            Self::Broken => "The signature is not valid".into(),
            Self::NotChecked => "Signature not checked".into(),
        }
    }
}

#[cfg(not(windows))]
pub fn check(_: &Path) -> Signature {
    Signature::NotChecked
}

#[cfg(windows)]
pub fn check(path: &Path) -> Signature {
    use windows::{
        Win32::{
            Foundation::{HWND, TRUST_E_NOSIGNATURE},
            Security::{Cryptography::*, WinTrust::*},
        },
        core::{HSTRING, PCWSTR},
    };
    let name = HSTRING::from(path);
    let mut file = WINTRUST_FILE_INFO {
        cbStruct: size_of::<WINTRUST_FILE_INFO>() as u32,
        pcwszFilePath: PCWSTR(name.as_ptr()),
        ..Default::default()
    };
    let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    let mut data = WINTRUST_DATA {
        cbStruct: size_of::<WINTRUST_DATA>() as u32,
        dwUIChoice: WTD_UI_NONE,
        fdwRevocationChecks: WTD_REVOKE_NONE,
        dwUnionChoice: WTD_CHOICE_FILE,
        Anonymous: WINTRUST_DATA_0 { pFile: &mut file },
        dwStateAction: WTD_STATEACTION_VERIFY,
        dwProvFlags: WTD_CACHE_ONLY_URL_RETRIEVAL,
        ..Default::default()
    };
    unsafe {
        let mut call = |data: &mut WINTRUST_DATA| {
            WinVerifyTrust(
                HWND::default(),
                &mut action,
                (data as *mut WINTRUST_DATA).cast(),
            )
        };
        let status = call(&mut data);
        let result = if status == 0 {
            let signer = || {
                let provider = WTHelperProvDataFromStateData(data.hWVTStateData);
                if provider.is_null() {
                    return None;
                }
                let signer = WTHelperGetProvSignerFromChain(provider, 0, false, 0);
                if signer.is_null() {
                    return None;
                }
                let cert = WTHelperGetProvCertFromChain(signer, 0).as_ref()?;
                let mut buf = [0u16; 256];
                let len = CertGetNameStringW(
                    cert.pCert,
                    CERT_NAME_SIMPLE_DISPLAY_TYPE,
                    0,
                    None,
                    Some(&mut buf),
                ) as usize;
                (len > 1).then(|| String::from_utf16_lossy(&buf[..len - 1]))
            };
            Signature::Signed(signer().unwrap_or_else(|| "an unknown publisher".into()))
        } else if status == TRUST_E_NOSIGNATURE.0 {
            Signature::Unsigned
        } else {
            Signature::Broken
        };
        data.dwStateAction = WTD_STATEACTION_CLOSE;
        call(&mut data);
        result
    }
}
