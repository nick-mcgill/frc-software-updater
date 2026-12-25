# AI Assistance Disclosure

## How to disclose

Contributors should include an AI assistance disclosure in the pull request or commit description
when an AI tool materially generated or revised source code, tests, configuration, documentation,
or packaging files.

Recommended disclosure:

```text
AI assistance: [tool name/version or "not applicable"]
Scope: [files or areas assisted]
Human review: [summary of validation performed]
```

## Repository automation

When Copilot or other repository-integrated AI automation creates or materially modifies a change,
it should identify the assistance and list:

1. The files or behaviors changed.
2. Tests, builds, or validation performed.
3. Areas needing human or external vendor verification.

AI assistance does not replace human review. A generated patch or log is not proof that a change
is safe or correct.
