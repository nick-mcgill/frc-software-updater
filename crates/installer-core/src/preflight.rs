use serde::Serialize;

const WINDOWS_11_MIN_BUILD: u32 = 22000;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct PendingRebootStatus {
    pub pending: bool,
    pub reasons: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PreflightReport {
    pub os_supported: bool,
    pub os_build: Option<u32>,
    pub architecture_supported: bool,
    pub winget_available: bool,
    pub elevated: bool,
    pub free_disk_bytes: Option<u64>,
    pub pending_reboot: bool,
    pub pending_reboot_reasons: Vec<String>,
    pub network_available: bool,
}

pub fn probe() -> PreflightReport {
    let architecture_supported = std::env::consts::ARCH == "x86_64";
    let os_build = probe_os_build();
    let os_supported = cfg!(windows) && os_build.map(is_windows_11_build).unwrap_or(true);
    let winget_available = std::process::Command::new("winget")
        .arg("--version")
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false);
    let reboot = detect_pending_reboot();

    PreflightReport {
        os_supported,
        os_build,
        architecture_supported,
        winget_available,
        elevated: cfg!(windows) && probe_elevation(),
        free_disk_bytes: probe_free_disk_bytes(),
        pending_reboot: reboot.pending,
        pending_reboot_reasons: reboot.reasons,
        network_available: probe_network(),
    }
}

pub fn is_windows_11_build(build: u32) -> bool {
    build >= WINDOWS_11_MIN_BUILD
}

pub fn parse_os_build(reg_output: &str) -> Option<u32> {
    for line in reg_output.lines() {
        let mut parts = line.split_whitespace();
        let Some(name) = parts.next() else {
            continue;
        };
        if !name.eq_ignore_ascii_case("CurrentBuildNumber") {
            continue;
        }
        // Expected format: `CurrentBuildNumber    REG_SZ    26100`
        let _reg_type = parts.next()?;
        let value = parts.next()?;
        return value.parse::<u32>().ok();
    }
    None
}

pub fn parse_free_disk_bytes(output: &str) -> Option<u64> {
    output.trim().parse::<u64>().ok()
}

pub fn detect_pending_reboot() -> PendingRebootStatus {
    #[cfg(windows)]
    {
        let mut reasons = Vec::new();
        if reg_key_exists(
            r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Component Based Servicing\RebootPending",
        ) {
            reasons.push("Component Based Servicing RebootPending".to_string());
        }
        if reg_key_exists(
            r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\WindowsUpdate\Auto Update\RebootRequired",
        ) {
            reasons.push("Windows Update RebootRequired".to_string());
        }
        if reg_value_present(
            r"HKLM\SYSTEM\CurrentControlSet\Control\Session Manager",
            "PendingFileRenameOperations",
        ) {
            reasons.push("PendingFileRenameOperations".to_string());
        }
        PendingRebootStatus {
            pending: !reasons.is_empty(),
            reasons,
        }
    }
    #[cfg(not(windows))]
    {
        PendingRebootStatus {
            pending: false,
            reasons: Vec::new(),
        }
    }
}

#[cfg(windows)]
fn reg_key_exists(key: &str) -> bool {
    std::process::Command::new("reg")
        .args(["query", key])
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false)
}

#[cfg(windows)]
fn reg_value_present(key: &str, value_name: &str) -> bool {
    std::process::Command::new("reg")
        .args(["query", key, "/v", value_name])
        .output()
        .map(|output| {
            output.status.success() && String::from_utf8_lossy(&output.stdout).contains(value_name)
        })
        .unwrap_or(false)
}

#[cfg(windows)]
fn probe_os_build() -> Option<u32> {
    let output = std::process::Command::new("reg")
        .args([
            "query",
            r"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion",
            "/v",
            "CurrentBuildNumber",
        ])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    parse_os_build(&String::from_utf8_lossy(&output.stdout))
}

#[cfg(not(windows))]
fn probe_os_build() -> Option<u32> {
    None
}

#[cfg(windows)]
fn probe_free_disk_bytes() -> Option<u64> {
    let output = std::process::Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "$drive = ($env:SystemDrive).TrimEnd(':'); (Get-PSDrive -Name $drive -PSProvider FileSystem).Free",
        ])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    parse_free_disk_bytes(&String::from_utf8_lossy(&output.stdout))
}

#[cfg(not(windows))]
fn probe_free_disk_bytes() -> Option<u64> {
    None
}

fn probe_network() -> bool {
    use std::net::ToSocketAddrs;
    ("github.com", 443)
        .to_socket_addrs()
        .map(|mut addrs| addrs.next().is_some())
        .unwrap_or(false)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_windows_build_number_from_reg_output() {
        let sample = "\r\nHKEY_LOCAL_MACHINE\\SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion\r\n    CurrentBuildNumber    REG_SZ    26100\r\n";
        assert_eq!(parse_os_build(sample), Some(26100));
        assert!(is_windows_11_build(26100));
        assert!(is_windows_11_build(22000));
        assert!(!is_windows_11_build(19045));
    }

    #[test]
    fn returns_none_for_missing_or_invalid_build_number() {
        assert_eq!(
            parse_os_build("ERROR: The system was unable to find the specified registry key"),
            None
        );
        assert_eq!(
            parse_os_build("    CurrentBuildNumber    REG_SZ    abc\n"),
            None
        );
    }

    #[test]
    fn parses_free_disk_bytes() {
        assert_eq!(parse_free_disk_bytes("123456789\r\n"), Some(123456789));
        assert_eq!(parse_free_disk_bytes(""), None);
        assert_eq!(parse_free_disk_bytes("not-a-number"), None);
    }
}
