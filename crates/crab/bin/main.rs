use anyhow::Result;
use berm_host::Denied;
use clap::{Args as Arguments, Parser, Subcommand};
use crab_agent::{cmd, context::Contexts};
use crabtalk_sdk::{
    account::{billing::PortalFlow, key::Scope, request::Purchase},
    client::{Client, Error, Owner},
};
use std::{io::IsTerminal, path::PathBuf, process::ExitCode};

#[derive(Parser)]
#[command(
    name = "crab",
    version,
    about = "Run the local host, deploy and inspect services on it or Cloud, and run a Cloud account"
)]
struct Args {
    /// The context to talk to, in place of the one in use.
    #[arg(long, global = true)]
    context: Option<String>,

    /// Act for this org, by handle or id, in place of the context's account.
    #[arg(long, global = true)]
    org: Option<String>,

    /// Print JSON. On whenever stdout is not a terminal.
    #[arg(long, global = true)]
    json: bool,

    /// Confirm terminal prompts. Commands with terminal prompts refuse without
    /// a terminal unless this is given. Cloud deploys with --yes require an API
    /// key with deployments:write; CLI sessions use browser approval instead.
    #[arg(long, short, global = true)]
    yes: bool,

    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Sign in to Cloud, sign out, and what `crab` acts with.
    #[command(subcommand)]
    Auth(AuthCommand),
    /// Where a request asked of a person stands: a payment or a secret.
    Request {
        /// Its code, as `WDJB-MJHT`.
        code: String,
        /// Return once it is no longer pending.
        #[arg(long)]
        wait: bool,
        /// End it now, as if its time had run out: its code stops working.
        #[arg(long, conflicts_with = "wait")]
        expire: bool,
        /// Seconds `--wait` waits at most.
        #[arg(long, default_value_t = 600)]
        timeout: u64,
    },
    /// Run the local host: deploy services to it and serve their tools over
    /// HTTP and MCP, in the foreground until Ctrl-C or `crab dev stop`.
    #[command(args_conflicts_with_subcommands = true)]
    Dev {
        #[command(subcommand)]
        command: Option<DevCommand>,
        #[command(flatten)]
        daemon: cmd::dev::Daemon,
        /// Run it in the background and return once it answers.
        #[arg(short, long)]
        detach: bool,
    },
    /// Scaffold a service crate.
    New { name: String },
    /// List deployed services.
    Ls,
    /// Caller storage, yours or the callers' of a service you operate, and a
    /// service's whole storage as a SQLite file.
    Storage {
        #[command(subcommand)]
        action: Option<cmd::storage::Action>,
    },
    /// Build the service in a directory and print the path of its image.
    Build {
        #[arg(default_value = ".")]
        dir: PathBuf,
    },
    /// Build and deploy your own source.
    Up(cmd::up::Up),
    /// Deploy an image from Cloud's image registry.
    Deploy(cmd::deploy::Deploy),
    /// Remix another account's service: `crab remix <owner/name> [dir]` writes
    /// its folder; `crab remix` in the folder deploys it.
    Remix(cmd::remix::Remix),
    /// Build and push images to Cloud's image registry.
    Push(cmd::push::Push),
    /// Download an image into the local host's image store.
    Pull { image: String },
    /// Serve stopped services again: those named, or those `crab up` would
    /// deploy here.
    Start { names: Vec<String> },
    /// Stop serving services, keeping what they committed: those named, or
    /// those `crab up` would deploy here.
    Stop { names: Vec<String> },
    /// Call one of a service's tools; list a service's calls, or run a failed
    /// one again.
    #[command(args_conflicts_with_subcommands = true, subcommand_negates_reqs = true)]
    Call {
        #[command(subcommand)]
        command: Option<CallCommand>,
        #[command(flatten)]
        call: cmd::call::Call,
    },
    /// Inspect and manage durable workflow runs.
    Workflow(cmd::workflow::Workflow),
    /// Show a service's README, tools and their arguments.
    Inspect {
        /// A service address, or a source directory starting with `.` or `/`.
        name: String,
        /// Select services in a source workspace.
        #[arg(short = 'p', long = "package")]
        packages: Vec<String>,
        /// Write the deployed service's IDL, which `declare_service!` reads,
        /// to `{out}/{name}.json`.
        #[arg(long)]
        idl: bool,
        /// Where `--idl` writes.
        #[arg(long, default_value = "idls", requires = "idl")]
        out: PathBuf,
    },
    /// Remove services and what they committed: those named, or those `crab
    /// up` would deploy here.
    Rm { names: Vec<String> },
    /// Print what a service emitted, oldest first.
    Logs {
        name: String,
        /// Only logs after this sequence number.
        #[arg(long, default_value_t = 0)]
        after: u64,
    },
    /// What a service used over the last 30 days, a day each; with no
    /// service, what the account's services used and how much of its plan.
    Usage {
        name: Option<String>,
        /// What the service cost in a UTC month, by resource, on Cloud:
        /// `YYYY-MM`, or this month when given no value.
        #[arg(long, requires = "name", num_args = 0..=1, default_missing_value = "")]
        month: Option<String>,
    },
    /// What the account's priced tools earned on Cloud, a UTC month each:
    /// revenue, the cut, compute and net, by service and tool; what is owed,
    /// and the payouts.
    Earnings {
        #[command(subcommand)]
        action: Option<EarningsCommand>,
    },
    /// When a service's tools run next, from its cron schedules and the wakes
    /// its code armed; set a schedule, or run a cron tool now.
    #[command(subcommand)]
    Cron(CronCommand),
    /// A service's vars: listed, set, returned to their defaults.
    #[command(subcommand)]
    Var(VarCommand),
    /// A service's last 100 deploys on Cloud, newest first, refused and
    /// failed ones included.
    Deploys { name: String },
    /// Stop serving a deprecated tool from a UTC day, or with no day, keep
    /// serving it.
    Sunset {
        name: String,
        tool: String,
        /// `YYYY-MM-DD`.
        on: Option<String>,
    },
    /// The most one call of a tool may use, what its runs of the last 30
    /// days used, and the `budget` for its `crab.toml` they fit; with
    /// `bench`, measure workloads in a temporary host.
    #[command(args_conflicts_with_subcommands = true, subcommand_negates_reqs = true)]
    Budget {
        #[command(subcommand)]
        command: Option<BudgetCommand>,
        #[arg(required = true)]
        name: Option<String>,
        #[arg(required = true)]
        tool: Option<String>,
    },
    /// A service's secrets on Cloud: set, listed by name, revoked.
    #[command(subcommand)]
    Secret(SecretCommand),
    /// A service's custom domains on Cloud, its MCP server served at a
    /// hostname of your own: listed, added, removed.
    #[command(subcommand)]
    Domain(DomainCommand),
    /// The account's plan, credit and payments; with no subcommand, where it
    /// stands.
    Billing {
        #[command(subcommand)]
        action: Option<BillingCommand>,
    },
    /// The account's API keys: what each may do, the priced services it may
    /// call, and what it may spend a day.
    #[command(subcommand)]
    Key(KeyCommand),
    /// The apps a website calls the account's services through.
    #[command(subcommand)]
    App(AppCommand),
    /// Orgs, their members and invitations; with `join`, the orgs that
    /// invited you.
    #[command(subcommand)]
    Org(OrgCommand),
    /// What an error code means and what to do about it, as `E0001`.
    Explain { code: String },
    /// Name the hosts `crab` talks to, and pick one.
    #[command(subcommand)]
    Context(ContextCommand),
    /// Replace this `crab` with the latest release, when it is newer.
    Update,
}

