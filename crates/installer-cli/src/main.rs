use clap::Parser;
use installer_core::adapters;
use installer_core::state::RunMode;
use installer_core::state::{RunState, RunStep, StepStatus};
use installer_core::{
    manifest,
    model::{Manifest, Scope},
    preflight, runner,
};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, clap::ValueEnum)]
enum ModeArg {
    InstallUpdate,
    Reinstall,
    Uninstall,
}

#[derive(Debug, Parser)]
#[command(name = "frc-installer", about = "2027 FRC software installer")]
struct Cli {
    #[arg(long)]
    check: bool,
    #[arg(long)]
    apply: bool,
    #[arg(long)]
    cleanup_session: bool,
    #[arg(long)]
    resume: Option<String>,
    #[arg(long)]
    manifest: Option<PathBuf>,
    #[arg(long, default_value_t = false)]
    dry_run: bool,
    #[arg(long)]
    validate_manifest: bool,
    #[arg(long)]
    elevated_winget: bool,
    #[arg(long)]
    package_json: Option<PathBuf>,
    #[arg(long)]
    result_json: Option<PathBuf>,
    #[arg(long)]
    elevated_request_public_key: Option<String>,
    #[arg(long)]
    elevated_request_signature: Option<String>,
    #[arg(long)]
    machine_scope: bool,
    #[arg(long, alias = "manual")]
    interactive: bool,
    #[arg(long)]
    fetch_manifest: Option<String>,
    #[arg(long)]
    manifest_public_key: Option<String>,
    #[arg(long)]
    sign_manifest: Option<PathBuf>,
    #[arg(long)]
    signing_key_env: Option<String>,
    #[arg(long, value_enum, default_value = "install-update")]
    mode: ModeArg,
    #[arg(long, value_delimiter = ',')]
    include: Vec<String>,
    #[arg(long, value_delimiter = ',')]
    exclude: Vec<String>,
}

#[derive(Debug, serde::Serialize)]
struct CheckOutput {
    preflight: preflight::PreflightReport,
    manifest: String,
    package_order: Vec<String>,
    package_status: Vec<(String, adapters::ProbeStatus)>,
    dry_run: bool,
}

