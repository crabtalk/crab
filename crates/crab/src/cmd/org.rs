//! `crab org` — orgs, their members and invitations, and joining one.

use crate::{format, runtime, terminal};
use anyhow::Result;
use crabtalk_sdk::{
    account::{
        auth::Client as Surface,
        org::{
            AddMemberRequest, CreateOrgRequest, InviteRequest, Role, UpdateMemberRequest,
            UpdateOrgRequest,
        },
    },
    client::Client,
};

pub fn ls(client: &Client, json: bool) -> Result<()> {
    let orgs = runtime::wait(client.orgs())?;
    if json {
        return terminal::json(&orgs);
    }
    for org in &orgs {
        println!(
            "{:<24}  {:<24}  {}",
            org.handle.as_deref().unwrap_or(&org.id),
            org.name,
            org.role
        );
    }
    Ok(())
}

/// Start an org on Go: it is made, and you own it, once the printed checkout
/// is paid.
pub fn create(client: &Client, handle: &str, name: Option<&str>, json: bool) -> Result<()> {
    let created = runtime::wait(client.create_org(&CreateOrgRequest {
        name: name.unwrap_or(handle).to_owned(),
        handle: handle.to_owned(),
        client: Surface::Terminal,
    }))?;
    if json {
        return terminal::json(&created);
    }
    eprintln!(
        "pay for its Go plan within 30 minutes to activate org {handle}:\n{}",
        created.checkout_url
    );
    Ok(())
}

pub fn info(client: &Client, org: &str, json: bool) -> Result<()> {
    let view = runtime::wait(client.org(org))?;
    if json {
        return terminal::json(&view);
    }
    let account = &view.account;
    println!(
        "{}  {}",
        account.handle.as_deref().unwrap_or(&account.id),
        account.name
    );
    println!("  since {}", format::date(account.created_at));
    if let Some(private) = &view.private {
        println!("  you are {}", private.role);
        println!("  plan {}", private.plan);
        if let Some(until) = private.paused_until {
            println!("  paused; recovery ends {}", format::date(until));
        }
    }
    Ok(())
}

pub fn update(client: &Client, org: &str, handle: Option<&str>, name: Option<&str>) -> Result<()> {
    runtime::wait(client.update_org(
        org,
        &UpdateOrgRequest {
            handle: handle.map(str::to_owned),
            name: name.map(str::to_owned),
            ..UpdateOrgRequest::default()
        },
    ))?;
    eprintln!("updated {org}");
    Ok(())
}

pub fn rm(client: &Client, org: &str, yes: bool) -> Result<()> {
    terminal::confirm(yes, &format!("delete org {org} and everything it owns"))?;
    runtime::wait(client.delete_org(org))?;
    eprintln!("deleted {org}");
    Ok(())
}

pub fn members(client: &Client, org: &str, json: bool) -> Result<()> {
    let members = runtime::wait(client.members(org))?;
    if json {
        return terminal::json(&members);
    }
    for member in &members {
        println!(
            "{:<26}  {:<24}  {:<8}  {}",
            member.user_id,
            member.handle.as_deref().unwrap_or(&member.name),
            member.role,
            member.email.as_deref().unwrap_or_default()
        );
    }
    Ok(())
}

/// The role a flag names: owner with `owner`, member otherwise.
fn role(owner: bool) -> Role {
    if owner { Role::Owner } else { Role::Member }
}

pub fn add(client: &Client, org: &str, email: &str, owner: bool) -> Result<()> {
    let role = role(owner);
    runtime::wait(client.add_member(
        org,
        &AddMemberRequest {
            email: email.to_owned(),
            role,
        },
    ))?;
    eprintln!("added {email} to {org} as {role}");
    Ok(())
}

pub fn set_role(client: &Client, org: &str, member: &str, owner: bool) -> Result<()> {
    let role = role(owner);
    runtime::wait(client.update_member(org, member, &UpdateMemberRequest { role }))?;
    eprintln!("{member} is {role} of {org}");
    Ok(())
}

pub fn remove(client: &Client, org: &str, member: &str, yes: bool) -> Result<()> {
    terminal::confirm(yes, &format!("remove {member} from {org}"))?;
    runtime::wait(client.remove_member(org, member))?;
    eprintln!("removed {member} from {org}");
    Ok(())
}

pub fn invite(client: &Client, org: &str, email: &str, owner: bool, json: bool) -> Result<()> {
    let invite = runtime::wait(client.invite(
        org,
        &InviteRequest {
            email: email.to_owned(),
            role: role(owner),
        },
    ))?;
    if json {
        return terminal::json(&invite);
    }
    println!("{}", invite.token);
    eprintln!("send {email} the token above; `crab org join <token>` joins {org}");
    Ok(())
}

pub fn invites(client: &Client, org: &str, json: bool) -> Result<()> {
    let invites = runtime::wait(client.invites(org))?;
    if json {
        return terminal::json(&invites);
    }
    for invite in &invites {
        println!(
            "{:<32}  {:<8}  expires {}  {}",
            invite.email,
            invite.role,
            format::date(invite.expires_at),
            invite.token
        );
    }
    Ok(())
}

pub fn uninvite(client: &Client, org: &str, token: &str) -> Result<()> {
    runtime::wait(client.revoke_invite(org, token))?;
    eprintln!("revoked the invitation");
    Ok(())
}

/// The orgs that invited you.
pub fn invitations(client: &Client, json: bool) -> Result<()> {
    let invites = runtime::wait(client.my_invites())?;
    if json {
        return terminal::json(&invites);
    }
    if invites.is_empty() {
        println!("no invitations");
    }
    for invite in &invites {
        println!(
            "{:<24}  {:<8}  expires {}  {}",
            invite.org_name,
            invite.role,
            format::date(invite.expires_at),
            invite.token
        );
    }
    Ok(())
}

/// Join the org `token` invites you to.
pub fn join(client: &Client, token: &str) -> Result<()> {
    runtime::wait(client.accept_invite(token))?;
    eprintln!("joined");
    Ok(())
}
