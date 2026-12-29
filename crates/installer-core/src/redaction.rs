const REDACTED: &str = "[REDACTED]";

const GITHUB_TOKEN_PREFIXES: &[&str] = &["ghp_", "gho_", "ghu_", "ghs_", "ghr_", "github_pat_"];

const SECRET_KEYS: &[&str] = &[
    "frc_manifest_signing_key_hex",
    "github_token",
    "access_token",
    "refresh_token",
    "client_secret",
    "private_key",
    "auth_token",
    "api_secret",
    "authorization",
    "gh_token",
    "id_token",
    "password",
    "api_key",
    "apikey",
    "passwd",
    "secret",
    "token",
    "pwd",
];

/// Redacts common tokens, credentials, authorization headers, URL userinfo,
/// and secret key-value pairs from log messages before display or persistence.
pub fn redact_secrets(input: &str) -> String {
    let mut output = String::with_capacity(input.len());
    let mut cursor = 0;

    while cursor < input.len() {
        let remaining = &input[cursor..];

        // 1. URL embedded credentials: scheme://userinfo@host
        if let Some((consumed, replacement)) = try_redact_url_userinfo(remaining) {
            output.push_str(&replacement);
            cursor += consumed;
            continue;
        }

        // 2. Bearer scheme: Bearer <token>
        if is_word_boundary_before(input, cursor) {
            if let Some((consumed, replacement)) = try_redact_bearer(remaining) {
                output.push_str(&replacement);
                cursor += consumed;
                continue;
            }

            // 3. GitHub token prefixes: ghp_..., github_pat_..., etc.
            if let Some((consumed, replacement)) = try_redact_github_token(remaining) {
                output.push_str(&replacement);
                cursor += consumed;
                continue;
            }

            // 4. Key-value secrets: token=..., "password": "...", Authorization: ...
            if let Some((consumed, replacement)) = try_redact_secret_kv(remaining) {
                output.push_str(&replacement);
                cursor += consumed;
                continue;
            }
        }

        let ch = remaining.chars().next().expect("cursor < input.len()");
        output.push(ch);
        cursor += ch.len_utf8();
    }

    output
}

fn is_word_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || ch == '_'
}

fn is_word_boundary_before(input: &str, cursor: usize) -> bool {
    if cursor == 0 {
        return true;
    }
    input[..cursor]
        .chars()
        .next_back()
        .map(|prev| !is_word_char(prev))
        .unwrap_or(true)
}

fn starts_with_ignore_ascii_case(haystack: &str, needle: &str) -> bool {
    haystack.len() >= needle.len() && haystack[..needle.len()].eq_ignore_ascii_case(needle)
}

fn try_redact_url_userinfo(remaining: &str) -> Option<(usize, String)> {
    let scheme_end = if starts_with_ignore_ascii_case(remaining, "https://") {
        "https://".len()
    } else if starts_with_ignore_ascii_case(remaining, "http://") {
        "http://".len()
    } else {
        return None;
    };

    let after_scheme = &remaining[scheme_end..];
    // Scan only up to the end of the authority component (/, ?, #, or whitespace).
    let authority_end = after_scheme
        .find(|ch: char| ch.is_whitespace() || matches!(ch, '/' | '?' | '#' | '"' | '\''))
        .unwrap_or(after_scheme.len());
    let authority = &after_scheme[..authority_end];
    let at_pos = authority.rfind('@')?;
    let userinfo = &authority[..at_pos];
    if userinfo.is_empty() {
        return None;
    }

    let scheme = &remaining[..scheme_end];
    let consumed = scheme_end + at_pos + 1;
    Some((consumed, format!("{scheme}{REDACTED}@")))
}

fn try_redact_bearer(remaining: &str) -> Option<(usize, String)> {
    let keyword = "bearer";
    if !starts_with_ignore_ascii_case(remaining, keyword) {
        return None;
    }
    let after_keyword = &remaining[keyword.len()..];
    let ws_len = after_keyword
        .char_indices()
        .take_while(|(_, ch)| ch.is_ascii_whitespace() && *ch != '\n' && *ch != '\r')
        .map(|(idx, ch)| idx + ch.len_utf8())
        .last()?;

    let value_start = keyword.len() + ws_len;
    let value_slice = &remaining[value_start..];
    if value_slice.starts_with(REDACTED) {
        return Some((
            value_start + REDACTED.len(),
            remaining[..value_start + REDACTED.len()].to_string(),
        ));
    }
    let value_len = value_slice
        .char_indices()
        .take_while(|(_, ch)| !ch.is_whitespace() && !matches!(ch, ',' | ';' | '"' | '\'' | ')'))
        .map(|(idx, ch)| idx + ch.len_utf8())
        .last()?;

    let prefix = &remaining[..value_start];
    Some((value_start + value_len, format!("{prefix}{REDACTED}")))
}

fn try_redact_github_token(remaining: &str) -> Option<(usize, String)> {
    let prefix = GITHUB_TOKEN_PREFIXES
        .iter()
        .copied()
        .find(|prefix| remaining.starts_with(prefix))?;

    let token_len = remaining
        .char_indices()
        .take_while(|(_, ch)| ch.is_ascii_alphanumeric() || *ch == '_')
        .map(|(idx, ch)| idx + ch.len_utf8())
        .last()?;

    // Avoid redacting bare prefix documentation with no payload characters.
    if token_len <= prefix.len() {
        return None;
    }

    Some((token_len, REDACTED.to_string()))
}

