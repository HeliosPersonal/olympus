# Version 1 interface — durable-execution

POST /api/projects/{projectId}/tasks/{taskId}/runs receives {idempotencyKey, expectedWorkflowRevision}; 201 creation, 200 idempotent retry, 403 disallowed, 409 mismatch/active conflict. GET /api/runs/{runId}?after=seq returns {snapshot, status, events, nextCursor}; 404 for inaccessible IDs. POST /api/runs/{runId}/actions receives {expectedRevision, key, kind, findingId?} for cancel/resume; 409 on stale state. TaskInput v1: {runId, stepId, attempt, task:{goal, acceptanceChecks, permissions}, projectId, baseSourceSha, checkpointRef?, role, tier, outputSchemaVersion}. TaskResult v1: {outcome, summary, artifactRefs, checkpointRef?, usage:{model, inputTokens?, outputTokens?, billedCost?, currency?}, findings:[]}. Runtime options are server-controlled; client-specific fields cannot change task intent or permission.

Unknown fields may be ignored only when non-authoritative. Reject an unknown major version or an invalid correlation key before making any change. Consumers check organization and project scope on every read. Test the contract with synthetic fixtures.

For the HTTP projection and error statuses, see [OpenAPI](openapi.yaml). Production authorization and Secrets Management never use this interface to disclose a secret value.