#[derive(Subcommand)]
enum AuthCommand {
    /// Sign in to Cloud and keep the credential as a context.
    ///
    /// Prints a link and waits until the person approves it in their browser;
    /// an agent runs it and sends them the link.
    Login {
        /// The Cloud to sign in to.
        #[arg(default_value = cmd::login::CLOUD)]
        host: String,
        /// Request a dedicated agent key. A person approves it at the printed link.
        #[arg(long)]
        device: bool,
        /// The context to keep the credential as.
        #[arg(long, default_value = "cloud")]
        name: String,
    },
    /// Forget the session of the context in use, or of `--context`.
    Logout,
    /// Where `crab` connects, its credential access, and the account plan.
    Status,
}

#[derive(Subcommand)]
enum CallCommand {
    /// A service's calls over the last 7 days, newest first, on Cloud.
    Ls {
        name: String,
        /// Only calls of this tool.
        #[arg(long)]
        tool: Option<String>,
        /// Only calls that ended so: done, failed, denied or refused.
        #[arg(long)]
        outcome: Option<String>,
        #[arg(long, default_value_t = 20)]
        limit: u32,
    },
    /// Run a call that failed again, read from the context in use: here, the
    /// image it ran answered from its tape, or with `--on` on that context's
    /// host, against its state.
    Replay {
        service: String,
        /// The call's id, as `crab call ls` lists it.
        id: u64,
        /// The context to run it on, against that host's state.
        #[arg(long, conflicts_with = "build")]
        on: Option<String>,
        /// Replay against the crate in the current directory, built as `crab build`.
        #[arg(long)]
        build: bool,
    },
}

