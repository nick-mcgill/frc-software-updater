use ed25519_dalek::SigningKey;
use rand::RngCore;
use std::fs;
use std::io;
use std::path::PathBuf;

fn private_key_path() -> io::Result<PathBuf> {
    let root = dirs::config_dir()
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no config directory"))?
        .join("frc-software-updater");
    fs::create_dir_all(&root)?;
    Ok(root.join("manifest-signing.key"))
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut seed = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut seed);
    let signing_key = SigningKey::from_bytes(&seed);
    let private_hex = hex::encode(signing_key.to_bytes());
    let public_hex = hex::encode(signing_key.verifying_key().to_bytes());
    let private_path = private_key_path()?;
    fs::write(&private_path, &private_hex)?;

    let public_path = std::env::current_dir()?
        .join("assets")
        .join("manifest-public-key.hex");
    fs::write(&public_path, &public_hex)?;

    println!(
        "private key stored outside the repository: {}",
        private_path.display()
    );
    println!("public key stored in: {}", public_path.display());
    Ok(())
}
