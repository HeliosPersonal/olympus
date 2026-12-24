//! The owner's commands: read summaries and the pause of all work.

use std::sync::Arc;

use async_trait::async_trait;
use olympus_domain::{
    clock::SharedClock,
    domain::actor::Actor,
    ids::MemberId,
    owner_channel::{
        ACTION_TTL_SECS, BotActionKind, CommandReply, InboundKind, InboundUpdate, Locale, Msg,
        Notice, ParsedCommand, Reply, ReplyButton, RunLine, Target, TaskLine, UsageLine,
        has_run_buttons, parse_command, plain, portal_only_word, render, render_command,
        run_button_kinds, task_key,
    },
    redact::{Redactor, Surface},
};

use super::{
    ActionTokens, AuditEntry, BindingError, CommandDispatcher, NewAction, OwnerControl,
    OwnerPreferences, OwnerStore, RunUsage,
};

const LINES: i64 = 10;
pub(super) const TITLE_CHARS: usize = 80;

pub struct OwnerCommands {
    pub control: Arc<OwnerControl>,
    pub store: Arc<dyn OwnerStore>,
    pub tokens: Arc<dyn ActionTokens>,
    pub preferences: Arc<dyn OwnerPreferences>,
    pub usage: Arc<dyn RunUsage>,
    pub clock: SharedClock,
    pub redactor: Redactor,
}

pub(super) fn failed<E: std::error::Error + Send + Sync + 'static>(error: E) -> BindingError {
    BindingError::Other(Box::new(error))
}

/// What a command answered and how it is audited.
struct Answer {
    reply: CommandReply,
    buttons: Vec<Vec<ReplyButton>>,
    target: Option<String>,
    outcome: &'static str,
}

impl Answer {
    fn of(reply: CommandReply) -> Self {
        Answer {
            reply,
            buttons: Vec::new(),
            target: None,
            outcome: "ok",
        }
    }
}

impl OwnerCommands {
    /// Free text of a stored row, redacted and on one line.
    pub(super) fn clean(&self, text: &str, max_chars: usize) -> String {
        plain(
            &self.redactor.redact(Surface::OutboxMessage, text),
            max_chars,
        )
    }

    /// The live runs and their buttons.
    pub(super) async fn runs(
        &self,
        member: MemberId,
        chat_id: i64,
        locale: Locale,
    ) -> Result<(CommandReply, Vec<Vec<ReplyButton>>), BindingError> {
        let mut runs = self.store.live_runs(LINES).await.map_err(failed)?;
        let mut buttons = Vec::new();
        for run in &mut runs {
            buttons.push(self.run_buttons(member, chat_id, locale, run).await?);
            run.reason = run.reason.take().map(|r| self.clean(&r, TITLE_CHARS));
        }
        Ok((CommandReply::Runs(runs), buttons))
    }

    async fn run_buttons(
        &self,
        member: MemberId,
        chat_id: i64,
        locale: Locale,
        run: &RunLine,
    ) -> Result<Vec<ReplyButton>, BindingError> {
        let mut row = Vec::new();
        for action in run_button_kinds(run.status, run.reason.as_deref()) {
            let (en, uk) = match action {
                BotActionKind::PauseRun => ("Pause", "Пауза"),
                BotActionKind::ResumeRun => ("Resume", "Відновити"),
                BotActionKind::RerunStep => ("Retry step", "Повторити крок"),
                _ => ("Cancel", "Скасувати"),
            };
            let label = match locale {
                Locale::En => en,
                Locale::Uk => uk,
            };
            let new = NewAction {
                member_id: member,
                chat_id,
                decision_key: format!("run:{}", run.run_id.0),
                action,
                target: Target::Run(run.run_id),
                ttl_secs: ACTION_TTL_SECS,
            };
            row.push(ReplyButton::Callback {
                text: format!("{label} {}", run.task_key),
                data: self.tokens.issue(new).await.map_err(failed)?,
            });
        }
        Ok(row)
    }

    async fn inbox(&self, locale: Locale) -> Result<Answer, BindingError> {
        let (total, items) = self.store.inbox_lines(LINES).await.map_err(failed)?;
        let mut answer = Answer::of(CommandReply::Inbox {
            total,
            items,
            now: self.clock.now(),
        });
        if total > 0 {
            let text = match locale {
                Locale::En => "Open inbox",
                Locale::Uk => "Відкрити вхідні",
            };
            answer.buttons = vec![vec![ReplyButton::Url {
                text: text.to_owned(),
                url: "/#inbox".to_owned(),
            }]];
        }
        Ok(answer)
    }

    async fn status(&self, args: &str) -> Result<Answer, BindingError> {
        let Some(key) = task_key(args) else {
            let mut answer = Answer::of(CommandReply::StatusUsage);
            answer.outcome = "usage";
            return Ok(answer);
        };
        let target = Some(key.clone());
        let unknown = |key: String| Answer {
            target: target.clone(),
            ..Answer::of(CommandReply::UnknownTask(key))
        };
        let Some((project, task)) = self.store.find_task(&key).await.map_err(failed)? else {
            return Ok(unknown(key));
        };
        let view = self.control.tasks.get(project, task).await;
        let Some(view) = view.map_err(failed)? else {
            return Ok(unknown(key));
        };
        let state = serde_json::to_value(view.state).map_err(failed)?;
        let (run, step) = self.store.task_run(task).await.map_err(failed)?;
        let line = TaskLine {
            task_key: key,
            title: self.clean(&view.title, TITLE_CHARS),
            state: state.as_str().unwrap_or_default().to_owned(),
            run: run.map(|(status, reason)| (status, reason.map(|r| self.clean(&r, TITLE_CHARS)))),
            step,
        };
        Ok(Answer {
            target,
            ..Answer::of(CommandReply::Status(line))
        })
    }

