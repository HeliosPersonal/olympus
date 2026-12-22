SELECT a.project_id, a.run_id, a.step_id, s.fencing_token, s.status::text AS status FROM attempt a JOIN step s ON s.id = a.step_id AND s.project_id = a.project_id WHERE a.id = $1
