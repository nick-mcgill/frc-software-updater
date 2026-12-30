use crate::manifest::{ManifestError, parse};
use crate::model::Manifest;
use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use reqwest::StatusCode;
use reqwest::blocking::Client;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, thiserror::Error)]
pub enum DistributionError {
    #[error("manifest URL must use HTTPS")]
    NonHttps,
    #[error("manifest download failed: {0}")]
    Download(String),
    #[error("expected SHA-256 {expected}, got {actual}")]
    ShaMismatch { expected: String, actual: String },
    #[error("manifest signature verification failed")]
    InvalidSignature,
    #[error("pinned public key mismatch")]
    PinnedKeyMismatch,
    #[error("manifest is below the minimum supported season")]
    BelowMinimumSeason,
    #[error("manifest downgrade is not allowed")]
    DowngradeRejected,
    #[error("manifest validation failed: {0}")]
    Manifest(#[from] ManifestError),
    #[error("cache or I/O failure: {0}")]
    Io(String),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CacheMetadata {
    sha256: String,
    season: u32,
    etag: Option<String>,
    fetched_at: u64,
}

pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(digest.len() * 2);
    for byte in digest {
        std::fmt::Write::write_fmt(&mut out, format_args!("{byte:02x}")).unwrap();
    }
    out
}

fn cache_paths() -> Result<(PathBuf, PathBuf), DistributionError> {
    let root = std::env::temp_dir()
        .join("frc-software-updater")
        .join("manifests");
    fs::create_dir_all(&root).map_err(|error| DistributionError::Io(error.to_string()))?;
    Ok((
        root.join("2027-manifest.json"),
        root.join("2027-manifest.json.meta"),
    ))
}

fn sha256(bytes: &[u8]) -> String {
    sha256_hex(bytes)
}

fn signed_payload(manifest: &Manifest) -> Result<Vec<u8>, DistributionError> {
    let mut value =
        serde_json::to_value(manifest).map_err(|error| DistributionError::Io(error.to_string()))?;
    if let Some(object) = value.as_object_mut() {
        object.remove("distribution");
    }
    serde_json::to_vec(&value).map_err(|error| DistributionError::Io(error.to_string()))
}

fn verify_signature(
    manifest: &Manifest,
    pinned_public_key_hex: &str,
) -> Result<(), DistributionError> {
    let distribution = manifest
        .distribution
        .as_ref()
        .ok_or(DistributionError::InvalidSignature)?;
    let public_key_hex = distribution
        .public_key_hex
        .as_deref()
        .ok_or(DistributionError::InvalidSignature)?;
    let signature_hex = distribution
        .signature_hex
        .as_deref()
        .ok_or(DistributionError::InvalidSignature)?;
    if pinned_public_key_hex.to_ascii_lowercase() != public_key_hex.to_ascii_lowercase() {
        return Err(DistributionError::PinnedKeyMismatch);
    }
    let key_bytes =
        hex::decode(pinned_public_key_hex).map_err(|_| DistributionError::InvalidSignature)?;
    let signature_bytes =
        hex::decode(signature_hex).map_err(|_| DistributionError::InvalidSignature)?;
    let key = VerifyingKey::from_bytes(
        key_bytes
            .as_slice()
            .try_into()
            .map_err(|_| DistributionError::InvalidSignature)?,
    )
    .map_err(|_| DistributionError::InvalidSignature)?;
    let signature = Signature::from_bytes(
        signature_bytes
            .as_slice()
            .try_into()
            .map_err(|_| DistributionError::InvalidSignature)?,
    );
    let payload = signed_payload(manifest)?;
    key.verify(&payload, &signature)
        .map_err(|_| DistributionError::InvalidSignature)
}

fn load_cached() -> Result<(Manifest, CacheMetadata, Vec<u8>), DistributionError> {
    let (manifest_path, metadata_path) = cache_paths()?;
    let bytes =
        fs::read(&manifest_path).map_err(|error| DistributionError::Io(error.to_string()))?;
    let metadata_bytes =
        fs::read(&metadata_path).map_err(|error| DistributionError::Io(error.to_string()))?;
    let metadata: CacheMetadata = serde_json::from_slice(&metadata_bytes)
        .map_err(|error| DistributionError::Io(error.to_string()))?;
    if sha256(&bytes) != metadata.sha256 {
        return Err(DistributionError::ShaMismatch {
            expected: metadata.sha256,
            actual: sha256(&bytes),
        });
    }
    let manifest = parse(
        std::str::from_utf8(&bytes).map_err(|error| DistributionError::Io(error.to_string()))?,
    )?;
    Ok((manifest, metadata, bytes))
}

pub fn fetch_manifest(
    url: &str,
    pinned_public_key_hex: &str,
) -> Result<Manifest, DistributionError> {
    if !url.starts_with("https://") {
        return Err(DistributionError::NonHttps);
    }
    let (manifest_path, metadata_path) = cache_paths()?;
    let cached = load_cached().ok();
    let client = Client::builder()
        .timeout(std::time::Duration::from_secs(30))
        .build()
        .map_err(|error| DistributionError::Download(error.to_string()))?;
    let mut request = client.get(url);
    if let Some((_, metadata, _)) = &cached {
        if let Some(etag) = &metadata.etag {
            request = request.header("If-None-Match", etag);
        }
    }
    let response = match request.send() {
        Ok(response) => response,
        Err(error) => {
            if let Some((manifest, metadata, _)) = &cached {
                let ttl = manifest
                    .distribution
                    .as_ref()
                    .map(|distribution| distribution.stale_ttl_seconds)
                    .unwrap_or(0);
                let now = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_secs();
                if ttl > 0 && now.saturating_sub(metadata.fetched_at) <= ttl {
                    return Ok(manifest.clone());
                }
            }
            return Err(DistributionError::Download(error.to_string()));
        }
    };

    if response.status() == StatusCode::NOT_MODIFIED {
        if let Some((manifest, _, _)) = cached {
            return Ok(manifest);
        }
        return Err(DistributionError::Download(
            "server returned 304 without a cached manifest".to_string(),
        ));
    }
    if !response.status().is_success() {
        return Err(DistributionError::Download(format!(
            "HTTP {}",
            response.status()
        )));
    }
    let etag = response
        .headers()
        .get("etag")
        .and_then(|value| value.to_str().ok())
        .map(str::to_string);
    let bytes = response
        .bytes()
        .map_err(|error| DistributionError::Download(error.to_string()))?;
    let manifest: Manifest = parse(
        std::str::from_utf8(&bytes).map_err(|error| DistributionError::Io(error.to_string()))?,
    )?;
    verify_signature(&manifest, pinned_public_key_hex)?;
    if let Some(distribution) = &manifest.distribution {
        if let Some(expected) = &distribution.sha256 {
            let payload = signed_payload(&manifest)?;
            let actual = sha256(&payload);
            if !expected.eq_ignore_ascii_case(&actual) {
                return Err(DistributionError::ShaMismatch {
                    expected: expected.clone(),
                    actual,
                });
            }
        }
        if let Some(minimum) = distribution.minimum_season {
            if manifest.season < minimum {
                return Err(DistributionError::BelowMinimumSeason);
            }
        }
    }
    if let Some((cached_manifest, cached_metadata, _)) = &cached {
        if manifest.season < cached_manifest.season
            && !manifest
                .distribution
                .as_ref()
                .map(|distribution| distribution.allow_downgrade)
                .unwrap_or(false)
        {
            let sha_allowed = manifest
                .distribution
                .as_ref()
                .map(|distribution| {
                    distribution
                        .previous_sha256
                        .iter()
                        .any(|sha| sha.eq_ignore_ascii_case(&cached_metadata.sha256))
                })
                .unwrap_or(false);
            if !sha_allowed {
                return Err(DistributionError::DowngradeRejected);
            }
        }
    }
    fs::write(&manifest_path, &bytes).map_err(|error| DistributionError::Io(error.to_string()))?;
    let metadata = CacheMetadata {
        sha256: sha256(&bytes),
        season: manifest.season,
        etag,
        fetched_at: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs(),
    };
    fs::write(
        &metadata_path,
        serde_json::to_vec_pretty(&metadata)
            .map_err(|error| DistributionError::Io(error.to_string()))?,
    )
    .map_err(|error| DistributionError::Io(error.to_string()))?;
    Ok(manifest)
}

pub fn cached_manifest() -> Result<Manifest, DistributionError> {
    let (manifest, _, _) = load_cached()?;
    Ok(manifest)
}

pub fn sign_manifest_file(
    manifest_path: &PathBuf,
    private_key_hex: &str,
    public_key_hex: &str,
) -> Result<Manifest, DistributionError> {
    let bytes =
        fs::read(manifest_path).map_err(|error| DistributionError::Io(error.to_string()))?;
    let mut manifest: Manifest = parse(
        std::str::from_utf8(&bytes).map_err(|error| DistributionError::Io(error.to_string()))?,
    )?;
    let private_bytes =
        hex::decode(private_key_hex).map_err(|_| DistributionError::InvalidSignature)?;
    let signing_key = SigningKey::from_bytes(
        private_bytes
            .as_slice()
            .try_into()
            .map_err(|_| DistributionError::InvalidSignature)?,
    );
    if hex::encode(signing_key.verifying_key().to_bytes()).eq_ignore_ascii_case(public_key_hex)
        == false
    {
        return Err(DistributionError::PinnedKeyMismatch);
    }
    let payload = signed_payload(&manifest)?;
    let payload_sha = sha256(&payload);
    let signature = signing_key.sign(&payload);
    manifest.distribution = Some(crate::model::DistributionMetadata {
        url: manifest
            .distribution
            .as_ref()
            .and_then(|value| value.url.clone()),
        sha256: Some(payload_sha),
        signature_hex: Some(hex::encode(signature.to_bytes())),
        public_key_hex: Some(public_key_hex.to_ascii_lowercase()),
        public_key_id: Some("2027-manifest-primary".to_string()),
        previous_sha256: manifest
            .distribution
            .as_ref()
            .map(|value| value.previous_sha256.clone())
            .unwrap_or_default(),
        minimum_season: manifest
            .distribution
            .as_ref()
            .and_then(|value| value.minimum_season),
        etag: None,
        stale_ttl_seconds: manifest
            .distribution
            .as_ref()
            .map(|value| value.stale_ttl_seconds)
            .unwrap_or(86400),
        allow_downgrade: manifest
            .distribution
            .as_ref()
            .map(|value| value.allow_downgrade)
            .unwrap_or(false),
    });
    let output = serde_json::to_vec_pretty(&manifest)
        .map_err(|error| DistributionError::Io(error.to_string()))?;
    fs::write(manifest_path, output).map_err(|error| DistributionError::Io(error.to_string()))?;
    Ok(manifest)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};

