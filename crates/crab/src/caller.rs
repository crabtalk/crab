use crate::{context::Contexts, runtime};
use anyhow::{Result, ensure};
use berm_api::host::{Caller, User};
use clap::Args;
use crabtalk_sdk::{
    account::auth::Status,
    client::{self, Client},
};

#[derive(Args)]
pub struct Identity {
    /// On the local host, override the default caller `local`.
    #[arg(long)]
    pub caller: Option<String>,
    /// On the local host, call without a caller.
    #[arg(long, conflicts_with_all = ["caller", "issuer", "user"])]
    pub anonymous: bool,
    /// On the local host, the end user's issuer (unchecked).
    #[arg(long, requires = "user")]
    pub issuer: Option<String>,
    /// On the local host, the end user's subject (unchecked).
    #[arg(long, requires = "issuer")]
    pub user: Option<String>,
}

impl Identity {
    /// Who a call to `client` is from; on the local host, the signed-in
    /// account of `contexts` is the caller's.
    pub fn resolve(&self, client: &Client, contexts: &Contexts) -> Result<Option<Caller>> {
        if client.owner.is_some() {
            ensure!(
                !self.anonymous
                    && self.caller.is_none()
                    && self.issuer.is_none()
                    && self.user.is_none(),
                "caller identity flags are only available on the local host; Cloud uses your credential"
            );
            return Ok(None);
        }
        let account = if self.caller.is_some() {
            None
        } else {
            let signed_in = contexts
                .current
                .as_ref()
                .and_then(|name| contexts.contexts.get(name))
                .filter(|context| context.token.is_some() && context.owner.is_some())
                .or_else(|| {
                    contexts
                        .contexts
                        .get("cloud")
                        .filter(|context| context.token.is_some())
                });
            Some(
                signed_in
                    .and_then(|context| {
                        if let Some(id) = &context.account_id {
                            return Some(id.clone());
                        }
                        match runtime::wait(Client::from(context.clone()).auth_status()).ok()? {
                            Status::Session { account, .. } => Some(account),
                            Status::ApiKey { key } => Some(key.owner_id),
                            Status::Local { .. } => None,
                        }
                    })
                    .unwrap_or_default(),
            )
        };
        Ok((!self.anonymous).then(|| Caller {
            account,
            id: self
                .caller
                .clone()
                .unwrap_or_else(|| client::LOCAL.to_owned()),
            app: self.user.as_ref().map(|_| client::LOCAL.to_owned()),
            user: self
                .issuer
                .clone()
                .zip(self.user.clone())
                .map(|(issuer, subject)| User { issuer, subject }),
            client: None,
            agent: None,
            key: None,
            member: false,
        }))
    }
}
