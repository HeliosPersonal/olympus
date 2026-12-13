import { execution, operationalProfiles } from "../workflow/runners.js";
import { createTask, event } from "../workflow/engine.js";
import { integrationDefaults, resourcesFor } from "./operations-data.js";
import { scenarios } from "./operation-scenarios.js";

function sampleId(project, code) {
  return project + "-SIG-" + code;
}
export function initial(project, at = Date.now()) {
  return (scenarios[project] || []).map((s) => {
    const time = at - s.age * 60000;
    return {
      id: sampleId(project, s.code),
      code: s.code,
      env: s.env,
      resource: s.resource,
      namespace: resourcesFor(project, s.env).find((r) => r.name === s.resource)
        ?.namespace,
      scope: s.scope,
      type: s.type,
      severity: s.severity,
      error: s.error,
      stack: s.stack,
      metric: s.metric,
      value: s.readings[0],
      unit: s.unit,
      trace: crypto.randomUUID().replaceAll("-", ""),
      time,
      count: s.count,
      diagnostic: { ...s.diagnostic },
      recurring: !!s.recurring,
    };
  });
}
export function incidentData(pr) {
  return (pr.incidents ??= initial(pr.id));
}

export function migrateOperationalData(db) {
  let changed = false;
  db.connections ??= {};
  for (const [name, defaults] of Object.entries(integrationDefaults)) {
    const conn = db.connections[name];
    if (!conn) {
      db.connections[name] = { ...defaults };
      changed = true;
    } else if (
      conn.endpoint === "helios-demo" &&
      conn.ref === "ref://helios/" + name.toLowerCase()
    ) {
      db.connections[name] = { ...defaults, active: conn.active };
      changed = true;
    }
  }
  for (const project of db.projects) {
    if (project.operationsVersion >= 2) continue;
    const records = project.incidents || [];
    const snapshot = initial(project.id);
    // Keep every captured decision reachable through its original incident ID.
    // Generic v1 fixtures with no history can be replaced by project-specific samples.
    const retained = records
      .filter((i, index) => {
        if (snapshot.some((s) => s.id === i.id)) return false;
        const isOldFixture =
          i.id === project.id + "-INC-" + (index + 1) &&
          ["postgres-0", "api-741", "worker-02", "rabbitmq-0"][index] ===
            i.resource;
        return (
          !isOldFixture ||
          i.analysis ||
          i.execution ||
          i.task ||
          i.capturedTrace ||
          i.verified ||
          db.tasks.some((t) => t.incident === i.id) ||
          (db.audit || []).some((e) => e.incident === i.id)
        );
      })
      .map((i) => ({ ...i, archived: true, legacySlot: records.indexOf(i) }));
    project.incidents = [
      ...snapshot.map(
        (i) => records.find((existing) => existing.code === i.code) || i,
      ),
      ...retained,
    ];
    project.operationsVersion = 2;
    changed = true;
  }
  return changed;
}

export function telemetryAt(project, now) {
  const tick = Math.floor(now / 15000),
    cadence = { overflow: 1, learning: 2, helios: 3 }[project.id];
  if (!cadence || (tick + cadence - 1) % cadence !== 0) return null;
  const scenario = scenarios[project.id].find((s) => s.recurring);
  const inc = incidentData(project).find(
    (s) => s.code === scenario.code && !s.archived,
  );
  if (!inc) return null;
  const observation = Math.floor(tick / cadence);
  return {
    inc,
    value: scenario.readings[observation % scenario.readings.length],
  };
}

export function triage(inc, db, project) {
  if (inc.task || inc.archived) return false;
  const scenario = scenarios[project.id]?.find((s) => s.code === inc.code);
  if (!scenario) return false;
  inc.execution ??= execution(
    project.profiles?.triage || operationalProfiles.triage,
  );
  if (!inc.analysis) inc.analysis = scenario.cause;
  else if (!inc.verified) {
    const diag = inc.diagnostic;
    if (!diag || !Number.isFinite(diag.value) || diag.value <= diag.limit) {
      inc.evidence = "Insufficient corroborating telemetry";
      return false;
    }
    inc.evidence =
      scenario.evidence +
      " · " +
      diag.metric +
      " = " +
      diag.value +
      " " +
      diag.unit +
      " (threshold " +
      diag.limit +
      ")";
    inc.verified = true;
  } else {
    const task = createTask(
      "FIX-" + crypto.randomUUID().slice(0, 6),
      scenario.fix,
      project.id,
    );
    Object.assign(task, {
      mode: "bug",
      priority: inc.severity === "critical" ? "high" : "normal",
      brief: [
        inc.env + " / " + inc.namespace + " / " + inc.resource,
        inc.error,
        inc.stack,
        inc.evidence,
        "trace_id " + inc.trace,
      ].join("\n"),
      criteria: scenario.criteria,
      incident: inc.id,
    });
    event(task, "Incident linked · " + inc.id);
    db.tasks.unshift(task);
    inc.task = task.id;
  }
  return true;
}
