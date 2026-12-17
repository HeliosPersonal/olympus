# OpenObserve baseline: telemetry coverage and single-node capacity

Read-only baseline for `platform-foundation/T4`. T5 to T9 read the criteria block in section 6 by key name. The document holds no URL, credential, contact address or Terraform state value.

## 1. Header

| Field | Value |
|---|---|
| Owner | Viacheslav Melnichenko (confirmed with `agree criteria` in chat, 2026-12-16T20:49:40Z) |
| Scope | `helios cluster, read-only` |
| Observation timestamp (UTC) | 2026-12-16T16:37:46Z |
| Method | Repository files plus read-only live commands run by the agent. The owner authorised read-only cluster access in chat during this session on 2026-12-16 (their words: reads are always free) and provided the SSH key for `ssh k3s`; that chat is the only record of the authorisation. Commands and output timestamps (UTC): `kubectl --context helios describe node k3s-01`, `top node`, `get pvc -A` and `top pods -A` at 16:37:39Z; Alloy pod start time and a read of the Alloy `/metrics` endpoint through the API server proxy at 16:37:46Z; `ssh k3s df -h /` at 16:37:15Z. No write and no Grafana Cloud access. Raw output is not stored in the repository. |

Citations are written `infrastructure-helios/<path>:<line>` and point at `main` at commit `437b8fe`. Paths below that start with `docs/` are Olympus files.

## 2. Alloy exporters (Q1)

The destination columns name Terraform variables only. The Alloy values file is rendered by `infrastructure-helios/terraform/monitoring.tf:142` with the variables listed.

| Component | Signal | Source or input | Interval | Destination variable | Evidence |
|---|---|---|---|---|---|
| `prometheus.remote_write.grafanacloud` | metrics | self and scrape forwards, plus the OTLP metrics bridge | per scrape job, see section 4 | `prometheus_url` | `infrastructure-helios/terraform/values/alloy-values.yaml:42` |
| `otelcol.exporter.otlp.tempo` | traces | OTLP receiver, batch output | n/a (batch) | `tempo_url` (auth user `tempo_user`) | `infrastructure-helios/terraform/values/alloy-values.yaml:59` |
| `loki.write.grafanacloud` | logs | pod-log processor and the OTLP logs bridge | n/a (stream) | `loki_url` | `infrastructure-helios/terraform/values/alloy-values.yaml:69` |
| `otelcol.exporter.loki.grafanacloud` (bridge) | OTLP logs converted to Loki format | `drop_health_logs` filter output | n/a | none, forwards to `loki.write.grafanacloud` | `infrastructure-helios/terraform/values/alloy-values.yaml:81` |

Related components: `otelcol.exporter.prometheus.default` (OTLP metrics to Prometheus format, `infrastructure-helios/terraform/values/alloy-values.yaml:167`); OTLP receiver on gRPC 4317 and HTTP 4318 (`infrastructure-helios/terraform/values/alloy-values.yaml:118`); batch processor (`infrastructure-helios/terraform/values/alloy-values.yaml:135`); `drop_health_logs` drops request paths `/ready`, `/alive` and `/health` (`infrastructure-helios/terraform/values/alloy-values.yaml:150`). The credentials Secret is `grafana_cloud_credentials` (`infrastructure-helios/terraform/monitoring.tf:109`); the chart is Alloy `1.16.0` (`infrastructure-helios/terraform/monitoring.tf:134`). T1 (HOLD-14) compared the live pod-log namespace rule and app allowlist with `infrastructure-helios/terraform/values/alloy-values.yaml:396`; the exporter blocks above were read from the repository only.

## 3. Alert authority (Q2)

