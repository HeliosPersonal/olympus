-- Verify down only on fixtures. Export durable evidence before retiring this schema.
DROP TABLE staging_samples;
DROP TABLE staging_evidence;
DROP TABLE verified_delivery_evidence;
DROP TABLE delivery_intents;