fn try_redact_secret_kv(remaining: &str) -> Option<(usize, String)> {
    let matched_key = SECRET_KEYS
        .iter()
        .copied()
        .find(|key| starts_with_ignore_ascii_case(remaining, key))?;

    let mut pos = matched_key.len();
    // Optional closing quote for JSON keys like `"token": "..."`.
    if matches!(remaining.as_bytes().get(pos), Some(b'"' | b'\'')) {
        pos += 1;
    }

    // Optional horizontal whitespace before separator.
    while let Some(b' ' | b'\t') = remaining.as_bytes().get(pos) {
        pos += 1;
    }

    // Separator must be `=` or `:`.
    let sep = *remaining.as_bytes().get(pos)?;
    if sep != b'=' && sep != b':' {
        return None;
    }
    pos += 1;

    // Optional horizontal whitespace after separator.
    while let Some(b' ' | b'\t') = remaining.as_bytes().get(pos) {
        pos += 1;
    }

    let value_start = pos;
    if value_start >= remaining.len() {
        return None;
    }

    // Special case: `Authorization: <scheme> <value>` (e.g., Basic, token, Bearer).
    if matched_key.eq_ignore_ascii_case("authorization") {
        let rest = &remaining[value_start..];
        let trimmed_end = rest
            .find(|ch: char| ch == '\n' || ch == '\r' || ch == ',' || ch == ';')
            .unwrap_or(rest.len());
        let value = rest[..trimmed_end].trim_end();
        if value.is_empty() {
            return None;
        }
        let prefix = &remaining[..value_start];
        return Some((value_start + value.len(), format!("{prefix}{REDACTED}")));
    }

    let first_byte = remaining.as_bytes()[value_start];
    if first_byte == b'"' || first_byte == b'\'' {
        let quote = first_byte as char;
        let inner_start = value_start + 1;
        let inner = &remaining[inner_start..];
        let inner_end = find_closing_quote(inner, quote)?;
        let prefix = &remaining[..inner_start];
        return Some((
            inner_start + inner_end + 1,
            format!("{prefix}{REDACTED}{quote}"),
        ));
    }

    let rest = &remaining[value_start..];
    if rest.starts_with(REDACTED) {
        return Some((
            value_start + REDACTED.len(),
            remaining[..value_start + REDACTED.len()].to_string(),
        ));
    }
    let value_len = rest
        .char_indices()
        .take_while(|(_, ch)| {
            !ch.is_whitespace() && !matches!(ch, ',' | ';' | '&' | ')' | '}' | ']')
        })
        .map(|(idx, ch)| idx + ch.len_utf8())
        .last()?;

    let prefix = &remaining[..value_start];
    Some((value_start + value_len, format!("{prefix}{REDACTED}")))
}

fn find_closing_quote(input: &str, quote: char) -> Option<usize> {
    let mut escaped = false;
    for (idx, ch) in input.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if ch == '\\' {
            escaped = true;
            continue;
        }
        if ch == quote {
            return Some(idx);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_github_tokens() {
        let line = "auth failed for ghp_1234567890abcdef and github_pat_11AA_bbbCCC";
        assert_eq!(
            redact_secrets(line),
            "auth failed for [REDACTED] and [REDACTED]"
        );
    }

    #[test]
    fn redacts_bearer_and_authorization_headers() {
        assert_eq!(
            redact_secrets("Authorization: Bearer eyJhbGciOiJIUzI1NiJ9.payload.sig"),
            "Authorization: [REDACTED]"
        );
        assert_eq!(
            redact_secrets("Authorization: Basic dXNlcjpwYXNz"),
            "Authorization: [REDACTED]"
        );
        assert_eq!(
            redact_secrets("sending bearer my-secret-token-value to server"),
            "sending bearer [REDACTED] to server"
        );
    }

    #[test]
    fn redacts_url_embedded_credentials() {
        assert_eq!(
            redact_secrets("cloning https://user:supersecret@github.com/org/repo.git"),
            "cloning https://[REDACTED]@github.com/org/repo.git"
        );
        assert_eq!(
            redact_secrets("fetching http://tokenonly@example.com/file.zip"),
            "fetching http://[REDACTED]@example.com/file.zip"
        );
    }

    #[test]
    fn redacts_secret_key_value_and_json_pairs() {
        assert_eq!(
            redact_secrets("GITHUB_TOKEN=abc123xyz&other=ok"),
            "GITHUB_TOKEN=[REDACTED]&other=ok"
        );
        assert_eq!(
            redact_secrets("password=\"my secret pass\" done"),
            "password=\"[REDACTED]\" done"
        );
        assert_eq!(
            redact_secrets("{\"client_secret\": \"s3cr3t!\", \"name\": \"frc\"}"),
            "{\"client_secret\": \"[REDACTED]\", \"name\": \"frc\"}"
        );
        assert_eq!(
            redact_secrets("FRC_MANIFEST_SIGNING_KEY_HEX=deadbeef01020304"),
            "FRC_MANIFEST_SIGNING_KEY_HEX=[REDACTED]"
        );
    }

    #[test]
    fn redaction_is_idempotent() {
        let redacted = redact_secrets("token=supersecret ghp_abcdef123456");
        assert_eq!(redact_secrets(&redacted), redacted);
    }

    #[test]
    fn preserves_normal_installer_log_lines() {
        let lines = [
            "[START] WPILib 2027",
            "[VALIDATED] Git: already at target version and scope",
            "[SKIP] REV Hardware Client 2: current - no changes required",
            "[FINISH] Git: completed",
            "https://github.com/OWNER/REPO/releases/download/v1.0/installer.zip",
            "sha256: 0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
            "tokenizer=enabled monkey=1",
        ];
        for line in lines {
            assert_eq!(redact_secrets(line), line);
        }
    }
}
