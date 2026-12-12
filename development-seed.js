// Rehearsal scenarios for the local demo. The component names and repository
// paths describe the local projects; the work, evidence and usage are fictional.
export const projectScenarios = [
  {
    id: "overflow",
    name: "Overflow",
    repository: "overflow",
    version: 3,
    description:
      "Private LLM chat and Planning Poker, with a Next.js web app and independently deployed .NET services.",
    delivery:
      "Build service images, validate the Kustomize overlay and smoke-test chat and estimation before promotion.",
    resources: [
      "Overflow.EstimationService",
      "Overflow.ChatService",
      "webapp",
      "k8s/overlays",
    ],
    engineering:
      "Work in the owning .NET service and its Next.js caller. Preserve the estimation WebSocket contract and tenant boundaries.",
    verification:
      "Exercise the organizer and guest journeys in separate browser contexts. Include reconnects and authorization checks.",
  },
  {
    id: "learning",
    name: "Constant Learning",
    repository: "constant-learning",
    version: 2,
    description:
      "A personal Polish tutor. Learners start lessons in a Telegram Mini App, review vocabulary and schedule reminders.",
    delivery:
      "Build the ASP.NET Core app and bundled React SPA; exercise signed Mini App requests with test learner data.",
    resources: [
      "ConstantLearning.MiniApp",
      "ConstantLearning/Features",
      "ConstantLearning.Tests",
      "k8s/overlays",
    ],
    engineering:
      "Keep learner state on the server. Account for retried Telegram updates and duplicate answers from the Mini App.",
    verification:
      "Use a synthetic learner and test bot. Check lesson progress, learner isolation and reminder idempotency.",
  },
  {
    id: "helios",
    name: "Helios",
    repository: "infrastructure-helios",
    version: 4,
    description:
      "Terraform definitions for the shared K3s cluster, PostgreSQL, RabbitMQ, ingress and cluster observability.",
    delivery:
      "Validate Terraform, inspect the saved plan and require owner approval before applying changes to shared infrastructure.",
    resources: [
      "terraform/monitoring.tf",
      "terraform/postgres.tf",
      "terraform/ingress.tf",
      "grafana-dashboards/kubernetes-cluster.json",
    ],
    engineering:
      "Keep Terraform changes narrow. Document affected shared services and any replacement operations in the plan.",
    verification:
      "Inspect the saved plan and dashboard queries. Flag destructive actions and unexpected changes to unrelated services.",
  },
];