- **Where rules live today:** not in the repository. A search of `infrastructure-helios` finds no alert rule, no contact point and no Grafana alerting resource, and no Grafana provider resource. `infrastructure-helios/docs/OBSERVABILITY.md` documents signal routing only and says nothing about alert authority. The only repository artifact is a dashboard (`infrastructure-helios/grafana-dashboards/kubernetes-cluster.json`).
- **Authority:** by elimination the alert rules and notification routes are presumed to be configured by hand in the Grafana Cloud stack that Alloy writes to. Who maintains them, and the rule list, are **held unknown U-01**. Nothing here is a guess about rule content.
- **Rule list** (`name`, `expression`, `for` duration, no-data state, contact-point name): resolved by an owner statement on 2026-12-17 (`U-01`): the Grafana Cloud stack holds no alert rules that must be carried over, so there are no incumbent rows. The agent could not verify this against an export. Only contact-point names may be recorded; never addresses or credentials.
- Requirement carried from `docs/features/rust-core/spec.md`: alerts reach the owner without passing through Olympus, and `docs/ad.md:173` requires an external heartbeat for total node failure (S11).

## 4. Required signal roster (Q3)

Scope vocabulary: `platform` (Alloy-owned scrapes S01 to S06), `overflow-apps` (S10: pod logs of `overflow-webapp` and `constant-learning`, ARCH-36 ruling 4), `producer` (S07 to S09, scope set by the application's `OTEL_RESOURCE_ATTRIBUTES`, see T6). Today no producer or scrape sets `olympus.scope`. The T6 candidate path adds the label for `platform` scrapes and `overflow-apps` pod logs (`docs/features/platform-foundation/tasks/t6.md:85`).

| ID | Signal | Source | Scope | Producer labels the signal with olympus.scope | Required for retirement |
|---|---|---|---|---|---|
| S01 | Alloy self metrics (1m) | `prometheus.exporter.self`, `infrastructure-helios/terraform/values/alloy-values.yaml:200` | platform | no (added by the T6 candidate relabel) | yes |
| S02 | cAdvisor (5m) | kubelet `/metrics/cadvisor`, `infrastructure-helios/terraform/values/alloy-values.yaml:224` | platform | no (added by the T6 candidate relabel) | yes |
| S03 | kube-state-metrics (5m) | service `kube-state-metrics`, `infrastructure-helios/terraform/values/alloy-values.yaml:244` | platform | no (added by the T6 candidate relabel) | yes |
| S04 | node-exporter (5m) | DaemonSet pods, `infrastructure-helios/terraform/values/alloy-values.yaml:263` | platform | no (added by the T6 candidate relabel) | yes |
| S05 | nginx-ingress (5m) | controller pods port 10254, `infrastructure-helios/terraform/values/alloy-values.yaml:282` | platform | no (added by the T6 candidate relabel) | yes |
| S06 | Redis (1m, namespace `infra-production`) | exporter port 9121, `infrastructure-helios/terraform/values/alloy-values.yaml:318` | platform | no (added by the T6 candidate relabel) | yes |
| S07 | OTLP traces | OTLP receiver, `infrastructure-helios/terraform/values/alloy-values.yaml:118` | producer | unknown, U-05 | yes |
| S08 | OTLP metrics | OTLP receiver, `infrastructure-helios/terraform/values/alloy-values.yaml:118` | producer | unknown, U-05 | yes |
| S09 | OTLP logs (after `drop_health_logs`) | OTLP receiver and filter, `infrastructure-helios/terraform/values/alloy-values.yaml:150` | producer | unknown, U-05 | yes |
| S10 | Pod logs for `overflow-webapp` and `constant-learning` (the latter after platform-foundation T8 step L1) in `apps-staging` or `apps-production` (labels `level`, `module`) | `loki.source.kubernetes`, `infrastructure-helios/terraform/values/alloy-values.yaml:450` | overflow-apps | no (added by the T6 candidate relabel) | yes |
| S11 | External heartbeat (new) | none today, `docs/ad.md:173` | platform | n/a | yes |

S10 note: the namespace keep is `apps-staging|apps-production` (`infrastructure-helios/terraform/values/alloy-values.yaml:402`) and the app allowlist holds only `overflow-webapp` (`infrastructure-helios/terraform/values/alloy-values.yaml:410`). The live check recorded in `docs/foundation/topology-reconciliation.md` (HOLD-14, 2026-12-16) confirmed that only `overflow-webapp` is tailed, so Constant Learning pod logs are not collected today. Per ARCH-36 ruling 4, platform-foundation T8 step L1 adds `constant-learning` to the allowlist and S10 covers both apps from then on. Over 7 days the Alloy log writer sent 782 entries in total, consistent with that.

## 5. Node headroom (Q4)

### (a) Declared requests and limits

Sources are the Terraform files; "var" means the value comes from a variable default in `infrastructure-helios/terraform/variables.tf`.

| Component | CPU request (m) | CPU limit (m) | Memory request (Mi) | Memory limit (Mi) | Evidence |
|---|---|---|---|---|---|
| kube-state-metrics | 100 | 200 | 128 | 256 | `infrastructure-helios/terraform/monitoring.tf:31` |
| node-exporter | 100 | 200 | 64 | 128 | `infrastructure-helios/terraform/monitoring.tf:79` |
| Alloy | 100 | 500 | 256 | 1024 | `infrastructure-helios/terraform/values/alloy-values.yaml:509` |
| PostgreSQL | 250 | 1000 | 256 | 1024 | `infrastructure-helios/terraform/postgres.tf:69` |
| RabbitMQ | 100 | 500 | 128 | 512 | `infrastructure-helios/terraform/rabbitmq.tf:46` |
| Redis | 100 | 300 | 64 | 512 | `infrastructure-helios/terraform/redis.tf:61` |
| Redis Insight | 100 | 500 | 256 | 512 | `infrastructure-helios/terraform/redis.tf:167` |
| Keycloak | 250 | 1000 | 512 | 1536 | `infrastructure-helios/terraform/keycloak.tf:72` |
| Ollama (var defaults) | 2000 | 8000 | 8192 | 30720 | `infrastructure-helios/terraform/variables.tf:239` (also 245, 251, 257) |
| Headlamp (var defaults) | 100 | 500 | 128 | 256 | `infrastructure-helios/terraform/variables.tf:275` |
| **Total declared** | **3200** | **12700** | **9984** | **36480** | sum of the rows above |

Declared PVC sizes: PostgreSQL 100 Gi (`infrastructure-helios/terraform/variables.tf:74`), RabbitMQ 30 Gi (`infrastructure-helios/terraform/variables.tf:96`), Redis 15 Gi (`infrastructure-helios/terraform/variables.tf:175`), Redis Insight 256 Mi (`infrastructure-helios/terraform/redis.tf:210`), Ollama 40 Gi default (`infrastructure-helios/terraform/variables.tf:233`), where `ignore_changes` on the requests (`infrastructure-helios/terraform/ollama.tf:38`) is why Terraform does not reconcile the live 20 Gi PVC. The committed `terraform/values/ollama-values.yaml` is generated and stale; the effective values are the variable defaults.

The declared total does not include the application workloads in `apps-production` and `apps-staging`, the ingress controller, or the Keycloak database, so it is lower than the live allocation in (b).

### (b) Live values (2026-12-16T16:37Z)

| Item | Value |
|---|---|
| Node | `k3s-01`, single control-plane node, k3s `v1.34.6+k3s1` |
| Allocatable CPU | 8000m |
| Allocatable memory | 48170768 KiB (about 47042 Mi) |
| Requested CPU | 4210m (52.6% of allocatable) |
| Requested memory | 13080 Mi (27.8% of allocatable) |
| CPU limits / memory limits | 13250m (165%) / 45354 Mi (96%) |
| `kubectl top node` | 169m CPU (2%), 7249 Mi memory (15%) |
| Root disk (`/`, also holds `local-path` volumes) | 521 GB size, 179 GB used, 316 GB available, 37% used as reported by `df` (the size includes reserved blocks, so used / (used + available) is 36.2%) |
| PVCs (all `local-path`) | `data-postgres-0` 100 Gi, `data-rabbitmq-0` 30 Gi, `ollama` 20 Gi, `data-redis-0` 15 Gi, `data-keycloak-postgres-0` 8 Gi, `redis-insight-data` 256 Mi; total about 173 Gi |
| Largest working sets now | `keycloak-0` 1035 Mi, `grafana-alloy` 414 Mi, `ollama` 405 Mi |
| Alloy uptime (pod started 2026-12-09T10:16:53Z) | 627653 s (7 d 6 h 21 m) |

Alloy counters since that start, with the mean rate over the uptime (peaks are not available from counters, `U-03`):

| Counter | Value | Mean rate |
|---|---|---|
| `prometheus_remote_storage_samples_total` | 41096761 | about 65.5 samples/s |
| `prometheus_remote_storage_bytes_total` | 1562624736 | about 2490 B/s, about 0.20 GiB/day on the wire |
| `otelcol_exporter_sent_spans_total` | 3640593 | about 5.8 spans/s (no byte counter exists) |
| `loki_write_sent_entries_total` (substituted for the card's `otelcol_exporter_sent_log_records_total`, which was not observed in the counters read; its existence is held in U-03) | 782 | about 0.001 entries/s |
| `loki_write_sent_bytes_total` | 567712 | negligible (about 78 KB/day) |

Findings:

- Headroom exists under the proposed bounds: adding the default OpenObserve requests (250m, 512 Mi) gives 4460m / 8000m = 55.8% CPU and 13592 Mi / 47042 Mi = 28.9% memory, both under 0.8, and disk is 37% used. The 24 h p95 working set is not measured yet (`U-02`), so the memory bound is checked against the current 15% only.
- Limits are overcommitted (CPU 165%, memory 96%), mainly from Ollama (8000m, 30 Gi). Requests, not limits, drive the bounds here.
- The self-hosted runner `k3s-01` and Constant Learning, overflow and infrastructure-helios deploy jobs share this node, so a deploy can compete with a measurement window; record the deploy times when sampling.
- Old Grafana log history is not part of any measurement here.

## 6. Criteria (Q5)

The owner confirmed this block in chat with the message `agree criteria` at 2026-12-16T20:49:40Z; the confirmation message carried no name, so the owner gave it in a following chat message. The values below are the card defaults, applied under the derivation rules; no measured value replaced a default.

```json
{
  "schema": "openobserve-criteria/v1",
  "owner": "Viacheslav Melnichenko",
  "measuredAt": "2026-12-16T16:37:46Z",
  "measurementRefs": {"node": "section 5(b) live rows; 24 h p95 held in U-02", "openobserve": "U-04", "ingest": "section 5(b) Alloy counters; peak rates held in U-03"},
  "agreedBy": "Viacheslav Melnichenko",
  "agreedAt": "2026-12-16T20:49:40Z",
  "node": {"cpuRequestRatioMax": 0.8, "memoryRequestRatioMax": 0.8, "memoryWorkingSetP95RatioMax": 0.8, "diskUsedRatioMax": 0.8},
  "openobserve": {"cpuRequestMilli": 250, "cpuLimitMilli": 1000, "memoryRequestMi": 512, "memoryLimitMi": 1536, "pvcSizeGi": 20, "pvcUsedRatioMax": 0.7, "retentionDays": 14},
  "ingest": {"basis": "default", "maxLogRecordsPerSecond": 200, "maxMetricSamplesPerSecond": 2000, "maxSpansPerSecond": 100},
  "restore": {"rpoSeconds": 86400, "rtoSeconds": 14400},
  "overlap": {"stableDays": 7, "maxUnexplainedMismatches": 0, "rollbackRetentionDays": 30},
  "alerts": {"ruleTimingToleranceSeconds": 120, "noDataSeconds": 300, "recoverySeconds": 300, "heartbeatIntervalSeconds": 60, "heartbeatGraceSeconds": 300, "rollbackMaxMinutes": 15}
}
```

Derivation applied:

| Value | Rule | Result here |
|---|---|---|
| `node.*Max` | Upper bounds after adding OpenObserve requests: CPU requests, memory requests, p95 working set and disk, each <= 0.8. | After adding 250m and 512 Mi: CPU 0.558, memory requests 0.289, disk 0.37. p95 working set is held (`U-02`). No "no headroom" finding, so T5 is not blocked by the bounds as measured; T5 must still confirm `U-02` before a live deploy. |
| `openobserve.cpuRequestMilli`, `memoryRequestMi` | Defaults 250m and 512 Mi; reduce only if a bound fails. `cpuLimitMilli` = 4 x request, `memoryLimitMi` = 3 x request. | No bound fails, defaults kept. Limits 1000m and 1536 Mi. |
| `openobserve.retentionDays` | 14, owner may set 7 to 30 in the confirmation. | 14. |
| `openobserve.pvcSizeGi` | Larger of 20 and `ceil(retentionDays x daily GiB x 1.5)`. | Metrics and logs measure about 0.20 GiB/day on the wire, which gives 4.2 Gi. Trace bytes have no counter (`U-04`). Even at an assumed 1 KiB per span (about 0.47 GiB/day) the product stays near 10 Gi, below 20, but that figure is an illustration, not a measurement. Result 20, with `measurementRefs.openobserve` naming `U-04`. |
| `ingest.max*` | `ceil(1.5 x` highest 5-minute average over 7 days`)`. | Only 7-day mean rates exist (about 65.5 samples/s, 5.8 spans/s, 0.001 log records/s), far below the defaults. Peaks are held (`U-03`), so `basis` stays `default`. |
| `restore.*` | RPO 24 h, RTO 4 h (ARCH-31 targets). | Defaults, owner may change at review. |
| `overlap.*` | 7 stable days, zero unexplained mismatches, previous routes retained 30 days. | Defaults. |
| `alerts.*` | Timing tolerance 120 s, no-data 300 s, recovery 300 s, heartbeat 60 s and 300 s grace, rollback 15 min. | Defaults. |

## 7. Exclusion of old logs (Q6)

No step in T5 to T9 exports, backfills, archives or retains old Grafana logs. The decision in `docs/foundation/openobserve-decision.md` keeps only fresh logs, metrics and traces from the cutover, and the prior route configuration, not log history, is retained for the rollback window.

- [ ] No export of the old Grafana log history is planned.
- [ ] No backfill of old Grafana logs into OpenObserve is planned.
- [ ] No archive or retention copy of old Grafana logs is planned.
- [ ] Sizing and the PVC rule use fresh ingest only, never old Grafana history.

## 8. Held unknowns

| ID | Unknown | Why held | Owner command (read-only) | Blocks |
|---|---|---|---|---|
| U-01 | Alert rule list, authority and contact-point names in the current Grafana Cloud stack | Resolved 2026-12-17 by the owner in chat: there are no alert rules to carry over (or none that need parity). Not verified against an export. | none (a redacted export would only confirm it) | none |
| U-02 | 24 h p95 working set and CPU for the node | Needs 24 h of metrics from Grafana Cloud; `kubectl top` is a single sample | In Grafana Cloud Explore run `quantile_over_time(0.95, sum(container_memory_working_set_bytes{container!="",pod!=""})[24h:5m])` for memory (bytes; allocatable is 48170768 KiB x 1024 bytes) and `quantile_over_time(0.95, sum(rate(container_cpu_usage_seconds_total{container!="",pod!=""}[5m]))[24h:5m])` for CPU (cores; allocatable is 8), then divide by the allocatable values | T5 |
| U-03 | Highest 5-minute rates over 7 days for samples, spans and log records | Alloy counters are cumulative; only the mean since 2026-12-09 is available | In Grafana Cloud Explore run `max_over_time(rate(prometheus_remote_storage_samples_total[5m])[7d:5m])`, `max_over_time(rate(otelcol_exporter_sent_spans_total[5m])[7d:5m])` and `max_over_time(rate(loki_write_sent_entries_total[5m])[7d:5m])`; also report whether `otelcol_exporter_sent_log_records_total` exists, because the card rule names it | none (defaults apply) |
| U-04 | Daily storage volume of traces and the unit of the OpenObserve storage statistics | Trace bytes have no Alloy counter and no OpenObserve instance exists yet | After T5 or T7, run `kubectl --context helios -n monitoring exec openobserve-0 -- df -k /data` and `GET /api/default/streams` (read-only); the agent then applies the storage unit-band check from the T4 card | T7 |
| U-05 | Whether OTLP producers set `olympus.scope` in `OTEL_RESOURCE_ATTRIBUTES` | Producer manifests live outside this repository | `kubectl --context helios get deploy,sts,job,cronjob -A -o yaml | grep -n OTEL_RESOURCE_ATTRIBUTES` (read-only, all namespaces) | T6 |
| U-06 | State and provider of the external heartbeat (S11) | Nothing in the repository or this baseline shows one today | Owner answer (not a command): the name of the external monitor, or confirmation that none exists | T8 |
