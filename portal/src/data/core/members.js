// The members of the workspace under Access. Only the owner may read or change them.
import { apiGet, apiPost } from "../../api/client.ts";

/** What the last good read answered, kept over a failed poll. */
const read = new WeakMap();

const PATH = "/api/v1/members";
const member = (id) => `${PATH}/${encodeURIComponent(id)}`;

// Both languages travel with the error: the dialog picks one.
const REFUSALS = {
  member_exists: [
    "This user is already registered. A revoked user cannot be added again.",
    "Цього користувача вже зареєстровано. Відкликаного користувача не можна додати знову.",
  ],
  invalid_project: ["One of the projects no longer exists.", "Одного з проєктів уже немає."],
  invalid_request: ["The core refused these values.", "Ядро відхилило ці значення."],
  member_revoked: [
    "This member was revoked, so their projects cannot be changed.",
    "Цього учасника відкликано, тому його проєкти не можна змінити.",
  ],
  member_not_found: ["This member no longer exists.", "Такого учасника вже немає."],
};

export default {
  pages: ["access"],
  unavailable: null,
  can: [],
  async load({ client, account }, data) {
    if (account?.role !== "admin") return;
    try {
      read.set(client, (await apiGet(client, PATH)).members);
    } finally {
      if (read.has(client)) data.members = read.get(client);
    }
  },
  actions({ client, reload }) {
    const write = async (path, body) => {
      try {
        await apiPost(client, path, body);
      } catch (err) {
        const [en, uk] = REFUSALS[err.code] ?? [
          "Could not save: " + err.message,
          "Не вдалося зберегти: " + err.message,
        ];
        throw Object.assign(new Error(en, { cause: err }), { uk });
      }
      await reload();
    };
    return {
      addObserver: (observer) => write(PATH, { ...observer, role: "observer" }),
      setObserverProjects: (id, projectIds) =>
        write(member(id) + "/role", { role: "observer", project_ids: projectIds }),
      revokeMember: (id) => write(member(id) + "/revoke", {}),
    };
  },
};
