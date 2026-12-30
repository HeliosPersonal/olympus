// A screen the core has no data for yet says why, instead of showing anything made up.
import React from "react";
import { tr } from "../i18n.js";

export function Unavailable({ reason }) {
  return (
    <section className="pad" role="note">
      <h2>{tr("Not available yet", "Поки недоступно")}</h2>
      <p>{tr(reason.en, reason.uk)}</p>
    </section>
  );
}
