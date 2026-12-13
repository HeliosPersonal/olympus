# ADR 0001 — Bind verified Google subjects to transactional workspace membership

Status: Proposed design. The explicit owner and observer roles are established by [W01](../../../product-workstreams.md#w01--identity-and-workspace-access). This ADR proposes the storage and service boundary.

## Context

The local portal holds process-local session state and supports a separate demo space. Multiple browser sessions and direct API consumers need current membership enforcement after a role is revoked. Choosing a stable identity binding affects every privileged endpoint.

## Decision

Use verified Google issuer and subject to bind one local identity and workspace membership. Use an atomic first-owner claim, centrally revocable local sessions, and a scope check at each protected operation. For existing routes, compose this check with domain enforcement instead of treating an owner session as general provider authority. Keep authorization and audit queryable in the same workspace boundary.

## Alternatives and consequences

A token with role claims verified at the gateway reduces server lookups but needs equivalent live revocation and risks propagating stale authorization. A delegated directory could remove manual observer management after organization policy is defined, but introduces external group synchronization and recovery. The proposed local design requires durable state and explicit administrative onboarding. Before acceptance prove the denied-role matrix and document provider configuration, recovery and retention. [Data model](../data-model.md) · [Test plan](../test-plan.md)
