use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct PreflightReport {
    pub os_supported: bool,
    pub architecture_supported: bool,
    pub winget_available: bool,
    pub elevated: bool,
}

pub fn probe() -> PreflightReport {
    let architecture_supported = std::env::consts::ARCH == "x86_64";
    let os_supported = cfg!(windows);
    let winget_available = std::process::Command::new("winget")
        .arg("--version")
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false);

    PreflightReport {
        os_supported,
        architecture_supported,
        winget_available,
        elevated: cfg!(windows) && probe_elevation(),
    }
}

#[cfg(windows)]
fn probe_elevation() -> bool {
    std::process::Command::new("net")
        .args(["session"])
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false)
}

#[cfg(not(windows))]
fn probe_elevation() -> bool {
    false
}
