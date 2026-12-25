-- name: q0001
DELETE FROM olympus.analyst_brief

-- name: q0002
DELETE FROM olympus.approval

-- name: q0003
DELETE FROM olympus.artifact

-- name: q0004
DELETE FROM olympus.artifact WHERE id = $1

-- name: q0005
DELETE FROM olympus.attempt_client_record

-- name: q0006
DELETE FROM olympus.attempt_input_pin

-- name: q0007
DELETE FROM olympus.attempt_pin

-- name: q0008
DELETE FROM olympus.attempt_usage

-- name: q0009
DELETE FROM olympus.audit_checkpoint

-- name: q0010
DELETE FROM olympus.audit_event

-- name: q0011
DELETE FROM olympus.capability_catalogue

-- name: q0012
DELETE FROM olympus.context_pack

-- name: q0013
DELETE FROM olympus.egress_allowlist_revision

-- name: q0014
DELETE FROM olympus.execution_history

-- name: q0015
DELETE FROM olympus.finding

-- name: q0016
DELETE FROM olympus.finding_link

-- name: q0017
DELETE FROM olympus.job_charge

-- name: q0018
DELETE FROM olympus.pricing_revision

-- name: q0019
DELETE FROM olympus.project_protected_path

-- name: q0020
DELETE FROM olympus.qa_check_review

-- name: q0021
DELETE FROM olympus.request_key

-- name: q0022
DELETE FROM olympus.rework_decision

-- name: q0023
DELETE FROM olympus.role_branch

-- name: q0024
DELETE FROM olympus.role_branch_head

-- name: q0025
DELETE FROM olympus.role_profile_revision

-- name: q0026
DELETE FROM olympus.step_receipt

-- name: q0027
DELETE FROM olympus.step_receipt_artifact

-- name: q0028
DELETE FROM olympus.task_revision

-- name: q0029
DELETE FROM olympus.verification_verdict

-- name: q0030
DELETE FROM olympus.verification_verdict WHERE id = $1

-- name: q0031
DELETE FROM olympus.webhook_delivery

-- name: q0032
DELETE FROM olympus.workflow_revision

-- name: q0033
INSERT INTO login_attempt (state, nonce, code_verifier, return_to, reauth, created_at, expires_at) VALUES ('old-state', 'nonce', 'verifier', '/', false, now() - interval '601 seconds', now() - interval '1 second')

-- name: q0034
INSERT INTO login_attempt (state, nonce, code_verifier, return_to, reauth, created_at, expires_at, consumed_at) VALUES ('used-state', 'nonce', 'verifier', '/', false, now(), now() + interval '10 minutes', now())

-- name: q0035
INSERT INTO login_attempt (state,nonce,code_verifier,return_to,reauth,created_at,expires_at) VALUES ($1,$2,$3,$4,$5,$6,$7)

-- name: q0036
INSERT INTO member (id, issuer, subject, display_name, role) VALUES ($1, 'https://issuer.example', $2, $2, $3::member_role)

-- name: q0037
INSERT INTO member (id, issuer, subject, display_name, role) VALUES ($1, 'https://issuer.example', $2, 'Fixture', $3::member_role)

-- name: q0038
INSERT INTO member (id, issuer, subject, display_name, role) VALUES ($1, 'https://issuer.example', $2, 'Fixture', $3::member_role) ON CONFLICT (id) DO NOTHING

-- name: q0039
INSERT INTO member (id, issuer, subject, display_name, role) VALUES ('00000000-0000-0000-0000-000000000001', 'https://issuer.example', 'subject', 'Owner', 'owner')

-- name: q0040
INSERT INTO member (id, issuer, subject, display_name, role) VALUES ('00000000-0000-0000-0000-000000000003', 'https://issuer.example', 'observer', 'Observer', 'observer')

-- name: q0041
INSERT INTO member (id,issuer,subject,display_name,role) VALUES ($1,$2,$3,$4,'owner')

-- name: q0042
INSERT INTO member (id,issuer,subject,display_name,role) VALUES ('00000000-0000-0000-0000-000000000001',$1,'unknown-subject','Owner','owner')

-- name: q0043
INSERT INTO member(id,issuer,subject,display_name,role) VALUES ($1,$2,$3,$4,'observer')

-- name: q0044
INSERT INTO olympus.agent_job (attempt_id,project_id,run_id,step_id,account_id,grant_id,role,namespace,operation_key,job_name,egress_revision,input_artifact_ids,state,created_at,updated_at) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$14)

-- name: q0045
INSERT INTO olympus.analyst_brief (id,project_id,run_id,task_id,task_revision,revision,supersedes_id,context_pack_id,artifact_id,content_sha256,criteria_count,case_count,analyst_attempt_id,reason,created_by,created_at) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16)

-- name: q0046
INSERT INTO olympus.approval (id,project_id,run_id,step_id,node_key,decision,subject,decided_by,auth_time,signal_id,decided_at) VALUES ($1,$2,$3,$4,$5,$6::olympus.approval_decision,$7,$8,$9,$10,$11)

-- name: q0047
INSERT INTO olympus.artifact (id, project_id, run_id, step_id, attempt_id, name, media_type, size_bytes, sha256, storage_key, created_by, created_at) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12) RETURNING id, project_id, run_id, step_id, attempt_id, name, media_type, size_bytes, sha256, created_at

-- name: q0048
INSERT INTO olympus.attempt (id, project_id, run_id, step_id, attempt_no, iteration, fencing_token, worker_id, status, started_at, lease_expires_at) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,'started',$9,$10)

-- name: q0049
INSERT INTO olympus.attempt_client_record (attempt_id,project_id,client,client_version,resolved_model,resolved_model_source,instructions_sha256,turn_count,outcome,recorded_at) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10) ON CONFLICT (attempt_id) DO NOTHING

-- name: q0050
INSERT INTO olympus.attempt_input_pin (attempt_id,project_id,run_id,role,brief_id,context_pack_id,source_revision,pinned_at) VALUES ($1,$2,$3,$4,$5,$6,$7,$8) ON CONFLICT (attempt_id) DO NOTHING

-- name: q0051
INSERT INTO olympus.attempt_pin (attempt_id,project_id,run_id,profile_id,profile_revision,agents_md_blob_sha,instructions_sha256,envelope_sha256,pinned_at) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9) ON CONFLICT (attempt_id) DO NOTHING

-- name: q0052
INSERT INTO olympus.attempt_usage (attempt_id,project_id,run_id,role,billing_mode,model,turn_count,complete,input_tokens,output_tokens,cache_read_tokens,cache_write_tokens,pricing_revision,estimate_usd_micros,exhaustion,recorded_at) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16) ON CONFLICT (attempt_id) DO NOTHING

-- name: q0053
INSERT INTO olympus.audit_checkpoint (checkpoint_date,last_seq,last_hash,row_count,created_at) SELECT $1, COALESCE(max(seq),0), COALESCE((SELECT row_hash FROM olympus.audit_event ORDER BY seq DESC LIMIT 1),decode(repeat('00',32),'hex')), count(*), $2 FROM olympus.audit_event ON CONFLICT (checkpoint_date) DO NOTHING

-- name: q0054
INSERT INTO olympus.audit_event (id, actor, event_name, schema_version, payload, occurred_at) VALUES (gen_random_uuid(), 'system', 'audit.event.created', 1, '{}', '2026-01-01T00:00:00Z')

-- name: q0055
INSERT INTO olympus.audit_event (id, actor, event_name, schema_version, payload, occurred_at, prev_hash, row_hash) VALUES (gen_random_uuid(), 'system', 'audit.event.created', 1, '{}', '2026-01-01T00:00:00Z', decode(repeat('ff',32),'hex'), decode(repeat('ff',32),'hex'))

-- name: q0056
INSERT INTO olympus.audit_event (id, project_id, actor, event_name, schema_version, payload, occurred_at) VALUES ($1,$2,$3,$4,1,$5,$6)

-- name: q0057
INSERT INTO olympus.audit_event (id,project_id,actor,event_name,schema_version,payload,occurred_at) VALUES ($1,$2,$3,'signal.signal.rejected',1,$4,$5)

-- name: q0058
INSERT INTO olympus.audit_event (id,project_id,actor,event_name,schema_version,payload,occurred_at) VALUES ($1,$2,$3,'workflow.revision.published',1,$4,$5)

-- name: q0059
INSERT INTO olympus.bot_action (id, token_hash, member_id, chat_id, decision_key, action, target, expected_revision, created_at, expires_at) VALUES ($1, $2, $3, $4, $5, $6::olympus.bot_action_kind, $7, $8, $9, $10)

-- name: q0060
INSERT INTO olympus.capability_catalogue (id,client,client_version,features,models,probe_source,probed_at) VALUES ($1,$2,$3,$4,$5,$6,$7)

-- name: q0061
INSERT INTO olympus.context_pack (id,project_id,run_id,revision,source_revision,artifact_id,content_sha256,explorer_attempt_id,summary,created_by,created_at) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11)

-- name: q0062
INSERT INTO olympus.egress_allowlist_revision (id,project_id,role,revision,hosts,published_by,published_at) SELECT $1,$2,$3,COALESCE(max(revision),0)+1,$4,$5,$6 FROM olympus.egress_allowlist_revision WHERE project_id=$2 AND role=$3 RETURNING revision

-- name: q0063
INSERT INTO olympus.execution_grant (id,project_id,namespace,roles,expires_at,created_by,created_at) VALUES ($1,$2,$3,$4,$5,$6,$7)

-- name: q0064
INSERT INTO olympus.execution_history (id, project_id, run_id, step_id, attempt_id, event_name, schema_version, from_status, to_status, actor, payload, occurred_at) VALUES ($1,$2,$3,$4,$5,'workflow.step.claimed',1,'ready','claimed',$6,$7,$8)

-- name: q0065
INSERT INTO olympus.execution_history (id, project_id, run_id, step_id, attempt_id, event_name, schema_version, from_status, to_status, cause, actor, payload, occurred_at) VALUES ($1,$2,$3,$4,$5,$6,1,$7,$8,$9,$10,$11,$12) RETURNING seq

-- name: q0066
INSERT INTO olympus.execution_history (id, project_id, run_id, step_id, attempt_id, event_name, schema_version, from_status, to_status, cause, actor, payload, occurred_at) VALUES ($1,$2,$3,$4,$5,'artifact.artifact.sealed',1,NULL,NULL,NULL,$6,$7,$8)

-- name: q0067
INSERT INTO olympus.execution_history (id,project_id,run_id,event_name,schema_version,from_status,to_status,actor,payload,occurred_at) SELECT $1,project_id,id,'workflow.run.resumed',1,'blocked','running',$2,'{}',$3 FROM olympus.run WHERE id=$4

-- name: q0068
INSERT INTO olympus.execution_history (id,project_id,run_id,event_name,schema_version,from_status,to_status,actor,payload,occurred_at) SELECT $1,project_id,id,'workflow.run.resumed',1,'blocked','running','system','{}',$2 FROM olympus.run WHERE id=$3

-- name: q0069
INSERT INTO olympus.execution_history (id,project_id,run_id,event_name,schema_version,from_status,to_status,actor,payload,occurred_at) VALUES ($1,$2,$3,'workflow.run.cancelled',1,'cancelling','cancelled',$4,'{}',$5)

-- name: q0070
INSERT INTO olympus.execution_history (id,project_id,run_id,event_name,schema_version,from_status,to_status,actor,payload,occurred_at) VALUES ($1,$2,$3,'workflow.run.resumed',1,'blocked','running',$4,'{}',$5)

-- name: q0071
INSERT INTO olympus.execution_history (id,project_id,run_id,step_id,attempt_id,event_name,schema_version,from_status,to_status,actor,payload,occurred_at) VALUES ($1,$2,$3,$4,$5,$6,1,$7,$8,$9,$10,$11)

-- name: q0072
INSERT INTO olympus.execution_history (id,project_id,run_id,step_id,attempt_id,event_name,schema_version,from_status,to_status,actor,payload,occurred_at) VALUES ($1,$2,$3,$4,$5,'workflow.receipt.recorded',1,'claimed',$6,$7,$8,$9)

-- name: q0073
INSERT INTO olympus.execution_history (id,project_id,run_id,step_id,attempt_id,event_name,schema_version,from_status,to_status,actor,payload,occurred_at) VALUES ($1,$2,$3,$4,$5,'workflow.step.retry_scheduled',1,'claimed','ready',$6,$7,$8)

-- name: q0074
INSERT INTO olympus.execution_history (id,project_id,run_id,step_id,attempt_id,event_name,schema_version,from_status,to_status,cause,actor,payload,occurred_at) VALUES ($1,$2,$3,$4,$5,'workflow.step.lease_expired',1,'claimed',$6,'lease_expired',$7,$8,$9)

-- name: q0075
INSERT INTO olympus.execution_history (id,project_id,run_id,step_id,event_name,schema_version,actor,payload,occurred_at) SELECT $1,project_id,run_id,id,$2,1,$3,'{}',$4 FROM olympus.step WHERE id=$5 AND run_id=$6

-- name: q0076
INSERT INTO olympus.execution_history (id,project_id,run_id,step_id,event_name,schema_version,actor,payload,occurred_at) SELECT $1,project_id,run_id,step_id,'workflow.timer.fired',1,'system','{}',$2 FROM olympus.timer WHERE id=$3

-- name: q0077
INSERT INTO olympus.execution_history (id,project_id,run_id,step_id,event_name,schema_version,actor,payload,occurred_at) VALUES ($1,$2,$3,$4,$5,1,$6,$7,$8)

-- name: q0078
INSERT INTO olympus.execution_history (id,project_id,run_id,step_id,event_name,schema_version,from_status,to_status,cause,actor,payload,occurred_at) SELECT $1,project_id,id,$2,$3,1,$4,$5,$6,$7,'{}',$8 FROM olympus.run WHERE id=$9

-- name: q0079
INSERT INTO olympus.finding (id,project_id,run_id,attempt_id,kind,severity,summary,detail,created_at) VALUES ($1,$2,$3,$4,$5,'blocking',$6,$7,$8)

