// The demo server as a data source: the workspace is one document the browser edits and saves.
import { api } from "./demo/api.js";
import { demoActions } from "./demo/actions.js";
import { seed } from "../workflow/engine.js";
import { reconcile } from "../workflow/reconcile.js";

const KEY = "genetic-flux.demo.v1";

export function createDemoSource() {
  let account = null;
  return {
    kind: "demo",
    /** What the shell holds before the first load. */
    initial() {
      try {
        return JSON.parse(localStorage.getItem(KEY)) || seed();
      } catch {
        return seed();
      }
    },
    async session() {
      try {
        const config = await api("session");
        account = config.account ?? null;
        return { state: account ? "ready" : "signedOut", account, config };
      } catch (e) {
        return { state: "error", account: null, config: {}, error: e.message };
      }
    },
    async login(body) {
      ({ account } = await api("login", body));
      return account;
    },
    async claim() {},
    async logout() {
      await api("logout", {});
      account = null;
    },
    async load() {
      const w = await api("workspace");
      const old = localStorage.getItem(KEY);
      if (w.rev === 0 && old && account?.provider === "Demo" && account.role === "admin") {
        const migrated = JSON.parse(old);
        if (migrated.projects?.length && Array.isArray(migrated.tasks)) {
          const result = await api("workspace", { data: migrated, rev: 0 });
          localStorage.removeItem(KEY);
          return { data: result.data || migrated, rev: result.rev };
        }
      }
      return w;
    },
    /** Saves `draft`, merged with another session's change when the revision moved; `seen` gets that change. */
    async save(before, draft, rev, seen) {
      let payload = draft,
        result;
      try {
        result = await api("workspace", { data: payload, rev });
      } catch (e) {
        if (!e.message.startsWith("Workspace changed")) throw e;
        const remote = await api("workspace");
        seen(remote);
        payload = reconcile(before, draft, remote.data);
        result = await api("workspace", { data: payload, rev: remote.rev });
      }
      return { data: result.data || payload, rev: result.rev };
    },
    actions: demoActions,
    unavailable: () => null,
    can: () => true,
  };
}
