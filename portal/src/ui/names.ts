// What a person calls the internal names of the core: step keys, roles, reasons, events, actors.
import { tr } from "./i18n.js";

type Pair = [string, string];
const own = (map: Record<string, Pair>, key: string) => (Object.hasOwn(map, key) ? tr(...map[key]) : null);
/** `rework_limit_reached` as `rework limit reached`, for a code with no words of its own. */
const spaced = (code: string) => code.replace(/[_.]+/g, " ");
const capital = (text: string) => text.charAt(0).toUpperCase() + text.slice(1);

const STEPS: Record<string, Pair> = {
  context: ["Context", "Контекст"],
  analysis: ["Analysis", "Аналіз"],
  developer: ["Development", "Розробка"],
  qa: ["Tests", "Тести"],
  join_dev_qa: ["Join", "Обʼєднання"],
  paired_verify: ["Paired check", "Спільна перевірка"],
  oracle_review: ["Oracle review", "Рев’ю Oracle"],
  oracle_gate: ["Oracle gate", "Гейт Oracle"],
  gate_implementation: ["Code gate", "Гейт коду"],
  gate_tests: ["Test gate", "Гейт тестів"],
  ci: ["CI", "CI"],
  ci_gate: ["CI gate", "Гейт CI"],
  merge: ["Merge", "Злиття"],
  candidate: ["Candidate build", "Збірка кандидата"],
  approval: ["Approval", "Погодження"],
  deploy: ["Deploy", "Розгортання"],
};
/** The title of a step: the workflow's own, unless it is only the key. */
export const stepName = (key: string, title?: string | null): string =>
  title && title !== key ? title : (own(STEPS, key) ?? title ?? key);

const ROLES: Record<string, Pair> = {
  explorer: ["Explorer", "Дослідник"],
  analyst: ["Business analyst", "Бізнес-аналітик"],
  developer: ["Developer", "Розробник"],
  qa: ["Test engineer", "Тестувальник"],
  oracle: ["Oracle", "Oracle"],
  human: ["Owner", "Власник"],
  release: ["Release automation", "Автоматика релізу"],
};
export const roleLabel = (role: string): string => own(ROLES, role) ?? role;

const REASONS: Record<string, Pair> = {
  rework_limit_reached: ["rework limit reached", "вичерпано ліміт доопрацювань"],
  quota_exhausted: ["quota exhausted", "квоту вичерпано"],
  paused_by_owner: ["paused by the owner", "призупинено власником"],
  credential_isolation_required: [
    "agent credentials are not isolated yet",
    "облікові дані агентів ще не ізольовані",
  ],
  approval_rejected: ["approval rejected", "погодження відхилено"],
  auth_expired: ["agent sign-in expired", "вхід агента прострочений"],
  candidate_timeout: ["the candidate build timed out", "збірка кандидата не вклалася в час"],
  merge_timeout: ["the merge timed out", "злиття не вклалося в час"],
  owner_merge_timeout: ["the owner's merge timed out", "злиття власником не відбулося вчасно"],
  held_again: ["held again", "знову утримано"],
  profile_missing: ["no published role profile", "немає опублікованого профілю ролі"],
  step_rejected: ["step rejected", "крок відхилено"],
  missing_build: ["no build evidence", "немає доказу збірки"],
  missing_tests: ["no test evidence", "немає доказу тестів"],
  missing_smoke: ["no smoke test evidence", "немає доказу smoke-тесту"],
  target_changed: ["the target changed since verification", "ціль змінилася після перевірки"],
};
export const reasonText = (code: string): string => own(REASONS, code) ?? spaced(code);

const STATUSES: Record<string, Pair> = {
  pending: ["pending", "очікує черги"],
  ready: ["ready", "готовий"],
  claimed: ["claimed", "взято в роботу"],
  running: ["running", "виконується"],
  waiting: ["waiting", "чекає"],
  succeeded: ["succeeded", "успішно"],
  failed: ["failed", "збій"],
  rejected: ["rejected", "відхилено"],
  blocked: ["blocked", "заблоковано"],
  cancelled: ["cancelled", "скасовано"],
  cancelling: ["cancelling", "скасовується"],
  suspended: ["suspended", "призупинено"],
  abandoned: ["abandoned", "покинуто"],
  paused: ["paused", "на паузі"],
  held: ["held", "утримується"],
  observing: ["observing", "триває спостереження"],
  healthy: ["healthy", "без проблем"],
  finding: ["problem found", "виявлено проблему"],
  unknown: ["unknown", "невідомо"],
  blocking: ["blocking", "блокує"],
};
export const statusWord = (status: string): string => own(STATUSES, status) ?? spaced(status);

