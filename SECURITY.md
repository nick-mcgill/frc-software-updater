# Security Policy

## Supported Versions

This project is currently in **Alpha**. There are **no supported live versions** at this time.

| Version | Supported |
| ------- | --------- |
| `0.1.x` (Alpha) | No (pre-release; active development only) |
| `< 0.1` | No |

While no production release is supported yet, security fixes are applied on a best-effort basis to `main` during Alpha development. See [README.md](README.md) for current repository status and [TODO.md](TODO.md) for remaining work.

## Reporting a Vulnerability

Please **do not** report security vulnerabilities through public GitHub issues, pull requests, or discussions.

Instead, report them privately using GitHub Security Advisories:

- <https://github.com/nick-mcgill/frc-software-updater/security/advisories/new>

When submitting a report, please include:

- A clear description of the vulnerability and its potential impact.
- Affected crate, file, CLI flag, or manifest/adapter behavior.
- Steps to reproduce (using non-destructive checks or synthetic test data where possible).
- Any suggested fix or mitigation, if you have one.

Maintainers will acknowledge reports as soon as practical and coordinate remediation and disclosure once a fix is ready.

## Security Model and Expectations

This repository follows these baseline security controls:

- **Download integrity:** All external downloads must use HTTPS and verify expected SHA-256 hashes before execution.
- **Manifest signing:** Season manifests use Ed25519 signatures verified against a pinned public key. The signing key secret (`FRC_MANIFEST_SIGNING_KEY_HEX`) must never be committed or logged. Application Authenticode/MSIX signing is kept separate from manifest signing.
- **Least privilege & elevation:** User scope is used for fresh installs unless machine scope is explicitly requested, and existing installed scopes are preserved. Elevation is requested only for machine-scoped operations via typed request/result files.
- **No unreviewed inline shell:** Vendor adapters use typed parameters rather than arbitrary inline shell execution.
- **Secrets & logs:** Credentials, tokens, authorization headers, URL userinfo, and secret key-value pairs are redacted via `installer_core::redaction` before log display, export, or run-state persistence. Secrets, private keys, and PFX files must never be committed to source control or generated artifacts.
- **Dry-run safety:** `--dry-run` and GUI dry-run mode must remain non-mutating.
- **Supply chain:** Third-party GitHub Actions are pinned to immutable commit SHAs and updated via Dependabot review.

## Out of Scope

- Vulnerabilities solely within upstream third-party installers or packages distributed by external vendors (please report those directly to the respective vendor, though feel free to note if our adapter invokes them unsafely).
- Issues that require already-compromised local administrator privileges without demonstrating a privilege-escalation or trust-boundary bypass.

## Related Documentation

- [README.md](README.md) - project overview, Alpha status, and workspace guide.
- [AGENTS.md](AGENTS.md) - repository rules and security/packaging requirements.
- [AI_POLICY.md](AI_POLICY.md) - AI assistance security and review rules.
- [AI_DISCLOSURE.md](AI_DISCLOSURE.md) - disclosure format for AI-assisted changes.
- [TODO.md](TODO.md) - completed and remaining Alpha/pre-release work.
- [FUTURE.md](FUTURE.md) - deferred post-Alpha enhancements.
