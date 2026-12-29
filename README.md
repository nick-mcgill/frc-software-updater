# FRC Software Updater

FRC Software Updater is a Windows 11 x64 Rust application for preparing and
maintaining FRC workstations. It provides a native GUI and a headless CLI over
a shared manifest and execution core.

The repository is an implementation workspace for the 2027 installer architecture.
It currently includes manifest validation, WinGet scope-aware probes, package
planning, resumable run state, elevation handoff, typed vendor-adapter scaffolding,
and a native `egui` application.

## Workspace

- `crates/installer-core` - manifest schema, DAG planning, WinGet/vendor adapters,
  elevation, run state, and probe logic.
- `crates/installer-cli` - automation entry point for check, apply, resume,
  cleanup, and manifest validation commands.
- `crates/installer-app` - native 1024 x 576 desktop GUI.
- `assets/2027-manifest.json` - baseline package and asset manifest.
- `assets/icon.svg` / `assets/icon.png` / `assets/icon.ico` - application icon.
- `.github/workflows/validate-2027-manifest.yml` - Windows manifest validation.
- `.github/workflows/build-and-test.yml` - formatting, test, build, and manifest CI.
- `.github/workflows/application-release.yml` - portable ZIP and standalone release publication.
- `.github/workflows/manifest-release.yml` - signed manifest release publication.

## Requirements

- Windows 11 x64
- Rust toolchain via `rustup`
- WinGet/App Installer
- Internet access for package and WinGet validation
- Administrator access only for machine-scoped operations

## Build and test

```powershell
cargo fmt --all
cargo test --workspace
cargo build --workspace
```

Run the CLI:

```powershell
cargo run -p installer-cli -- --check --manifest assets/2027-manifest.json
cargo run -p installer-cli -- --apply --manifest assets/2027-manifest.json
cargo run -p installer-cli -- --cleanup-session
cargo run -p installer-cli -- --resume <run-id>
cargo run -p installer-cli -- --validate-manifest --manifest assets/2027-manifest.json
```

Fetch and verify a signed/hashed manifest over HTTPS:

```powershell
cargo run -p installer-cli -- --fetch-manifest https://example.com/2027-manifest.json --manifest-public-key <64-byte-ed25519-public-key-hex>
```

Generate and configure manifest signing:

```powershell
cargo run -p installer-core --example generate_signing_key
```

The private key is written outside the repository to
`%APPDATA%\frc-software-updater\manifest-signing.key`. Add it to GitHub Actions
as the protected secret `FRC_MANIFEST_SIGNING_KEY_HEX`. The public key is
stored in `assets/manifest-public-key.hex` and pinned in the manifest.

Downloaded manifests are cached in `%TEMP%\frc-software-updater\manifests`.
The cache stores the ETag and SHA-256 metadata. A verified cache can be used
as a stale/offline fallback only within the manifest's `stale_ttl_seconds`
distribution policy.

Launch the GUI:

```powershell
cargo run -p installer-app
```

## Manifest package selection

Package entries use `required: true` for the default baseline and
`required: false` for optional packages. Optional packages are disabled by
default in the GUI.

The baseline currently includes:

Required:

- Git - `Git.Git`
- GitHub CLI - `GitHub.cli`

Optional:

- Raspberry Pi Imager - `RaspberryPiFoundation.RaspberryPiImager`
- Phoenix Tuner X - `9NVV4PWDW27Z`
- PathPlanner - `9NQBKB5DW909`

CLI selection options:

```powershell
cargo run -p installer-cli -- --check --manifest assets/2027-manifest.json --include raspberry-pi-imager
cargo run -p installer-cli -- --apply --manifest assets/2027-manifest.json --include raspberry-pi-imager
cargo run -p installer-cli -- --apply --manifest assets/2027-manifest.json --exclude github-cli
```

## Operation modes

The GUI and CLI support:

