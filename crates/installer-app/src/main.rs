use eframe::egui;
use installer_core::{
    adapters, manifest,
    model::Manifest,
    model::Scope,
    preflight, runner,
    state::{RunMode, RunState, RunStep, StepStatus},
};
use std::{
    collections::{BTreeMap, HashSet},
    fs,
    sync::mpsc::{self, Receiver, Sender},
    time::{SystemTime, UNIX_EPOCH},
};

fn status_tooltip(status: &str) -> &'static str {
    match status {
        "Checking" => "Status probe is running. WinGet is being queried in the background.",
        "Available" => "The package is available to WinGet but is not currently installed.",
        "Installed" => {
            "The package is installed. Scope and target version details appear in this row's Detail column."
        }
        "Current" => {
            "The package is installed at the target version and in the target scope. No changes are required."
        }
        "Unknown" => {
            "The package status could not be determined due to a probe, network, WinGet, or target-computer error."
        }
        "NeedsReboot" => "The operation completed or requires reboot before continuation.",
        "Pending" => "The package is queued and has not started.",
        "InProgress" => "The package operation is currently running.",
        "Completed" => "The package operation completed successfully.",
        "Failed" => "The package operation failed; details are in the run log or run state.",
        _ => "Status details are unavailable.",
    }
}

fn status_header_tooltip() -> &'static str {
    "Checking: probe in progress\nAvailable: package is not installed but is available\nCurrent: target version and scope match; no changes are required\nInstalled: package is installed but target details need checking\nUnknown: status could not be determined\nNeedsReboot: reboot is required before continuation"
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum LogSeverityFilter {
    #[default]
    All,
    Faults,
    WarningsAndSkips,
    Progress,
}

impl LogSeverityFilter {
    fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Faults => "Faults",
            Self::WarningsAndSkips => "Skips/Warnings",
            Self::Progress => "Progress",
        }
    }
}

fn package_matches_filter(package: &installer_core::model::Package, query: &str) -> bool {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return true;
    }
    let needle = trimmed.to_ascii_lowercase();
    package.title.to_ascii_lowercase().contains(&needle)
        || package.id.to_ascii_lowercase().contains(&needle)
        || package.adapter.to_ascii_lowercase().contains(&needle)
}

fn log_matches_filter(line: &str, filter: LogSeverityFilter) -> bool {
    match filter {
        LogSeverityFilter::All => true,
        LogSeverityFilter::Faults => {
            line.contains("[FAULT]") || line.contains("[ERROR]") || line.contains("error:")
        }
        LogSeverityFilter::WarningsAndSkips => {
            line.contains("[SKIP]")
                || line.contains("[WARN]")
                || line.to_ascii_lowercase().contains("reboot")
        }
        LogSeverityFilter::Progress => {
            line.contains("[START]")
                || line.contains("[VALIDATED]")
                || line.contains("[FINISH]")
                || line.contains("[END]")
                || line.contains("[DRY-RUN]")
                || line.contains("[PREFLIGHT]")
        }
    }
}

enum WorkerMessage {
    Finished(RunState),
    Failed(String),
    StatusWithVersions(
        Vec<(String, adapters::ProbeStatus)>,
        BTreeMap<String, String>,
    ),
    Progress(String),
}

struct InstallerApp {
    manifest_path: String,
    manifest: Option<Manifest>,
    package_status: Vec<(String, adapters::ProbeStatus)>,
    preflight: preflight::PreflightReport,
    dry_run: bool,
    busy: bool,
    log: Vec<String>,
    sender: Option<Sender<WorkerMessage>>,
    receiver: Option<Receiver<WorkerMessage>>,
    selected_packages: HashSet<String>,
    force_machine_scope: bool,
    status_busy: bool,
    status_sender: Option<Sender<WorkerMessage>>,
    status_receiver: Option<Receiver<WorkerMessage>>,
    installed_versions: BTreeMap<String, String>,
    mode: RunMode,
    interactive: bool,
    package_search: String,
    log_filter: LogSeverityFilter,
}

