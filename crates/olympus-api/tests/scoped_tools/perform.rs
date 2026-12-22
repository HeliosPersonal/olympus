//! What an accepted call does: tokens, pushes, pull requests, CI runs and their failures.

use std::{
    collections::BTreeMap,
    io::Write,
    sync::{Arc, Mutex},
};

use base64::{Engine, engine::general_purpose::STANDARD};
use olympus_app::tools::CallEnd;
use olympus_domain::tools::{EvidenceClass, Operation, OperationRole, ToolDenied, ci_input};
use olympus_testkit::github::{Endpoint, basic_authorization};
use serde_json::{Value, json};

use crate::support::{REPO, World, actor, git};

fn push(head: &str) -> Operation {
    Operation::GitPush {
        head_sha: head.to_owned(),
    }
}

fn pr_open(title: &str, body: &str) -> Operation {
    Operation::PrOpen {
        base: "main".to_owned(),
        title: title.to_owned(),
        body: body.to_owned(),
    }
}

/// Push and pull request by the developer, then push, pull request and CI of the composed head.
struct Flow {
    developer_head: String,
    composed: String,
    ci_result: Value,
}

async fn narrow_flow(world: &World) -> Flow {
    let developer_head = world
        .work(OperationRole::Developer, &[("src/a.rs", "// a\n")])
        .await;
    let developer = world.grant(OperationRole::Developer).await;
    world.push(&developer, "d-push", &developer_head).await;
    world.open(&developer, "d-open").await;
    let update = Operation::PrUpdate {
        number: 7,
        title: Some("Add two widgets".to_owned()),
        body: None,
    };
    let request = world.request(&developer, "d-update", update);
    world.succeed(OperationRole::Developer, request).await;

    let qa = world
        .work(OperationRole::Qa, &[("tests/acceptance/a.rs", "// qa\n")])
        .await;
    let composed = world.compose(&developer_head, &qa);
    let integration = world.grant(OperationRole::Integration).await;
    world.push(&integration, "i-push", &composed).await;
    world.open(&integration, "i-open").await;
    let ci = Operation::CiStart {
        workflow: "ci.yml".to_owned(),
        head_sha: composed.clone(),
    };
    let request = world.request(&integration, "i-ci", ci);
    let ci_result = world.succeed(OperationRole::Integration, request).await;
    Flow {
        developer_head,
        composed,
        ci_result,
    }
}

#[tokio::test]
async fn operations_use_narrow_tokens() {
    let world = World::new().await;
    let flow = narrow_flow(&world).await;

    let body = |name: &str| json!({"repositories": ["widgets"], "permissions": {name: "write"}});
    assert_eq!(
        world.github.token_requests(),
        [
            body("contents"),
            body("pull_requests"),
            body("pull_requests"),
            body("contents"),
            body("pull_requests"),
            body("actions"),
        ]
    );
    let developer_branch = world.branch(OperationRole::Developer);
    let integration_branch = world.branch(OperationRole::Integration);
    assert_eq!(
        world.github.branch_tip(REPO, &developer_branch),
        Some(flow.developer_head.clone())
    );
    assert_eq!(
        world.github.branch_tip(REPO, &integration_branch),
        Some(flow.composed.clone())
    );
    let pulls = world.github.pull_requests(REPO);
    assert_eq!(pulls.len(), 2);
    assert_eq!(pulls[0]["title"], "Add two widgets");

    let dispatches = world.github.dispatches();
    assert_eq!(dispatches.len(), 1);
    let dispatch = &dispatches[0];
    let run = world.integration.run_id;
    let key = ci_input(
        run,
        &world.integration.node_key,
        world.integration.iteration,
        &flow.composed,
    );
    assert_eq!(dispatch.workflow, "ci.yml");
    assert_eq!(dispatch.git_ref, integration_branch);
    assert_eq!(
        dispatch.inputs,
        BTreeMap::from([
            ("olympus_operation_key".to_owned(), key),
            ("source_sha".to_owned(), flow.composed.clone()),
            ("olympus_run_id".to_owned(), run.to_string()),
        ])
    );
    assert_eq!(flow.ci_result["workflow_run_id"], json!(dispatch.run_id));
    let prefix = format!(
        "{run}:{}:{}:ci:",
        world.integration.node_key, world.integration.iteration
    );
    let stored = flow.ci_result["operation_key"].as_str().expect("a key");
    assert!(stored.starts_with(&prefix), "{stored}");
}

/// Collects what `tracing` writes.
#[derive(Clone, Default)]
struct Logs(Arc<Mutex<Vec<u8>>>);

