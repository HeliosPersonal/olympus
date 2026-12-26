//! The presses of the message buttons.

use chrono::{DateTime, Utc};
use olympus_domain::{
    domain::{actor::Actor, status::RunStatus},
    ids::{MemberId, RunId},
    owner_channel::{
        BotActionKind, CONFIRM_TTL_SECS, CommandReply, InboundUpdate, Locale, PauseOutcome, Reply,
        ReplyButton, ResumeOutcome, RetryOutcome, RunLine, Target, render_command,
    },
};

use super::{
    AuditEntry, BindingError, NewAction, OwnerCommands, RedeemedAction, TokenError,
    commands::{TITLE_CHARS, failed},
};

/// What a press does to the pressed message.
struct Press {
    reply: CommandReply,
    buttons: Vec<Vec<ReplyButton>>,
    /// The audited outcome.
    outcome: &'static str,
}

impl Press {
    fn of(reply: CommandReply, outcome: &'static str) -> Self {
        Press {
            reply,
            buttons: Vec::new(),
            outcome,
        }
    }
}

fn answer(update: &InboundUpdate, text: Option<String>) -> Vec<Reply> {
    update
        .callback_query_id
        .iter()
        .map(|id| Reply::AnswerCallback {
            callback_query_id: id.clone(),
            show_alert: text.is_some(),
            text: text.clone(),
        })
        .collect()
}

fn finished(status: RunStatus) -> bool {
    !matches!(status, RunStatus::Running | RunStatus::Blocked)
}

/// Whether a change at `at` is the latest write of the `<status>@<microseconds>` revision.
fn updated_by(revision: &str, at: DateTime<Utc>) -> bool {
    revision
        .rsplit_once('@')
        .and_then(|(_, updated)| updated.parse::<i64>().ok())
        .is_some_and(|updated| at.timestamp_micros() >= updated)
}

impl OwnerCommands {
    pub(super) async fn callback(
        &self,
        member: MemberId,
        locale: Locale,
        update: &InboundUpdate,
    ) -> Result<Vec<Reply>, BindingError> {
        let refuse = |reply: &CommandReply| answer(update, Some(render_command(reply, locale)));
        let token = update.callback_data.as_deref().unwrap_or_default();
        let Some(known) = self.tokens.peek(token, member).await.map_err(failed)? else {
            return self.unknown_button(member, locale, update).await;
        };
        let Target::Run(run_id) = known.target else {
            return self.unknown_button(member, locale, update).await;
        };
        let Some(run) = self.store.run_line(run_id).await.map_err(failed)? else {
            return self.unknown_button(member, locale, update).await;
        };
        let redeemed = self.tokens.redeem(token, update.update_id, member).await;
        let (replies, outcome) = match redeemed {
            Ok(action) => {
                let press = self.press(member, locale, update, &action, &run).await?;
                let mut replies = answer(update, None);
                if let Some(message_id) = update.message_id {
                    replies.push(Reply::Edit {
                        chat_id: update.chat_id,
                        message_id,
                        text: render_command(&press.reply, locale),
                        buttons: press.buttons,
                    });
                }
                (replies, press.outcome)
            }
            Err(TokenError::Unknown) => return self.unknown_button(member, locale, update).await,
            Err(TokenError::Expired) => {
                let reply = CommandReply::Expired { status: run.status };
                (refuse(&reply), "expired")
            }
            Err(TokenError::Used { .. }) => {
                let reply = CommandReply::AlreadyUsed { status: run.status };
                (refuse(&reply), "used")
            }
            Err(TokenError::Stale { current }) => {
                // Read again: the change may have committed after the first read.
                let now = self.store.run_line(run_id).await.map_err(failed)?;
                let status = now.map_or(run.status, |now| now.status);
                // A change older than the run's revision did not make the button stale.
                let reply = match self.changed(run_id, status).await? {
                    CommandReply::ChangedBy { change, .. } if !updated_by(&current, change.at) => {
                        CommandReply::ChangedSince { status }
                    }
                    reply => reply,
                };
                (refuse(&reply), "stale")
            }
            Err(error @ TokenError::Other(_)) => return Err(failed(error)),
        };
        let entry = AuditEntry {
            member,
            update_id: update.update_id,
            command: None,
            action: Some(known.action),
            target: None,
            run_id: Some(run_id),
            outcome,
        };
        self.store.audit(entry).await.map_err(failed)?;
        Ok(replies)
    }

    /// Refuses a press that names no usable button, and audits it without its data.
    async fn unknown_button(
        &self,
        member: MemberId,
        locale: Locale,
        update: &InboundUpdate,
    ) -> Result<Vec<Reply>, BindingError> {
        let entry = AuditEntry {
            member,
            update_id: update.update_id,
            command: Some("callback".to_owned()),
            action: None,
            target: None,
            run_id: None,
            outcome: "unknown_button",
        };
        self.store.audit(entry).await.map_err(failed)?;
        let text = render_command(&CommandReply::UnknownButton, locale);
        Ok(answer(update, Some(text)))
    }

