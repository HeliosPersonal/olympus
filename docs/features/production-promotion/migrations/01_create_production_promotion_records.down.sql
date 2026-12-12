-- Verify down only on fixtures. Export durable approval and rollout evidence before retiring this schema.
DROP TABLE production_findings;
DROP TABLE production_observations;
DROP TABLE production_claims;
DROP TABLE production_dispatches;
DROP TABLE approval_events;
