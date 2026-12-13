# UX flows — Workspace identity

- Protected deep link → sign-in → verified owner/observer → safe original route. Unconfigured, provider-denied, expired and unauthorized accounts show specific recovery instructions without exposing why another identity was rejected.
- Header account menu → user profile and language → sessions. Mark the current session, support logout and an owner revocation confirmation. Preserve the selected supported language locally even without a business-data write. An unsupported preference falls back to English.
- Workspace settings → access list → owner chooses explicit observer membership → review scope → confirm or cancel. An observer sees the authorized read-only access summary with no mutation controls. A stale revision offers refresh before retry.
- Use readable labels and failure status announcements. After session expiry move focus to the sign-in heading. Test long profile names and narrow screens with keyboard-only navigation.

[Screen inventory](screens.md) · [API](contracts/openapi.yaml) · [Tests](test-plan.md)
