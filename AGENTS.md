# AGENTS.md

## Repository purpose

This is a Windows 11 x64 Rust workspace for an FRC software installer.
Preserve a shared Rust core and keep GUI/CLI behavior consistent.

## Workspace commands

Run from the repository root:

```powershell
cargo fmt --all
cargo test --workspace
cargo build --workspace
cargo run -p installer-cli -- --check --manifest assets/2027-manifest.json
cargo run -p installer-app
```

## Change boundaries

- Use `crates/installer-core` for shared models, probes, adapters, elevation,
  manifest validation, run state, and execution rules.
- Keep `installer-cli` and `installer-app` as thin consumers of core behavior.
- Do not add hardcoded season/version/drive assumptions to vendor adapters.
- Do not change package scope without preserving existing installed scope.
- Keep `--dry-run` non-mutating.
- Keep secrets, credentials, and signing material out of source, logs, manifests,
  tests, and generated diagnostics.

## WinGet rules

- Always validate the target machine, package ID, existing scope, and target
  version before applying a WinGet operation.
- User-scope manifests require a WinGet CI scope validation.
- Preserve existing user or machine scope.
- Use user scope only for fresh installs unless machine scope is explicitly requested.
- Interactive mode may omit silent and acceptance flags and must expose the installer UI.
- Do not treat an "upgrade" failure with an empty stderr as a fault-free success.

## UI rules

- Use non-destructive actions as the default.
- Mode and Interactive must not change execute-button color.
- Dry-run execution is blue; real execution is green.
- Status text must not depend on color alone.
- Matrix text is single-line and scrollable.
- Log Copy/Export controls belong in the top-right of the log header.
- Keep the default window fixed at 1024 x 576.

## Testing

Add focused tests for:

- Manifest parsing and dependency cycles
- Scope preservation
- Target/current version behavior
- Reinstall/uninstall installed-package filtering
- Interactive versus silent WinGet arguments
- Elevation request/result serialization
- Download SHA-256 validation
- WCAG contrast ratios

Do not perform real package installation or uninstallation in unit tests.

## Security and packaging

- Downloads must use HTTPS and expected SHA-256 verification.
- Elevation should run only for machine-scoped operations.
- Vendor installers must use typed parameters and never inline unreviewed shell.
- Signing certificates and credentials must come from CI secrets or secure local stores.
- Pin third-party GitHub Actions to immutable commit SHAs.
- Review Dependabot GitHub Actions updates before accepting new action SHAs.
- Never place private signing keys or PFX files in source control or generated artifacts.
- Use `FRC_MANIFEST_SIGNING_KEY_HEX` as the protected manifest signing secret.
- Do not generate, commit, or log PFX/private-key material.
- The standalone 0.1 release requires no PFX or Authenticode certificate.
- MSIX, App Installer, and application Authenticode are deferred optional packaging.
- Keep application signing separate from Ed25519 manifest signing.
- Review `SECURITY.md`, `AI_POLICY.md`, and `AI_DISCLOSURE.md` before AI-assisted changes.
