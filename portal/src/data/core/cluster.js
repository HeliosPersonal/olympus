// Which integrations the running API has configured. Names and states only.
import { ApiError, apiGet } from "../../api/client.ts";

/** What the last good read answered, kept over a failed poll. */
const read = new WeakMap();

export default {
  pages: ["cluster"],
  unavailable: null,
  can: [],
  async load({ client }, data) {
    try {
      read.set(client, (await apiGet(client, "/api/v1/integrations")).integrations);
    } catch (err) {
      // A server, or an ingress, without the route: the screen says so.
      if (!(err instanceof ApiError && err.status === 404)) throw err;
      read.set(client, null);
    } finally {
      if (read.has(client)) data.integrations = read.get(client);
    }
  },
  actions() {
    return {};
  },
};
