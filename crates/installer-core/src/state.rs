use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum StepStatus {
    Pending,
    InProgress,
    Completed,
    Failed,
    NeedsReboot,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub enum RunMode {
    #[default]
    InstallUpdate,
    Reinstall,
    Uninstall,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunStep {
    pub package_id: String,
    pub status: StepStatus,
    #[serde(default)]
    pub message: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunState {
    pub run_id: String,
    pub manifest_name: String,
    #[serde(default)]
    pub package_order: Vec<String>,
    #[serde(default)]
    pub manifest_path: Option<String>,
    #[serde(default)]
    pub selected_packages: Vec<String>,
    #[serde(default)]
    pub log: Vec<String>,
    #[serde(default)]
    pub mode: RunMode,
    #[serde(default)]
    pub manual: bool,
    pub steps: BTreeMap<String, RunStep>,
}

impl RunState {
    pub fn path(run_id: &str) -> Result<PathBuf, std::io::Error> {
        let root = std::env::temp_dir()
            .join("frc-software-updater")
            .join("runs");
        fs::create_dir_all(&root)?;
        Ok(root.join(format!("{run_id}.json")))
    }

    pub fn save(&self) -> Result<PathBuf, std::io::Error> {
        let path = Self::path(&self.run_id)?;
        let encoded = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        fs::write(&path, encoded)?;
        Ok(path)
    }

    pub fn load(run_id: &str) -> Result<Self, std::io::Error> {
        let path = Self::path(run_id)?;
        let input = fs::read_to_string(path)?;
        Ok(serde_json::from_str(&input).map_err(std::io::Error::other)?)
    }

    pub fn save_in(&self, path: &Path) -> Result<(), std::io::Error> {
        let encoded = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        fs::write(path, encoded)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn run_state_round_trips() {
        let run_id = format!("test-{}", std::process::id());
        let mut steps = BTreeMap::new();
        steps.insert(
            "git".to_string(),
            RunStep {
                package_id: "git".to_string(),
                status: StepStatus::InProgress,
                message: None,
            },
        );
        let state = RunState {
            run_id: run_id.clone(),
            manifest_name: "2027 test".to_string(),
            package_order: vec!["git".to_string()],
            manifest_path: Some("assets/2027-manifest.json".to_string()),
            selected_packages: vec!["git".to_string()],
            log: Vec::new(),
            mode: RunMode::InstallUpdate,
            manual: false,
            steps,
        };

        let path = std::env::temp_dir().join(format!("{run_id}.json"));
        state.save_in(&path).unwrap();
        let loaded = {
            let input = fs::read_to_string(path).unwrap();
            serde_json::from_str::<RunState>(&input).unwrap()
        };
        assert_eq!(loaded.steps["git"].status, StepStatus::InProgress);
        assert_eq!(loaded.package_order, vec!["git".to_string()]);
    }
}
