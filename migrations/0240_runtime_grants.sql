GRANT SELECT, INSERT, UPDATE ON olympus.project, olympus.task, olympus.run, olympus.step, olympus.attempt TO olympus_app;
GRANT SELECT, INSERT ON olympus.workflow_revision, olympus.execution_history, olympus.audit_event, olympus.audit_checkpoint, olympus.approval TO olympus_app;
GRANT USAGE ON SEQUENCE olympus.audit_event_seq, olympus.execution_history_seq_seq TO olympus_app;