fn load_manifest(path: &PathBuf) -> Result<Manifest, Box<dyn std::error::Error>> {
    let input = fs::read_to_string(path)?;
    Ok(manifest::parse(&input)?)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let cli = Cli::parse();

    if let Some(path) = cli.sign_manifest.as_ref() {
        let env_name = cli
            .signing_key_env
            .as_deref()
            .unwrap_or("FRC_MANIFEST_SIGNING_KEY_HEX");
        let private_key = std::env::var(env_name)
            .map_err(|_| format!("{env_name} is required for manifest signing"))?;
        let public_key_path = std::env::current_dir()?
            .join("assets")
            .join("manifest-public-key.hex");
        let public_key = fs::read_to_string(public_key_path)?
            .trim()
            .to_ascii_lowercase();
        let manifest =
            installer_core::distribution::sign_manifest_file(path, private_key.trim(), &public_key)
                .map_err(std::io::Error::other)?;
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({
                "manifest": manifest.name,
                "signed": true,
                "public_key_id": "2027-manifest-primary"
            }))?
        );
        return Ok(());
    }

    if let Some(url) = cli.fetch_manifest.as_ref() {
        let public_key = cli
            .manifest_public_key
            .as_ref()
            .ok_or("--manifest-public-key is required for signed manifest fetching")?;
        let manifest = installer_core::distribution::fetch_manifest(url, public_key)
            .map_err(std::io::Error::other)?;
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({
                "manifest": manifest.name,
                "season": manifest.season,
                "valid": true,
                "source": url
            }))?
        );
        return Ok(());
    }

    if cli.elevated_winget {
        let package_path = cli.package_json.ok_or("missing --package-json")?;
        let result_path = cli.result_json.ok_or("missing --result-json")?;
        let public_key = cli
            .elevated_request_public_key
            .ok_or("missing --elevated-request-public-key")?;
        let signature = cli
            .elevated_request_signature
            .ok_or("missing --elevated-request-signature")?;
        installer_core::elevation::execute_elevated_request(
            &package_path,
            &result_path,
            &public_key,
            &signature,
        )
        .map_err(std::io::Error::other)?;
        return Ok(());
    }

    if cli.validate_manifest {
        let manifest_path = cli
            .manifest
            .unwrap_or_else(|| PathBuf::from("assets").join("2027-manifest.json"));
        let parsed_manifest = load_manifest(&manifest_path)?;
        let mut failures = Vec::new();
        for package in &parsed_manifest.packages {
            if package.adapter == "winget"
                && matches!(package.scope, installer_core::model::Scope::User)
                && let Err(error) = adapters::validate_winget_user_scope(package)
            {
                failures.push(error);
            }
        }
        if failures.is_empty() {
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "manifest": parsed_manifest.name,
                    "valid": true,
                    "validated_user_scope_packages": parsed_manifest.packages
                        .iter()
                        .filter(|package| package.adapter == "winget"
                            && matches!(package.scope, installer_core::model::Scope::User))
                        .count()
                }))?
            );
            return Ok(());
        }
        return Err(format!("manifest validation failed:\n{}", failures.join("\n")).into());
    }

    if cli.cleanup_session {
        println!("cleanup-session: no session credentials are cached by this core build");
        return Ok(());
    }
    if let Some(run_id) = cli.resume {
        let state = RunState::load(&run_id)?;
        let manifest_path = cli
            .manifest
            .or_else(|| state.manifest_path.as_ref().map(PathBuf::from))
            .unwrap_or_else(|| PathBuf::from("assets").join("2027-manifest.json"));
        let parsed_manifest = load_manifest(&manifest_path)?;
        let package_order = if state.package_order.is_empty() {
            runner::build_package_order(&parsed_manifest)?
        } else {
            state.package_order.clone()
        };
        let scope_override = cli.machine_scope.then_some(Scope::Machine);
        let final_state = runner::execute_run_with_scope(
            &parsed_manifest,
            &package_order,
            state,
            cli.dry_run,
            scope_override,
        )
        .map_err(std::io::Error::other)?;
        println!("{}", serde_json::to_string_pretty(&final_state)?);
        return Ok(());
    }
    if !cli.check && !cli.apply {
        return Err("one of --check or --apply is required".into());
    }

    let manifest_path = cli
        .manifest
        .unwrap_or_else(|| PathBuf::from("assets").join("2027-manifest.json"));
    let parsed_manifest = load_manifest(&manifest_path)?;
    let mut package_order = runner::build_package_order(&parsed_manifest)?;
    package_order.retain(|package_id| {
        let Some(package) = parsed_manifest
            .packages
            .iter()
            .find(|candidate| candidate.id == *package_id)
        else {
            return false;
        };
        let installed_only = matches!(cli.mode, ModeArg::Reinstall | ModeArg::Uninstall);
        if installed_only && !adapters::probe_winget(package).is_installed() {
            return false;
        }
        (package.required || cli.include.contains(package_id)) && !cli.exclude.contains(package_id)
    });
    let package_status = parsed_manifest
        .packages
        .iter()
        .map(|package| (package.id.clone(), adapters::probe_winget(package)))
        .collect();
    let output = CheckOutput {
        preflight: preflight::probe(),
        manifest: parsed_manifest.name.clone(),
        package_order: package_order.clone(),
        package_status,
        dry_run: cli.dry_run || cli.check,
    };
    println!("{}", serde_json::to_string_pretty(&output)?);

    if cli.apply && !cli.dry_run {
        let timestamp = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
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
        let mut state = RunState {
            run_id: format!("{timestamp}-{}", parsed_manifest.season),
            manifest_name: parsed_manifest.name.clone(),
            package_order: package_order.clone(),
            manifest_path: Some(manifest_path.to_string_lossy().into_owned()),
            selected_packages: package_order.clone(),
            log: Vec::new(),
            mode: match cli.mode {
                ModeArg::InstallUpdate => RunMode::InstallUpdate,
                ModeArg::Reinstall => RunMode::Reinstall,
                ModeArg::Uninstall => RunMode::Uninstall,
            },
            interactive: cli.interactive,
            steps,
        };
        state.save()?;
        let scope_override = cli.machine_scope.then_some(Scope::Machine);
        state = runner::execute_run_with_scope(
            &parsed_manifest,
            &package_order,
            state,
            cli.dry_run,
            scope_override,
        )
        .map_err(std::io::Error::other)?;
        println!("{}", serde_json::to_string_pretty(&state)?);
    }
    Ok(())
}
