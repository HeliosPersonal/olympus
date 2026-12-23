ALTER TABLE olympus.operation
    ADD COLUMN dispatch_count int NOT NULL DEFAULT 0 CHECK (dispatch_count BETWEEN 0 AND 2),
    ADD COLUMN dispatched_at timestamptz,
    ADD COLUMN reconcile_after timestamptz,
    ADD COLUMN blocked_reason text CHECK (blocked_reason IN ('external_state_diverged', 'payload_changed', 'wrong_target', 'reconcile_unverifiable')),
    ADD COLUMN unverifiable_reported bool NOT NULL DEFAULT false,
    ADD UNIQUE (id, project_id);
ALTER TABLE olympus.tool_call
    ADD COLUMN operation_id uuid,
    ADD FOREIGN KEY (operation_id, project_id) REFERENCES olympus.operation(id, project_id);
CREATE INDEX operation_reconcile_after_open_idx ON olympus.operation (reconcile_after, id) WHERE state IN ('reserved', 'dispatched', 'uncertain');
CREATE INDEX tool_call_updated_at_unreserved_idx ON olympus.tool_call (updated_at, id) WHERE state = 'performing' AND operation_id IS NULL;
CREATE INDEX tool_call_operation_id_idx ON olympus.tool_call (operation_id);
