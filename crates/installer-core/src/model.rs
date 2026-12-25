use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub enum Scope {
    #[default]
    User,
    Machine,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Probe {
    pub kind: String,
    #[serde(default)]
    pub arguments: BTreeMap<String, serde_json::Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Package {
    pub id: String,
    pub title: String,
    pub adapter: String,
    #[serde(default)]
    pub required: bool,
    #[serde(default)]
    pub scope: Scope,
    #[serde(default)]
    pub dependencies: Vec<String>,
    #[serde(default)]
    pub probe: Option<Probe>,
    #[serde(default)]
    pub parameters: BTreeMap<String, serde_json::Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Asset {
    pub id: String,
    pub title: String,
    pub url: String,
    pub sha256: String,
    #[serde(default)]
    pub etag: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Manifest {
    pub schema: u32,
    pub season: u32,
    pub name: String,
    #[serde(default)]
    pub packages: Vec<Package>,
    #[serde(default)]
    pub assets: Vec<Asset>,
    #[serde(default)]
    pub distribution: Option<DistributionMetadata>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DistributionMetadata {
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub sha256: Option<String>,
    #[serde(default)]
    pub signature_hex: Option<String>,
    #[serde(default)]
    pub public_key_hex: Option<String>,
    #[serde(default)]
    pub public_key_id: Option<String>,
    #[serde(default)]
    pub previous_sha256: Vec<String>,
    #[serde(default)]
    pub minimum_season: Option<u32>,
    #[serde(default)]
    pub etag: Option<String>,
    #[serde(default)]
    pub stale_ttl_seconds: u64,
    #[serde(default)]
    pub allow_downgrade: bool,
}
