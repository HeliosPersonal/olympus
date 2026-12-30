---
slug: rust-core
date: 2026-12-30
triage: gap
acs: [AC-16]
commit: d7ede9d3
recurrence_of: none
---

# Fix: the production portal cannot sign in

## Symptom

Opening the production portal, expected to sign in through Keycloak, got
"Unexpected token '<', \"<html> <h\"... is not valid JSON" on the sign-in screen with no way
in. Every user, since the control plane first ran on 2026-12-30.

## Root cause

The API image ships the portal built from the demo shell. `portal/src/main.jsx` booted with
`GET /api/session`, a route of the Node demo server only, and put every page behind the demo
login, including the pages backed by the Rust API. There was no claim-owner action either.
Tests ran the portal next to the Vite server, where the route exists.

## The pinning test

`portal/tests/core-sign-in.spec.js` (browser) and two client tests in
`portal/tests/rust-client.test.js`, commit 5ba8e04c. First run:
`Expected: "/api/v1/auth/login?return_to=%2F"` / `Error: element(s) not found`, and
`TypeError: api.claimOwner is not a function`.

## Spec patch

AC-16 added to `../spec.md` §5.

## Follow-ups

- Sign out keeps the Keycloak session, so Sign in returns the same account: send `reauth=1`
  after a sign out or a refused claim (`portal/src/ui/core-shell.jsx`).
- A stale CSRF token makes sign out fail until a reload: drop it on `csrf_failed`
  (`portal/src/api/client.ts`).
- A 401 on claim-owner should return to the signed-out view.
- A first probe that is neither 200 nor 404 still shows the demo password form.