-- name: q0080
INSERT INTO olympus.finding (id,project_id,run_id,kind,severity,summary,detail,created_at) VALUES ($1,$2,$3,'semantics_unsupported','blocking',$4,$5,$6)

-- name: q0081
INSERT INTO olympus.finding (id,project_id,run_id,step_id,attempt_id,kind,severity,summary,created_at) SELECT $1,$2,$3,$4,$5,'usage_unverified','warning','usage_unverified',$6 WHERE NOT EXISTS (SELECT 1 FROM olympus.finding WHERE run_id=$3 AND kind='usage_unverified' AND NOT detail ? 'agent')

-- name: q0082
INSERT INTO olympus.finding (id,project_id,run_id,step_id,attempt_id,kind,severity,summary,created_at) VALUES ($1,$2,$3,$4,$5,$6,$7::olympus.finding_severity,$6,$8)

-- name: q0083
INSERT INTO olympus.finding (id,project_id,run_id,step_id,attempt_id,kind,severity,summary,created_at) VALUES ($1,$2,$3,$4,$5,$6,'warning',$6,$7)

-- name: q0084
INSERT INTO olympus.finding (id,project_id,run_id,step_id,attempt_id,kind,severity,summary,created_at) VALUES ($1,$2,$3,$4,$5,'attempt_ceiling','blocking','attempt_ceiling',$6)

-- name: q0085
INSERT INTO olympus.finding (id,project_id,run_id,step_id,attempt_id,kind,severity,summary,detail,created_at) SELECT $1,$2,$3,$4,$5,$6,'blocking',$6,$7,$8 WHERE NOT EXISTS (SELECT 1 FROM olympus.finding WHERE attempt_id=$5 AND kind=$6 AND NOT detail ? 'agent')

-- name: q0086
INSERT INTO olympus.finding (id,project_id,run_id,step_id,attempt_id,kind,severity,summary,detail,created_at) SELECT $1,$2,$3,$4,$5,$6,'blocking'::olympus.finding_severity,'paired verification blocked',$7,$8 WHERE NOT EXISTS (SELECT 1 FROM olympus.finding WHERE attempt_id=$5 AND kind=$6)

-- name: q0087
INSERT INTO olympus.finding (id,project_id,run_id,step_id,attempt_id,kind,severity,summary,detail,created_at) VALUES ($1,$2,$3,$4,$5,$6,$7::olympus.finding_severity,$8,$9,$10)

-- name: q0088
INSERT INTO olympus.finding (id,project_id,run_id,step_id,attempt_id,kind,severity,summary,detail,created_at) VALUES ($1,$2,$3,$4,$5,$6,'blocking','tool operation blocked',$7,$8)

-- name: q0089
INSERT INTO olympus.finding (id,project_id,run_id,step_id,attempt_id,kind,severity,summary,detail,created_at) VALUES ($1,$2,$3,$4,$5,'protected_path_change',$6::olympus.finding_severity,$7,$8,$9)

-- name: q0090
INSERT INTO olympus.finding (id,project_id,run_id,step_id,kind,severity,summary,created_at) SELECT $1,project_id,run_id,id,'wait_timeout','blocking','wait_timeout',$2 FROM olympus.step WHERE id=$3

-- name: q0091
INSERT INTO olympus.finding (id,project_id,run_id,step_id,kind,severity,summary,created_at) VALUES ($1,$2,$3,$4,$5,'blocking',$5,$6)

-- name: q0092
INSERT INTO olympus.finding_link (finding_id,project_id,run_id,linked_task_id,title,created_at) VALUES ($1,$2,$3,$4,$5,$6)

-- name: q0093
INSERT INTO olympus.job_charge (attempt_id,project_id,run_id,role,elapsed_ms,share_usd_micros,exhaustion,recorded_at) VALUES ($1,$2,$3,$4,$5,$6,$7,$8)

-- name: q0094
INSERT INTO olympus.operation (id, project_id, run_id, step_id, operation_key, kind, request, created_at, updated_at) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$8) ON CONFLICT (project_id, operation_key) DO NOTHING

-- name: q0095
INSERT INTO olympus.operation (id,project_id,run_id,step_id,operation_key,kind,expected_resource_revision,state,request,reconcile_after,created_at,updated_at) VALUES ($1,$2,$3,$4,$5,$6,$7,'reserved',$8,$9,$10,$10) ON CONFLICT (project_id,operation_key) DO NOTHING

-- name: q0096
INSERT INTO olympus.orchestrator_instance (worker_id, supported_semantics, current_semantics, started_at, last_seen_at) VALUES ($1,$2,$3,$4,$4) ON CONFLICT (worker_id) DO UPDATE SET supported_semantics = $2, current_semantics = $3, last_seen_at = $4, stopped_at = NULL

-- name: q0097
INSERT INTO olympus.owner_pause (scope, previous_max_active, active, paused_at, paused_by, resumed_at) VALUES ('agent_jobs', $1, true, $2, $3, NULL) ON CONFLICT (scope) DO UPDATE SET previous_max_active = excluded.previous_max_active, active = true, paused_at = excluded.paused_at, paused_by = excluded.paused_by, resumed_at = NULL

-- name: q0098
INSERT INTO olympus.owner_preference (member_id, locale, timezone, quiet_start, quiet_end, digest_time, updated_at) VALUES ($1, $2, $3, $4, $5, $6, $7) ON CONFLICT (member_id) DO UPDATE SET locale = excluded.locale, timezone = excluded.timezone, quiet_start = excluded.quiet_start, quiet_end = excluded.quiet_end, digest_time = excluded.digest_time, updated_at = excluded.updated_at

-- name: q0099
INSERT INTO olympus.pricing_revision (id,project_id,revision,models,published_by,published_at) SELECT $1,$2,COALESCE(max(revision),0)+1,$3,$4,$5 FROM olympus.pricing_revision WHERE project_id=$2 RETURNING revision

-- name: q0100
INSERT INTO olympus.project (id,slug,name,created_at) VALUES ($1,$2,$3,$4)

-- name: q0101
INSERT INTO olympus.project_protected_path (project_id,pattern,added_by,created_at) VALUES ($1,$2,$3,$4) ON CONFLICT DO NOTHING

-- name: q0102
INSERT INTO olympus.project_repository (project_id,repository,ci_workflow,updated_at) VALUES ($1,$2,$3,$4) ON CONFLICT (project_id) DO UPDATE SET repository=EXCLUDED.repository,ci_workflow=EXCLUDED.ci_workflow,updated_at=EXCLUDED.updated_at

-- name: q0103
INSERT INTO olympus.project_repository (project_id,repository,ci_workflow,updated_at) VALUES ('01a2ac64-984c-77d3-8f46-a3b829c40cd7',$1,$2,now())

-- name: q0104
INSERT INTO olympus.provider_account (id,project_id,name,client,billing_mode,concurrency_limit,secret_ref,monthly_fee_usd_micros,created_at,updated_at) VALUES ($1,$2,$3,'claude_code','subscription',1,$4,$5,$6,$6) ON CONFLICT DO NOTHING

-- name: q0105
INSERT INTO olympus.pull_request (id,project_id,run_id,role,repository,number,url,head_ref,base_ref,head_sha,state,check_state,review_state,flagged_paths,flagged_head_sha,provider_updated_at,reconcile_after,created_at,updated_at) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,'none','none',$12,$13,$14,$15,$15,$15) ON CONFLICT DO NOTHING

-- name: q0106
INSERT INTO olympus.qa_check_review (id,project_id,run_id,verdict_id,reviewer_attempt_id,approved,rationale,recorded_at) VALUES ($1,$2,$3,$4,$5,$6,$7,$8) ON CONFLICT (verdict_id) DO NOTHING

-- name: q0107
INSERT INTO olympus.qa_check_review (id,project_id,run_id,verdict_id,reviewer_attempt_id,approved,rationale,recorded_at) VALUES (gen_random_uuid(),'01a2ac64-984c-77d3-8f46-a3b829c40cd7','01a2ac64-987f-7622-8ada-21d34a84673f',gen_random_uuid(),gen_random_uuid(),true,$1,now())

-- name: q0108
INSERT INTO olympus.request_key (project_id,scope,key,request_hash,status_code,response,created_at) VALUES ($1,'run.start',$2,$3,201,$4,$5)

-- name: q0109
INSERT INTO olympus.rework_decision (id,project_id,run_id,gate_step_id,node_key,category,route,reason,created_at) VALUES (gen_random_uuid(),'01a2ac64-984c-77d3-8f46-a3b829c40cd7','01a2ac64-987f-7622-8ada-21d34a84673f','01a2ac64-9881-727a-a63f-5004c3bb7a2a','check',NULLIF($1,''),$2,$3,now())

-- name: q0110
INSERT INTO olympus.rework_decision (id,project_id,run_id,gate_step_id,node_key,verdict_id,category,route,reason,review_id,created_at) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11)

-- name: q0111
INSERT INTO olympus.role_branch (id,project_id,run_id,role,branch,base_sha,created_by,created_at) VALUES ($1,$2,$3,$4,$5,$6,$7,$8) ON CONFLICT (run_id,role) DO NOTHING

-- name: q0112
INSERT INTO olympus.role_branch_head (id,project_id,role_branch_id,head_sha,files_changed,recorded_by,recorded_at) VALUES ($1,$2,$3,$4,$5,$6,$7) ON CONFLICT (role_branch_id,head_sha) DO NOTHING

-- name: q0113
INSERT INTO olympus.role_profile_revision (id,project_id,role,profile_key,revision,client,model,effort,instructions,tools,budget,failover,published_by,published_at) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14)

-- name: q0114
INSERT INTO olympus.run (id,project_id,task_id,task_revision,task_snapshot,workflow_revision_id,source_revision,role_policy,budget,route,semantics_version,status,created_by,created_at,updated_at) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,'running',$12,$13,$13)

-- name: q0115
INSERT INTO olympus.signal (id,project_id,run_id,node_key,iteration,correlation_id,kind,source,payload,payload_sha256,received_at) VALUES ($1,$2,$3,$4,$5,$6,$7::olympus.signal_kind,$8,$9,$10,$11)

-- name: q0116
INSERT INTO olympus.step (id,project_id,run_id,node_key,node_kind,iteration,status,max_attempts,available_at,created_at,updated_at) SELECT $1,s.project_id,s.run_id,s.node_key,s.node_kind,$2,$3::olympus.step_status,(r.budget->>'max_attempts_per_step')::int,$4,$4,$4 FROM olympus.step s JOIN olympus.run r ON r.id=s.run_id WHERE s.id=$5

-- name: q0117
INSERT INTO olympus.step (id,project_id,run_id,node_key,node_kind,iteration,status,max_attempts,available_at,created_at,updated_at) SELECT $1,s.project_id,s.run_id,s.node_key,s.node_kind,$2,$3::olympus.step_status,(r.budget->>'max_attempts_per_step')::int,$4,$4,$4 FROM olympus.step s JOIN olympus.run r ON r.id=s.run_id WHERE s.run_id=$5 AND s.node_key=$6 ORDER BY s.iteration DESC LIMIT 1

-- name: q0118
INSERT INTO olympus.step (id,project_id,run_id,node_key,node_kind,iteration,status,max_attempts,available_at,created_at,updated_at) VALUES ($1,$2,$3,$4,$5::olympus.node_kind,0,$6::olympus.step_status,$7,$8,$8,$8)

-- name: q0119
INSERT INTO olympus.step_receipt (id,project_id,run_id,step_id,attempt_id,fencing_token,outcome,failure_class,detail,recorded_at) VALUES ($1,$2,$3,$4,$5,$6,$7::olympus.receipt_outcome,$8,$9,$10)

-- name: q0120
INSERT INTO olympus.step_receipt_artifact (receipt_id,project_id,artifact_id,name) VALUES ($1,$2,$3,$4)

-- name: q0121
INSERT INTO olympus.task (id,project_id,task_key,title,brief,created_at,updated_at) VALUES ($1,$2,$3,$4,$5,$6,$6)

-- name: q0122
INSERT INTO olympus.task_revision (task_id,project_id,revision,title,brief,edited_by,edited_at) VALUES ($1,$2,$3,$4,$5,$6,$7)

-- name: q0123
INSERT INTO olympus.timer (id,project_id,run_id,step_id,kind,due_at,created_at) VALUES ($1,$2,$3,$4,$5::olympus.timer_kind,$6,$7)

-- name: q0124
INSERT INTO olympus.timer (id,project_id,run_id,step_id,kind,due_at,created_at) VALUES ($1,$2,$3,$4,'retry',$5,$6)

-- name: q0125
INSERT INTO olympus.tool_call (id,project_id,run_id,step_id,attempt_id,grant_id,fencing_token,request_id,role,operation,repository,request,state,created_at,updated_at) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,'accepted',$13,$13)

-- name: q0126
INSERT INTO olympus.tool_grant (id,project_id,run_id,step_id,attempt_id,role,repository,environments,operations,version,issued_by,issued_at,expires_at) SELECT $1,r.project_id,r.id,$3,$4,$5,$6,$7,$8,r.source_revision,$9,$10,$11 FROM olympus.run r WHERE r.id=$2 RETURNING *

-- name: q0127
INSERT INTO olympus.verification_verdict (id,project_id,run_id,step_id,attempt_id,task_id,analyst_brief_id,brief_revision,base_sha,developer_sha,qa_sha,parent_composed_sha,composed_commit_sha,composed_tree_sha,outcome,runner_environment,checks,qa_check_manifest,evidence_artifact_id,evidence_sha256,created_by,created_at) SELECT $1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,a.id,a.sha256,$20,$21 FROM olympus.artifact a WHERE a.id=$19 AND a.project_id=$2

-- name: q0128
INSERT INTO olympus.workflow_revision (id,project_id,workflow_key,revision,schema_version,graph,graph_sha256,published_by,published_at) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9)

