// The demo's writes: each is a change to the browser-side workspace, saved by the shell.
import { start, act, answer, createTask, applicationGraph, profiles, validate } from "../../workflow/engine.js";
import { operationalProfiles } from "../../workflow/runners.js";

export function demoActions({ change, account }) {
  const onTask = (taskId, fn, label) =>
    change((d) => {
      const task = d.tasks.find((t) => t.id === taskId);
      fn(task, d.projects.find((p) => p.id === task.project));
    }, label);
  return {
    async createTask(projectId, values) {
      const task = Object.assign(
        createTask("GF-" + crypto.randomUUID().slice(0, 6), values.title, projectId),
        values,
      );
      const saved = await change((d) => {
        task.log.push({
          id: crypto.randomUUID(),
          time: Date.now(),
          label: "Task created",
          actor: account.name,
        });
        d.tasks.unshift(task);
      });
      return saved ? task.id : null;
    },
    startTask: (taskId) => onTask(taskId, start),
    stepAction: (taskId, nodeId, action) => onTask(taskId, (t) => act(t, nodeId, action)),
    answerStep: (taskId, nodeId, text) => onTask(taskId, (t) => answer(t, nodeId, text)),
    setBudget: (taskId, usd) =>
      onTask(
        taskId,
        (t) => {
          t.budget = usd;
        },
        "Budget updated · " + taskId,
      ),
    async createProject(values) {
      const saved = await change(
        (d) =>
          d.projects.push({
            ...values,
            graph: applicationGraph(values.targets),
            profiles: structuredClone(profiles),
            version: 1,
          }),
        "Provisioned · " + values.id,
        values.id,
      );
      return saved ? values.id : null;
    },
    publishWorkflow: (projectId, graph) =>
      change(
        (d) => {
          validate(graph);
          const project = d.projects.find((p) => p.id === projectId);
          project.graph = graph;
          project.version++;
        },
        "Workflow published",
        projectId,
      ),
    saveProfile: (projectId, role, values) =>
      change(
        (d) => {
          const project = d.projects.find((p) => p.id === projectId);
          project.profiles[role] = { ...(project.profiles[role] || operationalProfiles[role]), ...values };
          project.version++;
        },
        "Agent profile updated · " + role,
        projectId,
      ),
  };
}
