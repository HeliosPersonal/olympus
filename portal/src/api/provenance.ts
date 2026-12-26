// How Telegram steered a run, in one line of text.

export type ProvenanceEvent = { at: string; channel: "telegram"; action: string; update_id: number };

export function provenanceText(
  events: ProvenanceEvent[],
  tr: (en: string, uk: string) => string = (en) => en,
): string | null {
  const last = events.at(-1);
  if (!last) return null;
  const at = new Date(last.at).toISOString().slice(11, 19);
  return tr(
    `Steered from Telegram: ${events.length} action(s), last ${last.action} at ${at} UTC`,
    `Керування з Telegram: дій — ${events.length}, остання ${last.action} о ${at} UTC`,
  );
}