-- name: q0129
INSERT INTO olympus.workflow_revision (id,project_id,workflow_key,revision,schema_version,graph,graph_sha256,published_by,published_at) VALUES ($1,$2,'default',1,1,$3,$4,$5,$6)

-- name: q0130
INSERT INTO outbox (id, project_id, kind, priority, dedupe_key, decision_key, payload, created_at, due_at, available_at) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $8, $8) ON CONFLICT DO NOTHING

-- name: q0131
INSERT INTO project_grant (member_id, project_id) VALUES ($1, $2)

-- name: q0132
INSERT INTO project_grant (member_id, project_id) VALUES ('00000000-0000-0000-0000-000000000003', $1)

-- name: q0133
INSERT INTO project_grant(member_id,project_id) VALUES ($1,$2) ON CONFLICT (member_id,project_id) DO UPDATE SET revoked_at=NULL

-- name: q0134
INSERT INTO session (id, token_hash, member_id, csrf_token, auth_time, expires_at) VALUES ($1, $2, $3, $4, now(), now() + interval '1 hour')

-- name: q0135
INSERT INTO session (id, token_hash, member_id, csrf_token, auth_time, expires_at) VALUES ($1, decode('7a16f44e82f892c5db994ff1fe2c468656ad31af77ebe04b1d02be3bf8d4cc8e','hex'), $2, 'csrf-fixture', now(), now() + interval '1 hour') ON CONFLICT (token_hash) DO UPDATE SET member_id = EXCLUDED.member_id

-- name: q0136
INSERT INTO session (id, token_hash, member_id, csrf_token, auth_time, expires_at) VALUES ($1, sha256($2::bytea), $3, 'csrf-fixture', now(), now() + interval '1 hour')

-- name: q0137
INSERT INTO session (id, token_hash, member_id, csrf_token, auth_time, expires_at) VALUES ('00000000-0000-0000-0000-000000000002', decode('7a16f44e82f892c5db994ff1fe2c468656ad31af77ebe04b1d02be3bf8d4cc8e','hex'), '00000000-0000-0000-0000-000000000001', 'csrf-fixture', now(), now() + ($1 * interval '1 second'))

-- name: q0138
INSERT INTO session (id, token_hash, pending_issuer, pending_subject, csrf_token, auth_time, expires_at) VALUES ($1, $2, 'https://issuer.example', $3, 'csrf-fixture', now(), now() + interval '1 hour')

-- name: q0139
INSERT INTO session (id, token_hash, pending_issuer, pending_subject, csrf_token, auth_time, expires_at) VALUES ($1, sha256($2::bytea), 'https://issuer.example', $3, 'csrf-fixture', now(), now() + interval '1 hour')

-- name: q0140
INSERT INTO session(id,token_hash,member_id,pending_issuer,pending_subject,csrf_token,auth_time,created_at,expires_at) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9)

-- name: q0141
INSERT INTO telegram_binding (id, member_id, telegram_user_id, chat_id, telegram_name, state, created_at, updated_at) VALUES ($1, $2, $3, $4, $5, 'pending', $6, $6) ON CONFLICT ((true)) WHERE state IN ('pending','active') DO NOTHING

-- name: q0142
INSERT INTO telegram_link_code (id, member_id, code_hash, created_at, expires_at) VALUES ($1, $2, $3, $4, $5)

-- name: q0143
INSERT INTO telegram_message (id, outbox_id, decision_key, chat_id, message_id, created_at) VALUES ($1, $2, $3, $4, $5, $6) ON CONFLICT (chat_id, message_id) DO NOTHING

-- name: q0144
INSERT INTO telegram_update (update_id, processed_at) VALUES ($1, $2) ON CONFLICT (update_id) DO UPDATE SET processed_at = excluded.processed_at

-- name: q0145
INSERT INTO webhook_delivery(source,delivery_id,event,payload_sha256) VALUES ('github',$1,$2,$3) ON CONFLICT DO NOTHING

-- name: q0146
SELECT ($1::timestamptz AT TIME ZONE $2)::date, ($1::timestamptz AT TIME ZONE $2)::time

-- name: q0147
SELECT ($1::timestamptz AT TIME ZONE $2)::time

-- name: q0148
SELECT (COALESCE(max(substring(task_key FROM 3)::numeric),0)+1)::text FROM olympus.task WHERE project_id=$1 AND task_key ~ '^T-[0-9]+$'

-- name: q0149
SELECT (SELECT count(*) FROM olympus.execution_history WHERE event_name = 'workflow.run.succeeded' AND occurred_at >= $1 AND occurred_at < $2) AS finished, count(*) FILTER (WHERE kind = 'quota_parked') AS parked, count(*) FILTER (WHERE kind = 'blocked_run') AS blocked, count(*) FILTER (WHERE kind IN ('human_decision','production_approval','rollback_approval')) AS pending FROM olympus.decision_inbox_item

-- name: q0150
SELECT (SELECT count(*) FROM olympus.step_receipt), (SELECT count(*) FROM olympus.step_receipt_artifact WHERE artifact_id=$1 AND name='artifact')

-- name: q0151
SELECT * FROM decision_inbox_item WHERE item_id=$1 AND ($2 OR project_id = ANY($3))

-- name: q0152
SELECT * FROM olympus.analyst_brief WHERE run_id=$1 AND project_id=$2 ORDER BY revision DESC LIMIT 1

-- name: q0153
SELECT * FROM olympus.artifact WHERE attempt_id=$1 AND run_id=$2 AND project_id=$3 ORDER BY created_at,id

-- name: q0154
SELECT * FROM olympus.context_pack WHERE id=$1 AND run_id=$2 AND project_id=$3

-- name: q0155
SELECT * FROM olympus.context_pack WHERE run_id=$1 AND project_id=$2 AND source_revision=$3 ORDER BY revision DESC LIMIT 1

-- name: q0156
SELECT * FROM olympus.role_profile_revision WHERE project_id=$1 AND profile_key=$2 ORDER BY revision DESC LIMIT 1

-- name: q0157
SELECT * FROM olympus.tool_grant WHERE attempt_id=$1

-- name: q0158
SELECT * FROM olympus.tool_grant WHERE id=$1

-- name: q0159
SELECT * FROM olympus.verification_verdict WHERE id=$1 AND project_id=$2

-- name: q0160
SELECT * FROM olympus.verification_verdict WHERE run_id=$1 AND analyst_brief_id=$2 AND developer_sha=$3 AND qa_sha=$4 AND outcome<>'environment'

-- name: q0161
SELECT * FROM olympus.verification_verdict WHERE run_id=$1 AND analyst_brief_id=$2 AND developer_sha=$3 AND qa_sha=$4 ORDER BY (outcome='environment'),seq DESC LIMIT 1

-- name: q0162
SELECT * FROM olympus.verification_verdict WHERE run_id=$1 AND project_id=$2 ORDER BY seq DESC

-- name: q0163
SELECT *, count(*) OVER () AS total FROM decision_inbox_item WHERE ($1 OR project_id = ANY($2)) AND ($3 OR kind = ANY($4)) AND ($5::uuid IS NULL OR project_id = $5) ORDER BY since, item_id LIMIT $6

-- name: q0164
SELECT 1 FROM olympus.attempt WHERE id = $1 AND project_id = $2 AND run_id = $3

-- name: q0165
SELECT 1 FROM olympus.project WHERE id=$1 FOR NO KEY UPDATE

-- name: q0166
SELECT 1 FROM olympus.role_profile_revision WHERE id=$1 AND project_id=$2 AND revision=$3

-- name: q0167
SELECT 1 FROM olympus.run WHERE id = $1 AND project_id = $2

-- name: q0168
SELECT 1 FROM olympus.run WHERE id=$1 AND project_id=$2 FOR NO KEY UPDATE

-- name: q0169
SELECT 1 FROM olympus.run WHERE id=$1 AND project_id=$2 FOR UPDATE

-- name: q0170
SELECT 1 FROM olympus.run WHERE id=$1 FOR KEY SHARE

-- name: q0171
SELECT 1 FROM olympus.step WHERE id = $1 AND project_id = $2 AND run_id = $3

-- name: q0172
SELECT 1 FROM olympus.step WHERE id=$1 FOR UPDATE

-- name: q0173
SELECT COALESCE((SELECT h.head_sha FROM olympus.role_branch_head h WHERE h.role_branch_id=b.id ORDER BY h.seq DESC LIMIT 1),b.base_sha) FROM olympus.role_branch b WHERE b.id=$1

-- name: q0174
SELECT COALESCE(max(revision), 0) + 1 FROM olympus.role_profile_revision WHERE project_id=$1 AND profile_key=$2

-- name: q0175
SELECT COALESCE(max(revision),0)+1 FROM olympus.workflow_revision WHERE project_id=$1 AND workflow_key=$2

-- name: q0176
SELECT DISTINCT ON (node_key) id,node_key,status::text AS status FROM olympus.step WHERE run_id=$1 ORDER BY node_key,iteration DESC

-- name: q0177
SELECT DISTINCT ON (node_key) id,node_key,status::text AS status,EXISTS(SELECT 1 FROM olympus.step_receipt r WHERE r.step_id=s.id AND r.outcome='gate_failed') AS gate_failed FROM olympus.step s WHERE run_id=$1 ORDER BY node_key,iteration DESC

-- name: q0178
SELECT DISTINCT ON (node_key) node_key,iteration,status::text FROM olympus.step WHERE run_id=$1 AND node_key = ANY($2) ORDER BY node_key,iteration DESC

-- name: q0179
SELECT DISTINCT s.node_kind::text FROM olympus.step s JOIN olympus.run r ON r.id=s.run_id AND r.project_id=s.project_id WHERE s.status='ready' AND s.available_at <= $1 AND s.node_kind::text = ANY($2) AND r.status='running' AND r.semantics_version = ANY($3)

-- name: q0180
SELECT DISTINCT unnest(supported_semantics) FROM olympus.orchestrator_instance WHERE stopped_at IS NULL AND last_seen_at > $1

-- name: q0181
SELECT EXISTS (SELECT 1 FROM olympus.agent_job WHERE account_id=$1 AND state<>'finished')

-- name: q0182
SELECT EXISTS (SELECT 1 FROM olympus.agent_job WHERE attempt_id=$1 AND $2=ANY(input_artifact_ids))

-- name: q0183
SELECT EXISTS (SELECT 1 FROM olympus.agent_job j JOIN olympus.attempt a ON a.id=j.attempt_id WHERE a.step_id=$1 AND a.fencing_token=$2 AND j.state='finished')

-- name: q0184
SELECT EXISTS (SELECT 1 FROM olympus.finding WHERE attempt_id=$1 AND detail ? 'agent')

-- name: q0185
SELECT EXISTS (SELECT 1 FROM olympus.finding WHERE run_id=$1 AND kind='scope_change_requested' AND detail ? 'agent')

-- name: q0186
SELECT EXISTS (SELECT 1 FROM olympus.finding_link WHERE (run_id=$1 AND title=$2) OR finding_id=$3)

-- name: q0187
SELECT EXISTS (SELECT 1 FROM olympus.job_charge c JOIN olympus.attempt a ON a.id=c.attempt_id LEFT JOIN olympus.attempt_usage u ON u.attempt_id=c.attempt_id WHERE c.run_id=$1 AND c.project_id=$2 AND a.status<>'started' AND u.complete IS NOT TRUE AND NOT EXISTS (SELECT 1 FROM olympus.execution_history h WHERE h.run_id=c.run_id AND h.attempt_id=c.attempt_id AND h.event_name='workflow.step.deferred' AND h.cause='cluster_quota'))

-- name: q0188
SELECT EXISTS (SELECT 1 FROM olympus.project_protected_path WHERE project_id=$1)

-- name: q0189
SELECT EXISTS (SELECT 1 FROM olympus.provider_account WHERE project_id=$1 AND client=$2 AND status='auth_expired')

-- name: q0190
SELECT EXISTS (SELECT 1 FROM olympus.pull_request WHERE run_id=$1 AND role='integration')

-- name: q0191
SELECT EXISTS (SELECT 1 FROM olympus.step WHERE id=$1 AND fencing_token=$2 AND status='claimed' AND lease_expires_at>$3)

-- name: q0192
SELECT EXISTS (SELECT 1 FROM olympus.step WHERE run_id=$1 AND status='claimed')

-- name: q0193
SELECT EXISTS (SELECT 1 FROM olympus.step s JOIN olympus.attempt a ON a.step_id=s.id WHERE s.id=$1 AND s.run_id=$2 AND s.project_id=$3 AND s.fencing_token=$4 AND s.status='claimed' AND s.lease_expires_at>$5 AND a.id=$6 AND a.status='started')

-- name: q0194
SELECT EXISTS (SELECT 1 FROM olympus.tool_call WHERE operation_id=$1 AND state='performing')

-- name: q0195
SELECT EXISTS (SELECT 1 FROM olympus.verification_verdict WHERE id=$1 AND run_id=$2)

-- name: q0196
SELECT EXISTS (SELECT 1 FROM outbox WHERE starts_with(dedupe_key, $1))

-- name: q0197
SELECT EXISTS (SELECT 1 FROM pg_timezone_names WHERE name = $1)

-- name: q0198
SELECT EXISTS (SELECT 1 FROM telegram_update WHERE update_id = $1 AND processed_at > $2)

-- name: q0199
SELECT EXISTS(SELECT 1 FROM olympus.project WHERE id=$1)

-- name: q0200
SELECT EXISTS(SELECT 1 FROM olympus.run WHERE id=$1 AND project_id=$2)

-- name: q0201
SELECT EXISTS(SELECT 1 FROM olympus.step WHERE run_id=$1 AND status='claimed')

-- name: q0202
SELECT EXISTS(SELECT 1 FROM run WHERE id = $1 AND project_id = $2)

-- name: q0203
SELECT LEAST(COALESCE(SUM(input_tokens::numeric+output_tokens::numeric),0),9223372036854775807)::bigint FROM olympus.attempt_usage WHERE run_id=$1 AND project_id=$2

-- name: q0204
SELECT a.id FROM olympus.attempt a JOIN olympus.step s ON s.id=a.step_id WHERE s.run_id=$1