- `Install/Update` - install missing packages and update installed packages.
- `Reinstall` - uninstall and reinstall only packages that are already installed.
- `Uninstall` - remove only packages that are already installed.

`Dry run` is enabled by default. It emits a package plan without changing the
system. The execute button is blue for dry-run and green for real execution.

The `Interactive` checkbox omits WinGet agreement acceptance flags and exposes
interactive installer UI instead of running silently. It currently applies to
WinGet packages only; existing user/machine scope is still preserved.

## Scope behavior

- Fresh WinGet installs use the manifest scope.
- A user can opt into system/machine scope for fresh installs.
- Existing installations retain their discovered scope.
- The core validates WinGet and target scope/version before applying changes.
- Machine-scoped operations use elevation handoff and UAC approval.

Package matrix statuses:

- `Checking` - the asynchronous target probe is running.
- `Available` - WinGet reports the package as available but not installed.
- `Installed` - the package is installed, and target details need checking.
- `Current` - the installed version and scope match the target; no change is needed.
- `Unknown` - WinGet or target scope/version could not be determined.

## Logs

Run logs show start, validation, skip, fault, finish, and end markers.
The GUI supports full-width copy/export scrolling. Copy places the complete log
on the system clipboard. Export writes a timestamped text file under
`%TEMP%\frc-software-updater`.

## Manifest release validation

The Windows GitHub Actions workflow updates WinGet sources and validates every
user-scoped WinGet package with `winget show --scope user`.

The workflow runs for manifest and installer-validator changes:

```text
.github/workflows/validate-2027-manifest.yml
```

## Release artifacts

The Windows GitHub Actions release workflows produce:

- a portable ZIP containing the standalone GUI and CLI executables;
- SHA-256 sidecar files for package artifacts; and
- a signed `2027-manifest.json`, SHA-256 sidecar, and pinned public key.

The 0.1 standalone release does not require an application code-signing PFX.
Manifest authenticity is provided by Ed25519 signing and the pinned public key.
MSIX, `.appinstaller`, and Authenticode signing are deferred optional packaging.
Manifest signing requires `FRC_MANIFEST_SIGNING_KEY_HEX`.

For optional MSIX or Authenticode packaging, obtain a valid exportable
code-signing PFX and configure the matching GitHub Actions secrets:

- `FRC_SIGNING_CERTIFICATE_PFX_BASE64`
- `FRC_SIGNING_CERTIFICATE_PASSWORD`

These secrets are not needed for a standalone portable 0.1 release.

All third-party GitHub Actions are pinned to immutable commit SHAs. Dependabot
checks GitHub Actions weekly and proposes updated SHAs.

## Accessibility

The GUI is fixed at 1024 x 576 to maintain a predictable layout. It uses
high-contrast execute-button colors, text status labels, tooltips, native
checkboxes and combos, and auto-visible matrix/log scrollbars.

Automated WCAG 2.2 AA color-contrast tests cover execute-button text and matrix
status text. Screen-reader, keyboard-only, and contrast-mode testing should be
performed before release.

## Security and AI contribution files

- [SECURITY.md](SECURITY.md) - vulnerability reporting, security model, and Alpha support status.
- [AI_POLICY.md](AI_POLICY.md) - permitted use, prohibited use, and review rules.
- [AI_DISCLOSURE.md](AI_DISCLOSURE.md) - disclosure format for AI-assisted changes.
- [AGENTS.md](AGENTS.md) - repository-specific guidance for coding agents.
- [GEMINI.md](GEMINI.md) - Gemini CLI wrapper importing `AGENTS.md`.

## Repository status

This project is currently in **Alpha** and has **no supported live versions** (see
[SECURITY.md](SECURITY.md)).

Vendor-specific adapters, remaining upgrade/rollback testing, session cleanup,
reboot-resume behavior, lab-pilot validation, and certificate rotation remain
separate work items tracked in [TODO.md](TODO.md). Deferred locale and
localization work is tracked in [FUTURE.md](FUTURE.md).