impl Default for InstallerApp {
    fn default() -> Self {
        let mut app = Self {
            manifest_path: "assets/2027-manifest.json".to_string(),
            manifest: None,
            package_status: Vec::new(),
            preflight: preflight::probe(),
            dry_run: true,
            busy: false,
            log: vec!["Ready.".to_string()],
            sender: None,
            receiver: None,
            selected_packages: HashSet::new(),
            force_machine_scope: false,
            status_busy: false,
            status_sender: None,
            status_receiver: None,
            installed_versions: BTreeMap::new(),
            mode: RunMode::InstallUpdate,
            interactive: false,
            package_search: String::new(),
            log_filter: LogSeverityFilter::All,
        };
        app.load_manifest();
        app
    }
}

impl InstallerApp {
    fn log(&mut self, message: impl Into<String>) {
        let message = installer_core::redaction::redact_secrets(&message.into());
        self.log.push(message);
    }

    fn export_log(&mut self) {
        let text = self.log.join("\n");
        let timestamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_secs())
            .unwrap_or_default();
        let path = std::env::temp_dir()
            .join("frc-software-updater")
            .join(format!("installer-log-{timestamp}.txt"));
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        match fs::write(&path, &text) {
            Ok(()) => self.log(format!(
                "[EXPORT] Log copied and saved to {}",
                path.display()
            )),
            Err(error) => self.log(format!("[EXPORT] Could not export log: {error}")),
        }
    }

    fn load_manifest(&mut self) {
        match fs::read_to_string(&self.manifest_path) {
            Ok(input) => match manifest::parse(&input) {
                Ok(parsed) => {
                    self.selected_packages = parsed
                        .packages
                        .iter()
                        .filter(|package| package.required)
                        .map(|package| package.id.clone())
                        .collect();
                    self.package_status = parsed
                        .packages
                        .iter()
                        .map(|package| (package.id.clone(), adapters::ProbeStatus::Unknown))
                        .collect();
                    self.log(format!("Loaded manifest: {}", parsed.name));
                    self.manifest = Some(parsed);
                    self.refresh_status_async();
                }
                Err(error) => {
                    self.manifest = None;
                    self.package_status.clear();
                    self.log(format!("Manifest error: {error}"));
                }
            },
            Err(error) => {
                self.manifest = None;
                self.package_status.clear();
                self.log(format!("Could not read manifest: {error}"));
            }
        }
    }

    fn refresh_status(&mut self) {
        self.refresh_status_async();
    }

    fn refresh_status_async(&mut self) {
        let Some(manifest) = self.manifest.clone() else {
            return;
        };
        if self.status_busy {
            return;
        }
        self.package_status = manifest
            .packages
            .iter()
            .map(|package| (package.id.clone(), adapters::ProbeStatus::Unknown))
            .collect();
        let (sender, receiver) = mpsc::channel();
        self.status_sender = Some(sender.clone());
        self.status_receiver = Some(receiver);
        self.status_busy = true;
        self.log("Checking package status...");
        std::thread::spawn(move || {
            let status: Vec<(String, adapters::ProbeStatus)> = manifest
                .packages
                .iter()
                .map(|package| (package.id.clone(), adapters::probe_winget(package)))
                .collect();
            let mut versions = BTreeMap::new();
            for (package_id, package_status) in &status {
                if let Some(package) = manifest
                    .packages
                    .iter()
                    .find(|package| &package.id == package_id)
                    && let Some(version) = adapters::installed_version(package, package_status)
                {
                    versions.insert(package_id.clone(), version);
                }
            }
            let _ = sender.send(WorkerMessage::StatusWithVersions(status, versions));
        });
    }

    fn start_apply(&mut self) {
        let Some(manifest) = self.manifest.clone() else {
            self.log("Load a valid manifest before applying.");
            return;
        };
        let Ok(mut package_order) = runner::build_package_order(&manifest) else {
            self.log("Could not build package plan.");
            return;
        };
        package_order.retain(|package_id| self.selected_packages.contains(package_id));
        if matches!(self.mode, RunMode::Reinstall | RunMode::Uninstall) {
            package_order.retain(|package_id| {
                self.package_status
                    .iter()
                    .find(|(id, _)| id == package_id)
                    .map(|(_, status)| status.is_installed())
                    .unwrap_or(false)
            });
        }

        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_secs())
            .unwrap_or_default();
        let mut steps = BTreeMap::new();
        for package_id in &package_order {
            steps.insert(
                package_id.clone(),
                RunStep {
                    package_id: package_id.clone(),
                    status: StepStatus::Pending,
                    message: None,
                },
            );
        }
        let state = RunState {
            run_id: format!("{timestamp}-{}", manifest.season),
            manifest_name: manifest.name.clone(),
            package_order: package_order.clone(),
            manifest_path: Some(self.manifest_path.clone()),
            selected_packages: package_order.clone(),
            log: Vec::new(),
            mode: self.mode.clone(),
            interactive: self.interactive,
            steps,
        };

        if let Err(error) = state.save() {
            self.log(format!("Could not save run state: {error}"));
            return;
        }

        let dry_run = self.dry_run;
        let scope_override = if self.force_machine_scope {
            Some(installer_core::model::Scope::Machine)
        } else {
            None
        };
        let (sender, receiver) = mpsc::channel();
        self.sender = Some(sender.clone());
        self.receiver = Some(receiver);
        self.busy = true;
        let mode_name = match state.mode {
            RunMode::InstallUpdate => "Install/Update",
            RunMode::Reinstall => "Reinstall",
            RunMode::Uninstall => "Uninstall",
        };
        let interactive_text = if dry_run {
            if state.interactive {
                "inactive (dry run; enabled for real runs)"
            } else {
                "inactive (dry run)"
            }
        } else if state.interactive {
            "enabled"
        } else {
            "disabled"
        };
        self.log(format!(
            "Started run {} | Mode: {} | Dry run: {} | Interactive: {} | Machine scope: {}",
            state.run_id,
            mode_name,
            if dry_run { "enabled" } else { "disabled" },
            interactive_text,
            if self.force_machine_scope {
                "enabled"
            } else {
                "disabled"
            }
        ));

        std::thread::spawn(move || {
            let progress_sender = sender.clone();
            let result = runner::execute_run_with_scope_and_progress(
                &manifest,
                &package_order,
                state,
                dry_run,
                scope_override,
                move |message| {
                    let _ = progress_sender.send(WorkerMessage::Progress(message));
                },
            );
            match result {
                Ok(final_state) => {
                    let _ = sender.send(WorkerMessage::Finished(final_state));
                }
                Err(error) => {
                    let _ = sender.send(WorkerMessage::Failed(error));
                }
            }
        });
    }
}