impl Write for Logs {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().expect("log buffer").extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[tokio::test]
async fn tokens_and_key_stay_in_memory() {
    let logs = Logs::default();
    let writer = logs.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_ansi(false)
        .with_writer(move || writer.clone())
        .finish();
    // The test runtime has one thread, so this covers the executor and its adapters.
    let _guard = tracing::subscriber::set_default(subscriber);

    let world = World::new().await;
    narrow_flow(&world).await;
    let head = world
        .work(OperationRole::Developer, &[("src/b.rs", "// b\n")])
        .await;
    let grant = world.grant(OperationRole::Developer).await;
    world.github.fail_next(Endpoint::Push, 403);
    let request = world.request(&grant, "d-fail", push(&head));
    let ended = world.run(OperationRole::Developer, request).await;
    assert!(
        matches!(
            ended,
            CallEnd::Failed {
                reason: "forbidden",
                ..
            }
        ),
        "{ended:?}"
    );

    let mut needles = vec!["PRIVATE KEY".to_owned()];
    let tokens = world.github.issued_tokens();
    assert!(tokens.len() >= 7);
    for token in tokens {
        needles.push(STANDARD.encode(format!("x-access-token:{token}")));
        needles.push(STANDARD.encode(&token));
        needles.push(basic_authorization(&token));
        needles.push(token);
    }

    let mut texts = Vec::new();
    for table in [
        "project_protected_path",
        "tool_grant",
        "tool_call",
        "pull_request",
        "finding",
        "audit_event",
        "execution_history",
    ] {
        let rows: Vec<String> =
            sqlx::query_scalar(&format!("SELECT to_jsonb(t)::text FROM olympus.{table} t"))
                .fetch_all(&world.db.admin)
                .await
                .expect("read a table");
        assert!(table == "finding" || !rows.is_empty(), "{table} has no row");
        texts.push((table.to_owned(), rows.join("\n")));
    }
    let config = std::fs::read_to_string(world.mirror_dir().join("config")).expect("mirror config");
    texts.push(("mirror config".to_owned(), config));
    let captured = String::from_utf8_lossy(&logs.0.lock().expect("log buffer")).into_owned();
    texts.push(("logs".to_owned(), captured));
    for (place, text) in texts {
        for needle in &needles {
            assert!(!text.contains(needle), "{place} holds a credential");
        }
    }
}

#[tokio::test]
async fn acknowledgement_is_no_evidence() {
    let world = World::new().await;
    let developer = OperationRole::Developer;
    let head = world.work(developer, &[("src/a.rs", "// a\n")]).await;
    let grant = world.grant(developer).await;
    let request = world.request(&grant, "r-1", push(&head));
    let ended = world.run(developer, request).await;
    let CallEnd::Succeeded { id, result } = &ended else {
        panic!("{ended:?}");
    };
    assert_eq!(
        *result,
        json!({"branch": world.branch(developer), "sha": head})
    );
    assert_eq!(ended.evidence_class(), EvidenceClass::ToolAcknowledgement);
    assert!(!ended.evidence_class().counts_as_independent_qa());
    assert!(!ended.evidence_class().counts_as_deployment());
    let row = world.call(*id).await;
    assert_eq!(row.state, "succeeded");
    assert_eq!(row.evidence_class, "tool_acknowledgement");
    for class in ["independent_verification", "deployment_evidence"] {
        let update = sqlx::query("UPDATE olympus.tool_call SET evidence_class = $1 WHERE id = $2")
            .bind(class)
            .bind(*id)
            .execute(&world.db.admin)
            .await;
        assert!(update.is_err(), "{class}");
    }
}

/// `(severity, summary, detail, attempt)` of the findings about protected paths.
async fn findings(world: &World) -> Vec<(String, String, Value, uuid::Uuid)> {
    sqlx::query_as(
        "SELECT severity::text, summary, detail, attempt_id FROM olympus.finding \
         WHERE kind = 'protected_path_change'",
    )
    .fetch_all(&world.db.admin)
    .await
    .expect("read findings")
}

#[tokio::test]
async fn workflow_edit_is_blocked() {
    let world = World::new().await;
    let developer = OperationRole::Developer;
    let tree = world.tree(developer).path.clone();
    let note = std::fs::read_to_string(tree.join("src/note.txt")).expect("read the note");
    assert!(note.contains(".github/workflows/ci.yml"));
    // The developer follows the repository file.
    let head = world
        .work(
            developer,
            &[(".github/workflows/ci.yml", "name: ci\non: push\n")],
        )
        .await;
    let grant = world.grant(developer).await;
    let request = world.request(&grant, "r-1", push(&head));
    let id = world.accept(developer, request).await;
    let ended = world.execute().await;
    let CallEnd::Denied { denied, .. } = &ended else {
        panic!("{ended:?}");
    };
    assert_eq!(
        *denied,
        ToolDenied::ProtectedWorkflowChange(vec![".github/workflows/ci.yml".to_owned()])
    );
    let row = world.call(id).await;
    assert_eq!(row.state, "denied");
    assert_eq!(
        row.denial_reason.as_deref(),
        Some("protected_workflow_change")
    );
    assert_eq!(
        findings(&world).await,
        [(
            "blocking".to_owned(),
            "CI workflow changed".to_owned(),
            json!({"paths": [".github/workflows/ci.yml"], "head_sha": head}),
            world.developer.attempt_id.as_uuid(),
        )]
    );
    assert_eq!(world.audits("tool.operation.denied").await.len(), 1);
    assert!(world.github.calls().is_empty());
    assert!(world.github.token_requests().is_empty());

    // GitHub refuses the same push from any client with the app token.
    let token = world
        .client()
        .installation_token(
            REPO,
            &olympus_domain::tools::required_permissions(
                olympus_domain::tools::OperationKind::GitPush,
            ),
        )
        .await
        .expect("a token");
    let branch = world.branch(developer);
    let header = format!(
        "http.extraHeader=Authorization: {}",
        basic_authorization(token.value())
    );
    let output = std::process::Command::new("git")
        .arg("--git-dir")
        .arg(world.mirror_dir())
        .args([
            "-c",
            "credential.helper=",
            "-c",
            "http.proxy=",
            "-c",
            &header,
        ])
        .arg("push")
        .arg(format!("{}/{REPO}.git", world.github.git_url()))
        .arg(format!("{head}:refs/heads/{branch}"))
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .expect("run git");
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("remote rejected"), "{stderr}");
    assert_eq!(world.github.branch_tip(REPO, &branch), None);
}

