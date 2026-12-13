-- Remove only W03-owned structures. Preserve legacy and runtime tables.
DROP TABLE workflow_authoring_events;
DROP TRIGGER workflow_authoring_run_pins_reject_update;
DROP TABLE workflow_authoring_run_pins;
DROP TABLE workflow_authoring_activation;
DROP TRIGGER workflow_authoring_revisions_reject_delete;
DROP TRIGGER workflow_authoring_revisions_reject_update;
DROP TABLE workflow_authoring_revisions;
DROP TABLE workflow_authoring_drafts;
DROP TABLE workflow_authoring_workflows;
