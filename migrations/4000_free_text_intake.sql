-- Free-text task intake, its conversation, analysis jobs, change ledger and mentions
-- (portfolio-expansion T17).

CREATE TABLE olympus.task_intake (
    task_id uuid PRIMARY KEY,
    project_id uuid NOT NULL,
    member_id uuid NOT NULL,
    source_text text NOT NULL,
    idempotency_key uuid NOT NULL,
    request jsonb NOT NULL,
    created_at timestamptz NOT NULL,
    FOREIGN KEY (task_id, project_id) REFERENCES olympus.task(id, project_id),
    UNIQUE (project_id, member_id, idempotency_key)
);

CREATE TABLE olympus.task_intake_thread (
    id uuid PRIMARY KEY,
    project_id uuid NOT NULL,
    task_id uuid NOT NULL,
    state text NOT NULL CHECK (state IN ('open', 'resolved')),
    created_at timestamptz NOT NULL,
    FOREIGN KEY (task_id, project_id) REFERENCES olympus.task(id, project_id),
    UNIQUE (id, project_id, task_id)
);
CREATE UNIQUE INDEX task_intake_thread_open_key ON olympus.task_intake_thread (task_id) WHERE state = 'open';

-- `job_id` is the originating analysis of an agent question.
CREATE TABLE olympus.task_intake_message (
    id uuid PRIMARY KEY,
    project_id uuid NOT NULL,
    task_id uuid NOT NULL,
    thread_id uuid NOT NULL,
    seq bigint GENERATED ALWAYS AS IDENTITY,
    source text NOT NULL CHECK (source IN ('owner', 'analyst')),
    actor_id uuid NULL,
    body text NOT NULL,
    reply_key uuid NULL,
    job_id uuid NULL,
    created_at timestamptz NOT NULL,
    FOREIGN KEY (task_id, project_id) REFERENCES olympus.task(id, project_id),
    FOREIGN KEY (thread_id, project_id, task_id) REFERENCES olympus.task_intake_thread(id, project_id, task_id),
    UNIQUE (id, project_id, task_id),
    UNIQUE (thread_id, actor_id, reply_key),
    CHECK (CASE WHEN source = 'owner' THEN actor_id IS NOT NULL AND reply_key IS NOT NULL ELSE actor_id IS NULL AND job_id IS NOT NULL END)
);
CREATE UNIQUE INDEX task_intake_message_question_key ON olympus.task_intake_message (job_id) WHERE source = 'analyst';

CREATE TABLE olympus.task_intake_job (
    id uuid PRIMARY KEY,
    project_id uuid NOT NULL,
    task_id uuid NOT NULL,
    seq bigint GENERATED ALWAYS AS IDENTITY,
    reply_id uuid NULL,
    base_revision int NOT NULL CHECK (base_revision >= 1),
    cutoff bigint NOT NULL,
    input jsonb NOT NULL,
    state text NOT NULL CHECK (state IN ('queued', 'running', 'completed', 'failed', 'cancelled')),
    attempt int NOT NULL CHECK (attempt >= 1),
    lease_token uuid NULL,
    lease_expires_at timestamptz NULL,
    result jsonb NULL,
    failure_code text NULL CHECK (failure_code IN ('timeout', 'invalid_output', 'provider_unavailable', 'lease_expired')),
    created_at timestamptz NOT NULL,
    updated_at timestamptz NOT NULL,
    FOREIGN KEY (task_id, project_id) REFERENCES olympus.task(id, project_id),
    FOREIGN KEY (reply_id, project_id, task_id) REFERENCES olympus.task_intake_message(id, project_id, task_id),
    UNIQUE (id, project_id, task_id)
);
CREATE UNIQUE INDEX task_intake_job_active_key ON olympus.task_intake_job (task_id) WHERE state IN ('queued', 'running');
CREATE INDEX task_intake_job_queue_idx ON olympus.task_intake_job (state, seq);
ALTER TABLE olympus.task_intake_message
    ADD CONSTRAINT task_intake_message_job_fkey FOREIGN KEY (job_id, project_id, task_id)
    REFERENCES olympus.task_intake_job(id, project_id, task_id);

-- `review` is set only for a result that conflicted with the owner's edits.
CREATE TABLE olympus.task_intake_change (
    id uuid PRIMARY KEY,
    project_id uuid NOT NULL,
    task_id uuid NOT NULL,
    job_id uuid NOT NULL UNIQUE,
    base_revision int NOT NULL CHECK (base_revision >= 1),
    revision int NULL CHECK (revision >= 1),
    fields jsonb NOT NULL,
    review text NULL CHECK (review IN ('pending', 'applied', 'dismissed', 'superseded')),
    created_at timestamptz NOT NULL,
    FOREIGN KEY (task_id, project_id) REFERENCES olympus.task(id, project_id),
    FOREIGN KEY (job_id, project_id, task_id) REFERENCES olympus.task_intake_job(id, project_id, task_id)
);
CREATE UNIQUE INDEX task_intake_change_pending_key ON olympus.task_intake_change (task_id) WHERE review = 'pending';

CREATE TABLE olympus.task_intake_mention (
    id uuid PRIMARY KEY,
    project_id uuid NOT NULL,
    task_id uuid NOT NULL,
    thread_id uuid NOT NULL,
    message_id uuid NOT NULL,
    job_id uuid NOT NULL,
    recipient_id uuid NOT NULL,
    created_at timestamptz NOT NULL,
    read_at timestamptz NULL,
    FOREIGN KEY (task_id, project_id) REFERENCES olympus.task(id, project_id),
    FOREIGN KEY (thread_id, project_id, task_id) REFERENCES olympus.task_intake_thread(id, project_id, task_id),
    FOREIGN KEY (message_id, project_id, task_id) REFERENCES olympus.task_intake_message(id, project_id, task_id),
    FOREIGN KEY (job_id, project_id, task_id) REFERENCES olympus.task_intake_job(id, project_id, task_id),
    UNIQUE (job_id, recipient_id)
);
CREATE INDEX task_intake_mention_unread_idx ON olympus.task_intake_mention (project_id, recipient_id, created_at DESC) WHERE read_at IS NULL;

CREATE TRIGGER forbid_mutation BEFORE UPDATE OR DELETE ON olympus.task_intake FOR EACH ROW EXECUTE FUNCTION olympus.forbid_mutation();
CREATE TRIGGER forbid_mutation BEFORE UPDATE OR DELETE ON olympus.task_intake_message FOR EACH ROW EXECUTE FUNCTION olympus.forbid_mutation();
GRANT SELECT, INSERT ON olympus.task_intake, olympus.task_intake_message TO olympus_app;
GRANT SELECT, INSERT, UPDATE ON olympus.task_intake_thread, olympus.task_intake_job, olympus.task_intake_change, olympus.task_intake_mention TO olympus_app;
