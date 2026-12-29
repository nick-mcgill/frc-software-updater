# AI Assistance Policy

This repository permits contributors to use AI assistance for code, tests, documentation,
design, and troubleshooting. AI output remains the contributor's responsibility.

## Required behavior

- Review every AI-generated change for correctness, security, licensing, and repository style.
- Do not present AI output as independently verified when it has not been tested.
- Do not expose credentials, private keys, student data, team credentials, or other secrets
  in prompts or generated files.
- Use current vendor documentation and WinGet manifests for installer behavior; do not rely
  solely on model-generated package IDs or installer arguments.
- Treat elevation, download integrity, credential cleanup, and certificate/signing changes as
  security-sensitive and perform targeted manual review.
- Add or update tests for behavior changed by AI-generated implementation.
- Disclose meaningful AI assistance in pull requests or commit descriptions when it is practical
  to do so.

## Prohibited use

- Do not use AI tools to bypass elevation, signing, authentication, or security controls.
- Do not generate or commit secrets, fabricated test credentials, or fake package integrity hashes.
- Do not copy proprietary source or licensed material into the repository without authorization.

## Maintainer authority

Maintainers may reject any AI-assisted contribution, regardless of whether automated tests pass,
if it does not meet the project's correctness, security, licensing, or maintainability standards.

For vulnerability reporting and the repository's Alpha security/support status, see
[SECURITY.md](SECURITY.md). For disclosure format, see [AI_DISCLOSURE.md](AI_DISCLOSURE.md).
