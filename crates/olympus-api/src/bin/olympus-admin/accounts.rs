//! `register-provider-account`, `reactivate-provider-account`, `disable-provider-account` and
//! `publish-pricing`: the flags and the use of the provider port. No line names a Secret.

use std::{
    fs::File,
    io::{Read, Write},
    path::{Path, PathBuf},
};

use olympus_app::usage::{NewProviderAccount, ProviderAdmin, ProviderAdminError};
use olympus_domain::{
    domain::actor::Actor,
    usage::{PriceList, PriceProblem, parse_price_list},
};
use serde_json::json;

const MAX_PRICE_FILE: u64 = 64 * 1024;

#[derive(Debug, PartialEq, Eq)]
pub enum AccountCommand {
    Register {
        slug: String,
        name: String,
        secret_ref: String,
        monthly_fee_usd_micros: Option<u64>,
    },
    Reactivate {
        slug: String,
        name: String,
    },
    Disable {
        slug: String,
        name: String,
    },
    PublishPricing {
        slug: String,
        file: PathBuf,
    },
}

/// A command whose price file, if it has one, has been read.
pub enum Prepared {
    Register {
        slug: String,
        new: NewProviderAccount,
    },
    Reactivate {
        slug: String,
        name: String,
    },
    Disable {
        slug: String,
        name: String,
    },
    PublishPricing {
        slug: String,
        prices: PriceList,
    },
}

#[derive(Debug, thiserror::Error)]
pub enum AccountError {
    #[error(transparent)]
    Admin(#[from] ProviderAdminError),
    #[error("cannot read the price file: {0}")]
    File(std::io::Error),
    #[error("the price file is larger than 64 KiB")]
    FileTooLarge,
    #[error("the price file is not JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    Prices(#[from] PriceProblem),
    #[error("runs still parked for a login, run the command again: {0}")]
    RunsNotResumed(String),
    #[error("cannot write the result: {0}")]
    Output(std::io::Error),
}

impl AccountError {
    /// Whether the command or a value of it was refused.
    pub fn is_usage(&self) -> bool {
        !matches!(
            self,
            Self::Admin(ProviderAdminError::Adapter(_)) | Self::RunsNotResumed(_) | Self::Output(_)
        )
    }
}

/// The command of `name` with its flags in any order, `None` for another command or a bad,
/// repeated or missing flag or value.
pub fn parse(name: &str, flags: &[String]) -> Option<AccountCommand> {
    let (mut slug, mut account, mut secret_ref, mut fee, mut file) = (None, None, None, None, None);
    for pair in flags.chunks(2) {
        let [flag, value] = pair else { return None };
        let slot = match flag.as_str() {
            "--slug" => &mut slug,
            "--name" => &mut account,
            "--secret-ref" => &mut secret_ref,
            "--monthly-fee-usd-micros" => &mut fee,
            "--file" => &mut file,
            _ => return None,
        };
        if slot.replace(value.clone()).is_some() {
            return None;
        }
    }
    let slug = slug?;
    match (name, account, secret_ref, fee, file) {
        ("register-provider-account", Some(name), Some(secret_ref), fee, None) => {
            Some(AccountCommand::Register {
                slug,
                name,
                secret_ref,
                monthly_fee_usd_micros: fee.map(|fee| fee.parse()).transpose().ok()?,
            })
        }
        ("reactivate-provider-account", Some(name), None, None, None) => {
            Some(AccountCommand::Reactivate { slug, name })
        }
        ("disable-provider-account", Some(name), None, None, None) => {
            Some(AccountCommand::Disable { slug, name })
        }
        ("publish-pricing", None, None, None, Some(file)) => Some(AccountCommand::PublishPricing {
            slug,
            file: file.into(),
        }),
        _ => None,
    }
}

fn read_prices(path: &Path) -> Result<PriceList, AccountError> {
    let mut content = Vec::new();
    File::open(path)
        .and_then(|file| file.take(MAX_PRICE_FILE + 1).read_to_end(&mut content))
        .map_err(AccountError::File)?;
    if content.len() as u64 > MAX_PRICE_FILE {
        return Err(AccountError::FileTooLarge);
    }
    Ok(parse_price_list(&serde_json::from_slice(&content)?)?)
}

/// Reads what the command names, so that a bad file is refused before the database is reached.
pub fn prepare(command: AccountCommand) -> Result<Prepared, AccountError> {
    Ok(match command {
        AccountCommand::Register {
            slug,
            name,
            secret_ref,
            monthly_fee_usd_micros,
        } => Prepared::Register {
            slug,
            new: NewProviderAccount {
                name,
                secret_ref,
                monthly_fee_usd_micros,
            },
        },
        AccountCommand::Reactivate { slug, name } => Prepared::Reactivate { slug, name },
        AccountCommand::Disable { slug, name } => Prepared::Disable { slug, name },
        AccountCommand::PublishPricing { slug, file } => Prepared::PublishPricing {
            slug,
            prices: read_prices(&file)?,
        },
    })
}

pub async fn run(admin: &dyn ProviderAdmin, command: Prepared) -> Result<(), AccountError> {
    let actor = Actor::Machine("olympus-admin".into());
    let mut failed_runs = Vec::new();
    let line = match command {
        Prepared::Register { slug, new } => {
            let name = new.name.clone();
            let done = admin.register(&actor, &slug, new).await?;
            json!({"event":"provider_account_registered","project_id":done.project_id,"account_id":done.account_id,"name":name,"client":"claude_code","billing_mode":"subscription","concurrency_limit":1,"created":done.created})
        }
        Prepared::Reactivate { slug, name } => {
            let done = admin.reactivate(&actor, &slug, &name).await?;
            failed_runs = done.failed_runs;
            json!({"event":"provider_account_reactivated","account_id":done.account_id,"changed":done.changed,"runs_resumed":done.runs_resumed})
        }
        Prepared::Disable { slug, name } => {
            let done = admin.disable(&actor, &slug, &name).await?;
            json!({"event":"provider_account_disabled","account_id":done.account_id,"changed":done.changed})
        }
        Prepared::PublishPricing { slug, prices } => {
            let (project_id, revision) = admin.publish_pricing(&actor, &slug, prices).await?;
            json!({"event":"pricing_published","project_id":project_id,"revision":revision})
        }
    };
    writeln!(std::io::stdout(), "{line}").map_err(AccountError::Output)?;
    if failed_runs.is_empty() {
        return Ok(());
    }
    let failed: Vec<String> = failed_runs
        .iter()
        .map(|(run, cause)| format!("{} ({cause})", run.as_uuid()))
        .collect();
    Err(AccountError::RunsNotResumed(failed.join(", ")))
}
