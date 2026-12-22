SELECT EXISTS(SELECT 1 FROM run WHERE id = $1 AND project_id = $2)
