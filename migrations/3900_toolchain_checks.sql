-- Project toolchain images and check Jobs (agent-delivery/T13).

ALTER TABLE olympus.project_repository
    ADD COLUMN agent_image text NULL
        CHECK (agent_image ~ '^[a-z0-9._/:-]+@sha256:[0-9a-f]{64}$'
            AND char_length(agent_image) <= 200);

-- A check Job holds no provider account.
ALTER TABLE olympus.agent_job
    ALTER COLUMN account_id DROP NOT NULL,
    ADD COLUMN image text NULL,
    ADD CONSTRAINT agent_job_account_check CHECK ((role = 'checks') = (account_id IS NULL));
