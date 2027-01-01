# Security Findings

This document records the repository security review findings and remediation
status.

## High

### Elevated package request tampering

**Affected code:** `crates/installer-core/src/elevation.rs`

The elevated operation previously staged package JSON in a shared temporary
location and trusted it without proving provenance. A local process able to
replace or race the staged request could influence an elevated operation.

**Remediation:** Elevated requests are now signed with a fresh ephemeral
Ed25519 key. The public key and signature are passed to the elevated process
as fixed command arguments, the elevated process verifies the exact request
bytes before dispatch, elevated requests must target machine scope, and each
request uses an unpredictable directory that is removed on every exit path.

**Status:** Implemented; validation pending.

## Medium

### Cached manifest signature verification

Cached manifests are checked against cache metadata but are not
signature-verified on every load or return.

**Recommendation:** Verify the pinned Ed25519 signature whenever a cached
manifest is loaded or returned.

**Status:** Open.

### Temporary-file replacement races

Elevation and vendor-download flows use shared or fixed temporary paths.

**Recommendation:** Use randomized private directories, restrictive ACLs,
exclusive creation, and execution patterns that prevent replacement between
verification and use.

**Status:** Open.

### WPILib ISO URL validation

WPILib URL validation requires only that the parameter exist, unlike direct
and REV adapter validation.

**Recommendation:** Require HTTPS in both manifest validation and download
code.

**Status:** Open.

## Low/medium

### CI permissions and fail-closed checks

The broad build job grants OIDC write access, and cargo-deny checks are
non-blocking.

**Recommendation:** Limit OIDC permissions to the required job/step and make
security checks blocking after an intentional baseline is established.

**Status:** Open.