    async fn quota(&self) -> Result<Answer, BindingError> {
        let cap = self.control.capacity.agent_cap().await.map_err(failed)?;
        let pause = self.store.active_pause().await.map_err(failed)?;
        Ok(Answer::of(CommandReply::Quota {
            max_active: cap.max_active,
            active: cap.active,
            paused_since: pause.map(|pause| pause.paused_at),
            parked: self.store.parked(LINES).await.map_err(failed)?,
        }))
    }

    async fn usage_lines(&self) -> Result<Answer, BindingError> {
        let mut lines = Vec::new();
        for (project, run, task_key) in self.store.recent_runs(LINES).await.map_err(failed)? {
            lines.push(UsageLine {
                task_key,
                usd_micros: self.usage.run_usd_micros(project, run).await,
            });
        }
        Ok(Answer::of(CommandReply::Usage(lines)))
    }

    fn portal_only(locale: Locale) -> Answer {
        let text = match locale {
            Locale::En => "Open in Olympus",
            Locale::Uk => "Відкрити в Olympus",
        };
        Answer {
            buttons: vec![vec![ReplyButton::Url {
                text: text.to_owned(),
                url: "/".to_owned(),
            }]],
            outcome: "portal_only",
            ..Answer::of(CommandReply::PortalOnly)
        }
    }

    /// `None` for a command the bot does not know.
    async fn answer(
        &self,
        member: MemberId,
        chat_id: i64,
        locale: Locale,
        command: &ParsedCommand,
    ) -> Result<Option<Answer>, BindingError> {
        let actor = Actor::Owner(member);
        Ok(Some(match command.name.as_str() {
            "inbox" => self.inbox(locale).await?,
            "status" => self.status(&command.args).await?,
            "runs" => {
                let (reply, buttons) = self.runs(member, chat_id, locale).await?;
                Answer {
                    buttons,
                    ..Answer::of(reply)
                }
            }
            "quota" => self.quota().await?,
            "usage" => self.usage_lines().await?,
            "pause" => {
                let outcome = self.control.pause_all(&actor).await.map_err(failed)?;
                Answer::of(CommandReply::PauseAll(outcome))
            }
            "resume" => {
                let outcome = self.control.resume_all(&actor).await.map_err(failed)?;
                Answer::of(CommandReply::ResumeAll(outcome))
            }
            _ => return Ok(None),
        }))
    }

    async fn message(
        &self,
        member: MemberId,
        locale: Locale,
        update: &InboundUpdate,
    ) -> Result<Vec<Reply>, BindingError> {
        let chat_id = update.chat_id;
        let unknown = || vec![Reply::send(chat_id, render(&Msg::UnknownCommand, locale))];
        let command = update.text.as_deref().and_then(parse_command);
        let (name, answer) = match command {
            Some(command) if portal_only_word(&command.name) => {
                (command.name, Self::portal_only(locale))
            }
            Some(command) => {
                let Some(answer) = self.answer(member, chat_id, locale, &command).await? else {
                    return Ok(unknown());
                };
                (command.name, answer)
            }
            // A reply in words is a clarification or a decision.
            None if update.reply_to_message_id.is_some() => {
                ("reply".to_owned(), Self::portal_only(locale))
            }
            None => return Ok(unknown()),
        };
        let entry = AuditEntry {
            member,
            update_id: update.update_id,
            command: Some(name),
            action: None,
            target: answer.target,
            run_id: None,
            outcome: answer.outcome,
        };
        self.store.audit(entry).await.map_err(failed)?;
        Ok(vec![Reply::Send {
            chat_id,
            text: render_command(&answer.reply, locale),
            buttons: answer.buttons,
            priority: None,
        }])
    }
}

#[async_trait]
impl CommandDispatcher for OwnerCommands {
    async fn dispatch(
        &self,
        member: MemberId,
        update: &InboundUpdate,
    ) -> Result<Vec<Reply>, BindingError> {
        let preferences = self.preferences.get(member).await.map_err(failed)?;
        match update.kind {
            InboundKind::Message => self.message(member, preferences.locale, update).await,
            InboundKind::CallbackQuery => self.callback(member, preferences.locale, update).await,
        }
    }

    async fn notice_buttons(
        &self,
        member: MemberId,
        chat_id: i64,
        locale: Locale,
        notice: &Notice,
    ) -> Result<Vec<Vec<ReplyButton>>, BindingError> {
        let Some(run_id) = notice.run_id.filter(|_| has_run_buttons(notice)) else {
            return Ok(Vec::new());
        };
        let Some(run) = self.store.run_line(run_id).await.map_err(failed)? else {
            return Ok(Vec::new());
        };
        Ok(vec![self.run_buttons(member, chat_id, locale, &run).await?])
    }
}