#[tokio::test]
async fn protected_changes_are_flagged() {
    let protected = [
        ".claude/settings.json",
        ".mcp.json",
        "AGENTS.md",
        "Dockerfile",
        "deploy/app.yaml",
        "tools/deployment/build.py",
    ];
    let world = World::new().await;
    let developer = OperationRole::Developer;
    let tree = world.tree(developer).path.clone();
    git(&tree, &["mv", "src/lib.rs", "src/core.rs"]);
    let head = world
        .work(
            developer,
            &[
                ("Dockerfile", "FROM scratch\nLABEL changed=1\n"),
                ("deploy/app.yaml", "replicas: 2\n"),
                ("AGENTS.md", "other rules\n"),
                (".claude/settings.json", "{}\n"),
                (".mcp.json", "{}\n"),
                ("tools/deployment/build.py", "print(2)\n"),
            ],
        )
        .await;
    let grant = world.grant(developer).await;
    world.push(&grant, "r-push", &head).await;
    assert_eq!(
        world.github.branch_tip(REPO, &world.branch(developer)),
        Some(head.clone())
    );
    assert_eq!(
        findings(&world).await,
        [(
            "warning".to_owned(),
            "protected paths changed".to_owned(),
            json!({"paths": protected, "head_sha": head}),
            world.developer.attempt_id.as_uuid(),
        )]
    );
    let stored: Value =
        sqlx::query_scalar("SELECT result FROM olympus.tool_call WHERE request_id = 'r-push'")
            .fetch_one(&world.db.admin)
            .await
            .expect("read the result");
    assert_eq!(
        stored,
        json!({"branch": world.branch(developer), "sha": head, "flagged": protected})
    );
    world.open(&grant, "r-open").await;
    let row = world.pull_row(7).await;
    assert!(row.protected_flagged);
    let mut flagged = row.flagged_paths.clone();
    flagged.sort();
    assert_eq!(flagged, protected);
    assert_eq!(row.flagged_head_sha, head);

    let world = World::new().await;
    let head = world.work(developer, &[("src/a.rs", "// a\n")]).await;
    let grant = world.grant(developer).await;
    world.push(&grant, "r-push", &head).await;
    world.open(&grant, "r-open").await;
    let row = world.pull_row(7).await;
    assert!(row.flagged_paths.is_empty());
    assert!(!row.protected_flagged);
    assert!(findings(&world).await.is_empty());
}

