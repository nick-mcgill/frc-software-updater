use crate::model::Package;
use crate::redaction;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ElevatedResult {
    pub success: bool,
    pub message: String,
}

pub fn is_elevated() -> bool {
    #[cfg(windows)]
    {
        Command::new("net")
            .args(["session"])
            .output()
            .map(|output| output.status.success())
            .unwrap_or(false)
    }
    #[cfg(not(windows))]
    {
        false
    }
}

fn ps_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

#[cfg(windows)]
pub fn run_machine_package(package: &Package) -> Result<(), String> {
    let root = std::env::temp_dir()
        .join("frc-software-updater")
        .join("elevation");
    fs::create_dir_all(&root).map_err(|error| error.to_string())?;
    let request_id = format!(
        "{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_secs())
            .unwrap_or_default()
    );
    let package_path = root.join(format!("{request_id}-package.json"));
    let result_path = root.join(format!("{request_id}-result.json"));
    fs::write(
        &package_path,
        serde_json::to_vec(package).map_err(|error| error.to_string())?,
    )
    .map_err(|error| format!("could not stage elevated package: {error}"))?;

    let exe = std::env::current_exe()
        .map_err(|error| format!("could not locate installer executable: {error}"))?;
    let script = format!(
        "$process = Start-Process -FilePath {} -ArgumentList @('--elevated-winget','--package-json',{},'--result-json',{}) -Verb RunAs -Wait -PassThru; exit $process.ExitCode",
        ps_quote(&exe.to_string_lossy()),
        ps_quote(&package_path.to_string_lossy()),
        ps_quote(&result_path.to_string_lossy())
    );
    let encoded = utf16le_base64(&script);

    let output = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-EncodedCommand", &encoded])
        .output()
        .map_err(|error| format!("could not request elevation: {error}"))?;
    if !output.status.success() {
        let detail = String::from_utf8_lossy(&output.stderr);
        if detail.trim().is_empty() {
            return Err("elevation was cancelled or denied".to_string());
        }
        return Err(format!(
            "elevation failed: {}",
            redaction::redact_secrets(detail.trim())
        ));
    }

    let deadline = Instant::now() + Duration::from_secs(60 * 30);
    loop {
        if result_path.exists() {
            let result = read_elevated_result(&result_path);
            cleanup_request_files(&package_path, &result_path);
            return result;
        }
        if Instant::now() >= deadline {
            return Err("timed out waiting for the elevated operation".to_string());
        }
        thread::sleep(Duration::from_millis(250));
    }
}

#[cfg(not(windows))]
pub fn run_machine_package(_package: &Package) -> Result<(), String> {
    Err("elevation is only available on Windows".to_string())
}

pub fn execute_elevated_request(package_path: &Path, result_path: &Path) -> Result<(), String> {
    let package_json = fs::read(package_path)
        .map_err(|error| format!("could not read elevated package request: {error}"))?;
    let package: Package = serde_json::from_slice(&package_json)
        .map_err(|error| format!("invalid elevated package request: {error}"))?;
    let result = match package.adapter.as_str() {
        "winget" => match crate::adapters::apply_winget(&package) {
            Ok(()) => ElevatedResult {
                success: true,
                message: format!("WinGet operation completed for {}", package.id),
            },
            Err(error) => ElevatedResult {
                success: false,
                message: redaction::redact_secrets(&error),
            },
        },
        _ => match crate::vendor::apply(&package) {
            Ok(_) => ElevatedResult {
                success: true,
                message: format!("Vendor operation completed for {}", package.id),
            },
            Err(error) => ElevatedResult {
                success: false,
                message: redaction::redact_secrets(&error),
            },
        },
    };
    fs::write(
        result_path,
        serde_json::to_vec_pretty(&result).map_err(|error| error.to_string())?,
    )
    .map_err(|error| format!("could not write elevated result: {error}"))?;
    if result.success {
        Ok(())
    } else {
        Err(result.message)
    }
}

fn read_elevated_result(path: &Path) -> Result<(), String> {
    let input =
        fs::read(path).map_err(|error| format!("could not read elevation result: {error}"))?;
    let result: ElevatedResult = serde_json::from_slice(&input)
        .map_err(|error| format!("invalid elevation result: {error}"))?;
    if result.success {
        Ok(())
    } else {
        Err(result.message)
    }
}

fn utf16le_base64(input: &str) -> String {
    use std::num::Wrapping;
    let mut bytes = Vec::with_capacity(input.len() * 2);
    for unit in input.encode_utf16() {
        let value = Wrapping(unit);
        bytes.push((value.0 & 0xff) as u8);
        bytes.push(((value.0 >> 8) & 0xff) as u8);
    }
    let mut output = String::new();
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = chunk.get(1).copied().unwrap_or(0) as u32;
        let b2 = chunk.get(2).copied().unwrap_or(0) as u32;
        let triple = (b0 << 16) | (b1 << 8) | b2;
        output.push(ALPHABET[((triple >> 18) & 0x3f) as usize] as char);
        output.push(ALPHABET[((triple >> 12) & 0x3f) as usize] as char);
        if chunk.len() > 1 {
            output.push(ALPHABET[((triple >> 6) & 0x3f) as usize] as char);
        } else {
            output.push('=');
        }
        if chunk.len() > 2 {
            output.push(ALPHABET[(triple & 0x3f) as usize] as char);
        } else {
            output.push('=');
        }
    }
    output
}

pub fn cleanup_request_files(package_path: &Path, result_path: &Path) {
    let _ = fs::remove_file(package_path);
    let _ = fs::remove_file(result_path);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Package, Scope};

    fn package() -> Package {
        Package {
            id: "ni-driver".to_string(),
            title: "NI Driver".to_string(),
            adapter: "winget".to_string(),
            required: false,
            scope: Scope::Machine,
            dependencies: vec![],
            probe: None,
            parameters: Default::default(),
        }
    }

    #[test]
    fn elevated_request_round_trips_package() {
        let root = std::env::temp_dir().join(format!("frc-elevation-test-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let package_path = root.join("package.json");
        fs::write(&package_path, serde_json::to_vec(&package()).unwrap()).unwrap();

        let input: Package = serde_json::from_slice(&fs::read(&package_path).unwrap()).unwrap();
        assert_eq!(input.scope, Scope::Machine);
        assert_eq!(input.id, "ni-driver");

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn powershell_quote_escapes_apostrophe() {
        assert_eq!(ps_quote("O'Brien"), "'O''Brien'");
    }
}
