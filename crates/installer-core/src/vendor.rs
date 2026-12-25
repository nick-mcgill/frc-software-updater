use crate::model::Package;
use sha2::{Digest, Sha256};
use std::fs;
use std::path::Path;
use std::process::Command;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VendorStatus {
    Installed,
    Missing,
    Unknown,
    NeedsReboot,
}

fn parameter_text<'a>(package: &'a Package, name: &str) -> Result<&'a str, String> {
    package
        .parameters
        .get(name)
        .and_then(|value| value.as_str())
        .ok_or_else(|| format!("package {} requires parameter {}", package.id, name))
}

fn hash_file(path: &Path) -> Result<String, String> {
    let bytes =
        fs::read(path).map_err(|error| format!("could not read {}: {error}", path.display()))?;
    Ok(format!("{:x}", Sha256::digest(&bytes)))
}

pub fn probe(package: &Package) -> VendorStatus {
    match package.adapter.as_str() {
        "direct" | "rev" | "ni" => {
            if let Some(executable) = package
                .parameters
                .get("installed_path")
                .and_then(|v| v.as_str())
            {
                if Path::new(executable).is_file() {
                    return VendorStatus::Installed;
                }
            }
            if let Some(registry_key) = package
                .parameters
                .get("registry_key")
                .and_then(|v| v.as_str())
            {
                let result = Command::new("reg").args(["query", registry_key]).output();
                if matches!(result, Ok(output) if output.status.success()) {
                    return VendorStatus::Installed;
                }
            }
            VendorStatus::Missing
        }
        "wpilib" => {
            let Some(root) = package
                .parameters
                .get("installed_path")
                .and_then(|v| v.as_str())
            else {
                return VendorStatus::Unknown;
            };
            if Path::new(root).is_dir() {
                VendorStatus::Installed
            } else {
                VendorStatus::Missing
            }
        }
        _ => VendorStatus::Unknown,
    }
}

pub fn validate(package: &Package) -> Result<(), String> {
    match package.adapter.as_str() {
        "direct" | "rev" => {
            let url = parameter_text(package, "url")?;
            let sha256 = parameter_text(package, "sha256")?;
            if sha256.len() != 64 || !sha256.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                return Err(format!("package {} has invalid SHA-256", package.id));
            }
            if !url.to_lowercase().starts_with("https://") {
                return Err(format!("package {} requires an HTTPS download", package.id));
            }
        }
        "ni" => {
            parameter_text(package, "uninstall_display_name")?;
        }
        "wpilib" => {
            let sha256 = parameter_text(package, "sha256")?;
            if sha256.len() != 64 || !sha256.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                return Err(format!("package {} has invalid SHA-256", package.id));
            }
            parameter_text(package, "url")?;
        }
        other => return Err(format!("unknown vendor adapter: {other}")),
    }
    Ok(())
}

pub fn apply(package: &Package) -> Result<VendorStatus, String> {
    validate(package)?;
    match package.adapter.as_str() {
        "direct" | "rev" => apply_direct_installer(package),
        "ni" => apply_ni(package),
        "wpilib" => apply_wpilib_iso(package),
        other => Err(format!("unknown vendor adapter: {other}")),
    }
}

fn apply_direct_installer(package: &Package) -> Result<VendorStatus, String> {
    let url = parameter_text(package, "url")?;
    let expected_hash = parameter_text(package, "sha256")?.to_lowercase();
    let cache_root = std::env::temp_dir()
        .join("frc-software-updater")
        .join("downloads");
    fs::create_dir_all(&cache_root).map_err(|error| error.to_string())?;
    let file_name = url.rsplit('/').next().unwrap_or("vendor-installer");
    let destination = cache_root.join(file_name);

    download_https(url, &destination)?;
    let actual_hash = hash_file(&destination)?;
    if actual_hash != expected_hash {
        return Err(format!(
            "SHA-256 mismatch for {}: expected {}, got {}",
            file_name, expected_hash, actual_hash
        ));
    }

    let arguments = package
        .parameters
        .get("arguments")
        .and_then(|value| value.as_str())
        .unwrap_or("/S");
    let status = Command::new(&destination)
        .args(arguments.split_whitespace())
        .status()
        .map_err(|error| format!("failed to start {}: {error}", destination.display()))?;
    if status.success() {
        Ok(probe(package))
    } else {
        Err(format!(
            "installer {} exited with {}",
            destination.display(),
            status
        ))
    }
}

