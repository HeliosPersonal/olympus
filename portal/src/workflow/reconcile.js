// Merge disjoint edits after an optimistic concurrency conflict. Ordered workflow
// graphs, histories and task records are atomic within their owning entity.
const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);
function mergeValue(base, draft, latest) {
  if (same(base, draft)) return latest;
  if (same(base, latest) || same(draft, latest)) return draft;
  if (
    [base, draft, latest].every(
      (x) => x && typeof x === "object" && !Array.isArray(x),
    )
  ) {
    return Object.fromEntries(
      [...new Set([...Object.keys(draft), ...Object.keys(latest)])].map((k) => [
        k,
        mergeValue(base[k], draft[k], latest[k]),
      ]),
    );
  }
  throw Error("This item changed in another session. Review it and retry.");
}
export function reconcile(base, draft, latest) {
  const result = { ...latest };
  for (const name of ["projects", "tasks", "audit"]) {
    const old = base[name] || [],
      next = draft[name] || [],
      remote = latest[name] || [];
    result[name] = [...new Set([...next, ...remote].map((x) => x.id))]
      .map((id) =>
        mergeValue(
          old.find((x) => x.id === id),
          next.find((x) => x.id === id),
          remote.find((x) => x.id === id),
        ),
      )
      .filter(Boolean);
  }
  result.connections = mergeValue(
    base.connections,
    draft.connections,
    latest.connections,
  );
  return result;
}