-- name: q0205
SELECT a.id,a.status FROM olympus.agent_job j JOIN olympus.provider_account a ON a.id=j.account_id WHERE j.step_id=$1 AND j.outcome='quota_exhausted' ORDER BY j.finished_at DESC,j.attempt_id DESC LIMIT 1 FOR UPDATE OF a

-- name: q0206
SELECT a.project_id, a.run_id, a.step_id, s.fencing_token, s.status::text AS status, a.fencing_token AS attempt_fencing_token, a.status::text AS attempt_status FROM attempt a JOIN step s ON s.id = a.step_id AND s.project_id = a.project_id WHERE a.id = $1

-- name: q0207
SELECT actor, payload->>'channel' AS channel, occurred_at FROM execution_history WHERE run_id = $1 ORDER BY seq DESC LIMIT 1

-- name: q0208
SELECT actor, payload->>'channel' AS channel, occurred_at FROM execution_history WHERE step_id = $1 ORDER BY seq DESC LIMIT 1

-- name: q0209
SELECT actor, payload->>'channel', cause, occurred_at FROM olympus.execution_history WHERE run_id = $1 AND event_name IN ('workflow.run.paused', 'workflow.run.resumed', 'workflow.run.rerun_started', 'workflow.run.cancel_requested') ORDER BY seq DESC LIMIT 1

-- name: q0210
SELECT attempt_id,run_id,role,brief_id,context_pack_id,source_revision FROM olympus.attempt_input_pin WHERE attempt_id=$1

-- name: q0211
SELECT auth_time FROM session WHERE member_id='00000000-0000-0000-0000-000000000001'

-- name: q0212
SELECT b.id, b.member_id, b.state::text AS state, (m.status = 'active' AND m.role = 'owner') AS active_owner FROM telegram_binding b JOIN member m ON m.id = b.member_id WHERE b.telegram_user_id = $1 AND b.chat_id = $2 AND b.state IN ('pending','active')

-- name: q0213
SELECT b.id,b.project_id,b.run_id,b.role,b.branch,b.base_sha,COALESCE((SELECT h.head_sha FROM olympus.role_branch_head h WHERE h.role_branch_id=b.id ORDER BY h.seq DESC LIMIT 1),b.base_sha) AS head_sha FROM olympus.role_branch b WHERE b.project_id=$1 AND b.run_id=$2 AND b.role=$3

-- name: q0214
SELECT b.id,b.project_id,b.run_id,b.role,b.branch,b.base_sha,COALESCE((SELECT h.head_sha FROM olympus.role_branch_head h WHERE h.role_branch_id=b.id ORDER BY h.seq DESC LIMIT 1),b.base_sha) AS head_sha FROM olympus.role_branch b WHERE b.run_id=$1 AND b.role=$2

-- name: q0215
SELECT b.id,b.revision,c.artifact_id,c.content_sha256 FROM olympus.analyst_brief b JOIN olympus.context_pack c ON c.id=b.context_pack_id AND c.project_id=b.project_id WHERE b.run_id=$1 ORDER BY b.revision DESC LIMIT 1

-- name: q0216
SELECT b.role,b.branch,b.base_sha,(SELECT h.head_sha FROM olympus.role_branch_head h WHERE h.role_branch_id=b.id ORDER BY h.seq DESC LIMIT 1) AS head_sha FROM olympus.role_branch b WHERE b.run_id=$1 AND b.project_id=$2 AND b.role IN ('developer','qa') ORDER BY b.role

-- name: q0217
SELECT branch FROM olympus.role_branch WHERE run_id=$1 AND project_id=$2 AND role=$3

-- name: q0218
SELECT brief_id FROM olympus.attempt_input_pin WHERE run_id=$1 AND role=$2 ORDER BY pinned_at DESC,attempt_id DESC LIMIT 1

-- name: q0219
SELECT c.detail FROM olympus.step_receipt c JOIN olympus.attempt a ON a.id=c.attempt_id WHERE a.status='succeeded' AND c.step_id=(SELECT id FROM olympus.step WHERE run_id=$1 AND node_key='ci' AND status='succeeded' ORDER BY iteration DESC LIMIT 1)

-- name: q0220
SELECT c.id, c.member_id FROM telegram_link_code c JOIN member m ON m.id = c.member_id WHERE c.code_hash = $1 AND c.used_at IS NULL AND c.superseded_at IS NULL AND c.expires_at > $2 AND m.status = 'active' AND m.role = 'owner' FOR UPDATE OF c

-- name: q0221
SELECT c.id,c.project_id,c.run_id,c.step_id,c.attempt_id,c.request,c.created_at,s.node_key,s.iteration,r.source_revision FROM olympus.tool_call c JOIN olympus.step s ON s.id=c.step_id JOIN olympus.run r ON r.id=c.run_id WHERE c.id=$1

-- name: q0222
SELECT c.result->>'sha',c.result->'flagged' FROM olympus.tool_call c LEFT JOIN olympus.operation o ON o.id=c.operation_id WHERE c.run_id=$1 AND c.role=$2 AND c.repository=$3 AND c.operation='git_push' AND c.state='succeeded' ORDER BY coalesce(o.updated_at,c.finished_at) DESC,coalesce(o.id,c.id) DESC LIMIT 1

-- name: q0223
SELECT chat_id, member_id FROM telegram_binding WHERE state = 'active'

-- name: q0224
SELECT checkpoint_date,last_seq,last_hash,row_count,created_at FROM olympus.audit_checkpoint WHERE checkpoint_date=$1

-- name: q0225
SELECT client_version,features,models,probe_source,probed_at FROM olympus.capability_catalogue WHERE client=$1 ORDER BY seq DESC LIMIT 1

-- name: q0226
SELECT composed_commit_sha FROM olympus.verification_verdict WHERE run_id=$1 ORDER BY seq DESC LIMIT 1

-- name: q0227
SELECT confirmed_at, member_id FROM telegram_binding WHERE state = 'active'

-- name: q0228
SELECT count(*) FROM audit_event WHERE event_name = $1

-- name: q0229
SELECT count(*) FROM audit_event WHERE event_name = 'auth.login.rejected'

-- name: q0230
SELECT count(*) FROM audit_event WHERE event_name = 'auth.session.revoked'

-- name: q0231
SELECT count(*) FROM member WHERE role = 'owner' AND status = 'active'

-- name: q0232
SELECT count(*) FROM olympus.decision_inbox_item

-- name: q0233
SELECT count(*) FROM olympus.finding WHERE step_id=$1 AND kind IN ('quota_parked','auth_expired')

-- name: q0234
SELECT count(*) FROM olympus.project

-- name: q0235
SELECT count(*) FROM olympus.step WHERE status = 'claimed' AND node_kind IN ('agent', 'llm', 'operation')

-- name: q0236
SELECT count(*) FROM olympus.task

-- name: q0237
SELECT count(*) FROM olympus.workflow_revision

-- name: q0238
SELECT count(*) FROM run

-- name: q0239
SELECT count(*) FROM session

-- name: q0240
SELECT count(*) FROM session WHERE member_id IS NULL AND pending_issuer = $1 AND pending_subject = 'unknown-subject'

-- name: q0241
SELECT count(*) FROM signal WHERE run_id=$1

-- name: q0242
SELECT count(*) FROM webhook_delivery

-- name: q0243
SELECT count(*) FROM webhook_delivery WHERE delivery_id IN ('untrusted', 'missing-peer')

-- name: q0244
SELECT created_at,LEAST(due_at,COALESCE(fired_at,$3)) FROM olympus.timer WHERE run_id=$1 AND project_id=$2 AND kind='retry'

-- name: q0245
SELECT enumlabel FROM pg_catalog.pg_enum WHERE enumtypid = $1 ORDER BY enumsortorder

-- name: q0246
SELECT envelope_sha256 FROM olympus.attempt_pin WHERE attempt_id=$1

-- name: q0247
SELECT f.kind,f.severity::text AS severity,f.summary,f.detail FROM olympus.finding f JOIN olympus.attempt a ON a.id=f.attempt_id WHERE f.detail ? 'agent' AND a.status='succeeded' AND a.step_id=(SELECT id FROM olympus.step WHERE run_id=$1 AND node_key='oracle_review' AND status='succeeded' ORDER BY iteration DESC LIMIT 1) ORDER BY f.created_at,f.id

-- name: q0248
SELECT fencing_token FROM olympus.step WHERE id = $1

-- name: q0249
SELECT fencing_token, status::text AS status FROM olympus.step WHERE id = $1 FOR UPDATE

-- name: q0250
SELECT fencing_token, status::text AS status, lease_expires_at FROM olympus.step WHERE id = $1 FOR UPDATE

-- name: q0251
SELECT grant_id,fencing_token FROM olympus.tool_call WHERE id=$1

-- name: q0252
SELECT id FROM member WHERE id = $1 FOR NO KEY UPDATE

-- name: q0253
SELECT id FROM member WHERE issuer = $1 AND subject = $2 AND status = 'active'

-- name: q0254
SELECT id FROM olympus.attempt WHERE step_id=$1 AND fencing_token=$2 AND status='started'

-- name: q0255
SELECT id FROM olympus.context_pack WHERE run_id=$1 AND project_id=$2 AND source_revision=$3 ORDER BY revision DESC LIMIT 1

-- name: q0256
SELECT id FROM olympus.execution_grant WHERE project_id=$1 AND revoked_at IS NULL AND expires_at>$2 ORDER BY created_at DESC,id DESC LIMIT 1

-- name: q0257
SELECT id FROM olympus.finding WHERE project_id=$1 AND id = ANY($2)

-- name: q0258
SELECT id FROM olympus.operation WHERE id=$1 AND state IN ('reserved','dispatched','uncertain') AND reconcile_after<=$2 FOR UPDATE SKIP LOCKED

-- name: q0259
SELECT id FROM olympus.project WHERE id=$1

-- name: q0260
SELECT id FROM olympus.project WHERE slug=$1

-- name: q0261
SELECT id FROM olympus.provider_account WHERE project_id=$1 AND client=$2 AND status='active' ORDER BY name

-- name: q0262
SELECT id FROM olympus.provider_account WHERE project_id=$1 AND name=$2 AND secret_ref=$3 AND monthly_fee_usd_micros IS NOT DISTINCT FROM $4

-- name: q0263
SELECT id FROM olympus.run WHERE (status='running' AND NOT semantics_version = ANY($1)) OR (status='blocked' AND status_reason=$2 AND semantics_version = ANY($1)) ORDER BY id

-- name: q0264
SELECT id FROM olympus.run WHERE id=$1 AND project_id=$2 FOR UPDATE

-- name: q0265
SELECT id FROM olympus.run WHERE id=$1 AND status='cancelling' AND cancel_requested_at <= $2 FOR UPDATE SKIP LOCKED

-- name: q0266
SELECT id FROM olympus.run WHERE id=$1 AND status='running' FOR UPDATE SKIP LOCKED

-- name: q0267
SELECT id FROM olympus.run WHERE id=$1 FOR KEY SHARE SKIP LOCKED

-- name: q0268
SELECT id FROM olympus.run WHERE id=$1 FOR UPDATE

-- name: q0269
SELECT id FROM olympus.run WHERE project_id=$1 AND status='blocked' AND status_reason='auth_expired' ORDER BY id

-- name: q0270
SELECT id FROM olympus.run WHERE status='cancelling' AND cancel_requested_at <= $1 ORDER BY id

-- name: q0271
SELECT id FROM olympus.run WHERE task_id=$1 AND status IN ('running','blocked','cancelling')

-- name: q0272
SELECT id FROM olympus.run WHERE task_id=$1 ORDER BY created_at DESC,id DESC LIMIT 1

-- name: q0273
SELECT id FROM olympus.signal WHERE run_id=$1 AND node_key=$2 AND correlation_id=$3 AND ($4::int IS NULL OR iteration=$4) ORDER BY iteration DESC LIMIT 1

-- name: q0274
SELECT id FROM olympus.signal WHERE run_id=$1 AND node_key=$2 AND iteration=$3 AND correlation_id=$4 AND state='received' FOR UPDATE

-- name: q0275
SELECT id FROM olympus.step WHERE id=$1 FOR UPDATE SKIP LOCKED

-- name: q0276
SELECT id FROM olympus.step WHERE run_id = $1 AND status = 'ready' ORDER BY id

-- name: q0277
SELECT id FROM olympus.step WHERE run_id=$1 AND node_key=$2 AND ($3::int IS NULL OR iteration=$3) AND status NOT IN ('succeeded','failed','rejected','cancelled') ORDER BY iteration LIMIT 1

-- name: q0278
SELECT id FROM olympus.step WHERE run_id=$1 AND status='blocked' AND status_reason IN ('quota_exhausted','auth_expired') ORDER BY id FOR UPDATE

-- name: q0279
SELECT id FROM olympus.step WHERE run_id=$1 AND status='claimed' ORDER BY id FOR UPDATE

-- name: q0280
SELECT id FROM olympus.task WHERE project_id=$1 AND id = ANY($2)

-- name: q0281
SELECT id FROM olympus.tool_call WHERE id=$1 AND operation_id=$2 AND state='performing' FOR UPDATE

-- name: q0282
SELECT id FROM olympus.tool_call WHERE id=$1 AND state='performing' AND operation_id IS NULL AND updated_at<=$2 FOR UPDATE SKIP LOCKED

-- name: q0283
SELECT id FROM olympus.tool_call WHERE operation_id=$1 AND state='performing' ORDER BY created_at,id

-- name: q0284
SELECT id, member_id, action::text AS action, target, decision_key, expected_revision, expires_at, used_at, result FROM olympus.bot_action WHERE token_hash = $1

-- name: q0285
SELECT id, member_id, action::text AS action, target, decision_key, expected_revision, expires_at, used_at, result FROM olympus.bot_action WHERE token_hash = $1 FOR UPDATE

-- name: q0286
SELECT id, operation_key, kind, state, request, result FROM olympus.operation WHERE project_id = $1 AND operation_key = $2

