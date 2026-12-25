use crate::adapters;
use crate::elevation;
use crate::manifest;
use crate::model::Manifest;
use crate::model::Scope;
use crate::state::{RunMode, RunState, StepStatus};
use crate::vendor;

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
            progress(message.clone());
            state.log.push(message);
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
            progress(message.clone());
            state.log.push(message);
            state.save().map_err(|error| error.to_string())?;
            continue;
        }
        if state.steps.get(package_id).unwrap().status == StepStatus::NeedsReboot {
            continue;
        }

        if matches!(state.mode, RunMode::Uninstall) {
            if package.adapter == "winget" {
                let result = if state.manual {
                    adapters::uninstall_winget_manual(package)
                } else {
                    adapters::uninstall_winget(package)
                };
                match result {
                    Ok(()) => {
                        let step = state.steps.get_mut(package_id).unwrap();
                        step.status = StepStatus::Completed;
                        step.message = Some("uninstalled".to_string());
                        let message = format!("[FINISH] {}: uninstalled", package.title);
                        progress(message.clone());
                        state.log.push(message);
                    }
                    Err(error) => {
                        let step = state.steps.get_mut(package_id).unwrap();
                        step.status = StepStatus::Failed;
                        step.message = Some(error.clone());
                        let message = format!("[FAULT] {}: {}", package.title, error);
                        progress(message.clone());
                        state.log.push(message);
                    }
                }
                state.save().map_err(|error| error.to_string())?;
            }
            continue;
        }

        if matches!(state.mode, RunMode::Reinstall) {
            if package.adapter == "winget" {
                let result = if state.manual {
                    adapters::reinstall_winget_manual(package)
                } else {
                    adapters::reinstall_winget(package)
                };
                match result {
                    Ok(()) => {
                        let step = state.steps.get_mut(package_id).unwrap();
                        step.status = StepStatus::Completed;
                        step.message = Some("reinstalled".to_string());
                        let message = format!("[FINISH] {}: reinstalled", package.title);
                        progress(message.clone());
                        state.log.push(message);
                    }
                    Err(error) => {
                        let step = state.steps.get_mut(package_id).unwrap();
                        step.status = StepStatus::Failed;
                        step.message = Some(error.clone());
                        let message = format!("[FAULT] {}: {}", package.title, error);
                        progress(message.clone());
                        state.log.push(message);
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
        progress(start_message.clone());
        state.log.push(start_message);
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
                    progress(finish_message.clone());
                    state.log.push(finish_message);
                    let finish_message =
                        format!("[SKIP] {}: current - no changes required", package.title);
                    progress(finish_message.clone());
                    state.log.push(finish_message);
                    state.save().map_err(|error| error.to_string())?;
                    continue;
                }
                Ok(adapters::TargetValidation::UpgradeRequired) => {
                    let message = format!(
                        "[VALIDATED] {}: target version differs; upgrade required",
                        package.title
                    );
                    progress(message.clone());
                    state.log.push(message);
                }
                Ok(adapters::TargetValidation::Missing) => {
                    let message = format!(
                        "[VALIDATED] {}: not installed; fresh install required",
                        package.title
                    );
                    progress(message.clone());
                    state.log.push(message);
                }
                Err(error) => {
                    let step = state.steps.get_mut(package_id).unwrap();
                    step.status = StepStatus::Failed;
                    step.message = Some(error.clone());
                    let fault_message = format!("[FAULT] {}: {}", package.title, error);
                    progress(fault_message.clone());
                    state.log.push(fault_message);
                    state.save().map_err(|save_error| save_error.to_string())?;
                    continue;
                }
            }
        }

        let apply_result =
            if matches!(effective_package.scope, Scope::Machine) && !elevation::is_elevated() {
                elevation::run_machine_package(&effective_package)
            } else if package.adapter == "winget" {
                if state.manual {
                    adapters::apply_winget_manual(&effective_package)
                } else {
                    adapters::apply_winget(&effective_package)
                }
            } else {
                vendor::apply(package).map(|vendor_status| match vendor_status {
                    vendor::VendorStatus::NeedsReboot => {
                        state.steps.get_mut(package_id).unwrap().status = StepStatus::NeedsReboot;
                    }
                    vendor::VendorStatus::Installed => {}
                    _ => {}
                })
            };

        match apply_result {
            Ok(()) => {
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
                progress(finish_message.clone());
                state.log.push(finish_message);
            }
            Err(error) => {
                let step = state.steps.get_mut(package_id).unwrap();
                step.status = StepStatus::Failed;
                step.message = Some(error);
                let fault_message = format!(
                    "[FAULT] {}: {}",
                    package.title,
                    step.message.as_deref().unwrap_or("operation failed")
                );
                progress(fault_message.clone());
                state.log.push(fault_message);
            }
        }
        state.save().map_err(|error| error.to_string())?;
    }
    state.save().map_err(|error| error.to_string())?;
    Ok(state)
}
