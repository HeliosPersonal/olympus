import React from "react";
import { Profiles } from "../profiles.jsx";

export function Agents({ actions, admin, busy, p }) {
  return (
    <Profiles
      project={p}
      admin={admin}
      busy={busy}
      save={(role, values) => actions.saveProfile(p.id, role, values)}
    />
  );
}