-- name: q0287
SELECT id, project_id, run_id, step_id, attempt_id, name, media_type, size_bytes, sha256, created_at FROM olympus.artifact WHERE project_id = $1 AND run_id = $2 ORDER BY created_at, id

-- name: q0288
SELECT id, project_id, run_id, step_id, attempt_id, name, media_type, size_bytes, sha256, created_at, storage_key FROM olympus.artifact WHERE id = $1 AND project_id = $2

-- name: q0289
SELECT id, project_id, storage_key, size_bytes, sha256 FROM olympus.artifact ORDER BY created_at, id

-- name: q0290
SELECT id, revision, graph FROM olympus.workflow_revision WHERE project_id=$1 AND workflow_key=$2 ORDER BY revision DESC LIMIT 1

-- name: q0291
SELECT id, state::text AS state, telegram_user_id, telegram_name, created_at, confirmed_at, revoked_at FROM telegram_binding WHERE id = $1

-- name: q0292
SELECT id, status::text, status_reason FROM olympus.run WHERE task_id = $1 ORDER BY created_at DESC, id DESC LIMIT 1

-- name: q0293
SELECT id,node_key,iteration,status::text AS status,attempt_count FROM step WHERE run_id=$1 AND project_id=$2 ORDER BY node_key,iteration

-- name: q0294
SELECT id,node_key,iteration,status::text AS status,status_reason FROM olympus.step WHERE run_id=$1 ORDER BY id FOR UPDATE

-- name: q0295
SELECT id,operation_key,state::text AS state,expected_resource_revision,dispatch_count,blocked_reason,request,result FROM olympus.operation WHERE id=$1 FOR UPDATE

-- name: q0296
SELECT id,operation_key,state::text AS state,expected_resource_revision,dispatch_count,blocked_reason,request,result FROM olympus.operation WHERE project_id=$1 AND operation_key=$2 FOR UPDATE

-- name: q0297
SELECT id,project_id,run_id,fencing_token,attempt_count,max_attempts FROM olympus.step WHERE id=$1 AND status='claimed' AND lease_expires_at <= $2 FOR UPDATE SKIP LOCKED

-- name: q0298
SELECT id,project_id,run_id,head_sha,base_ref,state,check_state,review_state,provider_updated_at FROM olympus.pull_request WHERE id=$1 AND revision=$2 FOR UPDATE

-- name: q0299
SELECT id,project_id,run_id,head_sha,base_ref,state,check_state,review_state,provider_updated_at FROM olympus.pull_request WHERE lower(repository)=lower($1) AND head_sha=$2 AND state='open' ORDER BY id FOR UPDATE

-- name: q0300
SELECT id,project_id,run_id,head_sha,base_ref,state,check_state,review_state,provider_updated_at FROM olympus.pull_request WHERE lower(repository)=lower($1) AND number=$2 ORDER BY id FOR UPDATE

-- name: q0301
SELECT id,project_id,run_id,node_key,node_kind::text AS node_kind,iteration,status::text AS status,fencing_token,attempt_count,max_attempts,available_at FROM olympus.step WHERE id=$1 FOR UPDATE

-- name: q0302
SELECT id,project_id,run_id,node_key,node_kind::text AS node_kind,iteration,status::text AS status,fencing_token,attempt_count,max_attempts,available_at FROM olympus.step WHERE id=$1 FOR UPDATE NOWAIT

-- name: q0303
SELECT id,project_id,run_id,node_key,node_kind::text AS node_kind,iteration,status::text AS status,fencing_token,attempt_count,max_attempts,available_at FROM olympus.step WHERE id=$1 FOR UPDATE SKIP LOCKED

-- name: q0304
SELECT id,project_id,run_id,step_id,attempt_id,grant_id,fencing_token,request FROM olympus.tool_call WHERE state='accepted' ORDER BY created_at,id LIMIT 1 FOR UPDATE SKIP LOCKED

-- name: q0305
SELECT id,project_id,run_id,step_id,attempt_id,operation,role FROM olympus.tool_call WHERE operation_id=$1 AND state='performing' ORDER BY created_at,id FOR UPDATE

-- name: q0306
SELECT id,queue_position FROM olympus.task WHERE project_id=$1 AND queue_position IS NOT NULL ORDER BY queue_position

-- name: q0307
SELECT id,repository,number,revision FROM olympus.pull_request WHERE reconcile_after<=$1 ORDER BY reconcile_after,id LIMIT $2

-- name: q0308
SELECT id,revision FROM olympus.analyst_brief WHERE run_id=$1 AND project_id=$2 ORDER BY revision DESC LIMIT 1

-- name: q0309
SELECT id,revision FROM olympus.analyst_brief WHERE run_id=$1 ORDER BY revision DESC LIMIT 1

-- name: q0310
SELECT id,revision,EXISTS (SELECT 1 FROM olympus.analyst_brief WHERE run_id=$1 AND id=$2) FROM olympus.analyst_brief WHERE run_id=$1 ORDER BY revision DESC LIMIT 1

-- name: q0311
SELECT id,run_id,project_id,node_key,node_kind::text AS node_kind,iteration FROM olympus.step WHERE id=$1 AND status='ready' AND available_at <= $2 AND node_kind::text = ANY($3) FOR UPDATE SKIP LOCKED

-- name: q0312
SELECT id,run_id,step_id FROM olympus.timer WHERE state='pending' AND due_at <= $1 ORDER BY due_at,id LIMIT $2

-- name: q0313
SELECT id,run_id,step_id FROM olympus.tool_call WHERE state='performing' AND operation_id IS NULL AND updated_at<=$1 ORDER BY created_at,id LIMIT $2

-- name: q0314
SELECT id,run_id,verdict_id,reviewer_attempt_id,approved,rationale FROM olympus.qa_check_review WHERE verdict_id=$1

-- name: q0315
SELECT id,source_revision FROM olympus.context_pack WHERE id=$1 AND project_id=$2

-- name: q0316
SELECT id,state,request FROM olympus.tool_call WHERE attempt_id=$1 AND request_id=$2

-- name: q0317
SELECT id,status FROM olympus.provider_account WHERE project_id=$1 AND name=$2 FOR UPDATE

-- name: q0318
SELECT id,status::text AS status FROM olympus.step WHERE run_id=$1 AND status IN ('pending','ready','waiting','blocked') ORDER BY id FOR UPDATE

-- name: q0319
SELECT id,status::text FROM member WHERE issuer=$1 AND subject=$2

-- name: q0320
SELECT j.attempt_id,j.project_id,j.run_id,j.step_id,j.job_name,j.operation_key,a.secret_ref,j.egress_revision,j.state,j.created_at FROM olympus.agent_job j JOIN olympus.provider_account a ON a.id=j.account_id JOIN olympus.attempt t ON t.id=j.attempt_id WHERE j.state<>'finished' AND t.status<>'started' ORDER BY j.created_at,j.attempt_id

-- name: q0321
SELECT j.attempt_id,j.project_id,j.run_id,j.step_id,j.job_name,j.operation_key,a.secret_ref,j.egress_revision,j.state,j.created_at FROM olympus.agent_job j JOIN olympus.provider_account a ON a.id=j.account_id WHERE j.attempt_id=$1

-- name: q0322
SELECT j.attempt_id,j.project_id,j.run_id,j.step_id,j.job_name,j.operation_key,a.secret_ref,j.egress_revision,j.state,j.created_at FROM olympus.agent_job j JOIN olympus.provider_account a ON a.id=j.account_id WHERE j.step_id=$1 AND j.state<>'finished' ORDER BY j.created_at,j.attempt_id LIMIT 1

-- name: q0323
SELECT j.outcome,a.status,a.quota_reset_at FROM olympus.agent_job j JOIN olympus.provider_account a ON a.id=j.account_id WHERE j.step_id=$1 ORDER BY j.created_at DESC,j.attempt_id DESC LIMIT 1

-- name: q0324
SELECT j.role,a.billing_mode FROM olympus.agent_job j JOIN olympus.provider_account a ON a.id=j.account_id WHERE j.attempt_id=$1 AND j.project_id=$2

-- name: q0325
SELECT json_build_object('id',a.id,'step_id',a.step_id,'node_key',s.node_key,'attempt_no',a.attempt_no,'iteration',a.iteration,'status',a.status,'failure_class',a.failure_class,'worker_id',a.worker_id,'started_at',a.started_at,'finished_at',a.finished_at) FROM attempt a JOIN step s ON s.id=a.step_id AND s.project_id=a.project_id WHERE a.run_id=$1 AND a.project_id=$2 ORDER BY a.started_at, a.id

-- name: q0326
SELECT json_build_object('id',id,'node_key',node_key,'node_kind',node_kind,'iteration',iteration,'status',status,'status_reason',status_reason) FROM step WHERE run_id=$1 AND project_id=$2 ORDER BY created_at,id

-- name: q0327
SELECT json_build_object('id',id,'slug',slug,'name',name) FROM project WHERE ($1 OR id = ANY($2)) ORDER BY slug

-- name: q0328
SELECT json_build_object('id',r.id,'project_id',r.project_id,'task_id',r.task_id,'task_revision',r.task_revision,'workflow_key',w.workflow_key,'workflow_revision',w.revision,'workflow_revision_id',r.workflow_revision_id,'source_revision',r.source_revision,'semantics_version',r.semantics_version,'status',r.status,'status_reason',r.status_reason,'created_at',r.created_at,'updated_at',r.updated_at) FROM run r JOIN workflow_revision w ON w.id=r.workflow_revision_id WHERE r.id=$1 AND r.project_id=$2

-- name: q0329
SELECT kind, decision_key, attempts, state, resolved_at IS NOT NULL AS resolved FROM outbox WHERE id = $1 FOR UPDATE

-- name: q0330
SELECT kind, task_key, since FROM olympus.decision_inbox_item ORDER BY since, item_id LIMIT $1

-- name: q0331
SELECT kind::text AS kind FROM olympus.timer WHERE id=$1 AND state='pending' AND due_at <= $2 FOR UPDATE SKIP LOCKED

-- name: q0332
SELECT kind::text AS kind,source,payload FROM olympus.signal WHERE id=$1 FOR UPDATE

-- name: q0333
SELECT last_seq,last_hash,row_count FROM olympus.audit_checkpoint WHERE checkpoint_date=$1

-- name: q0334
SELECT lifecycle::text AS lifecycle,revision,brief FROM olympus.task WHERE id=$1 AND project_id=$2 FOR NO KEY UPDATE

-- name: q0335
SELECT locale, timezone, quiet_start, quiet_end, digest_time FROM olympus.owner_preference WHERE member_id = $1

-- name: q0336
SELECT m.message_id FROM telegram_message m JOIN outbox o ON o.id = m.outbox_id WHERE o.resolved_at IS NOT NULL AND m.decision_key = $1 AND m.chat_id = $2 AND m.resolved_at IS NULL ORDER BY m.message_id

-- name: q0337
SELECT max(created_at) FROM outbox WHERE kind = 'digest'

-- name: q0338
SELECT max(iteration) FROM olympus.step WHERE run_id=$1 AND node_key=$2

-- name: q0339
SELECT max(revision) FROM olympus.context_pack WHERE run_id=$1 AND project_id=$2

-- name: q0340
SELECT max(revision) FROM olympus.egress_allowlist_revision WHERE project_id=$1 AND role=$2

-- name: q0341
SELECT max_active FROM olympus.capacity WHERE scope = 'agent_jobs'

-- name: q0342
SELECT max_active FROM olympus.capacity WHERE scope = 'agent_jobs' FOR UPDATE

-- name: q0343
SELECT min(quota_reset_at) FROM olympus.provider_account WHERE project_id=$1 AND status='active' AND quota_reset_at>$2

-- name: q0344
SELECT monthly_fee_usd_micros FROM olympus.provider_account WHERE id=$1

-- name: q0345
SELECT n.id FROM unnest($1::uuid[]) WITH ORDINALITY AS n(id,at) LEFT JOIN olympus.run r ON r.id=n.id WHERE r.id IS NULL OR r.finished_at<=$2 ORDER BY n.at

-- name: q0346
SELECT n.name FROM unnest($1::text[]) WITH ORDINALITY AS n(name,at) WHERE NOT EXISTS (SELECT 1 FROM olympus.agent_job j WHERE j.job_name=n.name AND (j.state<>'finished' OR j.outcome<>ALL($2))) ORDER BY n.at

-- name: q0347
SELECT node_key, status::text FROM olympus.step WHERE run_id = $1 AND status IN ('claimed','waiting','ready','blocked') ORDER BY updated_at DESC, iteration DESC, id DESC LIMIT 1

-- name: q0348
SELECT number,repository FROM olympus.pull_request WHERE run_id=$1 AND role=$2

-- name: q0349
SELECT o.id, o.priority, o.payload, o.decision_key FROM outbox o WHERE o.state = 'pending' AND o.available_at <= $1 AND (o.claimed_until IS NULL OR o.claimed_until <= $1) AND NOT (o.kind = 'decision_resolved' AND EXISTS (SELECT 1 FROM outbox p WHERE p.decision_key = o.decision_key AND p.id <> o.id AND p.state = 'pending' AND p.resolved_at IS NOT NULL AND p.created_at <= o.created_at)) AND NOT ($3 AND o.priority = 'low' AND o.kind <> 'incident') ORDER BY (o.priority = 'high') DESC, o.created_at, o.id LIMIT $2 FOR UPDATE OF o SKIP LOCKED

-- name: q0350
SELECT o.id,o.run_id,o.step_id FROM olympus.operation o WHERE o.state IN ('reserved','dispatched','uncertain') AND o.reconcile_after<=$1 AND EXISTS (SELECT 1 FROM olympus.tool_call c WHERE c.operation_id=o.id AND c.state='performing') ORDER BY o.reconcile_after,o.id LIMIT $2

