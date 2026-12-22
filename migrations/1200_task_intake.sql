-- Task lifecycle, backlog order and append-only task revisions. Task business state is derived in code.
CREATE TYPE olympus.task_lifecycle AS ENUM ('draft', 'queued', 'started', 'cancelled');
ALTER TABLE olympus.task
    ADD COLUMN lifecycle olympus.task_lifecycle NOT NULL DEFAULT 'draft',
    ADD COLUMN priority smallint NOT NULL DEFAULT 3 CHECK (priority BETWEEN 1 AND 5),
    ADD COLUMN queue_position bigint NULL,
    ADD COLUMN cancelled_at timestamptz NULL,
    ADD CONSTRAINT task_project_id_queue_position_key UNIQUE (project_id, queue_position) DEFERRABLE INITIALLY DEFERRED,
    ADD CHECK (CASE WHEN lifecycle = 'queued' THEN queue_position IS NOT NULL WHEN lifecycle IN ('draft', 'cancelled') THEN queue_position IS NULL ELSE true END);
CREATE UNIQUE INDEX run_task_id_active_key ON olympus.run (task_id) WHERE status IN ('running', 'blocked', 'cancelling');
CREATE TABLE olympus.task_revision (
    task_id uuid NOT NULL,
    project_id uuid NOT NULL REFERENCES olympus.project(id),
    revision int NOT NULL CHECK (revision >= 1),
    title text NOT NULL,
    brief jsonb NOT NULL,
    edited_by text NOT NULL,
    edited_at timestamptz NOT NULL,
    PRIMARY KEY (task_id, revision),
    FOREIGN KEY (task_id, project_id) REFERENCES olympus.task(id, project_id)
);
INSERT INTO olympus.task_revision (task_id, project_id, revision, title, brief, edited_by, edited_at)
SELECT id, project_id, revision, title, brief, 'migration', updated_at FROM olympus.task;
CREATE TRIGGER forbid_mutation BEFORE UPDATE OR DELETE ON olympus.task_revision FOR EACH ROW EXECUTE FUNCTION olympus.forbid_mutation();
GRANT SELECT, INSERT ON olympus.task_revision TO olympus_app;
