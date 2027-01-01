# Future Work and Enhancements

Security review findings and remediation status are tracked in
[SECURITY_FINDINGS.md](SECURITY_FINDINGS.md).

For the 2027 baseline, the current WPILib setup documentation targets
Systemcore and its 2027 beta release notes state that NI Driver Station
support was removed. The NI FRC Game Tools tasks below are therefore
superseded unless a separate legacy-compatibility requirement is approved.
Source: [WPILib Installation Guide](https://docs.wpilib.org/en/latest/docs/zero-to-motion/wpilib-setup.html).

## Completed in the current repository

- [x] Rust Cargo workspace with core, CLI, and GUI crates
- [x] 2027 manifest model and JSON parsing
- [x] Manifest schema, package dependency, cycle, duplicate, and asset validation
- [x] Package DAG planning
- [x] Windows 11 x64 and WinGet preflight reporting
- [x] Structured run state with run ID, package order, selected packages, step state, and log
- [x] CLI check, apply, resume, cleanup-session, manifest validation, include/exclude, and scope options
- [x] Native egui GUI with manifest browser
- [x] Required and optional package selection
- [x] Install/Update, Reinstall, and Uninstall modes
- [x] Interactive WinGet operation option
- [x] Dry-run preview mode
- [x] User/machine scope preservation
- [x] Target version and scope validation
- [x] WinGet scope validation GitHub Action
- [x] Elevated machine-package handoff and structured elevation result
- [x] Direct installer/download, REV, NI, and WPILib adapter scaffolding
- [x] SHA-256 and HTTPS validation scaffolding
- [x] Per-package [START], [VALIDATED], [SKIP], [FINISH], [FAULT], and [END] logs
- [x] Copy/export log controls
- [x] Fixed 1024x576 no-resize GUI layout
- [x] Accessible execute-button contrast tests
- [x] Custom application icon source and PNG/ICO assets
- [x] README, AGENTS.md, AI_POLICY.md, and AI_DISCLOSURE.md
- [x] TODO.md and FUTURE.md repository planning documents

## Remaining original-plan work

### Manifest and runtime distribution

- [x] Implement signed/hashed season manifest fetching
- [ ] Add certificate verification and public-key rotation policy
- [x] Pin a trusted manifest public key through CLI/config verification
- [x] Reject malformed or unsigned manifests
- [ ] Add revocation checks and certificate-chain verification
- [x] Add ETag and SHA-256 manifest caching
- [x] Add stale-cache/offline fallback policy
- [x] Add manifest rollback and minimum-supported-version rules
- [x] Publish/verify `2027-manifest.json` and SHA-256 artifacts in GitHub Actions

### Vendor adapters

- [x] Decide NI FRC Game Tools scope for the 2027 baseline: exclude NI
  packages from the default Systemcore baseline because the WPILib 2027
  release notes state that NI Driver Station support was removed
- [ ] (Legacy compatibility only) Complete NI FRC Game Tools prior-season
  uninstall detection
- [ ] (Legacy compatibility only) Complete NI reboot-state tracking and
  post-reboot continuation
- [ ] (Legacy compatibility only) Complete NI silent installer automation
- [ ] Complete WPILib ISO download, dynamic mount, installer discovery, and dismount
- [ ] Complete REV Hardware Client 2 supported WinGet/direct package flow
- [ ] Add typed direct-installer registry/file probes
- [x] Add vendor retry, timeout, process result, and reboot outcome contracts
- [ ] Add vendor-specific clean-VM fixtures
- [ ] Add game manual PDF download/cache adapter
- [ ] Add other offline asset download and ETag verification

### WinGet and system operations

- [ ] Expand baseline packages into the complete vendor/software matrix
- [ ] Validate Store package availability and scope in the Windows runner
- [x] Add OS build, disk space, pending reboot, and network preflight checks
- [ ] Add bounded retry and cancellation behavior
- [ ] Add machine-scope elevation coverage for all adapters
- [ ] Add elevation timeout/cancellation cleanup tests
- [ ] Add Windows package-manager source validation to release CI

### Shared-laptop Git and authentication

- [x] Add session fallback Git identity handling
- [x] Support `GIT_USER_NAME` and `GIT_USER_EMAIL`
- [x] Support `GITHUB_USER_NAME` and `GITHUB_USER_EMAIL`
- [x] Add GitHub CLI session/auth status checks
- [ ] Register logoff/shutdown cleanup task
- [ ] Clear supported Git credentials and temporary SSH state on logoff/shutdown
- [ ] Add opt-in cleanup verification in the GUI
- [x] Redact tokens and credentials from logs

### Opt-in cleanup

- [ ] Convert cleanup.md behavior into a debloat adapter
- [ ] Add application allowlist and denylist
- [ ] Keep Remove Unused Windows Apps unchecked by default
- [ ] Add allowlist audit output
- [ ] Add remove/uninstall dry-run output
- [ ] Refuse unknown or protected system applications
- [ ] Add shared-profile cleanup audit log

### Reboot and resume

- [x] Detect pending reboot flags before and after operations
- [ ] Persist reboot/resume state for each package
- [ ] Stop the DAG before a required reboot
- [ ] Resume only incomplete packages after reboot
- [ ] Re-probe package state after reboot
- [ ] Test reboot-state persistence across elevation handoff

### Packaging and release

- [x] Produce standalone portable ZIP releases
- [x] Publish portable GUI/CLI GitHub Release artifacts
- [x] Generate portable artifact SHA-256 sidecars
- [ ] Create complete optional MSIX package metadata and assets
- [ ] Add optional x64 application identity and command-line/protocol registration
- [ ] Add optional team/school code-signing in CI
- [ ] Publish optional signed MSIX package
- [ ] Generate and publish optional `.appinstaller` feed
- [ ] Add optional GitHub Releases app-update metadata
- [ ] Test app upgrades from previous test builds
- [ ] Test downgrade rejection
- [ ] Test missing certificate trust
- [ ] Test offline app update fallback
- [ ] Test startup/background App Installer update checks
- [ ] For optional MSIX/Authenticode packaging: obtain and configure application code-signing PFX secrets
- [ ] Document optional certificate rotation and Local Machine trust/MDM setup
- [x] Pin third-party GitHub Actions to immutable commit SHAs
- [x] Enable weekly Dependabot updates for GitHub Actions

### GUI and CLI enhancements

- [x] Add package search/filter
- [ ] Add per-package adapter detail
- [ ] Add package descriptions and publisher links
- [ ] Add target/installed version and scope cache timestamps
- [ ] Add cancellation and bounded retry controls
- [ ] Add desktop notifications for completion/fault
- [x] Add a log severity filter
- [x] Add a clear-log action
- [ ] Add run-history browsing
- [ ] Add run-state resume from the GUI
- [ ] Add machine-scope toggle confirmation and elevation explanation
- [ ] Add keyboard-only end-to-end smoke automation
- [ ] Improve screen-reader labels and live region announcements

### Accessibility and quality

- [ ] Run automated keyboard navigation review
- [ ] Run screen-reader testing with NVDA and Narrator
- [ ] Test high-contrast Windows themes
- [ ] Test 125%, 150%, and 200% text scaling
- [ ] Test minimum supported 720p display
- [ ] Add automated CI WCAG contrast tests
- [ ] Add visual regression screenshots
- [ ] Add accessibility defect workflow

### Windows validation

- [ ] Add clean Windows 11 x64 VM baseline
- [ ] Test clean install
- [ ] Test repeat apply and repair
- [ ] Test partial failure and resume
- [ ] Test reboot/resume
- [ ] Test logout/shutdown cleanup
- [ ] Pilot on 2-3 shared lab machines
- [ ] Verify Driver Station, WPILib, hardware client, and Phoenix readiness
- [ ] Produce release rollback instructions
- [ ] Add pilot sign-off checklist
