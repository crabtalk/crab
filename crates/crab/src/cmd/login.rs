//! Sign in to Cloud by browser approval and keep the credential as a context.

use crate::{
    context::{self, Context, Contexts},
    runtime, terminal,
};
use anyhow::{Context as _, Result, bail};
use crabtalk_sdk::{
    account::{auth::Status, org::PublicAccount, request::device},
    client::{Client, Error, Owner},
};
use std::{thread, time::Duration};

/// The Cloud `crab auth login` signs in to unless told another.
pub const CLOUD: &str = "https://api.crabtalk.ai";

/// The longest name a key takes.
const KEY_NAME: usize = 100;

/// Sign in to `host` and keep the credential as context `name`. With `device`
/// it is an agent key named `key`, or after this computer.
pub fn run(name: &str, host: &str, device: bool, key: Option<&str>) -> Result<()> {
    context::reserved(name)?;
    let host = host.trim_end_matches('/');
    let client = Client::new(host);
    let asked = if device {
        if signed_in(name, host)? {
            return Ok(());
        }
        let key = key.map_or_else(computer, str::to_owned);
        runtime::wait(client.ask_agent_login(&key))?
    } else {
        runtime::wait(client.ask_login())?
    };
    eprintln!(
        "sign crab in: open the link, or enter {} at {}, within {} minutes",
        asked.user_code,
        asked.verification_uri,
        asked.expires_in / 60
    );
    if device || !terminal::open(&asked.verification_uri_complete) {
        println!("{}", asked.verification_uri_complete);
    }
    let mut interval = Duration::from_secs(asked.interval);
    let signed = loop {
        thread::sleep(interval);
        match runtime::wait(client.login_token(&asked.device_code)) {
            Ok(signed) => break signed,
            Err(Error::Api { status: 429, .. }) => interval += Duration::from_secs(5),
            Err(Error::Api {
                code: Some(code), ..
            }) => match code.as_str() {
                device::AUTHORIZATION_PENDING => {}
                device::SLOW_DOWN => interval += Duration::from_secs(5),
                device::ACCESS_DENIED => bail!("the person declined the sign-in"),
                device::EXPIRED_TOKEN => bail!("the code expired; run `crab auth login` again"),
                other => bail!("sign-in failed: {other}"),
            },
            Err(e) => return Err(e.into()),
        }
    };
    let client = client.token(&signed.token);
    keep(name, host, signed.token, signed.account)?;
    if device && let Ok(Status::ApiKey { key }) = runtime::wait(client.auth_status()) {
        eprintln!("this computer's key is named {:?}", key.label);
    }
    Ok(())
}

/// Whether context `name` still signs in to `host`, which puts it in use. One
/// whose credential was revoked or expired does not, and is replaced.
fn signed_in(name: &str, host: &str) -> Result<bool> {
    let mut contexts = Contexts::load()?;
    let Some(context) = contexts.contexts.get(name).cloned() else {
        return Ok(false);
    };
    let Some(owner) = context.owner.as_ref().filter(|_| context.host == host) else {
        bail!(
            "context {name:?} is for {}; sign in to {host} under another name with `--name`",
            context.host
        );
    };
    let who = owner.name().to_owned();
    match runtime::wait(Client::from(context).auth_status()) {
        Ok(_) => {}
        Err(Error::Api { status: 401, .. }) => return Ok(false),
        Err(error) => {
            return Err(error)
                .with_context(|| format!("cannot check the sign-in kept as {name:?}"));
        }
    }
    contexts.current = Some(name.to_owned());
    contexts.save()?;
    eprintln!("already signed in as {who}, as context {name}; no new key is needed");
    Ok(true)
}

/// This computer's name, without its domain.
fn computer() -> String {
    let host = gethostname::gethostname();
    let host = host.to_string_lossy();
    let name = host.split('.').next().unwrap_or_default().trim();
    if name.is_empty() {
        return "computer".to_owned();
    }
    name.chars().take(KEY_NAME).collect()
}

/// Keep `token` as context `name` on `host`, and use it from now on.
fn keep(name: &str, host: &str, token: String, account: Option<PublicAccount>) -> Result<()> {
    let (id, handle) = match account {
        Some(account) => (account.id, account.handle),
        None => {
            let me = runtime::wait(Client::new(host).token(&token).me())?;
            (me.user.id, me.user.handle)
        }
    };
    let who = handle.unwrap_or_else(|| id.clone());
    let mut contexts = Contexts::load()?;
    contexts.insert(
        name,
        Context {
            host: host.to_owned(),
            token: Some(token),
            account_id: Some(id),
            owner: Some(Owner::User(who.clone())),
        },
    )?;
    contexts.current = Some(name.to_owned());
    contexts.save()?;
    eprintln!("signed in as {who} on {host}, as context {name}");
    Ok(())
}