impl eframe::App for InstallerApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let messages: Vec<WorkerMessage> = self
            .receiver
            .as_ref()
            .map(|receiver| std::iter::from_fn(|| receiver.try_recv().ok()).collect())
            .unwrap_or_default();
        for message in messages {
            match message {
                WorkerMessage::Progress(line) => self.log(line),
                WorkerMessage::Finished(state) => {
                    self.busy = false;
                    if self.dry_run {
                        self.log(format!(
                            "Dry-run plan complete: {} package(s).",
                            state.package_order.len()
                        ));
                        self.log(format!("[END] Dry run {} complete", state.run_id));
                    } else {
                        let fault_count = state
                            .steps
                            .values()
                            .filter(|step| step.status == StepStatus::Failed)
                            .count();
                        self.log(format!(
                            "Run {} finished with {} fault(s).",
                            state.run_id, fault_count
                        ));
                        for line in &state.log {
                            if !self.log.contains(line) {
                                self.log(line.clone());
                            }
                        }
                        if fault_count == 0 {
                            self.log(format!("[END] Run {} complete", state.run_id));
                        } else {
                            self.log(format!(
                                "[END] Run {} complete with {} fault(s)",
                                state.run_id, fault_count
                            ));
                        }
                        if matches!(state.mode, RunMode::Uninstall) {
                            self.selected_packages.clear();
                        }
                        self.refresh_status();
                    }
                }
                WorkerMessage::Failed(error) => {
                    self.busy = false;
                    self.log(format!("[FAULT] Run failed: {error}"));
                    self.log("[END] Run stopped due to fault".to_string());
                }
                WorkerMessage::StatusWithVersions(_, _) => {}
            }
        }
        if let Some(receiver) = &self.status_receiver
            && let Ok(WorkerMessage::StatusWithVersions(status, versions)) = receiver.try_recv()
        {
            self.status_busy = false;
            self.package_status = status;
            self.installed_versions = versions;
            if matches!(self.mode, RunMode::Reinstall | RunMode::Uninstall) {
                self.selected_packages.retain(|package_id| {
                    self.package_status
                        .iter()
                        .find(|(id, _)| id == package_id)
                        .map(|(_, status)| status.is_installed())
                        .unwrap_or(false)
                });
            }
            self.preflight = preflight::probe();
            self.log("Rechecked system and package status.");
        }
        egui::CentralPanel::default().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label("Manifest");
                ui.add(egui::TextEdit::singleline(&mut self.manifest_path).desired_width(420.0));
                if ui.button("Browse").clicked()
                    && let Some(path) = rfd::FileDialog::new()
                        .add_filter("JSON manifest", &["json"])
                        .pick_file()
                    {
                        self.manifest_path = path.to_string_lossy().into_owned();
                        self.load_manifest();
                    }
                if ui.button("Load").clicked() {
                    self.load_manifest();
                }
            });

            ui.separator();
            ui.horizontal(|ui| {
                ui.label(format!(
                    "Windows 11 x64: {}",
                    if self.preflight.os_supported && self.preflight.architecture_supported {
                        "supported"
                    } else {
                        "unsupported"
                    }
                ));
                ui.label(format!(
                    "WinGet: {}",
                    if self.preflight.winget_available {
                        "available"
                    } else {
                        "missing"
                    }
                ));
                ui.label(format!(
                    "Elevated: {}",
                    if self.preflight.elevated { "yes" } else { "no" }
                ));
            });

            ui.separator();
            ui.horizontal(|ui| {
                ui.label("Mode");
                egui::ComboBox::from_id_salt("operation_mode")
                    .selected_text(match self.mode {
                        RunMode::InstallUpdate => "Install/Update",
                        RunMode::Reinstall => "Reinstall",
                        RunMode::Uninstall => "Uninstall",
                    })
                    .show_ui(ui, |ui| {
                        if ui.selectable_value(&mut self.mode, RunMode::InstallUpdate, "Install/Update").changed() {
                            self.selected_packages.clear();
                            if let Some(manifest) = &self.manifest {
                                self.selected_packages = manifest.packages.iter()
                                    .filter(|package| package.required)
                                    .map(|package| package.id.clone())
                                    .collect();
                            }
                        }
                        if ui.selectable_value(&mut self.mode, RunMode::Reinstall, "Reinstall").changed()
                            || ui.selectable_value(&mut self.mode, RunMode::Uninstall, "Uninstall").changed()
                        {
                            self.selected_packages.clear();
                        }
                    });
                ui.checkbox(&mut self.dry_run, "Dry run");
                let interactive_tooltip = if self.dry_run {
                    "Inactive during dry run because no installers are executed. Your selection is preserved for real runs."
                } else {
                    "Show WinGet prompts and installer UI instead of automatically accepting agreements. Applies to WinGet packages only; existing user/machine scope is still preserved."
                };
                ui.add_enabled(
                    !self.dry_run,
                    egui::Checkbox::new(&mut self.interactive, "Interactive"),
                )
                .on_hover_text(interactive_tooltip)
                .on_disabled_hover_text(interactive_tooltip);
                if ui
                    .add_enabled(!self.busy && !self.status_busy, egui::Button::new("Refresh"))
                    .clicked()
                {
                    self.refresh_status();
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let mode_text = match self.mode {
                    RunMode::InstallUpdate => "Install/Update",
                    RunMode::Reinstall => "Reinstall",
                    RunMode::Uninstall => "Uninstall",
                };
                let apply_label = if self.dry_run {
                    format!("Execute {mode_text} (dry run)")
                } else {
                    format!("Execute {mode_text}")
                };
                let execute_button = if self.dry_run {
                    egui::Button::new(
                        egui::RichText::new(apply_label)
                            .strong()
                            .color(egui::Color32::WHITE),
                    )
                    .fill(egui::Color32::from_rgb(20, 92, 170))
                    .stroke(egui::Stroke::new(
                        1.0_f32,
                        egui::Color32::from_rgb(12, 74, 138),
                    ))
                } else {
                    egui::Button::new(
                        egui::RichText::new(apply_label)
                            .strong()
                            .color(egui::Color32::from_rgb(17, 48, 24)),
                    )
                    .fill(egui::Color32::from_rgb(88, 180, 110))
                    .stroke(egui::Stroke::new(
                        1.0_f32,
                        egui::Color32::from_rgb(40, 120, 66),
                    ))
                };
                let button = ui
                    .add_enabled(
                        !self.busy && self.manifest.is_some(),
                        execute_button,
                    )
                    ;
                if button.clicked() {
                    self.start_apply();
                }
                });
            });

            ui.separator();
            ui.checkbox(
                &mut self.force_machine_scope,
                "Install fresh packages as system/machine scope",
            );
            ui.label("Existing package scopes are preserved; this toggle applies to fresh installs only.");

            ui.separator();
            ui.horizontal(|ui| {
                ui.label("Install matrix");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if !self.package_search.is_empty() && ui.button("Clear").clicked() {
                        self.package_search.clear();
                    }
                    ui.add(
                        egui::TextEdit::singleline(&mut self.package_search)
                            .hint_text("Search packages...")
                            .desired_width(180.0),
                    );
                });
            });
            egui::ScrollArea::both()
                .id_salt("install_matrix")
                .min_scrolled_height(170.0)
                .max_height(220.0)
                .auto_shrink([false, false])
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded)
                .show(ui, |ui| {
                    let middle_drag = ctx.input(|input| {
                        if input.pointer.middle_down() {
                            input.pointer.delta()
                        } else {
                            egui::Vec2::ZERO
                        }
                    });
                    if middle_drag != egui::Vec2::ZERO {
                        ui.scroll_with_delta(egui::Vec2::new(middle_drag.x, middle_drag.y));
                        ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
                    }

                    egui::Grid::new("package_matrix")
                        .striped(true)
                        .min_col_width(100.0)
                        .spacing([6.0, 2.0])
                        .show(ui, |ui| {
                    ui.strong("Select");
                    ui.strong("Package");
                    ui.label(egui::RichText::new("Status").strong())
                        .on_hover_text(status_header_tooltip());
                    ui.strong("Installed");
                    ui.strong("Target");
                    ui.strong("Source");
                    ui.end_row();
                    if let Some(manifest) = &self.manifest {
                        let mut matched_count = 0usize;
                        for package in manifest
                            .packages
                            .iter()
                            .filter(|package| package_matches_filter(package, &self.package_search))
                        {
                            matched_count += 1;
                            let mut selected = self.selected_packages.contains(&package.id);
                            let status_for_selection = self.package_status
                                .iter()
                                .find(|(id, _)| id == &package.id)
                                .map(|(_, status)| status.is_installed())
                                .unwrap_or(false);
                            let selection_enabled = matches!(self.mode, RunMode::InstallUpdate)
                                && (!package.required)
                                || matches!(self.mode, RunMode::Reinstall | RunMode::Uninstall)
                                    && status_for_selection;
                            let checkbox = ui.add_enabled(
                                selection_enabled,
                                egui::Checkbox::new(&mut selected, ""),
                            );
                            if checkbox.changed() {
                                if selected {
                                    self.selected_packages.insert(package.id.clone());
                                } else {
                                    self.selected_packages.remove(&package.id);
                                }
                            }
                            let status = self
                                .package_status
                                .iter()
                                .find(|(id, _)| id == &package.id)
                                .map(|(_, status)| format!("{status:?}"))
                                .unwrap_or_else(|| "Unknown".to_string());
                            ui.label(&package.title);
                            let status_color = match status.as_str() {
                                "Unknown" => egui::Color32::from_rgb(155, 25, 25),
                                "Missing" => egui::Color32::from_rgb(135, 82, 0),
                                "Current" => egui::Color32::from_rgb(25, 105, 55),
                                "InstalledUser" | "InstalledMachine" | "Installed" => {
                                    egui::Color32::from_rgb(25, 105, 55)
                                }
                                _ => egui::Color32::GRAY,
                            };
                            let display_status = if self.status_busy {
                                "Checking"
                            } else if status == "Missing" {
                                "Available"
                            } else if status == "InstalledUser" || status == "InstalledMachine" {
                                let installed = self.installed_versions.get(&package.id).cloned();
                                let target = adapters::target_version_text(package);
                                if target == "latest" {
                                    "Installed"
                                } else if installed
                                    .as_deref()
                                    .map(|current| format!("v{current}") == target)
                                    .unwrap_or(false)
                                {
                                    "Current"
                                } else {
                                    "Installed"
                                }
                            } else {
                                status.as_str()
                            };
                            ui.colored_label(status_color, display_status)
                                .on_hover_text(status_tooltip(display_status));
                            let target = adapters::target_version_text(package);
                            let installed = if self.status_busy {
                                String::new()
                            } else {
                                match status.as_str() {
                                    "Missing" => "Not installed".to_string(),
                                    "InstalledUser" | "InstalledMachine" | "Installed" => {
                                        let version = self.installed_versions.get(&package.id)
                                            .map(|value| format!("v{value}"))
                                            .unwrap_or_else(|| "Installed".to_string());
                                        let installed_scope = if status == "InstalledUser" {
                                            Some("User")
                                        } else if status == "InstalledMachine" {
                                            Some("Machine")
                                        } else {
                                            None
                                        };
                                        match installed_scope {
                                            Some(scope)
                                                if scope != match package.scope {
                                                    installer_core::model::Scope::User => "User",
                                                    installer_core::model::Scope::Machine => "Machine",
                                                } =>
                                            {
                                                format!("{version} ({scope})")
                                            }
                                            _ => version,
                                        }
                                    }
                                    "Unknown" => "Unknown".to_string(),
                                    _ => String::new(),
                                }
                            };
                            let target_scope = match package.scope {
                                Scope::Machine => Some("Machine"),
                                Scope::User if self.force_machine_scope => Some("Machine"),
                                _ => None,
                            };

                            let target = match target_scope {
                                Some(scope) => format!("{target} ({scope})"),
                                None => target,
                            };
                            ui.set_min_width(120.0);
                            ui.add(
                                egui::Label::new(installed)
                                    .wrap_mode(egui::TextWrapMode::Extend),
                            );
                            ui.set_min_width(120.0);
                            ui.add(
                                egui::Label::new(target)
                                    .wrap_mode(egui::TextWrapMode::Extend),
                            );
                            ui.label(&package.adapter);
                            ui.end_row();
                        }
                        if matched_count == 0 {
                            ui.label("");
                            ui.label("No packages match the current filter.");
                            ui.end_row();
                        }
                    }
                        });
                });

            ui.separator();
            ui.horizontal(|ui| {
                ui.label("Log");
                egui::ComboBox::from_id_salt("log_severity_filter")
                    .selected_text(self.log_filter.label())
                    .show_ui(ui, |ui| {
                        for option in [
                            LogSeverityFilter::All,
                            LogSeverityFilter::Faults,
                            LogSeverityFilter::WarningsAndSkips,
                            LogSeverityFilter::Progress,
                        ] {
                            ui.selectable_value(&mut self.log_filter, option, option.label());
                        }
                    });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Export").clicked() {
                        self.export_log();
                    }
                    if ui.button("Copy").clicked() {
                        let text = self.log.join("\n");
                        ctx.copy_text(text);
                        self.log("[LOG] Log copied to clipboard".to_string());
                    }
                    if ui.button("Clear").clicked() {
                        self.log.clear();
                        self.log.push("[LOG] Log cleared.".to_string());
                    }
                });
            });
            egui::ScrollArea::both()
                .id_salt("application_log")
                .min_scrolled_height(120.0)
                .max_height(220.0)
                .auto_shrink([false, false])
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded)
                .stick_to_bottom(true)
                .show(ui, |ui| {
                    for line in self
                        .log
                        .iter()
                        .filter(|line| log_matches_filter(line, self.log_filter))
                    {
                        ui.label(line);
                    }
                });
        });

        if self.busy || self.status_busy {
            ctx.request_repaint();
        }
    }
}

