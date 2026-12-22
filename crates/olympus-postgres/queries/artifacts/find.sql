SELECT id, project_id, run_id, step_id, attempt_id, name, media_type, size_bytes, sha256, created_at, storage_key FROM olympus.artifact WHERE id = $1 AND project_id = $2