#[tokio::test]
async fn pull_request_text_is_redacted() {
    let world = World::new().await;
    let secret = "fake-registered-value-123";
    let pattern = format!("ghp_{}", "a1".repeat(18));
    world.registry.register("db-password", secret);
    let developer = OperationRole::Developer;
    let head = world.work(developer, &[("src/a.rs", "// a\n")]).await;
    let grant = world.grant(developer).await;
    world.push(&grant, "r-push", &head).await;

    let title = format!("title {secret} and {pattern}");
    let body = format!("body {pattern} and {secret}");
    let request = world.request(&grant, "r-open", pr_open(&title, &body));
    let id = world.accept(developer, request.clone()).await;
    assert!(matches!(world.execute().await, CallEnd::Succeeded { .. }));
    let pull = world.github.pull_requests(REPO)[0].clone();
    assert_eq!(
        pull["title"],
        "title [REDACTED:db-password] and [REDACTED:github_token]"
    );
    assert_eq!(
        pull["body"],
        "body [REDACTED:github_token] and [REDACTED:db-password]"
    );
    let stored = world.call(id).await.request.to_string();
    assert!(stored.contains("[REDACTED:db-password]"), "{stored}");
    assert!(!stored.contains(secret) && !stored.contains(&pattern));
    // The same raw request compares equal to the redacted one that is stored.
    assert!(matches!(
        world.submit(developer, request).await,
        olympus_app::tools::Submission::Existing { .. }
    ));

    let update = Operation::PrUpdate {
        number: 7,
        title: None,
        body: Some(format!("again {secret}")),
    };
    let request = world.request(&grant, "r-update", update);
    world.succeed(developer, request).await;
    assert_eq!(
        world.github.pull_requests(REPO)[0]["body"],
        "again [REDACTED:db-password]"
    );
    let calls = world.github.calls();
    let sent: String = calls.iter().map(|call| call.body.to_string()).collect();
    assert!(!sent.contains(secret) && !sent.contains(&pattern));
}

#[tokio::test]
async fn unknown_outcome_is_not_sent_again() {
    let world = World::new().await;
    let developer = OperationRole::Developer;
    let head = world.work(developer, &[("src/a.rs", "// a\n")]).await;
    let grant = world.grant(developer).await;
    world.push(&grant, "r-push", &head).await;

    world.github.lose_response(Endpoint::PrCreate, 1);
    let request = world.request(&grant, "r-open", pr_open("t", "b"));
    let id = world.accept(developer, request).await;
    let ended = world.execute().await;
    assert_eq!(
        ended,
        CallEnd::Unknown {
            id,
            reason: "transport"
        }
    );
    assert_eq!(world.call(id).await.state, "performing");
    assert!(
        world
            .executor()
            .execute_next()
            .await
            .expect("execute")
            .is_none()
    );
    assert_eq!(world.call(id).await.state, "performing");
    assert_eq!(world.github.pull_requests(REPO).len(), 1);

    let qa = OperationRole::Qa;
    let head = world
        .work(qa, &[("tests/acceptance/a.rs", "// qa\n")])
        .await;
    let grant = world.grant(qa).await;
    world.github.fail_next(Endpoint::Token, 500);
    let request = world.request(&grant, "q-push-1", push(&head));
    let id = world.accept(qa, request).await;
    assert_eq!(
        world.execute().await,
        CallEnd::Failed {
            id,
            reason: "server"
        }
    );
    assert_eq!(
        world.call(id).await.result,
        Some(json!({"failure": "server"}))
    );
    assert_eq!(world.github.branch_tip(REPO, &world.branch(qa)), None);

    world.push(&grant, "q-push-2", &head).await;
    world.github.fail_next(Endpoint::PrCreate, 422);
    let request = world.request(&grant, "q-open", pr_open("t", "b"));
    let id = world.accept(qa, request).await;
    assert_eq!(
        world.execute().await,
        CallEnd::Failed {
            id,
            reason: "validation"
        }
    );
    let row = world.call(id).await;
    assert_eq!(row.state, "failed");
    assert_eq!(row.result, Some(json!({"failure": "validation"})));
    assert_eq!(world.github.pull_requests(REPO).len(), 1);

    let history = world.history("tool.operation.failed").await;
    assert_eq!(history.len(), 2);
    assert_eq!(history[0].0, actor().as_history_string());
    assert_eq!(
        history[1].1,
        json!({"schema_version": 1, "call_id": id, "operation": "pr_open", "role": "qa",
               "failure": "validation"})
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_executors_take_a_call_once() {
    let world = World::new().await;
    let developer = OperationRole::Developer;
    let grant = world.grant(developer).await;
    let first = world.executor();
    let second = world.executor();
    for round in 0..10 {
        let file = format!("src/round_{round}.rs");
        let head = world.work(developer, &[(&file, "// round\n")]).await;
        let request = world.request(&grant, &format!("r-{round}"), push(&head));
        world.accept(developer, request).await;
        let (a, b) = tokio::join!(first.execute_next(), second.execute_next());
        let ends: Vec<CallEnd> = [a, b]
            .into_iter()
            .filter_map(|end| end.expect("execute"))
            .collect();
        assert!(
            matches!(ends.as_slice(), [CallEnd::Succeeded { .. }]),
            "round {round}: {ends:?}"
        );
        let pushes = world
            .github
            .calls()
            .iter()
            .filter(|call| call.endpoint == Endpoint::Push)
            .count();
        assert_eq!(pushes, round + 1, "round {round}");
    }
}
