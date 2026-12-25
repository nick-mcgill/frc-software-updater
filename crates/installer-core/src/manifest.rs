use crate::model::{Manifest, Package};
use std::collections::{HashMap, HashSet};

#[derive(Debug, thiserror::Error)]
pub enum ManifestError {
    #[error("invalid JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("unsupported manifest schema: {0}")]
    UnsupportedSchema(u32),
    #[error("manifest season must be at least 2027")]
    InvalidSeason,
    #[error("duplicate package id: {0}")]
    DuplicatePackage(String),
    #[error("package {0} depends on unknown package {1}")]
    UnknownDependency(String, String),
    #[error("package dependency cycle detected")]
    DependencyCycle,
    #[error("invalid SHA-256 for asset {0}")]
    InvalidSha256(String),
    #[error("invalid adapter parameters: {0}")]
    InvalidAssetParameters(String),
    #[error("invalid distribution metadata: {0}")]
    InvalidDistribution(String),
}

pub fn parse(input: &str) -> Result<Manifest, ManifestError> {
    let manifest: Manifest = serde_json::from_str(input)?;
    validate(&manifest)?;
    Ok(manifest)
}

pub fn validate(manifest: &Manifest) -> Result<(), ManifestError> {
    if manifest.schema != 1 {
        return Err(ManifestError::UnsupportedSchema(manifest.schema));
    }
    if manifest.season < 2027 {
        return Err(ManifestError::InvalidSeason);
    }

    let mut ids = HashSet::new();
    for package in &manifest.packages {
        if !ids.insert(package.id.as_str()) {
            return Err(ManifestError::DuplicatePackage(package.id.clone()));
        }
    }
    for package in &manifest.packages {
        for dependency in &package.dependencies {
            if !ids.contains(dependency.as_str()) {
                return Err(ManifestError::UnknownDependency(
                    package.id.clone(),
                    dependency.clone(),
                ));
            }
        }
    }
    for asset in &manifest.assets {
        if asset.sha256.len() != 64 || !asset.sha256.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(ManifestError::InvalidSha256(asset.id.clone()));
        }
    }
    for package in &manifest.packages {
        match package.adapter.as_str() {
            "winget" => {
                if !package.parameters.contains_key("package_id") {
                    return Err(ManifestError::InvalidAssetParameters(format!(
                        "WinGet package {}",
                        package.id
                    )));
                }
            }
            "direct" | "rev" => {
                for name in ["url", "sha256"] {
                    if !package.parameters.contains_key(name) {
                        return Err(ManifestError::InvalidAssetParameters(format!(
                            "{} {}",
                            package.id, name
                        )));
                    }
                }
            }
            "ni" => {
                if !package.parameters.contains_key("uninstall_display_name") {
                    return Err(ManifestError::InvalidAssetParameters(format!(
                        "{} uninstall_display_name",
                        package.id
                    )));
                }
            }
            "wpilib" => {
                for name in ["url", "sha256"] {
                    if !package.parameters.contains_key(name) {
                        return Err(ManifestError::InvalidAssetParameters(format!(
                            "{} {}",
                            package.id, name
                        )));
                    }
                }
            }
            other => {
                return Err(ManifestError::InvalidAssetParameters(format!(
                    "{} uses unknown adapter {}",
                    package.id, other
                )));
            }
        }
    }
    if let Some(distribution) = &manifest.distribution {
        if let Some(url) = &distribution.url {
            if !url.starts_with("https://") {
                return Err(ManifestError::InvalidDistribution(
                    "manifest URL must use HTTPS".to_string(),
                ));
            }
        }
        for sha in distribution
            .sha256
            .iter()
            .chain(distribution.previous_sha256.iter())
        {
            if sha.len() != 64 || !sha.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                return Err(ManifestError::InvalidDistribution(
                    "SHA-256 must contain 64 hexadecimal characters".to_string(),
                ));
            }
        }
    }
    topological_order(&manifest.packages)?;
    Ok(())
}