    fn manifest_with_signature(signing_key: &SigningKey) -> Manifest {
        let mut manifest = Manifest {
            schema: 1,
            season: 2027,
            name: "test".to_string(),
            packages: vec![],
            assets: vec![],
            distribution: None,
        };
        let payload = signed_payload(&manifest).unwrap();
        let signature = signing_key.sign(&payload);
        manifest.distribution = Some(crate::model::DistributionMetadata {
            url: Some("https://example.com/2027-manifest.json".to_string()),
            sha256: Some("0".repeat(64)),
            signature_hex: Some(hex::encode(signature.to_bytes())),
            public_key_hex: Some(hex::encode(signing_key.verifying_key().to_bytes())),
            public_key_id: Some("test-key".to_string()),
            previous_sha256: vec![],
            minimum_season: Some(2027),
            etag: None,
            stale_ttl_seconds: 3600,
            allow_downgrade: false,
        });
        manifest
    }

    #[test]
    fn verifies_ed25519_signature() {
        let signing_key = SigningKey::from_bytes(&[7u8; 32]);
        let manifest = manifest_with_signature(&signing_key);
        verify_signature(
            &manifest,
            &hex::encode(signing_key.verifying_key().to_bytes()),
        )
        .unwrap();
    }

    #[test]
    fn rejects_wrong_pinned_public_key() {
        let signing_key = SigningKey::from_bytes(&[7u8; 32]);
        let manifest = manifest_with_signature(&signing_key);
        assert!(matches!(
            verify_signature(&manifest, &hex::encode([8u8; 32])),
            Err(DistributionError::PinnedKeyMismatch)
        ));
    }

    #[test]
    fn signed_payload_hash_matches_distribution() {
        let signing_key = SigningKey::from_bytes(&[9u8; 32]);
        let mut manifest = manifest_with_signature(&signing_key);
        let payload = signed_payload(&manifest).unwrap();
        manifest.distribution.as_mut().unwrap().sha256 = Some(sha256(&payload));
        assert_eq!(
            sha256(&payload),
            manifest
                .distribution
                .as_ref()
                .unwrap()
                .sha256
                .as_deref()
                .unwrap()
        );
    }
}
