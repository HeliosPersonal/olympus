import React from "react";
import { CoreProfiles, Profiles } from "../profiles.jsx";

export function Agents({ actions, admin, busy, p, source }) {
  const save = (role, values) => actions.saveProfile(p.id, role, values);
  if (source.kind === "core") return <CoreProfiles key={p.id} project={p} admin={admin} save={save} />;
  return <Profiles project={p} admin={admin} busy={busy} save={save} />;
}
