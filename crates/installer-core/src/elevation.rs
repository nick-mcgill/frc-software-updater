use crate::model::Package;
use crate::redaction;
use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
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

struct RequestFileGuard {
    directory: std::path::PathBuf,
}

impl Drop for RequestFileGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.directory);
    }
}

#[cfg(windows)]
pub fn run_machine_package(package: &Package) -> Result<(), String> {
    let root = std::env::temp_dir()
        .join("frc-software-updater")
        .join("elevation");
    fs::create_dir_all(&root).map_err(|error| error.to_string())?;
    let package_json = serde_json::to_vec(package)
        .map_err(|error| format!("could not serialize package: {error}"))?;
    let mut key_bytes = [0u8; 32];
    getrandom::fill(&mut key_bytes)
        .map_err(|error| format!("could not generate elevation request key: {error}"))?;
    let signing_key = SigningKey::from_bytes(&key_bytes);
    let public_key_hex = hex::encode(signing_key.verifying_key().to_bytes());
    let request_directory = root.join(&public_key_hex[..16]);
    fs::create_dir(&request_directory)
        .map_err(|error| format!("could not create elevation request directory: {error}"))?;
    let _request_guard = RequestFileGuard {
        directory: request_directory.clone(),
    };
    let package_path = request_directory.join("package.json");
    let result_path = request_directory.join("result.json");
    let signature_hex = hex::encode(signing_key.sign(&package_json).to_bytes());
    fs::write(&package_path, package_json)
        .map_err(|error| format!("could not stage elevated package: {error}"))?;

    let exe = std::env::current_exe()
        .map_err(|error| format!("could not locate installer executable: {error}"))?;
    let script = format!(
        "$process = Start-Process -FilePath {} -ArgumentList @('--elevated-winget','--package-json',{},'--result-json',{},'--elevated-request-public-key',{},'--elevated-request-signature',{}) -Verb RunAs -Wait -PassThru; exit $process.ExitCode",
        ps_quote(&exe.to_string_lossy()),
        ps_quote(&package_path.to_string_lossy()),
        ps_quote(&result_path.to_string_lossy()),
        ps_quote(&public_key_hex),
        ps_quote(&signature_hex)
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
            return read_elevated_result(&result_path);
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

pub fn execute_elevated_request(
    package_path: &Path,
    result_path: &Path,
    public_key_hex: &str,
    signature_hex: &str,
) -> Result<(), String> {
    let package_json = fs::read(package_path)
        .map_err(|error| format!("could not read elevated package request: {error}"))?;
    verify_elevated_request(&package_json, public_key_hex, signature_hex)?;
    let package: Package = serde_json::from_slice(&package_json)
        .map_err(|error| format!("invalid elevated package request: {error}"))?;
    if !matches!(package.scope, crate::model::Scope::Machine) {
        return Err("elevated package request must target machine scope".to_string());
    }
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

fn verify_elevated_request(
    package_json: &[u8],
    public_key_hex: &str,
    signature_hex: &str,
) -> Result<(), String> {
    let public_key_bytes = hex::decode(public_key_hex)
        .map_err(|_| "invalid elevated request public key".to_string())?;
    let public_key_array: [u8; 32] = public_key_bytes
        .try_into()
        .map_err(|_| "invalid elevated request public key".to_string())?;
    let public_key = VerifyingKey::from_bytes(&public_key_array)
        .map_err(|_| "invalid elevated request public key".to_string())?;
    let signature_bytes =
        hex::decode(signature_hex).map_err(|_| "invalid elevated request signature".to_string())?;
    let signature_array: [u8; 64] = signature_bytes
        .try_into()
        .map_err(|_| "invalid elevated request signature".to_string())?;
    let signature = Signature::from_bytes(&signature_array);
    public_key
        .verify(package_json, &signature)
        .map_err(|_| "elevated package request signature verification failed".to_string())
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

    #[test]
    fn elevated_request_signature_rejects_tampering() {
        let signing_key = SigningKey::from_bytes(&[7u8; 32]);
        let original = serde_json::to_vec(&package()).unwrap();
        let signature = signing_key.sign(&original);
        let mut tampered = original.clone();
        tampered.push(b' ');

        assert!(
            verify_elevated_request(
                &original,
                &hex::encode(signing_key.verifying_key().to_bytes()),
                &hex::encode(signature.to_bytes()),
            )
            .is_ok()
        );
        assert!(
            verify_elevated_request(
                &tampered,
                &hex::encode(signing_key.verifying_key().to_bytes()),
                &hex::encode(signature.to_bytes()),
            )
            .is_err()
        );
    }
}