#[derive(Subcommand)]
enum BudgetCommand {
    /// Build and measure local WebAssembly workloads in a temporary host.
    Bench(cmd::bench::Bench),
}

#[derive(Subcommand)]
enum CronCommand {
    /// List a service's cron tools, each with its expression and next run,
    /// and the wakes its code armed, soonest first.
    Ls { name: String },
    /// Run one of a service's cron tools now, as its schedule would, and
    /// print how the run ended. Each run is billed as a scheduled one is.
    Run { name: String, tool: String },
    /// Run a cron tool on another schedule, five fields in UTC, such as
    /// "0 * * * *" for hourly. Kept by later deploys that still schedule it.
    Set {
        name: String,
        tool: String,
        cron: String,
    },
    /// Return a cron tool to the schedule its image sets.
    Unset { name: String, tool: String },
}

#[derive(Subcommand)]
enum DomainCommand {
    /// List a service's custom domains, each with its status and, until it
    /// is active, the DNS records it needs.
    Ls { name: String },
    /// Serve a service's MCP server at a hostname of your own, such as
    /// `mcp.example.com`, once the records it prints are set.
    Add { name: String, host: String },
    /// Stop serving a service at a custom domain.
    Rm { name: String, host: String },
}

#[derive(Subcommand)]
enum VarCommand {
    /// List a service's vars, each with the value it holds or its default.
    Ls { name: String },
    /// Set a var, read from the service's next call.
    Set {
        name: String,
        var: String,
        value: String,
    },
    /// Return a var to its default.
    Unset { name: String, var: String },
}

#[derive(Subcommand)]
enum SecretCommand {
    /// Manage account-owned runtime secrets and service grants.
    Resource {
        #[command(subcommand)]
        action: SecretResourceCommand,
    },
    /// Set a secret of a service, its value read from stdin and sent only to
    /// its manifest destinations, replacing any stored value.
    Put { name: String, secret: String },
    /// List a service's secrets, by name, with the hosts each is sent to.
    Ls { name: String },
    /// Revoke a secret of a service.
    Rm { name: String, secret: String },
    /// Set a service's credentials at this terminal, typed by the person
    /// here: in `secrets.toml` under the local host's root against the local
    /// host, on the account against Cloud. Refused when not run at a terminal.
    Fill {
        name: String,
        /// A value the credentials have the person enter at the provider,
        /// such as `callback=https://example.com/auth/callback`.
        #[arg(long = "copy", value_parser = cmd::secret::copy)]
        copies: Vec<(String, String)>,
    },
    /// Ask a person to set a service's unset required secrets, or one
    /// credential's, optional or not: a
    /// code whose page they set them at, signed in, so no value passes
    /// through here.
    Request {
        name: String,
        /// Ask for this credential, set or not, and no other.
        #[arg(long)]
        credential: Option<String>,
        /// A value the credentials have the person enter at the provider,
        /// such as `callback=https://example.com/auth/callback`.
        #[arg(long = "copy", value_parser = cmd::secret::copy)]
        copies: Vec<(String, String)>,
        /// What they are for, shown to the person who sets them.
        #[arg(long, default_value = "")]
        r#for: String,
    },
}

#[derive(Subcommand)]
enum SecretResourceCommand {
    /// Create a secret from stdin; prints its ID, never the value.
    Create { name: String },
    /// List secret metadata and grants.
    Ls,
    /// Replace a secret value from stdin, keeping its ID and grants.
    Rotate { id: String },
    /// Delete a secret and all its grants.
    Rm { id: String },
    /// Grant one service access at the exact destination hosts.
    Grant {
        id: String,
        service: String,
        #[arg(long = "host", required = true)]
        hosts: Vec<String>,
    },
    /// Remove one service's grant.
    Revoke { id: String, service: String },
    /// Ask an owner to supply a value and approve a service grant on Cloud.
    Request {
        service: String,
        name: String,
        #[arg(long = "host", required = true)]
        hosts: Vec<String>,
        #[arg(long)]
        id: Option<String>,
        #[arg(long, default_value = "")]
        r#for: String,
    },
}