    /// Applies a redeemed button and records its result on the token.
    async fn press(
        &self,
        member: MemberId,
        locale: Locale,
        update: &InboundUpdate,
        action: &RedeemedAction,
        run: &RunLine,
    ) -> Result<Press, BindingError> {
        let actor = Actor::Owner(member);
        let task_key = run.task_key.clone();
        let status = run.status;
        let already = |task_key: String| {
            Press::of(
                CommandReply::AlreadyFinished { task_key, status },
                "already",
            )
        };
        let mut result = "applied";
        let press = match action.action {
            BotActionKind::PauseRun => {
                let outcome = self
                    .control
                    .runs
                    .pause_run(&actor, run.run_id, "telegram")
                    .await
                    .map_err(failed)?;
                match outcome {
                    PauseOutcome::Paused => Press::of(CommandReply::Paused { task_key }, "applied"),
                    PauseOutcome::AlreadyPaused => {
                        result = "duplicate";
                        Press::of(CommandReply::AlreadyPaused { task_key }, "already")
                    }
                    PauseOutcome::NotRunning(status) => {
                        result = "rejected";
                        Press::of(CommandReply::NotRunning { task_key, status }, "already")
                    }
                }
            }
            BotActionKind::CancelRunAsk if !finished(status) => {
                let mut press = Press::of(CommandReply::ConfirmCancel { task_key }, "applied");
                press.buttons = self
                    .confirm_buttons(member, locale, update.chat_id, run)
                    .await?;
                press
            }
            BotActionKind::CancelRun if !finished(status) => {
                self.control
                    .cancel(&actor, run.project_id, run.run_id)
                    .await
                    .map_err(failed)?;
                Press::of(CommandReply::Cancelling { task_key }, "applied")
            }
            BotActionKind::CancelRunAsk | BotActionKind::CancelRun => {
                result = "rejected";
                already(task_key)
            }
            BotActionKind::ResumeRun => {
                let project = Some(run.project_id);
                let outcome = self
                    .control
                    .runs
                    .resume_run(&actor, project, run.run_id, "telegram")
                    .await
                    .map_err(failed)?;
                match outcome {
                    ResumeOutcome::Resumed { readied } => {
                        let readied = readied.len();
                        Press::of(CommandReply::Resumed { task_key, readied }, "applied")
                    }
                    ResumeOutcome::HeldAgain(reason) => {
                        let reason = self.clean(&reason, TITLE_CHARS);
                        Press::of(CommandReply::HeldAgain { task_key, reason }, "applied")
                    }
                    ResumeOutcome::NotPaused(status) => {
                        result = "rejected";
                        Press::of(self.changed(run.run_id, status).await?, "already")
                    }
                }
            }
            BotActionKind::RerunStep => {
                let outcome = self
                    .control
                    .runs
                    .retry_run(&actor, run.run_id, "telegram")
                    .await
                    .map_err(failed)?;
                match outcome {
                    RetryOutcome::Started => {
                        Press::of(CommandReply::Retried { task_key }, "applied")
                    }
                    RetryOutcome::NotRetryable => {
                        result = "rejected";
                        Press::of(self.changed(run.run_id, status).await?, "already")
                    }
                }
            }
            BotActionKind::Dismiss => {
                let (reply, buttons) = self.runs(member, update.chat_id, locale).await?;
                let mut press = Press::of(reply, "applied");
                press.buttons = buttons;
                press
            }
        };
        self.tokens
            .finish(action.id, result)
            .await
            .map_err(failed)?;
        Ok(press)
    }

    /// Who changed the run, or only its state when no history tells.
    async fn changed(&self, run: RunId, status: RunStatus) -> Result<CommandReply, BindingError> {
        let change = self.store.last_change(run).await.map_err(failed)?;
        Ok(match change {
            Some(change) => CommandReply::ChangedBy { status, change },
            None => CommandReply::ChangedSince { status },
        })
    }

    async fn confirm_buttons(
        &self,
        member: MemberId,
        locale: Locale,
        chat_id: i64,
        run: &RunLine,
    ) -> Result<Vec<Vec<ReplyButton>>, BindingError> {
        let confirm = (
            BotActionKind::CancelRun,
            "Confirm cancel",
            "Підтвердити скасування",
        );
        let keep = (BotActionKind::Dismiss, "Keep running", "Не скасовувати");
        let mut row = Vec::new();
        for (action, en, uk) in [confirm, keep] {
            let new = NewAction {
                member_id: member,
                chat_id,
                decision_key: format!("run:{}", run.run_id.0),
                action,
                target: Target::Run(run.run_id),
                ttl_secs: CONFIRM_TTL_SECS,
            };
            let text = match locale {
                Locale::En => en,
                Locale::Uk => uk,
            };
            row.push(ReplyButton::Callback {
                text: text.to_owned(),
                data: self.tokens.issue(new).await.map_err(failed)?,
            });
        }
        Ok(vec![row])
    }
}
