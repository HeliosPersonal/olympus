// The project's release targets and candidates, and the observation and rollback of the newest one per target.
import { ApiError, apiGet, apiPost } from "../../api/client.ts";

/** What the last good read of each project answered, kept over a failed poll. */
const read = new WeakMap();

const project = (projectId) => "/api/v1/projects/" + encodeURIComponent(projectId);

// Both languages travel with the error: the form picks one.
const REFUSALS = {
  invalid_target: [
    "Every value must be 1 to 200 characters. The target name takes lowercase letters, digits and hyphens, and a digest is sha256: with 64 hex digits.",
    "Кожне значення має містити від 1 до 200 символів. Назва цілі складається з малих латинських літер, цифр і дефісів, а digest — це sha256: і 64 hex-цифри.",
  ],
  target_release_pending: [
    "A release of this target is waiting to be approved or deployed, so it cannot be changed. Let that run finish, or cancel it, then save again.",
    "Реліз на цю ціль очікує погодження або розгортання, тому її не можна змінити. Дочекайся завершення запуску або скасуй його і збережи ще раз.",
  ],
  target_approval_open: [
    "An approval of this target is still open, so it cannot be changed. Revoke the approval or wait until it expires, then finish or cancel its run.",
    "Погодження для цієї цілі ще чинне, тому її не можна змінити. Відклич погодження або дочекайся його завершення, а потім заверши чи скасуй запуск.",
  ],
  target_deploy_in_flight: [
    "A deployment or rollback of this target is in flight, so it cannot be changed. Save again after its result is reported.",
    "Триває розгортання або відкат на цю ціль, тому її не можна змінити. Збережи ще раз після звіту про результат.",
  ],
  base_digest_fixed: [
    "The base digest of a registered target cannot be changed.",
    "Базовий digest зареєстрованої цілі змінити не можна.",
  ],
};

/** `field` of the answer; a 404 means there is none. */
async function optional(client, path, field) {
  try {
    return (await apiGet(client, path))[field];
  } catch (err) {
    if (err instanceof ApiError && err.status === 404) return null;
    throw err;
  }
}

async function releases(client, projectId) {
  const root = project(projectId);
  const [{ candidates }, { targets }] = await Promise.all([
    apiGet(client, root + "/release-candidates"),
    apiGet(client, root + "/release-targets"),
  ]);
  // Newest first, so the first of a target is its newest.
  const first = new Map();
  for (const candidate of candidates) if (!first.has(candidate.target)) first.set(candidate.target, candidate);
  const newest = Object.fromEntries(
    await Promise.all(
      [...first].map(async ([target, candidate]) => {
        const run = root + "/runs/" + encodeURIComponent(candidate.run_id);
        const [observation, rollback] = await Promise.all([
          optional(client, run + "/observation", "observation"),
          optional(client, run + "/rollback", "rollback"),
        ]);
        return [target, { observation, rollback }];
      }),
    ),
  );
  return { projectId, targets, candidates, newest };
}

export default {
  pages: ["env"],
  unavailable: null,
  can: [],
  async load(ctx, data) {
    const { client } = ctx;
    const id = ctx.view.projectId;
    if (!id) return;
    if (!read.has(client)) read.set(client, new Map());
    const known = read.get(client);
    try {
      known.set(id, await releases(client, id));
    } finally {
      data.releases = known.get(id);
    }
  },
  actions({ client, reload }) {
    return {
      async saveTarget(projectId, target) {
        try {
          await apiPost(client, project(projectId) + "/release-targets", target);
        } catch (err) {
          const [en, uk] = REFUSALS[err.code] ?? [
            "Could not save: " + err.message,
            "Не вдалося зберегти: " + err.message,
          ];
          throw Object.assign(new Error(en, { cause: err }), { uk });
        }
        await reload();
      },
    };
  },
};