// age is minutes before the demo was initialized. Each completed historical
// block has a simulated token count and active duration; live runs use the
// normal runner. Evidence is intentionally concrete enough to inspect in the UI.
export const taskScenarios = [
  {
    id: "OVF-128",
    project: "overflow",
    title: "Розбіжності оцінок у Planning Poker",
    mode: "feature",
    priority: "high",
    age: 42,
    budget: 1.75,
    brief:
      "After a round closes, help the facilitator identify stories worth another discussion. Compare the spread of numeric votes without disclosing individual estimates.",
    criteria:
      "Rank closed stories by highest minus lowest numeric vote. Exclude abstentions; show “Not enough votes” for fewer than two numeric votes. Hide the ranking while voting is open.",
    run: [
      [
        "brief",
        3810,
        154,
        "Round summary contract: votes [3, 5, 8, abstain] yield spread 5; a single numeric vote has no rank. Include fixtures for a closed room and an active round.",
      ],
    ],
  },
  {
    id: "OVF-127",
    project: "overflow",
    title: "Фільтри історії чату",
    mode: "bug",
    priority: "high",
    age: 143,
    budget: 1.2,
    brief:
      "Open the second page of chat history, enter a title filter and return to the list from a matching conversation. The old unfiltered page reappears.",
    criteria:
      "Reset the cursor when the filter changes, retain the filter on back navigation and scope results to the signed-in profile.",
    run: [
      [
        "brief",
        2620,
        96,
        "Regression fixture: profile A has 31 conversations; a query matching one title on page two must return one row.",
      ],
      [
        "build",
        6980,
        283,
        "Saved the query-key change and list-state test before the worker stopped. Remaining work: wire the browser history restoration check.",
        "fail",
      ],
    ],
  },
  {
    id: "OVF-126",
    project: "overflow",
    title: "Експорт результатів сесії",
    mode: "feature",
    priority: "normal",
    age: 314,
    budget: 1.5,
    brief:
      "Give the organizer a CSV of the agreed estimates from a closed Planning Poker room.",
    criteria:
      "Export one row per completed story, quote titles with commas and reject requests from guests or open rooms.",
    run: [
      [
        "brief",
        2130,
        92,
        "CSV schema agreed: story title, agreed estimate and round count. Organizer-only export after room closure.",
      ],
      [
        "build",
        8540,
        407,
        "Implemented the closed-room export handler and an export action in the session summary. Quoted cells preserve commas and line breaks.",
      ],
      [
        "test",
        4980,
        173,
        "Validated closed/open room and organizer/guest combinations; a story titled “Search, sort” remains one CSV cell.",
      ],
      [
        "review",
        3210,
        128,
        "Checked authorization at the service boundary and compared exported values with revealed round results.",
      ],
      [
        "stage",
        0,
        181,
        "Staging smoke: organizer downloaded three story rows; the guest request returned 403. Production approval is pending.",
      ],
    ],
  },
  {
    id: "OVF-125",
    project: "overflow",
    title: "Сповіщення про завершення раунду",
    mode: "research",
    priority: "normal",
    age: 1260,
    budget: 0.65,
    brief:
      "Compare an in-room WebSocket notification with a queued notification for participants who have left a room.",
    criteria:
      "Document delivery guarantees, duplicate event behavior and whether an offline participant should receive a notification.",
  },
  {
    id: "OVF-124",
    project: "overflow",
    title: "Стани порожнього списку",
    mode: "feature",
    priority: "low",
    age: 2950,
    budget: 0.8,
    brief:
      "Differentiate an account with no conversations from a filter with no matching conversations.",
    criteria:
      "Offer “Start chat” for a new account and “Clear filter” for an empty search. Keep focus in the search field after clearing.",
  },
  {
    id: "OVF-122",
    project: "overflow",
    title: "Restore the current round after reconnect",
    mode: "bug",
    priority: "high",
    age: 4130,
    budget: 1.8,
    brief:
      "Disconnect the estimation client after voting and reconnect after the organizer reveals the cards. The old voting state can reappear.",
    criteria:
      "The reconnect snapshot matches the server round ID, revealed cards remain visible, and the reconnect does not add another vote.",
    run: [
      [
        "brief",
        1930,
        74,
        "Reproduction captured at the vote/reveal boundary with two participants.",
      ],
      [
        "build",
        10680,
        534,
        "Reconcile the server snapshot before accepting live WebSocket messages.",
      ],
      [
        "test",
        5230,
        205,
        "Verified reconnect before and after reveal with the same participant ID.",
      ],
      [
        "review",
        3410,
        138,
        "Confirmed clients cannot inject a vote into a previous round.",
      ],
      [
        "stage",
        0,
        142,
        "Smoke scenario rejoined one room after reveal without an additional vote.",
      ],
      ["prod", 0, 0, "", "approve"],
    ],
  },
  {
    id: "OVF-121",
    project: "overflow",
    title: "Keep a cancelled assistant reply out of chat history",
    mode: "bug",
    priority: "high",
    age: 2360,
    budget: 1.75,
    brief:
      "Cancel a streaming reply and immediately reopen the conversation. The history endpoint can return a partial assistant message as a completed reply.",
    criteria:
      "After cancellation, reopening the thread shows the last complete exchange. Finishing another reply in the same conversation still persists it exactly once.",
    run: [
      [
        "brief",
        2140,
        81,
        "Traced cancellation from the chat client to the streaming response writer and its history projection.",
      ],
      [
        "build",
        7930,
        426,
        "Kept incomplete response buffers outside the completed-message write path.",
      ],
      [
        "test",
        4420,
        193,
        "Covered client disconnect before the first token, after partial output and after the completion event.",
      ],
      [
        "review",
        2650,
        142,
        "Requested rework: cancellation after the final token could discard a successfully committed response.",
        "rework",
      ],
      [
        "build",
        3860,
        201,
        "Resumed from build-r1. Guarded the terminal state transition against late cancellation.",
      ],
      [
        "review",
        1930,
        83,
        "Rechecked the terminal-state race against the prior test report and the revised write path.",
      ],
      [
        "stage",
        0,
        108,
        "Smoke run cancelled one response and completed another; reloading the thread returned only the completed exchange.",
      ],
      ["prod", 0, 0, "", "approve"],
    ],
  },
  {
    id: "CL-18",
    project: "learning",
    title: "Повторення складних слів",
    mode: "feature",
    priority: "normal",
    age: 610,
    budget: 1.1,
    brief:
      "Offer a short review session from My Words for vocabulary with the highest historical error rate.",
    criteria:
      "Select at most 20 learned words for the current learner. Keep daily streak and daily lesson counters unchanged.",
  },
  {
    id: "CL-17",
    project: "learning",
    title: "Keep reminder time stable after changing timezone",
    mode: "bug",
    priority: "high",
    age: 87,
    budget: 1.35,
    brief:
      "A learner changes the timezone after a reminder was scheduled. The next notification can retain the previous UTC offset.",
    criteria:
      "Recalculate the next reminder from the new local time. Repeating the settings update must leave one pending reminder for the learner.",
    run: [
      [
        "brief",
        2810,
        105,
        "Test case: a 09:00 Warsaw reminder moved to UTC must retain the local 09:00 preference.",
      ],
      [
        "build",
        7340,
        315,
        "Recompute the next due instant on preference change and reuse the per-learner schedule key.",
      ],
    ],
  },
  {
    id: "CL-16",
    project: "learning",
    title: "Restore an unfinished lesson after reopening the Mini App",
    mode: "feature",
    priority: "normal",
    age: 1530,
    budget: 1.45,
    brief:
      "Return a learner to the next unanswered card when Telegram closes and reopens the Mini App.",
    criteria:
      "Persist answered cards, avoid scoring a duplicate submission, and load the same session only for the signed-in learner.",
    run: [
      [
        "brief",
        2480,
        84,
        "Specified reopen after card two of a five-card lesson and duplicate delivery of the second answer.",
      ],
      [
        "build",
        7850,
        410,
        "Rehydrate the active server-side session and reuse the answer idempotency key.",
      ],
      [
        "test",
        3710,
        162,
        "Test learner resumed on card three with two answers recorded. Another learner could not open that session.",
      ],
      [
        "review",
        2990,
        99,
        "Compared recovery behavior with the server-side session and signed initData decisions.",
      ],
      [
        "stage",
        0,
        154,
        "Reopened the test Mini App twice using synthetic learner data; the lesson retained its original session.",
      ],
      ["prod", 0, 0, "", "approve"],
    ],
  },
  {
    id: "CL-15",
    project: "learning",
    title: "Review ambiguous dictionary translations",
    mode: "research",
    priority: "low",
    age: 2110,
    budget: 0.55,
    brief:
      "Several Polish prompts have more than one valid Ukrainian answer. Inspect reported mistakes before changing normalization.",
    criteria:
      "Provide examples grouped by synonym, inflection and punctuation; propose which cases need an editorial decision.",
  },
  {
    id: "HEL-7",
    project: "helios",
    title: "Дашборд використання сховища",
    mode: "feature",
    priority: "normal",
    age: 117,
    budget: 1.3,
    brief:
      "Add a panel that lets the cluster owner distinguish PVC usage from node filesystem pressure.",
    criteria:
      "Show bytes used and capacity by namespace and claim. A missing capacity series should appear as unavailable rather than zero.",
    run: [
      [
        "brief",
        2240,
        91,
        "Separated volume growth from node pressure and selected kubelet volume stats for the claim-level view.",
      ],
      [
        "build",
        5620,
        257,
        "Updated the storage panel in grafana-dashboards/kubernetes-cluster.json; preserve namespace and PVC filters.",
      ],
      [
        "test",
        3250,
        145,
        "Validated panel JSON and checked a missing-capacity fixture against the unavailable state.",
      ],
    ],
  },
  {
    id: "HEL-6",
    project: "helios",
    title: "Verify PostgreSQL backup recovery in an isolated database",
    mode: "research",
    priority: "high",
    age: 1390,
    budget: 1.4,
    brief:
      "Prepare a restore rehearsal for the shared PostgreSQL instance using a disposable target database.",
    criteria:
      "Record recovery duration and a row-count comparison without changing application databases or their credentials.",
  },
  {
    id: "HEL-5",
    project: "helios",
    title: "Preserve namespace labels on workload telemetry",
    mode: "bug",
    priority: "normal",
    age: 3420,
    budget: 1.25,
    brief:
      "Shared service metrics can lose their namespace during collection, making workloads from different environments hard to compare.",
    criteria:
      "Keep namespace labels on the selected workload series and confirm the resulting Terraform plan changes monitoring resources only.",
    run: [
      [
        "brief",
        1820,
        75,
        "Limited the change to workload metrics collected by Alloy.",
      ],
      [
        "build",
        4830,
        222,
        "Adjusted the collection relabel rule for namespace on workload metrics.",
      ],
      [
        "test",
        2860,
        128,
        "Validated the sample PostgreSQL and ingress series retain distinct namespace labels.",
      ],
      [
        "review",
        3440,
        122,
        "Reviewed the Helm release diff and confirmed the selected labels have bounded cardinality.",
      ],
      [
        "stage",
        0,
        89,
        "Saved plan updates monitoring configuration; no resource replacement or deletion.",
      ],
      ["prod", 0, 0, "", "approve"],
    ],
  },
];
