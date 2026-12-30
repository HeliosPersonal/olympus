import React from "react";
import { Metrics as Report } from "../metrics.jsx";
import { Stats } from "../common.jsx";

export function Metrics({ tasks }) {
  return <Report tasks={tasks} cards={(data) => <Stats data={data} />} />;
}
