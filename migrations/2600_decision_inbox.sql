-- Decision inbox (owner-channel/T1). Items derive from execution state at read time, so resolving
-- the step or the run removes its item in the same transaction.

CREATE VIEW olympus.decision_inbox_item AS
-- Waiting human steps.
SELECT
    'step:' || s.id::text AS item_id,
    CASE n.node->'config'->>'approval_scope'
        WHEN 'production' THEN 'production_approval'
        WHEN 'rollback' THEN 'rollback_approval'
        ELSE 'human_decision'
    END AS kind,
    p.id AS project_id,
    p.slug AS project_slug,
    t.id AS task_id,
    t.task_key,
    t.title AS task_title,
    r.id AS run_id,
    s.id AS step_id,
    s.node_key,
    s.iteration,
    n.node->'config'->>'approval_scope' AS approval_scope,
    n.node->>'title' AS reason,
    coalesce(s.wait_started_at, s.updated_at) AS since,
    NULL::timestamptz AS deadline
FROM olympus.run r
JOIN olympus.task t ON t.id = r.task_id AND t.project_id = r.project_id
JOIN olympus.project p ON p.id = r.project_id
JOIN olympus.workflow_revision wr ON wr.id = r.workflow_revision_id AND wr.project_id = r.project_id
JOIN olympus.step s ON s.run_id = r.id AND s.project_id = r.project_id
LEFT JOIN LATERAL (
    SELECT e.node FROM jsonb_array_elements(wr.graph->'nodes') AS e(node)
    WHERE e.node->>'key' = s.node_key
) n ON true
WHERE s.status = 'waiting' AND s.node_kind = 'human' AND r.status IN ('running', 'blocked')
UNION ALL
-- Blocked runs, parked quota included.
SELECT
    'run:' || r.id::text,
    CASE WHEN r.status_reason = 'quota_exhausted' THEN 'quota_parked' ELSE 'blocked_run' END,
    p.id,
    p.slug,
    t.id,
    t.task_key,
    t.title,
    r.id,
    s.id,
    s.node_key,
    s.iteration,
    NULL::text,
    coalesce(r.status_reason, 'unknown'),
    r.updated_at,
    (SELECT min(tm.due_at) FROM olympus.timer tm
     WHERE tm.run_id = r.id AND tm.project_id = r.project_id
       AND tm.kind = 'retry' AND tm.state = 'pending')
FROM olympus.run r
JOIN olympus.task t ON t.id = r.task_id AND t.project_id = r.project_id
JOIN olympus.project p ON p.id = r.project_id
JOIN olympus.workflow_revision wr ON wr.id = r.workflow_revision_id AND wr.project_id = r.project_id
LEFT JOIN LATERAL (
    SELECT st.id, st.node_key, st.iteration FROM olympus.step st
    WHERE st.run_id = r.id AND st.project_id = r.project_id
      AND st.status IN ('blocked', 'rejected', 'failed')
    ORDER BY st.updated_at DESC, st.id
    LIMIT 1
) s ON true
WHERE r.status = 'blocked';

GRANT SELECT ON olympus.decision_inbox_item TO olympus_app;