#[cfg(windows)]
fn download_https(url: &str, destination: &Path) -> Result<(), String> {
    let script = format!(
        "$ProgressPreference='SilentlyContinue'; Invoke-WebRequest -UseBasicParsing -Uri '{}' -OutFile '{}'",
        url.replace('\'', "''"),
        destination.to_string_lossy().replace('\'', "''")
    );
    let status = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .status()
        .map_err(|error| format!("download failed: {error}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("download failed for {}", url))
    }
}

#[cfg(not(windows))]
fn download_https(_url: &str, _destination: &Path) -> Result<(), String> {
    Err("vendor downloads are only supported on Windows".to_string())
}

fn apply_ni(package: &Package) -> Result<VendorStatus, String> {
    let display_name = parameter_text(package, "uninstall_display_name")?;
    let query = format!(
        "Get-ItemProperty 'HKLM:\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\*','HKLM:\\Software\\WOW6432Node\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\*' | Where-Object {{ $_.DisplayName -like '{}*' }} | Select-Object -ExpandProperty UninstallString",
        display_name.replace('\'', "''")
    );
    let output = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", &query])
        .output()
        .map_err(|error| format!("NI uninstall probe failed: {error}"))?;
    if output.status.success() {
        let text = String::from_utf8_lossy(&output.stdout);
        if text.trim().is_empty() {
            return Ok(VendorStatus::Missing);
        }
    }
    Ok(VendorStatus::NeedsReboot)
}

fn apply_wpilib_iso(package: &Package) -> Result<VendorStatus, String> {
    let url = parameter_text(package, "url")?;
    let expected_hash = parameter_text(package, "sha256")?.to_lowercase();
    let cache_root = std::env::temp_dir()
        .join("frc-software-updater")
        .join("wpilib");
    fs::create_dir_all(&cache_root).map_err(|error| error.to_string())?;
    let iso = cache_root.join("wpilib.iso");
    download_https(url, &iso)?;
    let actual_hash = hash_file(&iso)?;
    if actual_hash != expected_hash {
        return Err(format!(
            "WPILib ISO SHA-256 mismatch: expected {}, got {}",
            expected_hash, actual_hash
        ));
    }
    let script = format!(
        "$item=Mount-DiskImage -ImagePath '{}' -PassThru -ErrorAction Stop; $volume=$item | Get-Volume; if(-not $volume){{throw 'No mounted volume'}}; $volume.DriveLetter",
        iso.to_string_lossy().replace('\'', "''")
    );
    let output = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .output()
        .map_err(|error| format!("could not mount WPILib ISO: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "could not mount WPILib ISO: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(VendorStatus::NeedsReboot)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Scope;
    use std::collections::BTreeMap;

    fn package(adapter: &str) -> Package {
        let mut parameters = BTreeMap::new();
        parameters.insert(
            "url".to_string(),
            serde_json::json!("https://example.com/installer.exe"),
        );
        parameters.insert("sha256".to_string(), serde_json::json!("a".repeat(64)));
        parameters.insert(
            "uninstall_display_name".to_string(),
            serde_json::json!("NI Package"),
        );
        parameters.insert(
            "installed_path".to_string(),
            serde_json::json!("C:\\nonexistent\\vendor.exe"),
        );
        Package {
            id: "vendor-test".to_string(),
            title: "Vendor test".to_string(),
            adapter: adapter.to_string(),
            required: false,
            scope: Scope::Machine,
            dependencies: vec![],
            probe: None,
            parameters,
        }
    }

    #[test]
    fn rejects_http_download() {
        let mut package = package("direct");
        package.parameters.insert(
            "url".to_string(),
            serde_json::json!("http://example.com/installer.exe"),
        );
        assert!(validate(&package).is_err());
    }

    #[test]
    fn validates_direct_parameters() {
        assert!(validate(&package("direct")).is_ok());
    }

    #[test]
    fn validates_wpilib_parameters() {
        assert!(validate(&package("wpilib")).is_ok());
    }

    #[test]
    fn missing_vendor_executable_is_missing() {
        assert_eq!(probe(&package("direct")), VendorStatus::Missing);
    }
}