fn load_window_icon() -> egui::IconData {
    let image = image::load_from_memory(include_bytes!("../../../assets/icon.png"))
        .expect("assets/icon.png must be a valid PNG")
        .into_rgba8();
    let width = image.width();
    let height = image.height();
    egui::IconData {
        rgba: image.into_raw(),
        width,
        height,
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|arg| arg == "--elevated-winget") {
        let package = args
            .iter()
            .position(|arg| arg == "--package-json")
            .and_then(|index| args.get(index + 1))
            .ok_or_else(|| {
                std::io::Error::new(std::io::ErrorKind::InvalidInput, "missing --package-json")
            });
        let package = match package {
            Ok(value) => value,
            Err(error) => {
                eprintln!("{error}");
                std::process::exit(2);
            }
        };
        let result = args
            .iter()
            .position(|arg| arg == "--result-json")
            .and_then(|index| args.get(index + 1))
            .ok_or_else(|| {
                std::io::Error::new(std::io::ErrorKind::InvalidInput, "missing --result-json")
            });
        let result = match result {
            Ok(value) => value,
            Err(error) => {
                eprintln!("{error}");
                std::process::exit(2);
            }
        };
        let public_key = args
            .iter()
            .position(|arg| arg == "--elevated-request-public-key")
            .and_then(|index| args.get(index + 1))
            .ok_or_else(|| {
                std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "missing --elevated-request-public-key",
                )
            });
        let public_key = match public_key {
            Ok(value) => value,
            Err(error) => {
                eprintln!("{error}");
                std::process::exit(2);
            }
        };
        let signature = args
            .iter()
            .position(|arg| arg == "--elevated-request-signature")
            .and_then(|index| args.get(index + 1))
            .ok_or_else(|| {
                std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "missing --elevated-request-signature",
                )
            });
        let signature = match signature {
            Ok(value) => value,
            Err(error) => {
                eprintln!("{error}");
                std::process::exit(2);
            }
        };
        if let Err(error) = installer_core::elevation::execute_elevated_request(
            std::path::Path::new(package),
            std::path::Path::new(result),
            public_key,
            signature,
        ) {
            eprintln!("{error}");
            std::process::exit(1);
        }
        return;
    }
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1024.0, 576.0])
            .with_resizable(false)
            .with_title("2027 FRC Software Updater")
            .with_icon(load_window_icon()),
        ..Default::default()
    };
    if let Err(error) = eframe::run_native(
        "2027 FRC Software Updater",
        options,
        Box::new(|_| Ok(Box::<InstallerApp>::default())),
    ) {
        eprintln!("{error}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod wcag_tests {
    use super::*;

    #[test]
    fn application_icon_has_expected_dimensions() {
        let icon = image::load_from_memory(include_bytes!("../../../assets/icon.png"))
            .expect("application icon must be valid");
        assert_eq!(icon.width(), 1024);
        assert_eq!(icon.height(), 1024);
    }

    fn srgb_channel(value: u8) -> f32 {
        let value = value as f32 / 255.0;
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    }

    fn luminance(color: egui::Color32) -> f32 {
        0.2126 * srgb_channel(color.r())
            + 0.7152 * srgb_channel(color.g())
            + 0.0722 * srgb_channel(color.b())
    }

    fn contrast(foreground: egui::Color32, background: egui::Color32) -> f32 {
        let first = luminance(foreground);
        let second = luminance(background);
        (first.max(second) + 0.05) / (first.min(second) + 0.05)
    }

    fn white() -> egui::Color32 {
        egui::Color32::WHITE
    }

    #[test]
    fn execute_button_dry_run_has_aa_contrast() {
        let foreground = white();
        let background = egui::Color32::from_rgb(20, 92, 170);
        assert!(contrast(foreground, background) >= 4.5);
    }

    #[test]
    fn execute_button_real_run_has_aa_contrast() {
        let foreground = egui::Color32::from_rgb(17, 48, 24);
        let background = egui::Color32::from_rgb(88, 180, 110);
        assert!(contrast(foreground, background) >= 4.5);
    }

    #[test]
    fn matrix_status_text_has_aa_contrast_on_light_background() {
        let background = egui::Color32::from_rgb(255, 255, 255);
        let colors = [
            egui::Color32::from_rgb(155, 25, 25),
            egui::Color32::from_rgb(135, 82, 0),
            egui::Color32::from_rgb(25, 105, 55),
        ];
        for foreground in colors {
            assert!(contrast(foreground, background) >= 4.5);
        }
    }

    #[test]
    fn package_filter_matches_title_id_and_adapter_case_insensitively() {
        let package = installer_core::model::Package {
            id: "wpilib-2027".to_string(),
            title: "WPILib Tools".to_string(),
            adapter: "wpilib".to_string(),
            required: true,
            scope: installer_core::model::Scope::Machine,
            dependencies: vec![],
            probe: None,
            parameters: Default::default(),
        };

        assert!(package_matches_filter(&package, ""));
        assert!(package_matches_filter(&package, "   "));
        assert!(package_matches_filter(&package, "tools"));
        assert!(package_matches_filter(&package, "WPILIB-2027"));
        assert!(package_matches_filter(&package, "WPILib"));
        assert!(!package_matches_filter(&package, "phoenix"));
    }

    #[test]
    fn log_filter_classifies_severity_correctly() {
        assert!(log_matches_filter("Ready.", LogSeverityFilter::All));
        assert!(log_matches_filter(
            "[FAULT] Git: failed",
            LogSeverityFilter::Faults
        ));
        assert!(!log_matches_filter(
            "[FINISH] Git: completed",
            LogSeverityFilter::Faults
        ));
        assert!(log_matches_filter(
            "[SKIP] Git: current",
            LogSeverityFilter::WarningsAndSkips
        ));
        assert!(log_matches_filter(
            "[PREFLIGHT] Pending reboot detected",
            LogSeverityFilter::WarningsAndSkips
        ));
        assert!(log_matches_filter(
            "[START] WPILib",
            LogSeverityFilter::Progress
        ));
        assert!(log_matches_filter(
            "[END] Run complete",
            LogSeverityFilter::Progress
        ));
        assert!(!log_matches_filter(
            "[FAULT] Git: failed",
            LogSeverityFilter::Progress
        ));
    }
}
