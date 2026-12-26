import { test } from "node:test";
import assert from "node:assert/strict";

const load = () => import("../src/api/provenance.ts");

const event = (at, action, update_id) => ({ at, channel: "telegram", action, update_id });

test("provenance_text_formats_events", async () => {
  const { provenanceText } = await load();
  const events = [
    event("2026-12-24T09:00:00Z", "pause_run", 1),
    event("2026-12-24T09:05:07Z", "resume_run", 2),
  ];
  assert.equal(
    provenanceText(events),
    "Steered from Telegram: 2 action(s), last resume_run at 09:05:07 UTC",
  );
  assert.equal(
    provenanceText(events, (_en, uk) => uk),
    "Керування з Telegram: дій — 2, остання resume_run о 09:05:07 UTC",
  );
});

test("no_events_gives_null", async () => {
  const { provenanceText } = await load();
  assert.equal(provenanceText([]), null);
});
