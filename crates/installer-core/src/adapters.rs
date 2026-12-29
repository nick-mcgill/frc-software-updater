use crate::model::{Package, Scope};
use serde::Serialize;
use std::process::Command;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub enum ProbeStatus {
    Installed,
    InstalledUser,
    InstalledMachine,
    Missing,
    Unknown,
}

impl ProbeStatus {
    pub fn is_installed(&self) -> bool {
        matches!(
            self,
            ProbeStatus::Installed | ProbeStatus::InstalledUser | ProbeStatus::InstalledMachine
        )
    }
}

fn classify_winget_list_output(output: &std::process::Output, package_id: &str) -> ProbeStatus {
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let combined = format!("{stdout}\n{stderr}");
    let no_match = combined
        .to_lowercase()
        .contains("no installed package found")
        || combined.to_lowercase().contains("no package found");

    if no_match {
        ProbeStatus::Missing
    } else if output.status.success()
        && stdout.lines().skip(2).any(|line| line.contains(package_id))
    {
        ProbeStatus::Installed
    } else if output.status.success() {
        ProbeStatus::Missing
    } else {
        ProbeStatus::Unknown
    }
}

pub fn probe_winget(package: &Package) -> ProbeStatus {
    let Some(package_id) = package
        .parameters
        .get("package_id")
        .and_then(|v| v.as_str())
    else {
        return ProbeStatus::Unknown;
    };
    let requested_status = match package.scope {
        Scope::User => ProbeStatus::InstalledUser,
        Scope::Machine => ProbeStatus::InstalledMachine,
    };
    match probe_winget_scope(package_id, &package.scope) {
        ProbeStatus::Installed => requested_status,
        ProbeStatus::Missing => {
            let opposite = match package.scope {
                Scope::User => Scope::Machine,
                Scope::Machine => Scope::User,
            };
            match probe_winget_scope(package_id, &opposite) {
                ProbeStatus::Installed => match opposite {
                    Scope::User => ProbeStatus::InstalledUser,
                    Scope::Machine => ProbeStatus::InstalledMachine,
                },
                ProbeStatus::Missing => ProbeStatus::Missing,
                other => other,
            }
        }
        other => other,
    }
}

pub fn installed_version(package: &Package, status: &ProbeStatus) -> Option<String> {
    let package_id = package
        .parameters
        .get("package_id")
        .and_then(|v| v.as_str())?;
    let scope = match status {
        ProbeStatus::InstalledUser => Scope::User,
        ProbeStatus::InstalledMachine => Scope::Machine,
        ProbeStatus::Installed => package.scope.clone(),
        _ => return None,
    };
    let mut command = Command::new("winget");
    command.args([
        "list",
        "--id",
        package_id,
        "--exact",
        "--accept-source-agreements",
    ]);
    match scope {
        Scope::User => command.arg("--scope").arg("user"),
        Scope::Machine => command.arg("--scope").arg("machine"),
    };
    let output = command.output().ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    for line in text.lines().filter(|line| line.contains(package_id)) {
        let candidate = line.split_whitespace().find(|token| {
            token.contains('.') && token.chars().next().is_some_and(|c| c.is_ascii_digit())
        });
        if let Some(version) = candidate {
            return Some(
                version
                    .trim_end_matches(|c: char| !c.is_ascii_alphanumeric() && c != '.')
                    .to_string(),
            );
        }
    }
    None
}

pub fn target_version_text(package: &Package) -> String {
    package
        .parameters
        .get("version")
        .and_then(|value| value.as_str())
        .map(|version| format!("v{version}"))
        .unwrap_or_else(|| "latest".to_string())
}

