# First live run: role inputs

Inputs for constant-learning-poc/T17. Publishing them is a production write: it needs the owner's approval, and T17 must not start before its prerequisites are done.

| File | Content |
|---|---|
| `developer.profile.json`, `qa.profile.json` | Role profile: Claude Code, `claude-sonnet-5`, medium effort, 40 turns, 15 minutes, 50000 run tokens, no failover |
| `developer.hosts.json`, `qa.hosts.json` | Egress allowlist: the model provider only |

The two 15-minute limits add up to the 30 minutes of the T17 contract. They do not count queueing, so the operator still stops the run at the bound.

`project_id` is a placeholder of zeros. Set `PROJECT_ID` to the UUID recorded by T12, then make filled copies outside the repository:

```bash
for role in developer qa; do jq --arg id "$PROJECT_ID" '.project_id = $id' "$role.profile.json" > "/tmp/$role.profile.json"; done
```

Deliver the files to the reviewed admin Pod and run the commands of the [T17 card](../../features/constant-learning-poc/tasks/t17.md#exact-administrative-commands) with `DEVELOPER_PROFILE`, `QA_PROFILE`, `DEVELOPER_HOSTS` and `QA_HOSTS` set to their paths there.

Only Developer and QA are published. Explorer, Business analyst and Oracle stay without a profile, and the portal shows "No profile" for them.
