use crate::adapters;
use crate::elevation;
use crate::manifest;
use crate::model::Manifest;
use crate::model::Scope;
use crate::preflight;
use crate::redaction;
use crate::state::{RunMode, RunState, StepStatus};
use crate::vendor;

fn emit_log(state: &mut RunState, progress: &mut impl FnMut(String), message: String) {
    let redacted = state.push_log(message);
    progress(redacted);
}

#[derive(Debug, thiserror::Error)]
pub enum PlanError {
    #[error("manifest validation failed: {0}")]
    Manifest(#[from] manifest::ManifestError),
}

pub fn build_package_order(manifest: &Manifest) -> Result<Vec<String>, PlanError> {
    manifest::validate(manifest)?;
    Ok(manifest::topological_order(&manifest.packages)?)
}

pub fn execute_run(
    manifest: &Manifest,
    package_order: &[String],
    state: RunState,
    dry_run: bool,
) -> Result<RunState, String> {
    execute_run_with_scope_and_progress(manifest, package_order, state, dry_run, None, |_| {})
}

pub fn execute_run_with_scope(
    manifest: &Manifest,
    package_order: &[String],
    state: RunState,
    dry_run: bool,
    scope_override: Option<Scope>,
) -> Result<RunState, String> {
    execute_run_with_scope_and_progress(
        manifest,
        package_order,
        state,
        dry_run,
        scope_override,
        |_| {},
    )
}

pub fn execute_run_with_scope_and_progress(
    manifest: &Manifest,
    package_order: &[String],
    mut state: RunState,
    dry_run: bool,
    scope_override: Option<Scope>,
    mut progress: impl FnMut(String),
) -> Result<RunState, String> {
    let reboot_before = if dry_run {
        preflight::PendingRebootStatus {
            pending: false,
            reasons: Vec::new(),
        }
    } else {
        let status = preflight::detect_pending_reboot();
        if status.pending {
            emit_log(
                &mut state,
                &mut progress,
                format!(
                    "[PREFLIGHT] Pending reboot detected before operations: {}",
                    status.reasons.join(", ")
                ),
            );
        }
        status
    };

    for package_id in package_order {
        let Some(package) = manifest
            .packages
            .iter()
            .find(|candidate| candidate.id == *package_id)
        else {
            continue;
        };

        let probe_status = if package.adapter == "winget" {
            adapters::probe_winget(package)
        } else {
            match vendor::probe(package) {
                vendor::VendorStatus::Installed => adapters::ProbeStatus::Installed,
                vendor::VendorStatus::Missing => adapters::ProbeStatus::Missing,
                vendor::VendorStatus::NeedsReboot => adapters::ProbeStatus::Unknown,
                vendor::VendorStatus::Unknown => adapters::ProbeStatus::Unknown,
            }
        };
        if matches!(state.mode, RunMode::Reinstall | RunMode::Uninstall)
            && !probe_status.is_installed()
        {
            let step = state.steps.get_mut(package_id).unwrap();
            step.status = StepStatus::Completed;
            step.message = Some("not installed; excluded by selected mode".to_string());
            let message = format!("[SKIP] {}: not installed", package.title);
            emit_log(&mut state, &mut progress, message);
            continue;
        }
        if dry_run {
            let step = state.steps.get_mut(package_id).unwrap();
            step.status = StepStatus::Pending;
            step.message = Some(match state.mode {
                RunMode::InstallUpdate if probe_status.is_installed() => {
                    "existing package would be validated and upgraded in its current scope"
                        .to_string()
                }
                RunMode::InstallUpdate => "package would be installed".to_string(),
                RunMode::Reinstall => {
                    "installed package would be uninstalled and reinstalled".to_string()
                }
                RunMode::Uninstall => "installed package would be uninstalled".to_string(),
            });
            let message = format!(
                "[DRY-RUN] {}: {}",
                package.title,
                step.message.as_deref().unwrap_or_default()
            );
            emit_log(&mut state, &mut progress, message);
            state.save().map_err(|error| error.to_string())?;
            continue;
        }
        if state.steps.get(package_id).unwrap().status == StepStatus::NeedsReboot {
            continue;
        }

        if matches!(state.mode, RunMode::Uninstall) {
            if package.adapter == "winget" {
                let result = if state.interactive {
                    adapters::uninstall_winget_interactive(package)
                } else {
                    adapters::uninstall_winget(package)
                };
                match result {
                    Ok(()) => {
                        let step = state.steps.get_mut(package_id).unwrap();
                        step.status = StepStatus::Completed;
                        step.message = Some("uninstalled".to_string());
                        let message = format!("[FINISH] {}: uninstalled", package.title);
                        emit_log(&mut state, &mut progress, message);
                    }
                    Err(error) => {
                        let safe_error = redaction::redact_secrets(&error);
                        let step = state.steps.get_mut(package_id).unwrap();
                        step.status = StepStatus::Failed;
                        step.message = Some(safe_error.clone());
                        let message = format!("[FAULT] {}: {}", package.title, safe_error);
                        emit_log(&mut state, &mut progress, message);
                    }
                }
                state.save().map_err(|error| error.to_string())?;
            }
            continue;
        }

        if matches!(state.mode, RunMode::Reinstall) {
            if package.adapter == "winget" {
                let result = if state.interactive {
                    adapters::reinstall_winget_interactive(package)
                } else {
                    adapters::reinstall_winget(package)
                };
                match result {
                    Ok(()) => {
                        let step = state.steps.get_mut(package_id).unwrap();
                        step.status = StepStatus::Completed;
                        step.message = Some("reinstalled".to_string());
                        let message = format!("[FINISH] {}: reinstalled", package.title);
                        emit_log(&mut state, &mut progress, message);
                    }
                    Err(error) => {
                        let safe_error = redaction::redact_secrets(&error);
                        let step = state.steps.get_mut(package_id).unwrap();
                        step.status = StepStatus::Failed;
                        step.message = Some(safe_error.clone());
                        let message = format!("[FAULT] {}: {}", package.title, safe_error);
                        emit_log(&mut state, &mut progress, message);
                    }
                }
                state.save().map_err(|error| error.to_string())?;
            }
            continue;
        }

        let step = state.steps.get_mut(package_id).unwrap();
        step.status = StepStatus::InProgress;
        step.message = None;
        state.save().map_err(|error| error.to_string())?;
        let start_message = format!("[START] {}", package.title);
        emit_log(&mut state, &mut progress, start_message);
        state.save().map_err(|error| error.to_string())?;

        let mut effective_package = package.clone();
        if scope_override.is_some()
            && package.adapter == "winget"
            && matches!(probe_status, adapters::ProbeStatus::Missing)
        {
            effective_package.scope = scope_override.clone().unwrap();
        }

        if package.adapter == "winget" {
            match adapters::validate_target_state(&effective_package) {
                Ok(adapters::TargetValidation::AtTarget) => {
                    let step = state.steps.get_mut(package_id).unwrap();
                    step.status = StepStatus::Completed;
                    let finish_message = format!(
                        "[VALIDATED] {}: already at target version and scope",
                        package.title
                    );
                    emit_log(&mut state, &mut progress, finish_message);
                    let finish_message =
                        format!("[SKIP] {}: current - no changes required", package.title);
                    emit_log(&mut state, &mut progress, finish_message);
                    state.save().map_err(|error| error.to_string())?;
                    continue;
                }
                Ok(adapters::TargetValidation::UpgradeRequired) => {
                    let message = format!(
                        "[VALIDATED] {}: target version differs; upgrade required",
                        package.title
                    );
                    emit_log(&mut state, &mut progress, message);
                }
                Ok(adapters::TargetValidation::Missing) => {
                    let message = format!(
                        "[VALIDATED] {}: not installed; fresh install required",
                        package.title
                    );
                    emit_log(&mut state, &mut progress, message);
                }
                Err(error) => {
                    let safe_error = redaction::redact_secrets(&error);
                    let step = state.steps.get_mut(package_id).unwrap();
                    step.status = StepStatus::Failed;
                    step.message = Some(safe_error.clone());
                    let fault_message = format!("[FAULT] {}: {}", package.title, safe_error);
                    emit_log(&mut state, &mut progress, fault_message);
                    state.save().map_err(|save_error| save_error.to_string())?;
                    continue;
                }
            }
        }

        let mut vendor_needs_reboot = false;
        let apply_result =
            if matches!(effective_package.scope, Scope::Machine) && !elevation::is_elevated() {
                elevation::run_machine_package(&effective_package)
            } else if package.adapter == "winget" {
                if state.interactive {
                    adapters::apply_winget_interactive(&effective_package)
                } else {
                    adapters::apply_winget(&effective_package)
                }
            } else {
                vendor::apply(package).map(|vendor_status| {
                    if matches!(vendor_status, vendor::VendorStatus::NeedsReboot) {
                        vendor_needs_reboot = true;
                    }
                })
            };

        match apply_result {
            Ok(()) => {
                let reboot_after = preflight::detect_pending_reboot();
                let new_reboot_flag = reboot_after.pending && !reboot_before.pending;
                if vendor_needs_reboot || new_reboot_flag {
                    let detail = if new_reboot_flag {
                        format!(
                            "reboot required before continuation ({})",
                            reboot_after.reasons.join(", ")
                        )
                    } else {
                        "vendor adapter reported reboot required before continuation".to_string()
                    };
                    let step = state.steps.get_mut(package_id).unwrap();
                    step.status = StepStatus::NeedsReboot;
                    step.message = Some(detail.clone());
                    emit_log(
                        &mut state,
                        &mut progress,
                        format!("[VALIDATED] {}: {}", package.title, detail),
                    );
                    state.save().map_err(|error| error.to_string())?;
                    break;
                }
                let step = state.steps.get_mut(package_id).unwrap();
                step.status = StepStatus::Completed;
                step.message = match adapters::probe_winget(package) {
                    status if status.is_installed() => None,
                    _ => Some("WinGet completed; final probe was inconclusive".to_string()),
                };
                let finish_message = match &step.message {
                    Some(detail) => format!("[FINISH] {}: {}", package.title, detail),
                    None => format!("[FINISH] {}: completed", package.title),
                };
                emit_log(&mut state, &mut progress, finish_message);
            }
            Err(error) => {
                let safe_error = redaction::redact_secrets(&error);
                let step = state.steps.get_mut(package_id).unwrap();
                step.status = StepStatus::Failed;
                step.message = Some(safe_error);
                let fault_message = format!(
                    "[FAULT] {}: {}",
                    package.title,
                    step.message.as_deref().unwrap_or("operation failed")
                );
                emit_log(&mut state, &mut progress, fault_message);
            }
        }
        state.save().map_err(|error| error.to_string())?;
    }
    state.save().map_err(|error| error.to_string())?;
    Ok(state)
}