#[derive(Subcommand)]
enum EarningsCommand {
    /// Open Stripe's onboarding for the account's payout account, a US one,
    /// creating it the first time.
    Connect,
    /// Open the payout account's Stripe dashboard.
    Dashboard,
}

#[derive(Subcommand)]
enum BillingCommand {
    /// Cloud plans and their allowances, and the rates every plan pays.
    Plans,
    /// Ask a person to put the account on a plan: a code whose page they pay
    /// at.
    Plan {
        slug: String,
        /// What it is for, shown to the person who pays.
        #[arg(long, default_value = "")]
        r#for: String,
    },
    /// Verify the account on GitHub, which lets it deploy on Free: here when
    /// the check passes, else a code whose page the person verifies at.
    Verify {
        /// What it is for, shown to the person who verifies.
        #[arg(long, default_value = "")]
        r#for: String,
    },
    /// Ask a person to buy credit: a code whose page takes the amount.
    Credit {
        /// What it is for, shown to the person who pays.
        #[arg(long, default_value = "")]
        r#for: String,
    },

    /// Refill prepaid when it runs low; a cap of 0 turns it off.
    Refill {
        /// USD one refill buys, 20 or more.
        #[arg(long, default_value_t = 20)]
        amount: u32,
        /// USD of prepaid below which a refill is charged.
        #[arg(long, default_value_t = 5)]
        below: u32,
        /// The most USD refills may buy in a UTC month.
        #[arg(long)]
        cap: u32,
    },
    /// The account's invoices, newest first.
    Invoices,
    /// Open the Stripe portal.
    Portal {
        /// Open it on changing the card.
        #[arg(long, conflicts_with = "cancel")]
        card: bool,
        /// Open it on cancelling the plan at the period's end.
        #[arg(long)]
        cancel: bool,
    },
}

#[derive(Subcommand)]
enum DevCommand {
    /// Whether the local host runs, and where.
    Status,
    /// Stop the local host.
    Stop,
}

#[derive(Subcommand)]
enum KeyCommand {
    /// List the account's keys, active and revoked.
    Ls,
    /// Mint an API key. Its token is printed once.
    Create {
        label: String,
        /// Days until it expires; never by default.
        #[arg(long)]
        days: Option<u32>,
        /// Key permissions, replacing the default read permissions.
        #[arg(long, default_values_t = Scope::defaults())]
        scope: Vec<Scope>,
        /// Create a key without management permissions.
        #[arg(long, conflicts_with = "scope")]
        no_scopes: bool,
    },
    /// Revoke a key.
    Rm { id: String },
    /// Ask an owner of the account to let the key `crab` signs in with call
    /// other accounts' priced services, or spend more a day. Prints the link
    /// to send them.
    Ask {
        /// A priced service to call, `{owner}/{name}`.
        #[arg(long = "service")]
        services: Vec<String>,
        /// USD a UTC day the key may spend on tool prices.
        #[arg(long)]
        budget: Option<u32>,
        /// What it is for, shown to them.
        #[arg(long, default_value = "")]
        context: String,
    },
    /// Let a key call another account's priced service, `{owner}/{name}`.
    Grant { id: String, service: String },
    /// Stop a key calling another account's priced service.
    Ungrant { id: String, service: String },
    /// Set the USD a key may spend on tool prices in a UTC day.
    Budget { id: String, usd: u32 },
}

#[derive(Arguments)]
struct AppFields {
    name: String,
    /// An origin a browser may call from, `scheme://host[:port]`, or `*`.
    #[arg(long = "origin", required_unless_present = "mcp")]
    origins: Vec<String>,
    /// A service it may call, `{owner}/{name}`.
    #[arg(long = "service", required = true)]
    services: Vec<String>,
    /// An identity provider whose tokens name its users, `ISSUER=AUDIENCE`.
    #[arg(long = "issuer")]
    issuers: Vec<String>,
    /// Calls with no token reach the services' `access = "anonymous"` tools.
    #[arg(long)]
    anonymous: bool,
    /// Its services' own MCP servers take its issuers' tokens.
    #[arg(long)]
    mcp: bool,
}