const EVENTS: Record<string, Pair> = {
  "task.lifecycle.changed": ["Task state changed", "Стан задачі змінено"],
  "workflow.run.created": ["Run started", "Запуск створено"],
  "workflow.run.succeeded": ["Run succeeded", "Запуск успішний"],
  "workflow.run.failed": ["Run failed", "Запуск зі збоєм"],
  "workflow.run.blocked": ["Run blocked", "Запуск заблоковано"],
  "workflow.run.cancelled": ["Run cancelled", "Запуск скасовано"],
  "workflow.run.cancel_requested": ["Run cancel requested", "Запитано скасування запуску"],
  "workflow.run.paused": ["Run paused", "Запуск на паузі"],
  "workflow.run.held": ["Run held", "Запуск утримано"],
  "workflow.run.resumed": ["Run resumed", "Запуск відновлено"],
  "workflow.run.rerun_started": ["Rerun started", "Повторний запуск розпочато"],
  "workflow.step.ready": ["Step ready", "Крок готовий"],
  "workflow.step.claimed": ["Step taken", "Крок взято в роботу"],
  "workflow.step.waiting": ["Step waiting", "Крок чекає"],
  "workflow.step.succeeded": ["Step succeeded", "Крок успішний"],
  "workflow.step.failed": ["Step failed", "Крок зі збоєм"],
  "workflow.step.rejected": ["Step rejected", "Крок відхилено"],
  "workflow.step.blocked": ["Step blocked", "Крок заблоковано"],
  "workflow.step.cancelled": ["Step cancelled", "Крок скасовано"],
  "workflow.step.deferred": ["Step deferred", "Крок відкладено"],
  "workflow.receipt.recorded": ["Step result recorded", "Результат кроку записано"],
  "workflow.signal.received": ["Decision received", "Рішення отримано"],
  "workflow.signal.consumed": ["Decision applied", "Рішення застосовано"],
  "workflow.rework.started": ["Rework started", "Розпочато доопрацювання"],
  "workflow.revision.published": ["Workflow published", "Workflow опубліковано"],
  "release.candidate.created": ["Release candidate created", "Створено кандидата релізу"],
  "release.candidate.completed": ["Release candidate completed", "Кандидат релізу готовий"],
  "release.candidate.superseded": ["Release candidate replaced", "Кандидата релізу замінено"],
  "release.evidence.recorded": ["Release evidence recorded", "Доказ релізу записано"],
  "release.evidence.rejected": ["Release evidence rejected", "Доказ релізу відхилено"],
  "release.approval.consumed": ["Approval used by the deployment", "Погодження використано розгортанням"],
  "release.approval.revoked": ["Approval revoked", "Погодження відкликано"],
  "release.deployment.confirmed": ["Deployment confirmed", "Розгортання підтверджено"],
  "release.observation.started": ["Observation started", "Спостереження розпочато"],
  "release.observation.healthy": ["Observation found no problem", "Спостереження без проблем"],
  "release.observation.finding": ["Observation found a problem", "Спостереження виявило проблему"],
  "release.observation.unknown": ["Observation inconclusive", "Спостереження без висновку"],
  "release.rollback.proposed": ["Rollback proposed", "Запропоновано відкат"],
  "release.target.registered": ["Release target registered", "Ціль релізу зареєстровано"],
  "release.target.updated": ["Release target updated", "Ціль релізу оновлено"],
  "delivery.repository.set": ["Repository connected", "Репозиторій підключено"],
  "delivery.pull_request.opened": ["Pull request opened", "Pull request відкрито"],
  "agent.profile.published": ["Role profile published", "Профіль ролі опубліковано"],
  "auth.member.created": ["Member added", "Учасника додано"],
  "auth.member.revoked": ["Member revoked", "Учасника відкликано"],
  "auth.member.role_changed": ["Member projects changed", "Проєкти учасника змінено"],
  "auth.session.created": ["Signed in", "Вхід"],
  "auth.session.revoked": ["Session ended", "Сесію завершено"],
  "auth.owner.claimed": ["Owner claimed the workspace", "Власник зайняв простір"],
};
export const eventText = (kind: string): string => own(EVENTS, kind) ?? capital(spaced(kind));

/** `machine:olympus-observer` and the like; a member id says no more than the role. */
export function actorText(actor: string): string {
  const [type, ...rest] = actor.split(":");
  const name = rest.join(":");
  if (type === "system") return "Olympus";
  if (type === "owner") return tr("Owner", "Власник");
  if (type === "orchestrator") return tr("Orchestrator", "Оркестратор");
  if (type !== "machine" || !name) return actor;
  if (name === "olympus-observer") return tr("Release observer", "Спостерігач релізів");
  if (name === "olympus-admin") return tr("Administrator tool", "Інструмент адміністратора");
  const [source, ...repository] = name.split(":");
  if (source === "github-oidc") return `GitHub Actions · ${repository.join(":")}`;
  return `${tr("Automation", "Автоматика")} · ${name}`;
}