-- name: q0351
SELECT occurred_at, action, update_id FROM (SELECT seq, occurred_at, payload->>'action' AS action, (payload->>'update_id')::bigint AS update_id FROM olympus.audit_event WHERE event_name = 'telegram.action.applied' AND payload->>'run_id' = $1 AND payload->>'outcome' = 'applied' AND payload->>'action' IN ('pause_run', 'resume_run', 'rerun_step', 'cancel_run') ORDER BY seq DESC LIMIT $2) newest ORDER BY seq

-- name: q0352
SELECT oid::regtype::text, typtype, typcategory, typrelid, typelem, typbasetype FROM pg_catalog.pg_type WHERE oid = $1

-- name: q0353
SELECT operation_id FROM olympus.tool_call WHERE id=$1

-- name: q0354
SELECT p.slug,b.id,b.project_id,b.run_id,b.role,b.branch,b.base_sha,COALESCE((SELECT h.head_sha FROM olympus.role_branch_head h WHERE h.role_branch_id=b.id ORDER BY h.seq DESC LIMIT 1),b.base_sha) AS head_sha FROM olympus.role_branch b JOIN olympus.project p ON p.id=b.project_id WHERE b.run_id=$1 ORDER BY b.role

-- name: q0355
SELECT p.slug,r.task_id,t.task_key,r.source_revision FROM olympus.run r JOIN olympus.task t ON t.id=r.task_id AND t.project_id=r.project_id JOIN olympus.project p ON p.id=r.project_id WHERE r.project_id=$1 AND r.id=$2

-- name: q0356
SELECT p.slug,r.task_id,t.task_key,r.task_revision,r.task_snapshot,r.source_revision,r.created_at,(r.budget->>'max_wall_clock_ms')::bigint AS max_wall_clock_ms,w.graph,s.max_attempts,repo.repository,repo.ci_workflow FROM olympus.run r JOIN olympus.project p ON p.id=r.project_id JOIN olympus.task t ON t.id=r.task_id AND t.project_id=r.project_id JOIN olympus.workflow_revision w ON w.id=r.workflow_revision_id JOIN olympus.step s ON s.run_id=r.id AND s.id=$3 LEFT JOIN olympus.project_repository repo ON repo.project_id=r.project_id WHERE r.id=$1 AND r.project_id=$2

-- name: q0357
SELECT p.slug,t.task_key,r.source_revision FROM olympus.run r JOIN olympus.task t ON t.id=r.task_id AND t.project_id=r.project_id JOIN olympus.project p ON p.id=r.project_id WHERE r.project_id=$1 AND r.id=$2

-- name: q0358
SELECT pattern FROM olympus.project_protected_path WHERE project_id=$1 ORDER BY pattern COLLATE "C"

-- name: q0359
SELECT payload FROM audit_event WHERE event_name = 'auth.member.role_changed'

-- name: q0360
SELECT pending_issuer, pending_subject FROM session WHERE token_hash=$1 AND member_id IS NULL AND revoked_at IS NULL AND expires_at>$2 FOR UPDATE

-- name: q0361
SELECT pg_advisory_xact_lock(7283001)

-- name: q0362
SELECT pg_advisory_xact_lock(hashtextextended($1, 0))

-- name: q0363
SELECT pg_advisory_xact_lock(hashtextextended($1,0))

-- name: q0364
SELECT previous_max_active, paused_at FROM olympus.owner_pause WHERE scope = 'agent_jobs' AND active

-- name: q0365
SELECT project_id FROM olympus.run WHERE id=$1 AND status='blocked' AND status_reason='auth_expired' FOR UPDATE

-- name: q0366
SELECT project_id FROM project_grant WHERE member_id=$1 AND revoked_at IS NULL

-- name: q0367
SELECT project_id FROM project_grant WHERE member_id=$1 AND revoked_at IS NULL ORDER BY project_id

-- name: q0368
SELECT project_id, id FROM olympus.run WHERE created_at >= $1 AND created_at < $2

-- name: q0369
SELECT project_id, id FROM olympus.task WHERE task_key = $1 ORDER BY updated_at DESC, id LIMIT 1

-- name: q0370
SELECT project_id, node_key FROM olympus.decision_inbox_item WHERE item_id = $1

-- name: q0371
SELECT project_id, status::text AS status, status_reason FROM olympus.run WHERE id = $1 FOR UPDATE

-- name: q0372
SELECT project_id, status::text AS status, status_reason, semantics_version FROM olympus.run WHERE id=$1 FOR UPDATE SKIP LOCKED

-- name: q0373
SELECT project_id,account_id,run_id,role,state,created_at FROM olympus.agent_job WHERE attempt_id=$1 AND state<>'finished' FOR UPDATE

-- name: q0374
SELECT project_id,namespace,roles,expires_at,revoked_at FROM olympus.execution_grant WHERE id=$1

-- name: q0375
SELECT r.id, r.project_id, t.task_key, r.status::text AS status, r.status_reason, s.node_key FROM olympus.run r JOIN olympus.task t ON t.id = r.task_id AND t.project_id = r.project_id LEFT JOIN LATERAL (SELECT st.node_key FROM olympus.step st WHERE st.run_id = r.id AND st.status IN ('claimed','waiting','ready','blocked') ORDER BY st.updated_at DESC, st.iteration DESC, st.id DESC LIMIT 1) s ON true WHERE r.id = $1

-- name: q0376
SELECT r.id, r.project_id, t.task_key, r.status::text AS status, r.status_reason, s.node_key FROM olympus.run r JOIN olympus.task t ON t.id = r.task_id AND t.project_id = r.project_id LEFT JOIN LATERAL (SELECT st.node_key FROM olympus.step st WHERE st.run_id = r.id AND st.status IN ('claimed','waiting','ready','blocked') ORDER BY st.updated_at DESC, st.iteration DESC, st.id DESC LIMIT 1) s ON true WHERE r.status IN ('running','blocked','cancelling') ORDER BY r.updated_at DESC, r.id LIMIT $1

-- name: q0377
SELECT r.id,r.outcome::text AS outcome,r.failure_class FROM olympus.step_receipt r JOIN olympus.attempt a ON a.id=r.attempt_id WHERE a.step_id=$1 AND a.fencing_token=$2

-- name: q0378
SELECT r.id,r.task_id,r.status::text AS status,r.status_reason,w.workflow_key,w.revision,r.semantics_version,r.updated_at,w.graph FROM run r JOIN workflow_revision w ON w.id=r.workflow_revision_id WHERE r.id=$1 AND r.project_id=$2

-- name: q0379
SELECT r.project_id, r.id, t.task_key FROM olympus.run r JOIN olympus.task t ON t.id = r.task_id AND t.project_id = r.project_id WHERE r.created_at > $1 ORDER BY r.created_at DESC, r.id LIMIT $2

-- name: q0380
SELECT r.project_id,w.graph FROM olympus.run r JOIN olympus.workflow_revision w ON w.id=r.workflow_revision_id WHERE r.id=$1 FOR UPDATE OF r

-- name: q0381
SELECT r.role,r.budget FROM olympus.attempt_pin p JOIN olympus.role_profile_revision r ON r.id=p.profile_id AND r.project_id=p.project_id AND r.revision=p.profile_revision WHERE p.attempt_id=$1 AND p.project_id=$2

-- name: q0382
SELECT r.status = 'cancelling' FROM olympus.run r JOIN olympus.step s ON s.run_id=r.id WHERE s.id=$1

-- name: q0383
SELECT r.task_id,COALESCE(c.role,u.role) AS role,c.attempt_id IS NOT NULL OR u.billing_mode='subscription' AS has_job,COALESCE(u.complete,false) AS complete,u.input_tokens,u.output_tokens,u.estimate_usd_micros,u.pricing_revision,c.share_usd_micros FROM (SELECT attempt_id,run_id,project_id FROM olympus.job_charge UNION SELECT attempt_id,run_id,project_id FROM olympus.attempt_usage) a JOIN olympus.run r ON r.id=a.run_id AND r.project_id=a.project_id LEFT JOIN olympus.job_charge c ON c.attempt_id=a.attempt_id LEFT JOIN olympus.attempt_usage u ON u.attempt_id=a.attempt_id WHERE a.project_id=$1 AND ($2::uuid IS NULL OR a.run_id=$2) AND ($3::uuid[] IS NULL OR r.task_id=ANY($3)) AND NOT EXISTS (SELECT 1 FROM olympus.execution_history h WHERE h.run_id=a.run_id AND h.attempt_id=a.attempt_id AND h.event_name='workflow.step.deferred' AND h.cause='cluster_quota')

-- name: q0384
SELECT request->'operation'->>'head_sha' FROM olympus.tool_call WHERE run_id=$1 AND role='integration' AND operation='git_push' AND state IN ('accepted','performing')

-- name: q0385
SELECT request_hash,response FROM olympus.request_key WHERE project_id=$1 AND scope='run.start' AND key=$2

-- name: q0386
SELECT revision, lifecycle::text AS lifecycle, to_jsonb(t) AS snapshot FROM olympus.task t WHERE id=$1 AND project_id=$2 FOR NO KEY UPDATE

-- name: q0387
SELECT revision,graph_sha256 FROM olympus.workflow_revision WHERE project_id=$1 AND workflow_key=$2 ORDER BY revision DESC LIMIT 1

-- name: q0388
SELECT revision,models FROM olympus.pricing_revision WHERE project_id=$1 ORDER BY revision DESC LIMIT 1

-- name: q0389
SELECT revoked_at IS NOT NULL FROM project_grant WHERE member_id = '00000000-0000-0000-0000-000000000003' AND project_id = $1

-- name: q0390
SELECT revoked_at IS NULL FROM project_grant WHERE member_id = '00000000-0000-0000-0000-000000000003' AND project_id = $1

-- name: q0391
SELECT role,number,url FROM olympus.pull_request WHERE project_id=$1 AND run_id=$2 ORDER BY number

-- name: q0392
SELECT role::text FROM member WHERE id=$1

-- name: q0393
SELECT role::text FROM member WHERE id=$1 FOR UPDATE

-- name: q0394
SELECT route,category FROM olympus.rework_decision WHERE gate_step_id=$1

-- name: q0395
SELECT run_id FROM olympus.role_branch WHERE project_id=$1 AND branch=$2

-- name: q0396
SELECT run_id FROM olympus.step WHERE id=$1

-- name: q0397
SELECT s.attempt_count,s.max_attempts,s.available_at,w.graph FROM olympus.step s JOIN olympus.run r ON r.id=s.run_id JOIN olympus.workflow_revision w ON w.id=r.workflow_revision_id WHERE s.id=$1

-- name: q0398
SELECT s.id,s.csrf_token,s.auth_time,s.expires_at,s.pending_issuer,s.pending_subject,m.id AS member_id,m.display_name,m.role::text AS role,m.status='active' AS active FROM session s LEFT JOIN member m ON m.id=s.member_id WHERE s.token_hash=$1 AND s.revoked_at IS NULL AND s.expires_at>$2

-- name: q0399
SELECT s.id,s.run_id FROM olympus.step s JOIN olympus.run r ON r.id=s.run_id AND r.project_id=s.project_id WHERE s.status='ready' AND s.available_at <= $1 AND s.node_kind::text = ANY($2) AND r.status='running' AND r.semantics_version = ANY($3) ORDER BY s.available_at,s.id LIMIT 100

-- name: q0400
SELECT s.id,s.run_id FROM olympus.step s JOIN olympus.run r ON r.id=s.run_id WHERE s.status='claimed' AND s.lease_expires_at <= $1 ORDER BY (r.status<>'running'),s.lease_expires_at,s.id LIMIT $2

-- name: q0401
SELECT s.node_key,s.iteration,r.source_revision, s.status='claimed' AND s.fencing_token=$2 AND s.lease_expires_at>$3 AND a.status='started' AS live FROM olympus.step s JOIN olympus.run r ON r.id=s.run_id JOIN olympus.attempt a ON a.id=$4 AND a.step_id=s.id WHERE s.id=$1

-- name: q0402
SELECT s.project_id FROM olympus.attempt a JOIN olympus.step s ON s.id=a.step_id WHERE a.id=$1 AND s.run_id=$2 AND s.node_key='oracle_review' AND a.status IN ('started','succeeded')

-- name: q0403
SELECT s.run_id,s.id,s.node_key,s.iteration,s.wait_started_at,w.graph FROM olympus.step s JOIN olympus.run r ON r.id=s.run_id JOIN olympus.workflow_revision w ON w.id=r.workflow_revision_id WHERE s.project_id=$1 AND s.node_kind='human' AND s.status='waiting' ORDER BY s.wait_started_at,s.id

-- name: q0404
SELECT s.status::text,d.status::text FROM olympus.step s JOIN olympus.step d ON d.run_id=s.run_id AND d.node_key='deploy' WHERE s.id=$1

-- name: q0405
SELECT secret_ref,quota_reset_at FROM olympus.provider_account WHERE id=$1 AND status='active' FOR UPDATE

-- name: q0406
SELECT seq,row_hash,prev_hash,olympus.audit_hash(prev_hash,seq,id,project_id,actor,event_name,schema_version,payload,occurred_at) AS calc,lag(row_hash) OVER (ORDER BY seq) AS expected_prev FROM olympus.audit_event WHERE seq <= $1 ORDER BY seq

-- name: q0407
SELECT sha256 FROM olympus.artifact WHERE id=$1 AND project_id=$2

-- name: q0408
SELECT slug FROM olympus.project WHERE id=$1

-- name: q0409
SELECT source_revision,task_id,task_revision FROM olympus.run WHERE id=$1 AND project_id=$2

-- name: q0410
SELECT state = 'unavailable' AND reason = 'blocked_by_user' FROM telegram_channel_state WHERE scope = 'telegram' AND state = 'unavailable' FOR UPDATE

-- name: q0411
SELECT state = 'unavailable' FROM telegram_channel_state WHERE scope = 'telegram'

-- name: q0412
SELECT state FROM olympus.tool_call WHERE id=$1 FOR UPDATE

-- name: q0413
SELECT state, nonce FROM login_attempt

-- name: q0414
SELECT state, reason, detail FROM telegram_channel_state WHERE scope = 'telegram' FOR UPDATE

