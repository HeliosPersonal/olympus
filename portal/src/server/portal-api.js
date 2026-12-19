import { checkInfisical } from "../integrations/infisical.js";
import { migrateOperationalData, triage, telemetryAt } from "../operations/incidents.js";
import { OAuth2Client } from "google-auth-library";
import { randomUUID, randomBytes } from "node:crypto";
import { DatabaseSync } from "node:sqlite";
import { mkdirSync } from "node:fs";
import { upgradeDevelopmentSeed, seed } from "../workflow/engine.js";
function upgradeWorkspace(data) {
  const developmentChanged = upgradeDevelopmentSeed(data);
  const operationsChanged = migrateOperationalData(data);
  return developmentChanged || operationsChanged;
}
export function portalApi(env, onClose = () => {}) {
  const sessions = new Map(),
    challenges = new Map(),
    verifier = new OAuth2Client();
  const dir = env.FLUX_DATA_DIR || ".flux";
  mkdirSync(dir, { recursive: true });
  const sql = new DatabaseSync(dir + "/workspace.sqlite");
  sql.exec(
    "CREATE TABLE IF NOT EXISTS workspaces (id TEXT PRIMARY KEY, rev INTEGER, data TEXT)",
  );
  // Migrate before background sampling so a slot from an older catalog cannot
  // be treated as a new signal. Each workspace revision changes atomically.
  for (const row of sql.prepare("SELECT id, data FROM workspaces").all()) {
    const data = JSON.parse(row.data);
    if (upgradeWorkspace(data))
      sql
        .prepare("UPDATE workspaces SET data=?,rev=rev+1 WHERE id=?")
        .run(JSON.stringify(data), row.id);
  }

  sql.exec(
    "CREATE TABLE IF NOT EXISTS telemetry (space TEXT, project TEXT, slot INTEGER, count INTEGER, seen INTEGER, PRIMARY KEY(space,project,slot))",
  );
  sql.exec(
    "CREATE TABLE IF NOT EXISTS samples (space TEXT, project TEXT, slot INTEGER, time INTEGER, value REAL, trace TEXT, PRIMARY KEY(space,project,slot,time))",
  );
  // The v1 slot column was an index into a shared list. Keep that history isolated.
  sql.exec(
    "CREATE TABLE IF NOT EXISTS signal_counts (space TEXT, project TEXT, incident TEXT, count INTEGER, seen INTEGER, PRIMARY KEY(space,project,incident))",
  );
  sql.exec(
    "CREATE TABLE IF NOT EXISTS signal_samples (space TEXT, project TEXT, incident TEXT, time INTEGER, value REAL, trace TEXT, PRIMARY KEY(space,project,incident,time))",
  );
  const sample = sql.prepare(
    "INSERT OR IGNORE INTO signal_samples VALUES(?,?,?,?,?,?)",
  );
  const countSample = sql.prepare(
    "INSERT INTO signal_counts VALUES(?,?,?,1,?) ON CONFLICT(space,project,incident) DO UPDATE SET count=count+1, seen=excluded.seen RETURNING count",
  );
  const timer = setInterval(() => {
    const now = Date.now();
    for (const row of sql.prepare("SELECT id,data FROM workspaces").all()) {
      const db = JSON.parse(row.data);
      if (db.connections?.OpenTelemetry?.active === false) continue;
      let dirty = false;
      for (const pr of db.projects) {
        const observation = telemetryAt(pr, now);
        if (!observation) continue;
        const { inc, value } = observation,
          trace = randomBytes(16).toString("hex");
        if (!sample.run(row.id, pr.id, inc.id, now, value, trace).changes)
          continue;
        const { count } = countSample.get(row.id, pr.id, inc.id, now);
        if (count < 2 || pr.autoTriage === false || inc.task) continue;
        inc.capturedTrace ??= trace;
        inc.trace = inc.capturedTrace;
        const phase = inc.verified
          ? "Fix queued"
          : inc.analysis
            ? "Evidence verified"
            : "Hypothesis recorded";
        if (triage(inc, db, pr)) {
          (db.audit ??= []).push({
            id: randomUUID(),
            project: pr.id,
            time: now,
            label: phase + " · " + inc.id,
            actor: "Triage agent",
            incident: inc.id,
          });
          dirty = true;
        }
      }
      if (dirty)
        sql
          .prepare("UPDATE workspaces SET data=?,rev=rev+1 WHERE id=?")
          .run(JSON.stringify(db), row.id);
    }
    sql
      .prepare("DELETE FROM signal_samples WHERE time < ?")
      .run(now - 86400000);
    sql.prepare("DELETE FROM samples WHERE time < ?").run(now - 86400000);
  }, 15000);
  timer.unref();
  onClose(() => {
    clearInterval(timer);
    sql.close();
  });
  const cookie = (k, v, age) =>
    k +
    "=" +
    v +
    "; HttpOnly; SameSite=Strict; Path=/; Max-Age=" +
    age +
    (env.PUBLIC_ORIGIN?.startsWith("https://") ? "; Secure" : "");
  return async (req, res, next) => {
    if (!req.url.startsWith("/api/") || req.url.startsWith("/api/v1/")) return next();
    const send = (code, data) => {
      res.statusCode = code;
      res.setHeader("content-type", "application/json");
      res.setHeader("cache-control", "no-store");
      res.end(JSON.stringify(data));
    };
    const cookies = Object.fromEntries(
      (req.headers.cookie || "").split(";").map((s) => s.trim().split("=")),
    );
    const user = sessions.get(cookies.gf_session),
      valid = user && user.until > Date.now();
    const path = req.url.split("?")[0],
      post = req.method === "POST";
    try {
      if (
        post &&
        (req.headers.origin !==
          (env.PUBLIC_ORIGIN || "http://" + req.headers.host) ||
          !req.headers["content-type"]?.startsWith("application/json"))
      )
        return send(403, { error: "Origin rejected" });
      let body = {};
      if (post) {
        let raw = "";
        for await (const chunk of req) {
          raw += chunk;
          if (raw.length > 4e6)
            return send(413, { error: "Workspace too large" });
        }
        body = JSON.parse(raw || "{}");
      }
      if (path === "/api/session" && !post) {
        const nonce = randomBytes(24).toString("hex");
        challenges.set(nonce, Date.now() + 300000);
        for (const [k, v] of challenges)
          if (v < Date.now()) challenges.delete(k);
        res.setHeader("set-cookie", cookie("gf_nonce", nonce, 300));
        return send(200, {
          account: valid ? user.account : null,
          clientId: env.GOOGLE_CLIENT_ID || "",
          nonce,
          demo: !env.GOOGLE_CLIENT_ID,
        });
      }
      if (path === "/api/login" && post) {
        let account,
          space,
          c = [];
        if (body.credential && env.GOOGLE_CLIENT_ID) {
          const token = await verifier.verifyIdToken({
            idToken: body.credential,
            audience: env.GOOGLE_CLIENT_ID,
          });
          const p = token.getPayload();
          if (
            !cookies.gf_nonce ||
            p.nonce !== cookies.gf_nonce ||
            !(challenges.get(p.nonce) > Date.now())
          )
            return send(401, { error: "Expired sign-in" });
          challenges.delete(p.nonce);
          const admins = (env.GOOGLE_ADMIN_SUBS || "").split(","),
            readers = (env.GOOGLE_READER_SUBS || "").split(",");
          if (!admins.includes(p.sub) && !readers.includes(p.sub))
            return send(403, { error: "Account has no workspace access" });
          account = {
            id: p.sub,
            name: p.name || p.email,
            email: p.email,
            role: admins.includes(p.sub) ? "admin" : "reader",
            provider: "Google",
          };
          space = "google";
        } else if (
          !env.GOOGLE_CLIENT_ID &&
          ["demo", "reader"].includes(body.user) &&
          body.pass === "flux-demo"
        ) {
          const key = /^[a-f0-9]{48}$/.test(cookies.gf_demo || "")
            ? cookies.gf_demo
            : randomBytes(24).toString("hex");
          c.push(cookie("gf_demo", key, 2592000));
          space = "demo-" + key;
          account = {
            id: body.user,
            name:
              body.user === "demo" ? "Workspace owner" : "Workspace observer",
            role: body.user === "demo" ? "admin" : "reader",
            provider: "Demo",
          };
        } else return send(401, { error: "Invalid sign-in" });
        const sid = randomUUID();
        sessions.delete(cookies.gf_session);
        sessions.set(sid, { account, space, until: Date.now() + 28800000 });
        res.setHeader("set-cookie", [...c, cookie("gf_session", sid, 28800)]);
        return send(200, { account });
      }
      if (path === "/api/logout" && post) {
        sessions.delete(cookies.gf_session);
        res.setHeader("set-cookie", cookie("gf_session", "", 0));
        return send(200, { ok: true });
      }
      if (!valid) return send(401, { error: "Sign in again" });
      if (path === "/api/integrations/infisical/check" && post) {
        if (user.account.role !== "admin")
          return send(403, { error: "Administrator access required" });
        return send(200, await checkInfisical(env));
      }
      if (path === "/api/telemetry" && !post) {
        const saved = sql
          .prepare("SELECT data FROM workspaces WHERE id=?")
          .get(user.space);
        const projects = saved ? JSON.parse(saved.data).projects : [];
        // The UI can navigate rows by their current position while storage follows stable IDs.
        const position = new Map(),
          legacy = new Map();
        for (const p of projects)
          for (const [index, inc] of (p.incidents || []).entries()) {
            position.set(inc.id, index);
            if (inc.archived && Number.isInteger(inc.legacySlot))
              legacy.set(p.id + ":" + inc.legacySlot, index);
          }
        const byId = (rows) =>
          rows
            .filter((r) => position.has(r.incident))
            .map((r) => ({ ...r, slot: position.get(r.incident) }));
        const retained = (rows) =>
          rows
            .filter((r) => legacy.has(r.project + ":" + r.slot))
            .map((r) => ({ ...r, slot: legacy.get(r.project + ":" + r.slot) }));
        const groups = byId(
          sql
            .prepare(
              "SELECT project,incident,count,seen FROM signal_counts WHERE space=?",
            )
            .all(user.space),
        );
        const samples = byId(
          sql
            .prepare(
              "SELECT project,incident,time,value,trace FROM signal_samples WHERE space=? ORDER BY time DESC LIMIT 256",
            )
            .all(user.space),
        );
        if (legacy.size) {
          groups.push(
            ...retained(
              sql
                .prepare(
                  "SELECT project,slot,count,seen FROM telemetry WHERE space=?",
                )
                .all(user.space),
            ),
          );
          samples.push(
            ...retained(
              sql
                .prepare(
                  "SELECT project,slot,time,value,trace FROM samples WHERE space=? ORDER BY time DESC LIMIT 256",
                )
                .all(user.space),
            ),
          );
        }
        return send(200, {
          groups,
          samples: samples.sort((a, b) => b.time - a.time).slice(0, 256),
        });
      }
      if (path === "/api/workspace") {
        if (post && user.account.role !== "admin")
          return send(403, { error: "Read-only workspace" });
        let rec = sql
          .prepare("SELECT * FROM workspaces WHERE id=?")
          .get(user.space);
        if (!rec) {
          const initial = seed();
          upgradeWorkspace(initial);
          sql
            .prepare("INSERT INTO workspaces VALUES(?,0,?)")
            .run(user.space, JSON.stringify(initial));
          rec = sql
            .prepare("SELECT * FROM workspaces WHERE id=?")
            .get(user.space);
        }
        if (!post)
          return send(200, { data: JSON.parse(rec.data), rev: rec.rev });
        if (body.rev !== rec.rev)
          return send(409, { error: "Workspace changed. Reload and retry." });
        if (!Array.isArray(body.data?.tasks) || !body.data.projects?.length)
          return send(400, { error: "Invalid workspace" });
        const upgraded = upgradeWorkspace(body.data);
        sql
          .prepare("UPDATE workspaces SET data=?,rev=rev+1 WHERE id=?")
          .run(JSON.stringify(body.data), user.space);
        return send(200, {
          rev: rec.rev + 1,
          ...(upgraded ? { data: body.data } : {}),
        });
      }
      send(404, { error: "Unknown route" });
    } catch {
      send(path === "/api/login" ? 401 : 400, { error: "Request failed" });
    }
  };
}