pub fn versions_match(installed: &str, target: &str) -> bool {
    installed.trim_start_matches('v').trim() == target.trim_start_matches('v').trim()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TargetValidation {
    AtTarget,
    UpgradeRequired,
    Missing,
}

pub fn validate_target_state(package: &Package) -> Result<TargetValidation, String> {
    let status = validate_winget_target(package)?;
    if matches!(status, ProbeStatus::Missing) {
        return Ok(TargetValidation::Missing);
    }
    let Some(target) = target_version(package) else {
        return Ok(TargetValidation::AtTarget);
    };
    match installed_version(package, &status) {
        Some(installed) if installed == target => Ok(TargetValidation::AtTarget),
        Some(_) => Ok(TargetValidation::UpgradeRequired),
        None => Ok(TargetValidation::AtTarget),
    }
}

fn probe_winget_scope(package_id: &str, scope: &Scope) -> ProbeStatus {
    let mut command = Command::new("winget");
    command.args(["list", "--id", package_id, "--accept-source-agreements"]);
    match scope {
        Scope::Machine => command.arg("--scope").arg("machine"),
        Scope::User => command.arg("--scope").arg("user"),
    };
    match command.output() {
        Ok(output) => classify_winget_list_output(&output, package_id),
        Err(_) => ProbeStatus::Unknown,
    }
}

fn package_id(package: &Package) -> Result<&str, String> {
    package
        .parameters
        .get("package_id")
        .and_then(|value| value.as_str())
        .ok_or_else(|| format!("package {} has no package_id", package.id))
}

fn target_version(package: &Package) -> Option<&str> {
    package
        .parameters
        .get("version")
        .and_then(|value| value.as_str())
}

pub fn validate_winget_target(package: &Package) -> Result<ProbeStatus, String> {
    if !cfg!(windows) {
        return Err("WinGet updates require a Windows target".to_string());
    }
    if std::env::consts::ARCH != "x86_64" {
        return Err("WinGet updates require x64 Windows".to_string());
    }
    let package_id = package_id(package)?;

    if !std::process::Command::new("winget")
        .arg("--version")
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false)
    {
        return Err("WinGet is not available on the target computer".to_string());
    }

    let status = probe_winget(package);
    if matches!(status, ProbeStatus::Unknown) {
        return Err(format!(
            "could not determine the existing scope for {}",
            package_id
        ));
    }

    let status_scope = match status {
        ProbeStatus::InstalledUser => Some(Scope::User),
        ProbeStatus::InstalledMachine => Some(Scope::Machine),
        ProbeStatus::Installed => Some(package.scope.clone()),
        ProbeStatus::Missing => match package.scope {
            Scope::User => Some(Scope::User),
            Scope::Machine => Some(Scope::Machine),
        },
        ProbeStatus::Unknown => None,
    };
    if let Some(scope) = status_scope {
        if probe_winget_scope(package_id, &scope) == ProbeStatus::Unknown {
            return Err(format!(
                "could not validate {} scope availability for {}",
                format!("{scope:?}").to_lowercase(),
                package_id
            ));
        }
        validate_winget_scope(package, &scope)?;
    }

    Ok(status)
}

pub fn apply_winget(package: &Package) -> Result<(), String> {
    let status = validate_winget_target(package)?;
    let package_id = package_id(package)?;
    let desired_scope = choose_execution_scope(status.clone(), &package.scope)?;

    let action = if status.is_installed() {
        "upgrade"
    } else {
        "install"
    };

    let mut command = Command::new("winget");
    command.arg(action).args([
        "--id",
        package_id,
        "--exact",
        "--accept-package-agreements",
        "--accept-source-agreements",
    ]);
    if matches!(desired_scope, Scope::Machine) {
        command.arg("--scope").arg("machine");
    } else {
        command.arg("--scope").arg("user");
    }

    if let Some(version) = target_version(package) {
        command.arg("--version").arg(version);
    }

    let output = command
        .output()
        .map_err(|error| format!("failed to start WinGet: {error}"))?;
    if output.status.success() {
        Ok(())
    } else {
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        let detail = if stderr.trim().is_empty() {
            stdout.trim()
        } else {
            stderr.trim()
        };
        if detail.is_empty() {
            Err(format!(
                "WinGet {} failed for {} with exit status {}",
                action, package_id, output.status
            ))
        } else {
            Err(format!(
                "WinGet {} failed for {}: {}",
                action, package_id, detail
            ))
        }
    }
}

pub fn uninstall_winget(package: &Package) -> Result<(), String> {
    let package_id = package_id(package)?;
    let status = validate_winget_target(package)?;
    let desired_scope = choose_execution_scope(status, &package.scope)?;
    let mut command = Command::new("winget");
    command
        .arg("uninstall")
        .args(["--id", package_id, "--exact", "--accept-source-agreements"]);
    match desired_scope {
        Scope::User => command.arg("--scope").arg("user"),
        Scope::Machine => command.arg("--scope").arg("machine"),
    };
    let output = command
        .output()
        .map_err(|error| format!("failed to start WinGet uninstall: {error}"))?;
    if output.status.success() {
        Ok(())
    } else {
        Err(format!(
            "WinGet uninstall failed for {}: {}",
            package_id,
            String::from_utf8_lossy(&output.stderr).trim()
        ))
    }
}

pub fn reinstall_winget(package: &Package) -> Result<(), String> {
    let status = validate_winget_target(package)?;
    if status.is_installed() {
        uninstall_winget(package)?;
    }
    apply_winget(package)
}

