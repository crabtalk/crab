//! Sign in to Cloud by browser approval and keep the credential as a context.

use crate::{
    context::{self, Context, Contexts, Pending},
    runtime, terminal,
};
use anyhow::{Context as _, Result, bail};
use crabtalk_sdk::{
    account::{
        auth::Status,
        request::{DeviceAuthorization, DeviceToken, device},
    },
    client::{Client, Error, Owner},
};
use std::{
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

/// The Cloud `crab auth login` signs in to unless told another.
pub const CLOUD: &str = "https://api.crabtalk.ai";

/// The context a sign-in is kept as unless told another.
pub const CONTEXT: &str = "cloud";

const DECLINED: &str = "the person declined the sign-in";

/// The longest name a key takes.
const KEY_NAME: usize = 100;

/// How a poll of a sign-in ended.
enum Answer {
    Signed(DeviceToken),
    Pending,
    SlowDown,
    Expired,
    Declined,
}

/// Sign in to `host` and keep the credential as context `name`. With `device`
/// it is an agent key named `key`, or after this computer, and nothing waits:
/// the first run asks and a run after the approval finishes.
pub fn run(name: &str, host: &str, device: bool, key: Option<&str>) -> Result<()> {
    context::reserved(name)?;
    let host = host.trim_end_matches('/');
    if device {
        return computer_key(name, host, key);
    }
    let client = Client::new(host);
    let asked = runtime::wait(client.ask_login())?;
    show(&asked, asked.expires_in / 60);
    if !terminal::open(&asked.verification_uri_complete) {
        println!("{}", asked.verification_uri_complete);
    }
    let mut interval = Duration::from_secs(asked.interval);
    loop {
        thread::sleep(interval);
        match poll(&client, &asked)? {
            Answer::Signed(signed) => return keep(name, host, signed),
            Answer::Pending => {}
            Answer::SlowDown => interval += Duration::from_secs(5),
            Answer::Expired => bail!("the code expired; run `crab auth login` again"),
            Answer::Declined => bail!(DECLINED),
        }
    }
}

/// Finish the sign-in pending as context `name`, or ask for one.
fn computer_key(name: &str, host: &str, key: Option<&str>) -> Result<()> {
    if signed_in(name, host)? {
        return Ok(());
    }
    let client = Client::new(host);
    let mut contexts = Contexts::load()?;
    let kept = contexts
        .pending
        .get(name)
        .filter(|kept| kept.host == host && key.is_none_or(|key| key == kept.key))
        .cloned();
    let mut key = key.map_or_else(computer, str::to_owned);
    if let Some(kept) = kept {
        match poll(&client, &kept.asked)? {
            Answer::Signed(signed) => {
                let signed_client = client.token(&signed.token);
                keep(name, host, signed)?;
                if let Ok(Status::ApiKey { key }) = runtime::wait(signed_client.auth_status()) {
                    eprintln!("this computer's key is named {:?}", key.label);
                }
                return Ok(());
            }
            Answer::Pending | Answer::SlowDown => {
                eprintln!("nobody has approved this sign-in yet");
                hand_over(name, &kept);
                return Ok(());
            }
            Answer::Expired => {
                eprintln!("the last link expired; here is a new one");
                key = kept.key;
            }
            Answer::Declined => {
                contexts.pending.remove(name);
                contexts.save()?;
                bail!(DECLINED);
            }
        }
    }
    let asked = runtime::wait(client.ask_agent_login(&key))?;
    let pending = Pending {
        host: host.to_owned(),
        key,
        expires_at: now() + asked.expires_in,
        asked,
    };
    contexts.pending.insert(name.to_owned(), pending.clone());
    contexts.save()?;
    hand_over(name, &pending);
    Ok(())
}

fn poll(client: &Client, asked: &DeviceAuthorization) -> Result<Answer> {
    match runtime::wait(client.login_token(&asked.device_code)) {
        Ok(signed) => Ok(Answer::Signed(signed)),
        Err(Error::Api { status: 429, .. }) => Ok(Answer::SlowDown),
        Err(Error::Api {
            code: Some(code), ..
        }) => match code.as_str() {
            device::AUTHORIZATION_PENDING => Ok(Answer::Pending),
            device::SLOW_DOWN => Ok(Answer::SlowDown),
            device::ACCESS_DENIED => Ok(Answer::Declined),
            device::EXPIRED_TOKEN => Ok(Answer::Expired),
            other => bail!("sign-in failed: {other}"),
        },
        Err(error) => Err(error.into()),
    }
}

fn show(asked: &DeviceAuthorization, minutes: i64) {
    eprintln!(
        "sign crab in: open the link, or enter {} at {}, within {minutes} minutes",
        asked.user_code, asked.verification_uri,
    );
}

/// Print `pending`'s link for the person, and the command that finishes it.
fn hand_over(name: &str, pending: &Pending) {
    show(&pending.asked, (pending.expires_at - now() + 59) / 60);
    println!("{}", pending.asked.verification_uri_complete);
    let mut finish = String::from("crab auth login");
    if pending.host != CLOUD {
        finish.push_str(&format!(" {}", pending.host));
    }
    finish.push_str(" --device");
    if name != CONTEXT {
        finish.push_str(&format!(" --name {name}"));
    }
    eprintln!("once they approve, finish with `{finish}`");
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs() as i64)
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

/// Keep `signed` as context `name` on `host`, and use it from now on.
fn keep(name: &str, host: &str, signed: DeviceToken) -> Result<()> {
    let DeviceToken { token, account } = signed;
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
    contexts.pending.remove(name);
    contexts.current = Some(name.to_owned());
    contexts.save()?;
    eprintln!("signed in as {who} on {host}, as context {name}");
    Ok(())
}
