# UI flows — Environment and integration administration

1. Owner opens target inventory and requests an owner-scoped, expiring read-only proposal with canonical binding and policy. Confirmation uses that exact ID. Unknown or invalid routes stay unresolved.
2. Confirmation and retire validate current version and operating references, then record the durable outcome. A blocked change links to affected work.
3. Owner runs read-only capability probe or selects an authorized diagnostic/reference action. Display target and grant before invocation.
4. On mismatch or uncertainty, show safe recovery details and reconcile before attempting a second write. Observer sees redacted state only.

See [screens](screens.md), [design system](../../design-system.md) and [runtime branches](sequences.md).
