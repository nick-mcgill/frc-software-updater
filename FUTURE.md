# Future and Deferred Enhancements

## Locale and localization

The current application and repository scope are en-US only. The following
localization work is deferred until a locale policy and maintained translation
ownership are established.

- Localized WinGet output parsing and status detection
- Translated GUI labels and action names
- Translated CLI help and structured log fields
- Localized package titles and manifest descriptions
- Localized status, fault, reboot, and elevation messages
- Locale-specific numeric, date, and time formatting
- RTL layout support
- CJK, accented-character, and fallback-font testing
- Translation coverage and terminology review
- Locale-specific app-installer metadata
- Automated localization completeness checks

Implementation of these items must not rely on parsing English-only WinGet
messages. WinGet success/failure detection should use stable exit codes,
machine-readable output, or typed APIs before localized text is considered.