pub fn uninstall_winget_interactive(package: &Package) -> Result<(), String> {
    let status = validate_winget_target(package)?;
    let package_id = package_id(package)?;
    let desired_scope = choose_execution_scope(status, &package.scope)?;
    let mut command = Command::new("winget");
    command
        .arg("uninstall")
        .args(["--id", package_id, "--exact"]);
    match desired_scope {
        Scope::User => command.arg("--scope").arg("user"),
        Scope::Machine => command.arg("--scope").arg("machine"),
    };
    let status = command
        .status()
        .map_err(|error| format!("failed to launch interactive WinGet uninstall: {error}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!(
            "interactive WinGet uninstall failed for {} with exit status {}",
            package_id, status
        ))
    }
}

pub fn reinstall_winget_interactive(package: &Package) -> Result<(), String> {
    uninstall_winget_interactive(package)?;
    apply_winget_interactive(package)
}

pub fn apply_winget_interactive(package: &Package) -> Result<(), String> {
    let status = validate_winget_target(package)?;
    let package_id = package_id(package)?;
    let desired_scope = choose_execution_scope(status.clone(), &package.scope)?;
    let action = if status.is_installed() {
        "upgrade"
    } else {
        "install"
    };
    let mut command = Command::new("winget");
    command.arg(action).args(["--id", package_id, "--exact"]);
    match desired_scope {
        Scope::User => command.arg("--scope").arg("user"),
        Scope::Machine => command.arg("--scope").arg("machine"),
    };
    if let Some(version) = target_version(package) {
        command.arg("--version").arg(version);
    }
    let status = command
        .status()
        .map_err(|error| format!("failed to launch interactive WinGet: {error}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!(
            "interactive WinGet {} failed for {} with exit status {}",
            action, package_id, status
        ))
    }
}

pub fn validate_winget_user_scope(package: &Package) -> Result<(), String> {
    validate_winget_scope(package, &Scope::User)
}

pub fn choose_execution_scope(
    status: ProbeStatus,
    manifest_scope: &Scope,
) -> Result<Scope, String> {
    match status {
        ProbeStatus::InstalledUser => Ok(Scope::User),
        ProbeStatus::InstalledMachine => Ok(Scope::Machine),
        ProbeStatus::Installed => Ok(manifest_scope.clone()),
        ProbeStatus::Missing => Ok(manifest_scope.clone()),
        ProbeStatus::Unknown => Err("could not determine package scope".to_string()),
    }
}

pub fn validate_winget_scope(package: &Package, scope: &Scope) -> Result<(), String> {
    let package_id = package_id(package)?;
    let mut command = Command::new("winget");
    command.args([
        "show",
        "--id",
        package_id,
        "--exact",
        "--accept-source-agreements",
    ]);
    match scope {
        Scope::Machine => {
            command.arg("--scope").arg("machine");
        }
        Scope::User => {
            command.arg("--scope").arg("user");
        }
    }
    if let Some(version) = target_version(package) {
        command.arg("--version").arg(version);
    }
    let output = command
        .output()
        .map_err(|error| format!("failed to run WinGet for {}: {error}", package.id))?;

    if output.status.success() {
        Ok(())
    } else {
        Err(format!(
            "WinGet package {} is not available for {:?} scope at target version {}: {}",
            package_id,
            scope,
            target_version(package).unwrap_or("latest"),
            String::from_utf8_lossy(&output.stderr).trim()
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::ExitStatus;

    #[cfg(windows)]
    fn exit_status(code: i32) -> ExitStatus {
        use std::os::windows::process::ExitStatusExt;
        ExitStatus::from_raw(code as u32)
    }

    #[cfg(windows)]
    #[test]
    fn winet_no_match_is_missing() {
        let output = std::process::Output {
            status: exit_status(-1978335212),
            stdout: Vec::new(),
            stderr: b"No installed package found matching input criteria.\n".to_vec(),
        };
        assert_eq!(
            classify_winget_list_output(&output, "Git.Git"),
            ProbeStatus::Missing
        );
    }

    #[test]
    fn never_switches_existing_machine_scope() {
        assert_eq!(
            choose_execution_scope(ProbeStatus::InstalledMachine, &Scope::User).unwrap(),
            Scope::Machine
        );
    }

    #[test]
    fn never_switches_existing_user_scope() {
        assert_eq!(
            choose_execution_scope(ProbeStatus::InstalledUser, &Scope::Machine).unwrap(),
            Scope::User
        );
    }

    #[test]
    fn fresh_user_install_uses_user_scope() {
        assert_eq!(
            choose_execution_scope(ProbeStatus::Missing, &Scope::User).unwrap(),
            Scope::User
        );
    }

    #[test]
    fn target_versions_match_with_optional_v_prefix() {
        assert!(versions_match("2.56.1.2", "v2.56.1.2"));
        assert!(versions_match("v2.56.1.2", "2.56.1.2"));
    }
}