pub fn topological_order(packages: &[Package]) -> Result<Vec<String>, ManifestError> {
    let dependencies: HashMap<&str, &Vec<String>> = packages
        .iter()
        .map(|p| (p.id.as_str(), &p.dependencies))
        .collect();
    let mut visiting = HashSet::new();
    let mut visited = HashSet::new();
    let mut order = Vec::new();

    fn visit<'a>(
        id: &'a str,
        dependencies: &HashMap<&'a str, &'a Vec<String>>,
        visiting: &mut HashSet<&'a str>,
        visited: &mut HashSet<&'a str>,
        order: &mut Vec<String>,
    ) -> Result<(), ManifestError> {
        if visited.contains(id) {
            return Ok(());
        }
        if !visiting.insert(id) {
            return Err(ManifestError::DependencyCycle);
        }
        if let Some(package_dependencies) = dependencies.get(id) {
            for dependency in *package_dependencies {
                visit(dependency, dependencies, visiting, visited, order)?;
            }
        }
        visiting.remove(id);
        visited.insert(id);
        order.push(id.to_owned());
        Ok(())
    }

    for package in packages {
        visit(
            &package.id,
            &dependencies,
            &mut visiting,
            &mut visited,
            &mut order,
        )?;
    }
    Ok(order)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Asset, Package};

    fn package(id: &str, dependencies: Vec<&str>) -> Package {
        Package {
            id: id.to_string(),
            title: id.to_string(),
            adapter: "winget".to_string(),
            required: false,
            scope: Default::default(),
            dependencies: dependencies.into_iter().map(str::to_string).collect(),
            probe: None,
            parameters: Default::default(),
        }
    }

    #[test]
    fn orders_dependencies_before_dependents() {
        let packages = vec![package("wpilib", vec!["git"]), package("git", vec![])];
        assert_eq!(
            topological_order(&packages).unwrap(),
            vec!["git".to_string(), "wpilib".to_string()]
        );
    }

    #[test]
    fn rejects_unknown_dependencies() {
        let manifest = Manifest {
            schema: 1,
            season: 2027,
            name: "2027 test".to_string(),
            packages: vec![package("wpilib", vec!["missing"])],
            assets: vec![],
            distribution: None,
        };
        assert!(matches!(
            validate(&manifest),
            Err(ManifestError::UnknownDependency(_, _))
        ));
    }

    #[test]
    fn rejects_cycles() {
        let packages = vec![package("a", vec!["b"]), package("b", vec!["a"])];
        assert!(matches!(
            topological_order(&packages),
            Err(ManifestError::DependencyCycle)
        ));
    }

    #[test]
    fn rejects_bad_asset_hash() {
        let manifest = Manifest {
            schema: 1,
            season: 2027,
            name: "2027 test".to_string(),
            packages: vec![],
            assets: vec![Asset {
                id: "manual".to_string(),
                title: "Manual".to_string(),
                url: "https://example.com/manual.pdf".to_string(),
                sha256: "not-a-sha256".to_string(),
                etag: None,
            }],
            distribution: None,
        };
        assert!(matches!(
            validate(&manifest),
            Err(ManifestError::InvalidSha256(_))
        ));
    }

    #[test]
    fn parses_required_and_optional_packages() {
        let manifest = r#"{
            "schema": 1,
            "season": 2027,
            "name": "selection test",
            "packages": [
                {"id":"git","title":"Git","adapter":"winget","required":true,"parameters":{"package_id":"Git.Git"}},
                {"id":"imager","title":"Imager","adapter":"winget","required":false,"parameters":{"package_id":"RaspberryPiFoundation.RaspberryPiImager"}}
            ]
        }"#;
        let parsed = parse(manifest).unwrap();
        assert!(parsed.packages[0].required);
        assert!(!parsed.packages[1].required);
    }
}