-- name: q0415
SELECT state,finished_at FROM olympus.tool_call WHERE id=$1

-- name: q0416
SELECT state,finished_at FROM olympus.tool_call WHERE run_id=$1 AND ($2::uuid IS NULL OR step_id=$2) AND role='integration' AND operation=$3 AND state='succeeded' AND request->'operation'->>'head_sha'=$4 ORDER BY finished_at DESC LIMIT 1

-- name: q0417
SELECT state::text FROM telegram_binding WHERE id = $1 AND member_id = $2 FOR UPDATE

-- name: q0418
SELECT state::text FROM telegram_binding WHERE id = $1 FOR UPDATE

-- name: q0419
SELECT status::text AS status,status_reason,project_id FROM olympus.run WHERE id=$1 FOR UPDATE SKIP LOCKED

-- name: q0420
SELECT status::text FROM olympus.run WHERE id=$1

-- name: q0421
SELECT status::text FROM olympus.run WHERE id=$1 FOR UPDATE

-- name: q0422
SELECT status::text FROM olympus.run WHERE id=$1 FOR UPDATE SKIP LOCKED

-- name: q0423
SELECT status::text FROM olympus.run WHERE task_id=$1 ORDER BY created_at DESC, id DESC LIMIT 1

-- name: q0424
SELECT status::text FROM run WHERE id = $1

-- name: q0425
SELECT status::text FROM step WHERE id = $1

-- name: q0426
SELECT status::text || '@' || (extract(epoch FROM updated_at) * 1000000)::bigint FROM olympus.run WHERE id = $1

-- name: q0427
SELECT status::text,status_reason FROM olympus.run WHERE id=$1

-- name: q0428
SELECT status::text,status_reason FROM olympus.run WHERE id=$1 FOR UPDATE

-- name: q0429
SELECT status::text,status_reason,project_id FROM olympus.run WHERE id=$1 FOR UPDATE

-- name: q0430
SELECT status_reason FROM olympus.step WHERE run_id = $1 AND status = 'blocked' AND status_reason IN ('auth_expired', 'quota_exhausted') ORDER BY (status_reason = 'auth_expired') DESC LIMIT 1

-- name: q0431
SELECT t.id,t.project_id,t.task_key,t.revision,t.title,t.brief,t.lifecycle::text AS lifecycle,t.priority,t.queue_position,t.created_at,t.updated_at,r.id AS run_id,r.status::text AS run_status,r.status_reason AS run_reason,r.workflow_revision, EXISTS(SELECT 1 FROM olympus.step s CROSS JOIN LATERAL jsonb_array_elements(r.graph->'nodes') n WHERE s.run_id=r.id AND s.node_kind='human' AND s.status='waiting' AND n->>'key'=s.node_key AND n->'config'->>'approval_scope'='production') AS awaiting_approval FROM olympus.task t LEFT JOIN LATERAL (SELECT run.id,run.status,run.status_reason,w.revision AS workflow_revision,w.graph FROM olympus.run JOIN olympus.workflow_revision w ON w.id=run.workflow_revision_id WHERE run.task_id=t.id AND run.project_id=t.project_id ORDER BY run.created_at DESC,run.id DESC LIMIT 1) r ON true WHERE t.project_id=$1 AND ($2::uuid IS NULL OR t.id=$2)

-- name: q0432
SELECT t.task_key FROM olympus.run r JOIN olympus.task t ON t.id=r.task_id AND t.project_id=r.project_id WHERE r.id=$1 AND r.project_id=$2

-- name: q0433
SELECT t.task_key, (SELECT min(tm.due_at) FROM olympus.timer tm WHERE tm.run_id = r.id AND tm.kind = 'retry' AND tm.state = 'pending') AS resumes_at FROM olympus.run r JOIN olympus.task t ON t.id = r.task_id AND t.project_id = r.project_id WHERE r.status = 'blocked' AND r.status_reason = 'quota_exhausted' ORDER BY r.updated_at DESC, r.id LIMIT $1

-- name: q0434
SELECT task_id FROM olympus.run WHERE id=$1 AND project_id=$2

-- name: q0435
SELECT to_char(occurred_at AT TIME ZONE $3, 'HH24:MI') || ' ' || coalesce(payload->>'command', payload->>'action') || ' ' || coalesce(payload->>'target', left(payload->>'run_id', 8), '-') || ' ' || (payload->>'outcome') FROM olympus.audit_event WHERE event_name IN ('telegram.command.executed','telegram.action.applied') AND occurred_at >= $1 AND occurred_at < $2 ORDER BY seq

-- name: q0436
SELECT translate(encode(substring(uuid_send(gen_random_uuid()) || uuid_send(gen_random_uuid()) FROM 1 FOR 24), 'base64'), '+/', '-_')

-- name: q0437
SELECT w.graph FROM olympus.run r JOIN olympus.workflow_revision w ON w.id=r.workflow_revision_id WHERE r.id=$1

-- name: q0438
SELECT w.graph FROM olympus.run r JOIN olympus.workflow_revision w ON w.id=r.workflow_revision_id WHERE r.id=$1 AND r.project_id=$2

-- name: q0439
SELECT w.graph FROM run r JOIN workflow_revision w ON w.id=r.workflow_revision_id WHERE r.id=$1 AND r.project_id=$2

-- name: q0440
SELECT workflow_revision_id,semantics_version FROM olympus.run WHERE id=$1

-- name: q0441
UPDATE login_attempt SET consumed_at=$2 WHERE state=$1 AND consumed_at IS NULL AND expires_at>$2 RETURNING nonce,code_verifier,return_to

-- name: q0442
UPDATE member SET status = 'revoked', revoked_at = now() WHERE id = '00000000-0000-0000-0000-000000000001'

-- name: q0443
UPDATE member SET status='revoked',revoked_at=$2,updated_at=$2 WHERE id=$1 AND role='observer'

-- name: q0444
UPDATE olympus.agent_job SET state=$2,updated_at=$3 WHERE attempt_id=$1 AND state<>'finished'

-- name: q0445
UPDATE olympus.agent_job SET state='finished',outcome=$2,finished_at=$3,updated_at=$3 WHERE attempt_id=$1

-- name: q0446
UPDATE olympus.analyst_brief SET id = id

-- name: q0447
UPDATE olympus.analyst_brief SET project_id = project_id

-- name: q0448
UPDATE olympus.approval SET id = id

-- name: q0449
UPDATE olympus.artifact SET id = id

-- name: q0450
UPDATE olympus.artifact SET name = 'other' WHERE id = $1

-- name: q0451
UPDATE olympus.artifact SET name = 'x' WHERE id = $1

-- name: q0452
UPDATE olympus.attempt SET lease_expires_at = $3 WHERE step_id = $1 AND fencing_token = $2 AND status = 'started'

-- name: q0453
UPDATE olympus.attempt SET status = $3::olympus.attempt_status, finished_at = $4 WHERE step_id = $1 AND fencing_token = $2 AND status = 'started'

-- name: q0454
UPDATE olympus.attempt SET status='abandoned',finished_at=$2 WHERE id=$1 AND status='started'

-- name: q0455
UPDATE olympus.attempt SET status='abandoned',finished_at=$3 WHERE step_id=$1 AND fencing_token=$2 AND status='started' RETURNING id

-- name: q0456
UPDATE olympus.attempt SET status='cancelled',finished_at=$2 WHERE step_id=$1 AND status='started'

-- name: q0457
UPDATE olympus.attempt SET status='cancelled',finished_at=$2 WHERE step_id=$1 AND status='suspended'

-- name: q0458
UPDATE olympus.attempt SET status='failed',failure_class='permanent',finished_at=$2 WHERE step_id=$1 AND status='suspended'

-- name: q0459
UPDATE olympus.attempt SET status='suspended',finished_at=$2,lease_expires_at=NULL WHERE id=$1 AND status='started'

-- name: q0460
UPDATE olympus.attempt_client_record SET attempt_id = attempt_id

-- name: q0461
UPDATE olympus.attempt_input_pin SET attempt_id = attempt_id

-- name: q0462
UPDATE olympus.attempt_input_pin SET project_id = project_id

-- name: q0463
UPDATE olympus.attempt_pin SET attempt_id = attempt_id

-- name: q0464
UPDATE olympus.attempt_usage SET attempt_id = attempt_id

-- name: q0465
UPDATE olympus.audit_checkpoint SET checkpoint_date = checkpoint_date

-- name: q0466
UPDATE olympus.audit_event SET id = id

-- name: q0467
UPDATE olympus.bot_action SET result = $2 WHERE id = $1

-- name: q0468
UPDATE olympus.bot_action SET used_at = $2, used_by_update = $3, result = $4 WHERE id = $1 AND used_at IS NULL

-- name: q0469
UPDATE olympus.capability_catalogue SET id = id

-- name: q0470
UPDATE olympus.capacity SET max_active = $1, updated_by = $2, updated_at = $3 WHERE scope = 'agent_jobs'

-- name: q0471
UPDATE olympus.context_pack SET id = id

-- name: q0472
UPDATE olympus.context_pack SET project_id = project_id

-- name: q0473
UPDATE olympus.egress_allowlist_revision SET id = id

-- name: q0474
UPDATE olympus.execution_grant SET revoked_at=$3 WHERE id=$1 AND project_id=$2 AND revoked_at IS NULL AND expires_at>$3

-- name: q0475
UPDATE olympus.execution_history SET id = id

-- name: q0476
UPDATE olympus.finding SET id = id

-- name: q0477
UPDATE olympus.finding_link SET finding_id = finding_id

-- name: q0478
UPDATE olympus.finding_link SET run_id = run_id

-- name: q0479
UPDATE olympus.job_charge SET attempt_id = attempt_id

-- name: q0480
UPDATE olympus.operation SET reconcile_after=$2 WHERE id=$1

-- name: q0481
UPDATE olympus.operation SET reconcile_after=$2,updated_at=$3 WHERE id=$1

-- name: q0482
UPDATE olympus.operation SET state='confirmed',result=$2,updated_at=$3 WHERE id=$1

-- name: q0483
UPDATE olympus.operation SET state='dispatched',dispatch_count=dispatch_count+1,dispatched_at=$2,reconcile_after=$3,updated_at=$2 WHERE id=$1

-- name: q0484
UPDATE olympus.operation SET state='failed',blocked_reason=$2,result=$3,updated_at=$4 WHERE id=$1

-- name: q0485
UPDATE olympus.operation SET state='reserved',dispatch_count=0,request=$2,step_id=$3,kind=$4,expected_resource_revision=$5,reconcile_after=$6,updated_at=$7,result=NULL,dispatched_at=NULL,unverifiable_reported=false WHERE id=$1

-- name: q0486
UPDATE olympus.operation SET state='uncertain',reconcile_after=$2,updated_at=$3 WHERE id=$1

-- name: q0487
UPDATE olympus.operation SET unverifiable_reported=true WHERE id=$1 AND NOT unverifiable_reported

-- name: q0488
UPDATE olympus.operation o SET state=$2::olympus.operation_state,result=$3,updated_at=$4 WHERE step_id=$1 AND state='reserved' AND reconcile_after IS NULL AND NOT EXISTS (SELECT 1 FROM olympus.tool_call c WHERE c.operation_id=o.id)

-- name: q0489
UPDATE olympus.orchestrator_instance SET stopped_at = $2 WHERE worker_id = $1

-- name: q0490
UPDATE olympus.owner_pause SET active = false, resumed_at = $1 WHERE scope = 'agent_jobs' AND active

-- name: q0491
UPDATE olympus.pricing_revision SET id = id

-- name: q0492
UPDATE olympus.project_protected_path SET pattern = '/x/**'

-- name: q0493
UPDATE olympus.project_protected_path SET project_id = project_id

-- name: q0494
UPDATE olympus.provider_account SET quota_reset_at=$2,updated_at=$3 WHERE id=$1

-- name: q0495
UPDATE olympus.provider_account SET status=$2,updated_at=$3 WHERE id=$1

-- name: q0496
UPDATE olympus.provider_account SET status='auth_expired',updated_at=$2 WHERE id=$1 AND status='active'

-- name: q0497
UPDATE olympus.pull_request SET head_sha=$2,base_ref=$3,state=$4,check_state=$5,review_state=$6,provider_updated_at=$7,reconcile_after=$8,revision=revision+1,updated_at=CASE WHEN $9 THEN $10 ELSE updated_at END WHERE id=$1

-- name: q0498
UPDATE olympus.pull_request SET head_sha=$3,flagged_paths=$4,flagged_head_sha=$3,check_state='pending',reconcile_after=$5,updated_at=$5,revision=revision+1 WHERE run_id=$1 AND role=$2 AND repository=$6

-- name: q0499
UPDATE olympus.pull_request SET provider_updated_at=$4,updated_at=$5,revision=revision+1 WHERE run_id=$1 AND role=$2 AND number=$3 AND provider_updated_at<$4

-- name: q0500
UPDATE olympus.pull_request SET reconcile_after=$3,revision=revision+1 WHERE id=$1 AND revision=$2

-- name: q0501
UPDATE olympus.qa_check_review SET id = id

-- name: q0502
UPDATE olympus.qa_check_review SET run_id = run_id

-- name: q0503
UPDATE olympus.request_key SET project_id = project_id

-- name: q0504
UPDATE olympus.rework_decision SET id = id

-- name: q0505
UPDATE olympus.rework_decision SET run_id = run_id

-- name: q0506
UPDATE olympus.role_branch SET base_sha = repeat('b',40)

-- name: q0507
UPDATE olympus.role_branch SET id = id

-- name: q0508
UPDATE olympus.role_branch_head SET files_changed = 9

-- name: q0509
UPDATE olympus.role_branch_head SET id = id

-- name: q0510
UPDATE olympus.role_profile_revision SET id = id

-- name: q0511
UPDATE olympus.run SET status = $2::olympus.run_status, status_reason = $3, updated_at = $4 WHERE id = $1

