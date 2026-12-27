//! Parses the `stream-json` event stream of the Claude Code CLI.

use chrono::{DateTime, Utc};
use olympus_domain::agent_contract::{
    AdapterFailure, ModelSource, ResolvedModel, TurnRecord, Usage,
};
use serde_json::Value;

use super::failure::{Signals, classify};

#[derive(Debug)]
pub struct ParsedRun {
    pub turns: Vec<TurnRecord>,
    pub usage: Usage,
    pub resolved_model: ResolvedModel,
    pub final_message: Option<String>,
    pub failure: Option<AdapterFailure>,
    pub malformed_lines: usize,
}

fn usage(value: Option<&Value>) -> Usage {
    let count = |name: &str| {
        value
            .and_then(|usage| usage.get(name))
            .and_then(Value::as_u64)
    };
    match (count("input_tokens"), count("output_tokens")) {
        (Some(input_tokens), Some(output_tokens)) => Usage::Reported {
            input_tokens,
            output_tokens,
            cache_read_tokens: count("cache_read_input_tokens"),
            cache_write_tokens: count("cache_creation_input_tokens"),
        },
        _ => Usage::Unknown,
    }
}

/// The sum of the turns; unknown as soon as one turn is, so that a total is never too low.
fn sum(turns: &[TurnRecord]) -> Usage {
    let add = |a: Option<u64>, b: Option<u64>| match (a, b) {
        (None, None) => None,
        _ => Some(a.unwrap_or(0).saturating_add(b.unwrap_or(0))),
    };
    let mut reported = turns.iter().map(|turn| &turn.usage);
    let Some(first) = reported.next() else {
        return Usage::Unknown;
    };
    reported.fold(first.clone(), |total, next| match (total, next) {
        (
            Usage::Reported {
                input_tokens,
                output_tokens,
                cache_read_tokens,
                cache_write_tokens,
            },
            Usage::Reported {
                input_tokens: input,
                output_tokens: output,
                cache_read_tokens: read,
                cache_write_tokens: write,
            },
        ) => Usage::Reported {
            input_tokens: input_tokens.saturating_add(*input),
            output_tokens: output_tokens.saturating_add(*output),
            cache_read_tokens: add(cache_read_tokens, *read),
            cache_write_tokens: add(cache_write_tokens, *write),
        },
        _ => Usage::Unknown,
    })
}

#[derive(Default)]
struct Events {
    signals: Signals,
    /// The one MCP server that the adapter itself configured.
    own_server: Option<&'static str>,
    model: Option<String>,
    /// `message.id` of each turn, parallel to `turns`.
    ids: Vec<String>,
    turns: Vec<TurnRecord>,
}

impl Events {
    fn read(&mut self, event: Value) {
        let text = |value: &Value| value.as_str().map(str::to_owned);
        match event["type"].as_str() {
            Some("system") => match event["subtype"].as_str() {
                Some("init") => {
                    self.model = text(&event["model"]);
                    let servers = event["mcp_servers"].as_array();
                    let foreign = |server: &Value| {
                        self.own_server.is_none() || server["name"].as_str() != self.own_server
                    };
                    self.signals.project_settings |=
                        servers.is_some_and(|servers| servers.iter().any(foreign));
                }
                Some("hook_started" | "hook_response") => self.signals.project_settings = true,
                _ => {}
            },
            Some("rate_limit_event") => {
                let info = &event["rate_limit_info"];
                if info["status"] == "rejected" {
                    self.signals.rejected_limit = Some(info["resetsAt"].as_i64());
                }
            }
            // Messages of a subagent are not turns of this run.
            Some("assistant") if event["parent_tool_use_id"].is_null() => {
                let message = &event["message"];
                let Some(id) = message["id"].as_str() else {
                    return;
                };
                let at = self.ids.iter().position(|known| known == id);
                let at = at.unwrap_or_else(|| {
                    self.ids.push(id.to_owned());
                    self.turns.push(TurnRecord {
                        index: u32::try_from(self.turns.len()).unwrap_or(u32::MAX),
                        usage: Usage::Unknown,
                        model: None,
                    });
                    self.turns.len() - 1
                });
                self.turns[at].usage = usage(message.get("usage"));
                self.turns[at].model = text(&message["model"]);
            }
            Some("result") => self.signals.result = Some(event),
            _ => {}
        }
    }
}

pub fn parse_stream(
    lines: &[String],
    stderr: &str,
    exit_code: Option<i32>,
    requested_model: &str,
    now: DateTime<Utc>,
) -> ParsedRun {
    parse_run(lines, stderr, exit_code, requested_model, now, None)
}

/// [`parse_stream`] of a run that may load the MCP server `own_server` and no other.
pub(super) fn parse_run(
    lines: &[String],
    stderr: &str,
    exit_code: Option<i32>,
    requested_model: &str,
    now: DateTime<Utc>,
    own_server: Option<&'static str>,
) -> ParsedRun {
    let mut events = Events {
        own_server,
        ..Events::default()
    };
    let mut malformed_lines = 0;
    for line in lines.iter().filter(|line| !line.trim().is_empty()) {
        match serde_json::from_str::<Value>(line) {
            Ok(event) if event.is_object() => events.read(event),
            _ => malformed_lines += 1,
        }
    }
    let failure = classify(&events.signals, stderr, exit_code, now);
    let result = events.signals.result.as_ref();
    let total = match usage(result.and_then(|result| result.get("usage"))) {
        Usage::Unknown => sum(&events.turns),
        total => total,
    };
    let final_message = result
        .and_then(|result| result["result"].as_str())
        .map(str::to_owned);
    let resolved_model = match events.model {
        Some(name) => ResolvedModel {
            name,
            source: ModelSource::Stream,
        },
        None => ResolvedModel {
            name: requested_model.to_owned(),
            source: ModelSource::Requested,
        },
    };
    ParsedRun {
        turns: events.turns,
        usage: total,
        resolved_model,
        final_message,
        failure,
        malformed_lines,
    }
}