#[derive(Subcommand)]
enum AppCommand {
    /// List the account's apps.
    Ls,
    /// Make an app.
    Create(AppFields),
    /// Replace an app.
    Update {
        id: String,
        #[command(flatten)]
        fields: AppFields,
    },
    /// Delete an app.
    Rm { id: String },
}

#[derive(Subcommand)]
enum OrgCommand {
    /// List the orgs you belong to.
    Ls,
    /// Start an org you own, on the Go plan: prints the checkout that
    /// activates it.
    Create {
        handle: String,
        /// Its display name; the handle by default.
        #[arg(long)]
        name: Option<String>,
    },
    /// One org, as much of it as you may see.
    Info { org: String },
    /// Change an org's handle or name.
    Update {
        org: String,
        #[arg(long)]
        handle: Option<String>,
        #[arg(long)]
        name: Option<String>,
    },
    /// Join the org an invitation is for; with no token, the orgs that
    /// invited you.
    Join { token: Option<String> },
    /// Delete an org.
    Rm { org: String },
    /// List an org's members.
    Members { org: String },
    /// Add someone with an account to an org, by email.
    Add {
        org: String,
        email: String,
        /// As an owner.
        #[arg(long)]
        owner: bool,
    },
    /// Make a member an owner, or with `--member`, a member.
    Role {
        org: String,
        member_id: String,
        #[arg(long, conflicts_with = "member")]
        owner: bool,
        #[arg(long)]
        member: bool,
    },
    /// Remove a member from an org, or leave it.
    Remove { org: String, member_id: String },
    /// Invite an address to an org. Prints the token to send them.
    Invite {
        org: String,
        email: String,
        /// As an owner.
        #[arg(long)]
        owner: bool,
    },
    /// An org's pending invitations.
    Invites { org: String },
    /// Revoke a pending invitation.
    Uninvite { org: String, token: String },
}

#[derive(Subcommand)]
enum ContextCommand {
    /// Name a host: a local host, or Cloud with a token and the account to deploy
    /// under (`--org`, or `--user`).
    Add {
        name: String,
        host: String,
        /// A Cloud API key.
        #[arg(long, conflicts_with = "token_stdin")]
        token: Option<String>,
        /// Read the key from stdin, keeping it out of the process arguments.
        #[arg(long)]
        token_stdin: bool,
        /// A person, by handle or id.
        #[arg(long)]
        user: Option<String>,
    },
    /// Talk to `name` from now on.
    Use { name: String },
    /// List the contexts, marking the one in use.
    Ls,
    /// Forget a context.
    Rm { name: String },
}

fn main() -> ExitCode {
    let e = match run() {
        Ok(code) => return code,
        Err(e) => e,
    };
    eprintln!("Error: {e:?}");
    let refusal = e.chain().find_map(|cause| {
        if let Some(Error::Api {
            explain, request, ..
        }) = cause.downcast_ref()
        {
            return Some((explain.as_deref(), request.as_deref()));
        }
        cause
            .downcast_ref::<Denied>()
            .map(|denied| (denied.explain, None))
    });
    if let Some((_, Some(request))) = refusal {
        eprintln!(
            "\nSend {} to a person who can approve it; `crab request {} --wait` returns once they do.",
            request.url, request.code
        );
    }
    if let Some((Some(code), _)) = refusal {
        eprintln!("\nFor more information about this error, try `crab explain {code}`.");
    }
    ExitCode::FAILURE
}

