SELECT id, project_id, run_id, step_id, attempt_id, name, media_type, size_bytes, sha256, created_at FROM olympus.artifact WHERE project_id = $1 AND run_id = $2 ORDER BY created_at, id
