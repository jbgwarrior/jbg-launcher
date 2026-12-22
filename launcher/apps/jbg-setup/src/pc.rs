//! Checks the PC and says which optional parts make sense on it.

use larp_launcher::discover::{Hardware, parse_driver_version};

pub const DRIVER: (u32, u32) = larp_launcher::preflight::MIN_NVIDIA_DRIVER;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Good,
    Note,
    /// The launcher cannot work here.
    Stop,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Check {
    pub title: String,
    pub detail: String,
    pub level: Level,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Os {
    pub major: u32,
    pub build: u32,
    pub x64: bool,
}

/// Windows and processor of this PC. `None` if they cannot be read.
pub fn os() -> Option<Os> {
    crate::system::os()
}

/// The engine needs these instructions; most processors since 2013 have them.
pub fn cpu_ok() -> bool {
    #[cfg(target_arch = "x86_64")]
    {
        std::is_x86_feature_detected!("avx2")
            && std::is_x86_feature_detected!("fma")
            && std::is_x86_feature_detected!("bmi2")
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        false
    }
}

pub fn checks(os: Option<Os>, hw: &Hardware, cpu_ok: bool) -> Vec<Check> {
    let check = |title: String, detail: String, level| Check {
        title,
        detail,
        level,
    };
    let mut out = Vec::new();
    out.push(match os {
        Some(os) if os.major < 10 => check(
            "Windows is too old".into(),
            "The launcher needs Windows 10 or 11, 64-bit.".into(),
            Level::Stop,
        ),
        Some(os) if !os.x64 => check(
            "This Windows is not for 64-bit Intel or AMD processors".into(),
            "The launcher needs Windows 10 or 11 on a 64-bit Intel or AMD processor.".into(),
            Level::Stop,
        ),
        Some(os) => check(
            format!("Windows {}", if os.build >= 22000 { 11 } else { 10 }),
            "64-bit, supported.".into(),
            Level::Good,
        ),
        None => check(
            "Windows version unknown".into(),
            "The launcher needs Windows 10 or 11, 64-bit.".into(),
            Level::Note,
        ),
    });
    if !cpu_ok {
        out.push(check(
            "The processor is too old".into(),
            "The game engine needs a processor with AVX2 and FMA.".into(),
            Level::Stop,
        ));
    }
    let name = hw.gpu.clone();
    let memory = hw.dedicated_mib.unwrap_or(0);
    out.push(match name {
        None => check(
            "No graphics card found".into(),
            "The game needs a graphics card with DirectX 12. Install its driver, then check again."
                .into(),
            Level::Note,
        ),
        Some(name) if memory > 0 && memory < 5632 => check(
            name,
            format!(
                "{:.0} GB of video memory. The game may run slowly or run out of memory.",
                memory as f64 / 1024.
            ),
            Level::Note,
        ),
        Some(name) => check(
            name,
            if memory > 0 {
                format!("{:.0} GB of video memory.", memory as f64 / 1024.)
            } else {
                "Video memory unknown.".into()
            },
            Level::Good,
        ),
    });
    if hw.vendor_name() == "nvidia" {
        let shown = hw.driver_version.clone().unwrap_or_default();
        out.push(match parse_driver_version(&shown) {
            Some(v) if v >= DRIVER => check(
                format!("NVIDIA driver {shown}"),
                "Up to date.".into(),
                Level::Good,
            ),
            Some(_) => check(
                format!("NVIDIA driver {shown}"),
                format!(
                    "Version {}.{:02} or newer is recommended. You can go on and update it later.",
                    DRIVER.0, DRIVER.1
                ),
                Level::Note,
            ),
            None => check(
                "NVIDIA driver version unknown".into(),
                format!(
                    "Version {}.{:02} or newer is recommended.",
                    DRIVER.0, DRIVER.1
                ),
                Level::Note,
            ),
        });
    } else if hw.gpu.is_some() {
        out.push(check(
            hw.driver_version
                .as_ref()
                .map_or("Graphics driver".into(), |v| format!("Graphics driver {v}")),
            "Use the newest driver from the maker of your card.".into(),
            Level::Good,
        ));
    }
    out
}

pub fn can_go_on(checks: &[Check]) -> bool {
    checks.iter().all(|c| c.level != Level::Stop)
}

pub fn rtx(hw: &Hardware) -> bool {
    matches!(hw.arch_name(), "turing" | "ampere" | "ada" | "blackwell")
}

/// The unlocker adds multi frame generation to RTX 40 cards. RTX 50 cards have
/// it built in, and older cards have no DLSS frame generation.
pub fn mfg_unlocker(hw: &Hardware) -> bool {
    hw.arch_name() == "ada"
}