fn run() -> Result<ExitCode> {
    let args = Args::parse();
    let json = args.json || !std::io::stdout().is_terminal();
    let yes = args.yes;
    let client = || {
        let client = Client::from(Contexts::load()?.get(args.context.as_deref())?);
        Ok::<_, anyhow::Error>(match &args.org {
            Some(org) => client.owner(Owner::Org(org.clone())),
            None => client,
        })
    };
    // The Cloud whose rates price the context's calls.
    let image_cloud = || {
        let at = Contexts::load()?.get(args.context.as_deref())?;
        Ok::<_, anyhow::Error>(if at.owner.is_some() {
            Client::from(at)
        } else {
            at.cloud()
        })
    };
    let cloud = || Ok::<_, anyhow::Error>(Contexts::load()?.get(args.context.as_deref())?.cloud());

    match &args.command {
        Command::Workflow(workflow) => return workflow.run(&client()?, json, yes),
        Command::Auth(AuthCommand::Login { host, device, name }) => {
            cmd::login::run(name, host, *device)?
        }
        Command::Auth(AuthCommand::Logout) => cmd::logout::run(args.context.as_deref())?,
        Command::Auth(AuthCommand::Status) => {
            cmd::status::run(&client()?, args.context.as_deref(), json)?
        }
        Command::Request {
            code, expire: true, ..
        } => cmd::request::expire(&client()?, code, json)?,
        Command::Request {
            code,
            wait,
            timeout,
            ..
        } => cmd::request::run(&client()?, code, *wait, *timeout, json)?,
        Command::Dev {
            command: Some(DevCommand::Status),
            ..
        } => cmd::dev::status(json)?,
        Command::Dev {
            command: Some(DevCommand::Stop),
            ..
        } => cmd::dev::stop()?,
        Command::Dev {
            command: None,
            daemon,
            detach: true,
        } => cmd::dev::detach(daemon)?,
        Command::Dev {
            command: None,
            daemon,
            detach: false,
        } => cmd::dev::run(daemon)?,
        Command::Context(ContextCommand::Add {
            name,
            host,
            token,
            token_stdin,
            user,
        }) => cmd::context::add(
            name,
            host,
            token.as_deref(),
            *token_stdin,
            args.org.as_deref(),
            user.as_deref(),
        )?,
        Command::Context(ContextCommand::Use { name }) => cmd::context::use_(name)?,
        Command::Context(ContextCommand::Ls) => cmd::context::ls(json)?,
        Command::Context(ContextCommand::Rm { name }) => cmd::context::rm(name)?,
        Command::New { name } => cmd::new::run(name)?,
        Command::Ls => cmd::ls::run(&client()?, json)?,
        Command::Storage { action } => cmd::storage::run(&client()?, action.as_ref(), json, yes)?,
        Command::Build { dir } => cmd::build::run(dir)?,
        Command::Up(up) => up.run(&client()?, yes)?,
        Command::Deploy(deploy) => deploy.run(&client()?, &image_cloud()?, yes)?,
        Command::Remix(remix) => remix.run(&client()?, &image_cloud()?, yes)?,
        Command::Push(push) => push.run(&client()?)?,
        Command::Pull { image } => cmd::pull::run(&image_cloud()?, image)?,
        Command::Start { names } => cmd::start::run(&client()?, names)?,
        Command::Stop { names } => cmd::stop::run(&client()?, names)?,
        Command::Inspect {
            name,
            packages,
            idl,
            out,
        } => {
            if name.starts_with(['.', '/']) {
                anyhow::ensure!(!idl, "--idl writes a deployed service's IDL");
                cmd::inspect::directory(std::path::Path::new(name), packages, json)?;
            } else {
                anyhow::ensure!(packages.is_empty(), "--package selects a service directory");
                if *idl {
                    cmd::inspect::idl(&client()?, name, out)?;
                } else {
                    cmd::inspect::run(&client()?, &cloud()?, name, json)?;
                }
            }
        }
        Command::Rm { names } => cmd::rm::run(&client()?, names, yes)?,
        Command::Logs { name, after } => cmd::logs::run(&client()?, name, *after, json)?,
        Command::Usage {
            name: Some(name),
            month: Some(month),
        } => cmd::usage::month(
            &client()?,
            name,
            Some(month.as_str()).filter(|month| !month.is_empty()),
            json,
        )?,
        Command::Usage {
            name: Some(name),
            month: None,
        } => cmd::usage::run(&client()?, name, json)?,
        Command::Usage { name: None, .. } => cmd::usage::account(&client()?, json)?,
        Command::Earnings { action: None } => cmd::earnings::run(&client()?, json)?,
        Command::Earnings {
            action: Some(EarningsCommand::Connect),
        } => cmd::earnings::connect(&client()?)?,
        Command::Earnings {
            action: Some(EarningsCommand::Dashboard),
        } => cmd::earnings::dashboard(&client()?)?,
        Command::Cron(CronCommand::Ls { name }) => cmd::cron::ls(&client()?, name, json)?,
        Command::Cron(CronCommand::Run { name, tool }) => {
            cmd::cron::run(&client()?, name, tool, json)?
        }
        Command::Cron(CronCommand::Set { name, tool, cron }) => {
            cmd::cron::set(&client()?, name, tool, Some(cron), json)?
        }
        Command::Cron(CronCommand::Unset { name, tool }) => {
            cmd::cron::set(&client()?, name, tool, None, json)?
        }
        Command::Domain(DomainCommand::Ls { name }) => cmd::domain::ls(&client()?, name, json)?,
        Command::Domain(DomainCommand::Add { name, host }) => {
            cmd::domain::add(&client()?, name, host, json)?
        }
        Command::Domain(DomainCommand::Rm { name, host }) => {
            cmd::domain::rm(&client()?, name, host)?
        }
        Command::Var(VarCommand::Ls { name }) => cmd::var::ls(&client()?, name, json)?,
        Command::Var(VarCommand::Set { name, var, value }) => {
            cmd::var::set(&client()?, name, var, Some(value))?
        }
        Command::Var(VarCommand::Unset { name, var }) => {
            cmd::var::set(&client()?, name, var, None)?
        }
        Command::Deploys { name } => cmd::deploys::run(&client()?, name, json)?,
        Command::Sunset { name, tool, on } => {
            cmd::sunset::run(&client()?, name, tool, on.as_deref())?
        }
        Command::Secret(SecretCommand::Resource { action }) => {
            let client = client()?;
            match action {
                SecretResourceCommand::Create { name } => {
                    cmd::secret::create_resource(&client, name)?
                }
                SecretResourceCommand::Ls => cmd::secret::resources(&client)?,
                SecretResourceCommand::Rotate { id } => cmd::secret::rotate_resource(&client, id)?,
                SecretResourceCommand::Rm { id } => cmd::secret::delete_resource(&client, id, yes)?,
                SecretResourceCommand::Grant { id, service, hosts } => {
                    cmd::secret::grant_resource(&client, id, service, hosts)?
                }
                SecretResourceCommand::Revoke { id, service } => {
                    cmd::secret::revoke_resource(&client, id, service, yes)?
                }
                SecretResourceCommand::Request {
                    service,
                    name,
                    hosts,
                    id,
                    r#for,
                } => cmd::secret::request_resource(
                    &client,
                    service,
                    name,
                    hosts,
                    id.as_deref(),
                    r#for,
                    json,
                )?,
            }
        }
        Command::Secret(SecretCommand::Put { name, secret }) => {
            cmd::secret::put(&client()?, name, secret)?
        }
        Command::Secret(SecretCommand::Ls { name }) => cmd::secret::ls(&client()?, name, json)?,
        Command::Secret(SecretCommand::Rm { name, secret }) => {
            cmd::secret::rm(&client()?, name, secret, yes)?
        }
        Command::Secret(SecretCommand::Fill { name, copies }) => {
            cmd::secret::fill(&client()?, name, copies)?
        }
        Command::Secret(SecretCommand::Request {
            name,
            credential,
            copies,
            r#for,
        }) => cmd::secret::request(&client()?, name, credential.as_deref(), copies, r#for, json)?,
        Command::Budget {
            command: Some(BudgetCommand::Bench(bench)),
            ..
        } => return cmd::bench::run(&client()?, bench, json),
        Command::Budget {
            command: None,
            name,
            tool,
        } => cmd::budget::show(
            &client()?,
            &cloud()?,
            name.as_deref().unwrap_or_default(),
            tool.as_deref().unwrap_or_default(),
            json,
        )?,
        Command::Billing { action: None } => cmd::billing::status(&client()?, json)?,
        Command::Billing {
            action: Some(action),
        } => {
            let client = client()?;
            match action {
                BillingCommand::Plans => cmd::billing::plans(&client, json)?,
                BillingCommand::Plan { slug, r#for } => {
                    cmd::billing::ask(&client, Purchase::Plan, Some(slug), r#for, json)?
                }
                BillingCommand::Verify { r#for } => cmd::billing::verify(&client, r#for, json)?,
                BillingCommand::Credit { r#for } => {
                    cmd::billing::ask(&client, Purchase::Credit, None, r#for, json)?
                }

                BillingCommand::Refill { amount, below, cap } => {
                    cmd::billing::refill(&client, *amount, *below, *cap)?
                }
                BillingCommand::Invoices => cmd::billing::invoices(&client, json)?,
                BillingCommand::Portal { card, cancel } => {
                    let flow = match (card, cancel) {
                        (true, _) => Some(PortalFlow::PaymentMethodUpdate),
                        (_, true) => Some(PortalFlow::SubscriptionCancel),
                        _ => None,
                    };
                    cmd::billing::portal(&client, flow)?
                }
            }
        }
        Command::Key(action) => {
            let client = client()?;
            match action {
                KeyCommand::Ls => cmd::key::ls(&client, json)?,
                KeyCommand::Create {
                    label,
                    days,
                    scope,
                    no_scopes,
                } => cmd::key::create(
                    &client,
                    label,
                    *days,
                    if *no_scopes { &[] } else { scope },
                    json,
                )?,
                KeyCommand::Rm { id } => cmd::key::rm(&client, id, yes)?,
                KeyCommand::Ask {
                    services,
                    budget,
                    context,
                } => cmd::key::ask(&client, services, *budget, context, json)?,
                KeyCommand::Grant { id, service } => cmd::key::grant(&client, id, service)?,
                KeyCommand::Ungrant { id, service } => cmd::key::ungrant(&client, id, service)?,
                KeyCommand::Budget { id, usd } => cmd::key::budget(&client, id, *usd, json)?,
            }
        }
        Command::App(action) => {
            let client = client()?;
            let request = |fields: &AppFields| {
                cmd::app::request(
                    &fields.name,
                    &fields.origins,
                    &fields.services,
                    &fields.issuers,
                    fields.anonymous,
                    fields.mcp,
                )
            };
            match action {
                AppCommand::Ls => cmd::app::ls(&client, json)?,
                AppCommand::Create(fields) => cmd::app::create(&client, &request(fields)?, json)?,
                AppCommand::Update { id, fields } => {
                    cmd::app::update(&client, id, &request(fields)?, json)?
                }
                AppCommand::Rm { id } => cmd::app::rm(&client, id, yes)?,
            }
        }
        Command::Org(action) => {
            let client = client()?;
            match action {
                OrgCommand::Ls => cmd::org::ls(&client, json)?,
                OrgCommand::Join { token: None } => cmd::org::invitations(&client, json)?,
                OrgCommand::Join { token: Some(token) } => cmd::org::join(&client, token)?,
                OrgCommand::Create { handle, name } => {
                    cmd::org::create(&client, handle, name.as_deref(), json)?
                }
                OrgCommand::Info { org } => cmd::org::info(&client, org, json)?,
                OrgCommand::Update { org, handle, name } => {
                    cmd::org::update(&client, org, handle.as_deref(), name.as_deref())?
                }
                OrgCommand::Rm { org } => cmd::org::rm(&client, org, yes)?,
                OrgCommand::Members { org } => cmd::org::members(&client, org, json)?,
                OrgCommand::Add { org, email, owner } => {
                    cmd::org::add(&client, org, email, *owner)?
                }
                OrgCommand::Role {
                    org,
                    member_id,
                    owner,
                    member,
                } => {
                    if !owner && !member {
                        anyhow::bail!("say `--owner` or `--member`");
                    }
                    cmd::org::set_role(&client, org, member_id, *owner)?
                }
                OrgCommand::Remove { org, member_id } => {
                    cmd::org::remove(&client, org, member_id, yes)?
                }
                OrgCommand::Invite { org, email, owner } => {
                    cmd::org::invite(&client, org, email, *owner, json)?
                }
                OrgCommand::Invites { org } => cmd::org::invites(&client, org, json)?,
                OrgCommand::Uninvite { org, token } => cmd::org::uninvite(&client, org, token)?,
            }
        }
        Command::Explain { code } => cmd::explain::run(&client()?, code, json)?,
        Command::Update => cmd::update::run(yes)?,
        Command::Call {
            command:
                Some(CallCommand::Ls {
                    name,
                    tool,
                    outcome,
                    limit,
                }),
            ..
        } => cmd::calls::run(
            &client()?,
            name,
            tool.as_deref(),
            outcome.as_deref(),
            *limit,
            json,
        )?,
        // The one command whose exit code carries the call's result.
        Command::Call {
            command: None,
            call,
        } => return cmd::call::run(&client()?, &cloud()?, call),
        Command::Call {
            command:
                Some(CallCommand::Replay {
                    service,
                    id,
                    on,
                    build,
                }),
            ..
        } => {
            return match on {
                Some(on) => {
                    let on = Contexts::load()?.get(Some(on))?;
                    let cloud = on.cloud();
                    cmd::replay::on(&client()?, &Client::from(on), &cloud, service, *id)
                }
                None => cmd::replay::tape(
                    &client()?,
                    service,
                    *id,
                    build.then_some(std::path::Path::new(".")),
                ),
            };
        }
    }
    Ok(ExitCode::SUCCESS)
}