-- name: q0512
UPDATE olympus.run SET status=$2::olympus.run_status,status_reason=$3,updated_at=$4,finished_at=CASE WHEN $2='failed' THEN $4 ELSE finished_at END WHERE id=$1

-- name: q0513
UPDATE olympus.run SET status='blocked', status_reason=$2, updated_at=$3 WHERE id=$1

-- name: q0514
UPDATE olympus.run SET status='blocked',status_reason=$2,updated_at=$3 WHERE id=$1

-- name: q0515
UPDATE olympus.run SET status='cancelled',finished_at=$2,updated_at=$2 WHERE id=$1

-- name: q0516
UPDATE olympus.run SET status='cancelled',updated_at=$2,finished_at=$2 WHERE id=$1

-- name: q0517
UPDATE olympus.run SET status='cancelling',cancel_requested_at=$2,cancel_reason=$3,updated_at=$2 WHERE id=$1

-- name: q0518
UPDATE olympus.run SET status='failed',status_reason='attempt_ceiling',updated_at=$2,finished_at=$2 WHERE id=$1

-- name: q0519
UPDATE olympus.run SET status='running', status_reason=NULL, updated_at=$2 WHERE id=$1

-- name: q0520
UPDATE olympus.run SET status='running',status_reason=NULL,finished_at=NULL,updated_at=$2 WHERE id=$1

-- name: q0521
UPDATE olympus.run SET status='running',status_reason=NULL,updated_at=$2 WHERE id=$1

-- name: q0522
UPDATE olympus.run SET status='succeeded',updated_at=$2,finished_at=$2 WHERE id=$1

-- name: q0523
UPDATE olympus.signal SET state='consumed',consumed_at=$2,consumed_step_id=$3 WHERE id=$1

-- name: q0524
UPDATE olympus.step SET available_at=$2,finished_at=NULL WHERE id=$1

-- name: q0525
UPDATE olympus.step SET lease_expires_at = $2, updated_at = $3 WHERE id = $1

-- name: q0526
UPDATE olympus.step SET max_attempts=max_attempts+1 WHERE id=$1

-- name: q0527
UPDATE olympus.step SET status = $3::olympus.step_status, finished_at = $4, updated_at = $4, lease_owner = NULL, lease_expires_at = NULL WHERE id = $1 AND fencing_token = $2 AND status = 'claimed'

-- name: q0528
UPDATE olympus.step SET status = 'claimed', fencing_token = fencing_token + 1, lease_owner = $2, lease_expires_at = $3, attempt_count = attempt_count + 1, updated_at = $4 WHERE id = $1 RETURNING fencing_token, attempt_count

-- name: q0529
UPDATE olympus.step SET status=$2::olympus.step_status,finished_at=$3,updated_at=$3 WHERE id=$1

-- name: q0530
UPDATE olympus.step SET status=$2::olympus.step_status,updated_at=$3,finished_at=$3 WHERE id=$1

-- name: q0531
-- types: uuid, timestamptz, text
UPDATE olympus.step SET status=$3::olympus.step_status,available_at=$2,lease_owner=NULL,lease_expires_at=NULL,updated_at=$2,finished_at=CASE WHEN $3='ready' THEN NULL ELSE $2 END WHERE id=$1

-- name: q0532
UPDATE olympus.step SET status='blocked',updated_at=$2 WHERE id=$1

-- name: q0533
UPDATE olympus.step SET status='cancelled',finished_at=$2,updated_at=$2 WHERE id=$1

-- name: q0534
UPDATE olympus.step SET status='cancelled',lease_owner=NULL,lease_expires_at=NULL,finished_at=$2,updated_at=$2 WHERE id=$1

-- name: q0535
UPDATE olympus.step SET status='ready',available_at=$2,lease_owner=NULL,lease_expires_at=NULL,max_attempts=max_attempts+1,updated_at=$3 WHERE id=$1

-- name: q0536
UPDATE olympus.step SET status='ready',available_at=$2,updated_at=$2 WHERE id=$1 AND status='pending'

-- name: q0537
UPDATE olympus.step SET status='ready',available_at=$2,updated_at=$2,status_reason=NULL WHERE id=$1

-- name: q0538
UPDATE olympus.step SET status='ready',status_reason=NULL,available_at=$2,finished_at=NULL,updated_at=$2 WHERE id=$1

-- name: q0539
UPDATE olympus.step SET status='ready',status_reason=NULL,available_at=$2,updated_at=$2 WHERE id=$1

-- name: q0540
UPDATE olympus.step SET status='ready',status_reason=NULL,available_at=$2,updated_at=$2 WHERE run_id=$1 AND status='blocked' AND status_reason='auth_expired'

-- name: q0541
UPDATE olympus.step SET status='succeeded', finished_at=now(), updated_at=now() WHERE id=$1

-- name: q0542
UPDATE olympus.step SET status='waiting',wait_started_at=$2,lease_owner=NULL,lease_expires_at=NULL,updated_at=$2 WHERE id=$1

-- name: q0543
UPDATE olympus.step SET status_reason=$2,finished_at=NULL WHERE id=$1

-- name: q0544
UPDATE olympus.step_receipt SET id = id

-- name: q0545
UPDATE olympus.step_receipt_artifact SET receipt_id = receipt_id

-- name: q0546
UPDATE olympus.task SET lifecycle='cancelled',queue_position=NULL,cancelled_at=$2,updated_at=$2 WHERE id=$1

-- name: q0547
UPDATE olympus.task SET lifecycle='queued',priority=$2,queue_position=$3,updated_at=$4 WHERE id=$1

-- name: q0548
UPDATE olympus.task SET lifecycle='started',updated_at=$2 WHERE id=$1

-- name: q0549
UPDATE olympus.task SET queue_position=$2 WHERE id=$1 AND queue_position IS NOT NULL

-- name: q0550
UPDATE olympus.task SET revision=revision+1,title=$2,brief=$3,updated_at=$4 WHERE id=$1

-- name: q0551
UPDATE olympus.task_revision SET task_id = task_id

-- name: q0552
UPDATE olympus.timer SET state=$2::olympus.timer_state,fired_at=$3 WHERE id=$1

-- name: q0553
UPDATE olympus.timer SET state='cancelled' WHERE step_id=$1 AND state='pending'

-- name: q0554
UPDATE olympus.timer SET state='cancelled' WHERE step_id=$1 AND state='pending' AND kind IN ('wake','wait_timeout')

-- name: q0555
UPDATE olympus.timer SET state='cancelled',fired_at=$2 WHERE step_id=$1 AND kind='retry' AND state='pending'

-- name: q0556
UPDATE olympus.tool_call SET operation_id=$2,updated_at=$3 WHERE id=$1

-- name: q0557
UPDATE olympus.tool_call SET state=$2,denial_reason=$3,finished_at=$4,updated_at=$5 WHERE id=$1

-- name: q0558
UPDATE olympus.tool_call SET state=$2,denial_reason=$3,result=$4,finished_at=$5,updated_at=$5 WHERE id=$1 AND state='performing'

-- name: q0559
UPDATE olympus.tool_call SET updated_at=$2 WHERE id=$1

-- name: q0560
UPDATE olympus.tool_grant SET revoked_at=$3 WHERE id=$1 AND project_id=$2 AND revoked_at IS NULL AND expires_at>$3

-- name: q0561
UPDATE olympus.verification_verdict SET id = id

-- name: q0562
UPDATE olympus.verification_verdict SET outcome = 'fail' WHERE id = $1

-- name: q0563
UPDATE olympus.webhook_delivery SET source = source

-- name: q0564
UPDATE olympus.workflow_revision SET id = id

-- name: q0565
UPDATE outbox SET attempts = $2, last_error = coalesce($3, last_error), available_at = $4, state = $5, claimed_until = NULL WHERE id = $1

-- name: q0566
UPDATE outbox SET claimed_until = $2 WHERE id = $1

-- name: q0567
UPDATE outbox SET claimed_until = NULL WHERE id = $1

-- name: q0568
UPDATE outbox SET resolved_at = $2 WHERE resolved_at IS NULL AND decision_key IS NOT NULL AND kind NOT IN ('decision_resolved','reminder') AND state IN ('delivered','failed') AND created_at < $1

-- name: q0569
UPDATE outbox SET state = 'delivered', delivered_at = $2, claimed_until = NULL WHERE id = $1

-- name: q0570
UPDATE outbox SET state = 'suppressed', delivered_at = $1, resolved_at = coalesce(resolved_at, $1), claimed_until = NULL WHERE state = 'pending'

-- name: q0571
UPDATE project_grant SET revoked_at=$2 WHERE member_id=$1 AND revoked_at IS NULL

-- name: q0572
UPDATE session SET auth_time = now() - ($1 * interval '1 second')

-- name: q0573
UPDATE session SET member_id = '00000000-0000-0000-0000-000000000003'

-- name: q0574
UPDATE session SET member_id = NULL, pending_issuer = 'https://issuer.example', pending_subject = 'other'

-- name: q0575
UPDATE session SET member_id = NULL, pending_issuer = 'https://issuer.example', pending_subject = 'pending'

-- name: q0576
UPDATE session SET member_id=$1 WHERE token_hash=$2

-- name: q0577
UPDATE session SET revoked_at=$2 WHERE member_id=$1 AND revoked_at IS NULL

-- name: q0578
UPDATE session SET revoked_at=$2 WHERE token_hash=$1 AND revoked_at IS NULL AND expires_at>$2 RETURNING member_id

-- name: q0579
UPDATE telegram_binding SET state = 'active', confirmed_at = $2, updated_at = $2 WHERE id = $1

-- name: q0580
UPDATE telegram_binding SET state = 'revoked', revoked_at = $2, revoked_by = $3, updated_at = $2 WHERE id = $1

-- name: q0581
UPDATE telegram_channel_state SET state = $1, reason = $2, detail = $3, updated_at = $4 WHERE scope = 'telegram'

-- name: q0582
UPDATE telegram_link_code SET superseded_at = $2 WHERE member_id = $1 AND used_at IS NULL AND superseded_at IS NULL

-- name: q0583
UPDATE telegram_link_code SET used_at = $2, binding_id = $3 WHERE id = $1

-- name: q0584
UPDATE telegram_message m SET resolved_at = $2 FROM outbox o WHERE o.id = m.outbox_id AND o.resolved_at IS NOT NULL AND m.decision_key = $1 AND m.resolved_at IS NULL

-- name: q0585
WITH event AS ( SELECT CASE r.status WHEN 'failed' THEN 'run_failed' ELSE 'task_finished' END AS kind, r.id AS source, r.id AS run_id, NULL::int AS pr_number FROM run r WHERE r.status IN ('failed','succeeded') AND coalesce(r.finished_at, r.updated_at) >= $1 UNION ALL SELECT 'ci_failed', sr.step_id, sr.run_id, NULL FROM step_receipt sr WHERE sr.detail->>'ci_conclusion' = 'failure' AND sr.recorded_at >= $1 UNION ALL SELECT 'pull_request_opened', p.id, p.run_id, p.number FROM pull_request p WHERE p.created_at >= $1 ) SELECT e.kind, e.source, e.run_id, e.pr_number, r.project_id, t.task_key, t.title AS task_title FROM event e JOIN run r ON r.id = e.run_id JOIN task t ON t.id = r.task_id AND t.project_id = r.project_id WHERE NOT EXISTS (SELECT 1 FROM outbox o WHERE o.dedupe_key = e.kind || ':' || e.source::text)

-- name: q0586
WITH wanted AS (SELECT i.*, CASE i.kind WHEN 'human_decision' THEN 'decision_needed' WHEN 'production_approval' THEN 'production_decision' WHEN 'rollback_approval' THEN 'rollback_decision' WHEN 'blocked_run' THEN 'run_blocked' ELSE i.kind END AS notice_kind FROM decision_inbox_item i WHERE NOT (i.kind = 'blocked_run' AND i.reason = 'paused_by_owner')) SELECT w.item_id, w.kind, w.project_id, w.run_id, w.task_key, w.task_title, w.since FROM wanted w WHERE w.kind IN ('human_decision','production_approval','rollback_approval','blocked_run')

-- name: q0587
WITH wanted AS (SELECT i.*, CASE i.kind WHEN 'human_decision' THEN 'decision_needed' WHEN 'production_approval' THEN 'production_decision' WHEN 'rollback_approval' THEN 'rollback_decision' WHEN 'blocked_run' THEN 'run_blocked' ELSE i.kind END AS notice_kind FROM decision_inbox_item i WHERE NOT (i.kind = 'blocked_run' AND i.reason = 'paused_by_owner')) SELECT w.item_id, w.notice_kind, w.project_id, w.run_id, w.task_key, w.task_title, w.reason, w.deadline FROM wanted w WHERE NOT EXISTS (SELECT 1 FROM outbox o WHERE o.decision_key = w.item_id AND o.resolved_at IS NULL AND o.kind NOT IN ('decision_resolved','reminder'))

-- name: q0588
WITH wanted AS (SELECT i.*, CASE i.kind WHEN 'human_decision' THEN 'decision_needed' WHEN 'production_approval' THEN 'production_decision' WHEN 'rollback_approval' THEN 'rollback_decision' WHEN 'blocked_run' THEN 'run_blocked' ELSE i.kind END AS notice_kind FROM decision_inbox_item i WHERE NOT (i.kind = 'blocked_run' AND i.reason = 'paused_by_owner')) UPDATE outbox o SET resolved_at = $1, state = CASE WHEN o.state = 'pending' AND o.claimed_until IS NULL THEN 'suppressed' ELSE o.state END, delivered_at = CASE WHEN o.state = 'pending' AND o.claimed_until IS NULL THEN $1 ELSE o.delivered_at END WHERE o.resolved_at IS NULL AND o.decision_key IS NOT NULL AND o.kind <> 'decision_resolved' AND NOT EXISTS (SELECT 1 FROM wanted w WHERE w.item_id = o.decision_key AND (w.notice_kind = o.kind OR (o.kind = 'reminder' AND w.kind <> 'quota_parked'))) RETURNING o.id, o.kind, o.state, o.decision_key, o.payload
