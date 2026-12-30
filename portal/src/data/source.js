// Where the shell's data comes from: the Olympus core, or the demo server.
import { createClient } from "../api/client.ts";
import { createCoreSource } from "./core-source.js";
import { createDemoSource } from "./demo-source.js";

/** @returns {Promise<object>} core when GET /api/session answers 404, else demo. */
export async function detectSource(fetchImpl = (path) => fetch(path)) {
  let core = false;
  try {
    core = (await fetchImpl("/api/session")).status === 404;
  } catch {
    core = false;
  }
  return core ? createCoreSource(createClient()) : createDemoSource();
}
