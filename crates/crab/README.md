# crab

The [local node](https://crabtalk.ai/docs/platform/local), and the command-line client for it and CrabTalk Cloud.

```sh
crab node start -d
crab new example
cd example
crab build
crab deploy
crab ls
crab inspect example
crab inspect example --idl
crab logs example
crab usage example
crab rm example
```

`crab build` installs missing build tools automatically. It uses the official rustup installer for Rust and adds the `wasm32-unknown-unknown` target. Installed tools are available to the same invocation without restarting the shell. The local loop needs no account or login.

## crab.toml

Host calls are discovered from the linked Wasm imports. Set allowed outbound destinations under `[http]` with `fetch = ["api.example.com"]`. Credential hosts join `fetch`; list only other direct destinations under `[http] fetch`. Missing or empty lists add no hosts; linked libraries contribute their destinations.

`crab build` builds source and prints its image path. `crab deploy [dir]` builds and deploys your source, selecting workspace services with `-p`. A service whose `crab.toml` sets `deploy = false` is left out unless its own directory or `-p` names it. `crab remix owner/name [dir]` writes a remix's folder and `crab remix` in it deploys the remix. On the local node, `crab remix` stores the image it runs, downloading it when needed.

```toml
# When the host calls each `#[tool(cron)]` tool: five fields, minute to day of
# week, in UTC.
[schedules]
tick = "*/5 * * * *"

# Settings read through `berm_lang::var`; an empty one is for a remix to set.
[vars]
keywords = "rust, wasm"

# What the service's database may hold: 1GiB when unset, from 64KiB to 10GiB.
[storage]
size = "2GiB"
# A SQLite database, relative to this file, a service on Cloud starts from on its first deploy.
seed = "seed.sqlite"

# Directories of `*.sql` migrations, relative to this file, applied in name
# order; these are the defaults, used when the directory exists.
[storage.migrations]
service = "migrations/service"
caller = "migrations/caller"

[image]
name = "alice/example"
public = true
remix = true
logo = "https://example.com/logo.svg"

[listing]
tagline = "Search your notes"
category = "Productivity"
privacy = "https://example.com/privacy"
terms = "https://example.com/terms"
support = "https://example.com/support"
declines = ["delete every note", "what's the weather"]
```

`logo` is optional and must be an absolute HTTPS URL. Builds and deployments reject invalid values without fetching the image. The URL belongs to the service image and is retained by deployments; linked libraries do not contribute a logo.

A service carries the [Agent Skills](https://agentskills.io/specification) in `skills/` beside its `crab.toml`, or in the directory `[image] skills` names. Each subdirectory is one skill: a `SKILL.md` whose YAML frontmatter has `name`, equal to the directory's name, and `description`, plus any other files. Entries whose names start with `.` are left out. The build embeds every file in the image and refuses a skill of more than 512 files or 16 MiB. Linked libraries do not contribute skills. `crab inspect` lists a service's skills; the local node's MCP names each in `inspect` and serves its files at `crab://NAME/skills/SKILL/PATH`.

With `[listing]`, `crab build` also writes the service's plugin bundle to `target/berm/bundle/NAME/` and names what each marketplace still needs. The bundle holds Agent Plugins' `plugin.json` and `mcp.json`, with ChatGPT's listing and review cases under `extensions["com.openai"]`; Claude Code's `.claude-plugin/plugin.json` and `.mcp.json`, which Grok Build also reads; Antigravity's `.antigravity-plugin/plugin.json` and `mcp_config.json`; the logo fetched from `[image] logo` into `assets/`; the README; and `skills/`. Each points at the service's MCP server, `https://OWNER.crabtalk.app/NAME`. The description, homepage and license come from `Cargo.toml`; a `license-file` is copied in as `LICENSE`. Claude's plugin directory takes a README of at least 40 words. Public tools' `prompt`s become suggested prompts and positive review cases, and `declines` become negative review cases. `tagline` holds at most 30 characters, each URL is HTTPS, and `[listing]` needs `[image] name`.

Tools declare access, price, catalog and `budget(...)` on `#[tool]`. A tool without `access` is internal; `"public"` takes every signed-in caller, services included, and `"anonymous"` also takes calls with no sign-in. Who else a tool admits is its own check on `berm_lang::caller()`. Price is in USD micros, at least 100 when set. The title is the first doc-comment line, at most 60 characters and without a final period; the remaining comment is the description. Every declaration, including price, is compiled into the image. `crab.toml` refuses `[tools]`.

The build embeds `[storage] size` as the image's default reservation. New deployments use it when no size is supplied; redeployments keep their existing reservation unless explicitly resized. The default is 1 GiB for shared storage and zero for a service using caller storage alone.

A service keeps caller storage when it has caller migrations: `migrations/caller`, or the directory `[storage.migrations] caller` names. Service code uses `berm_lang::caller_storage` to read and write data scoped to the verified caller. On Cloud, the billed account's plan bounds the bytes held. With the local node, the unchecked caller (default `local`) and any supplied end user select the file. Removing a local deployment retains its caller files. Use `crab storage` to list your files and `crab storage ls NAME` to see caller metadata for a service you operate. A deploy runs new caller migrations on every caller's file before it switches, and is refused with `E0087` when one fails; keep each migration working with the previous code, removing a column only in a later deploy.

The build embeds `[schedules]` in the image. Every deploy applies those schedules; an omitted tool has no schedule. Build a new image to change them; a remix may set its own in `crab.remix.toml`. A write that would take the database past `size` fails, and a deploy is refused while the database holds more than its `size`. On a service's first deploy to Cloud, `crab deploy` uploads a copy of `seed` and the service's SQL and key-value data start from it. SQL seeds must hold to the image's migrations: those recorded as applied are the image's first, unchanged. Services without SQL accept a seed containing only exported key-value state. An existing service takes no seed, and the local node takes none.

`berm_lang::var("keywords")` answers the value in `crab.toml`, or a remix's own from its `crab.remix.toml`; a var `[vars]` does not declare is refused. An empty value is one a remix must set; the README says what each var is for. A service declares at most 32, each name letters, digits and `_`, each value at most 4096 bytes. `crab inspect NAME` shows each var's declared value and, to the service's owners, a remix's own. Linked libraries do not contribute variable declarations; declare the settings your deployment needs itself.

## Developing

`crab node start` runs the local node on `127.0.0.1:7777` in the foreground until Ctrl-C; `-d`/`--detach` starts it in the background, writing to `node.log` under its data root. It is one per machine and knows nothing of directories. Services reach it through `crab deploy` on the context `node`, which starts it in the background when nothing answers. `crab deploy [dir]` selects the service in that directory, or all Cargo workspace services beneath it with a `crab.toml`. The directory defaults to `.`; `-p <name>`, repeatable, selects services by name anywhere in the workspace instead. `crab start` and `crab stop` serve and stop services, named or the same set, keeping what they committed, and `crab ls` shows which run. `crab rm` with no name deletes the same set, permanently, after asking. `crab node status` prints its pid, data root and start, and `crab node stop` stops it. A node keeps running the `crab` it started with; commands that find it older than theirs say to restart it.

| File | Written by | Override |
|---|---|---|
| `~/.crab/contexts.toml` | `crab auth login`, `crab context` | `CRAB_CONFIG` names the directory |
| `~/.config/crab/node.toml` | you; no command writes it | `--config-file` |
| `~/.local/share/crab/`: `node.db`, `node.log`, `images/`, `databases/`, `cache/` | the node | `--data-root`, or `data_root` in `node.toml` |
| `~/.cache/crab/release.json` (`%LOCALAPPDATA%\crab\release.json` on Windows) | the update check | `XDG_CACHE_HOME` |
| `$XDG_RUNTIME_DIR/crab/` (`$TMPDIR/crab-<uid>/` without it) | the node, while it runs | `--exec-root`, or `exec_root` in `node.toml` |

`node.toml` takes `addr`, `data_root`, `exec_root`, `max_call_depth`, `max_cpu_millis` and `max_call_seconds`, every key optional. A flag to `crab node start` wins over its key for that run and is never saved. `XDG_CONFIG_HOME` and `XDG_DATA_HOME` move the defaults; on Windows they are `%APPDATA%\crab` and `%LOCALAPPDATA%\crab`.

`crab --context node auth status` probes the local node at `/meta/health`. On Cloud, `crab auth status` also reads the current credential through `GET /auth/status`: its type and expiry, and for keys, their account, permissions, daily budget and spend, and priced-service grants. This needs no management scope; the selected account stays separate from the credential’s account. Plan details appear when usage access permits them.

## Updates

`crab update` replaces `crab` with the latest release. About once a day a command also asks GitHub, while it works, whether a newer release is out, and says so on stderr when it ends. It never waits for the answer: a command that ends first says nothing, and the next one to run an hour or more later asks again. When a command fails on a `crab.toml` key, a subcommand or a flag this `crab` doesn't know, or on `E0118`, it names the newer release already seen. The check is off when `CI` or `CRAB_NO_UPDATE_CHECK` is set.

## Contexts

`crab` talks to the host its context names, the way `kubectl` picks a cluster. `crab auth login` keeps a Cloud context, `cloud` unless named, and puts it in use; the built-in context `node` is the local node at the address `node.toml` gives, and is in use when no other context is; it is never stored, and `crab context add`, `rename` and `rm` refuse its name. `crab explain` asks Cloud. `--context` picks another for one command.

```sh
crab context add ci https://api.crabtalk.ai --token "$KEY" --org acme
crab context use ci
crab context ls
crab context rename ci acme
crab context use node
```

A service's manifest declares its secrets and their destinations. `crab secret ls NAME` lists names and hosts, never values. `crab secret fill NAME`, run by a person at a terminal, shows each credential's guide and fixed manifest hosts, then provisions or replaces the values they enter. On Cloud provisioning requires a signed-in owner. `crab secret request NAME` prints a link where an owner supplies unset credentials; `--credential ID` requests one again for rotation. `--copy KEY=VALUE` supplies provider setup values such as a callback URL. For direct provisioning, `printf %s "$VALUE" | crab secret put NAME SECRET` provisions or replaces a declared secret; `crab secret rm NAME SECRET` revokes one. Cloud CLI sessions open a browser approval request for revocation. API keys with `services:write` revoke directly. Outbound credentials need `hosts` in `[credentials]`; a hostless credential has no outbound destinations. Changing manifest destinations requires fresh provisioning. Saved values are never returned, including fields with `masked = false`.

Runtime secret resources belong to the account and have stable opaque IDs. A service using them declares `secret_resources = true` and its HTTP permissions. On Cloud, `crab secret resource request SERVICE "Research Bot" --host api.example.com` prints a secure provisioning link and the future secret ID. A signed-in owner of the secret’s account supplies the value and approves the grant there. The target can be a service in that account or a public service it can call in another account. Use `--id ID` to rotate an existing resource through the same flow. At a person's terminal, `crab secret resource create NAME` and `rotate ID` read the value from stdin. `resource ls` shows metadata, `resource grant ID SERVICE --host HOST` grants a service access, `resource revoke ID SERVICE` removes that grant, and `resource rm ID` deletes the secret and all grants. Cloud writes require a signed-in session; API keys can propose secure requests. Use `{secret:ID}` in outgoing headers or bodies. An authenticated call can use runtime secrets owned by its account. Scheduled calls require the service to bind the resource during an authenticated write call and hold a current grant for the destination. Use declared named secrets for credentials used on behalf of other callers. Grants never expand HTTP permissions, and secret values are never returned. Resource creation, rotation and grants do not redeploy the service.

A context with a token and `--org` or `--user` is Cloud. `crab deploy` sends built images to the selected host. On Cloud each service goes to the account its `[image] name` names, `name = "acme/search"` deploying into `acme`; the context only signs in, a deploy refuses `--org`, and the services one deploy selects name one account. `crab remix` deploys a remix of an image from Cloud. A write permission includes its resource’s read permission. Cloud deployments made with a CLI session wait for browser approval; `--yes` requires an API key with `deployments:write`. The local node requires no account.

`crab usage NAME` reports sampled database allocation in its Database column. WAL, logs and runtime caches are excluded; older hosts without database samples show `—`.

A deploy that waits for approval prints its link and goes live once approved, even when the command stopped: `crab request <code> --wait` follows it. Deploying again replaces the link. Refused and failed deploys print when they happen. Calls to an undeployed service awaiting approval return `E0046` to its owners. Pending uploads still count toward storage.

Contexts are kept in `~/.crab/contexts.toml`.

## Cloud account

`crab auth login` opens a browser approval page and prints its link and code. Approve the terminal while signed in to the intended account. The CLI saves that personal session as the `cloud` context. On a machine without a browser, open the printed link on another device. Cloud CLI sessions open a browser approval request for `crab rm`. API keys with `services:write` remove services directly. API keys reach only operations their permissions allow; identity, payment and security operations require a personal session.

`crab auth login --device` requests a key for this computer, which every agent on it shares, and keeps it as the context `cloud`. It prints a link and a code that last 30 minutes, and exits. A person signed in to Cloud reviews the key's name, account, permissions and daily budget; once they approve, running the command again finishes the sign-in. Before that it prints the same link, and after the link expired a new one. When this computer is already signed in, it uses that sign-in and makes no new key; one whose key was revoked or expired is replaced. The key is named after the computer; an agent on a machine of its own gives its name, as `--key-name grok-bot`. When an active key on the account has the name, the person chooses on the approval page to replace it or keep both. `--name` names another context, for a second account. The key initially requests the standard read permissions and a $5 daily budget. Manage or revoke it under Computers and API keys on the Account page. To swap a personal session for a key, run `crab auth logout` first, then revoke the old session under Signed-in devices on the Account page.

`crab billing plans` lists Cloud plans with what each includes and their limits, then the pay as you go rates, the same on every plan. On a local context it asks you to sign in with `crab auth login`.

`crab billing` shows the plan's calls used and left, what pay as you go comes to and what of it was collected while it is on, prepaid and what of it expires within 30 days, auto-refill, the card, and when a held account's services are retired. On Pro, pay as you go covers calls past the plan's uses and what a call uses past the amount the plan includes in it, up to the limit the owner sets, $0 by default. Priced tools and rotating IPs are paid from prepaid. `crab billing refill --amount 20 --below 5 --cap 100` refills prepaid under $5, at most $100 a month.

Free includes a number of calls each UTC month, and what each may use; once the calls are used, the rest wait for the next month, and services and data are kept. `crab billing plans` shows the current amounts.

`crab billing plan` and `credit` ask a person to pay: each prints a link, `https://crabtalk.ai/pay/WDJB-MJHT`, whose page shows the account, the price and `--for`, and takes the payment or a decline. The code also works typed at `https://crabtalk.ai/pay`, and lasts 30 minutes. A refusal from Cloud that names a code, as `Error: 402 [E0001]: …`, ends with `crab explain E0001`, which prints what it means and what to do about it; the same explanations are at `https://crabtalk.ai/docs/errors/introduction`. `crab request <code> --wait` follows a request: it returns once the request is done, declined or expired, and fails unless it was done. `crab request <code> --expire` ends one now, as if its time had run out; secrets already saved through it stay set.

```sh
crab auth login
crab auth login --device
crab auth status
crab usage                     # the account's services and its plan this period
crab earnings                  # what the account's priced tools earned, a month each, what is owed and the payouts
crab earnings connect          # opens Stripe's onboarding of the account's payout account, a US one
crab earnings dashboard        # opens the payout account's Stripe dashboard
crab billing                   # plan, usage, prepaid, refill, card
crab billing plan pro --for "Pro, to run the crawler past Free"
crab request WDJB-MJHT --wait
crab explain E0001             # what an error's code means and what to do about it
crab feedback "the guide skips setting the var"   # tell CrabTalk, with no sign-in and nothing about you sent
crab billing portal            # opens Stripe's portal in the browser
crab key create ci --days 90
crab app ls
crab domain add acme/search mcp.acme.dev   # serve a service's MCP server at a hostname of yours
crab org create acme
crab org invite acme bob@example.com --editor   # may publish and change app settings
crab --org acme billing
```

`crab storage export owner/service` downloads a consistent SQLite snapshot of the service's SQL and key-value data as `service.sqlite`, `-o PATH` choosing the file; local contexts take `crab storage export service`. An export can seed a new Cloud deployment of the same service. `crab storage` lists the SQLite files services hold for the signed-in caller, `crab storage download ID` and `crab storage delete ID` manage one, and `crab storage ls owner/service` shows a service's owner its callers.

A service's calls, cost, crons, wakes and sunset have their own commands. `--org` acts for an org in place of the context's account. Output is JSON with `--json`, and whenever stdout is not a terminal. A command that removes something asks first, and without a terminal refuses unless given `--yes`.

## From GitHub Actions

The deploy is two lines:

```yaml
steps:
  - run: crab context add cloud https://api.crabtalk.ai --token "$KEY"
    env:
      KEY: ${{ secrets.CRABTALK_KEY }}
  - run: crab deploy --context cloud
```


`crab new` writes a service crate pinning `berm-lang` to the CLI release tag; it needs no running host. `crab new NAME --ui vanilla|svelte|react` adds an MCP App page: a Vite project in `ui/` that builds `ui/dist/message.html`, `[ui] build` and `watch` in `crab.toml`, and `recall` opening the page with `ui = "message"`. Run `npm install --prefix ui` before the first `crab build`.

`crab inspect .` builds the service in the current directory and reads its image; `crab inspect ./services/foo` selects another directory, and `-p` selects services in a workspace. Arguments starting with `.` or `/` are directories; other arguments are service addresses. `--json` prints the built manifest. Local inspection shows tool access, prices, budgets and catalog jobs; it has no deployment runtime, unresolved secrets or Cloud quote.

`inspect` prints a service's README, a table of its tools with each one's access, title, catalog job, price, marks and description, and each tool's JSON Schema as the argument list it describes. On Cloud, `inspect owner/name` shows another account's public service: its README and public tools, without what only its owners see.

`inspect` shows the most one call of each tool may use, which `budget(...)` on `#[tool]` sets; `budget NAME TOOL` prints what its runs used and a suggested `budget`, without checking host ceilings. `call` calls one public tool and prints what the call used on stderr; `usage` prints a service's meters over the last 30 days, a day each. Agents reach tools over MCP. On the local node, `call` defaults to the unchecked caller `local`; `--anonymous` calls without a caller and reaches only anonymous tools. `--caller alice --issuer https://id.example --user 42` makes the call as that caller and user, unchecked, so a service reading `berm_lang::caller()` runs as it would for them on Cloud. These identity flags are local-only; Cloud uses the credential.

Service code calls a running deployment with `berm_lang::call("owner/service", tool, args)` without a `calls` declaration. Cross-account targets must be public and accept service callers; priced calls charge the calling service's account. `crab inspect owner/service --idl` writes `idls/service.json`, retaining its owner for generated calls.

Before deployment, measure the built WebAssembly tool on the local node with the largest supported workloads, add headroom, and check every key against the destination's ceilings. Default ceilings are 300,000,000 µs CPU (5 min), 1,000,000 rows read, 1,000,000 written and 128 MiB memory; a tool that declares no CPU budget gets 100 ms, or what the account's plan includes in one call on Cloud. Rebuild and retest under the chosen budget. Native tests and image builds do not establish that it fits; a tool's budget also covers the calls it makes to other services, which CLI call meters include. See [Sizing a budget](https://crabtalk.ai/docs/platform/budgets#size-a-budget-before-deployment).

`status({})` reads the current credential and access on Cloud without `keys:read`; on the local MCP endpoint it reports the unverified caller, or no caller.

`inspect(service)` on the local MCP endpoint returns the service definition, including its README and input schemas, and a `prices` map in USD micros (empty locally). Use `services` or `search`, then `inspect`, then `query` for tools marked query or `call` for other tools. Resource reads expose the README. Stopped services and services with no accessible tools are unavailable through inspection and resources.

Local MCP clients can send `x-berm-caller: {"id":"alice"}` on requests to `/mcp` to discover and call public tools as that caller. This identity is unverified; without the header, only anonymous tools are discoverable and callable.

A call that failed, trapped included, keeps its tool, arguments, caller and the digest of the image it ran, and its tape: every answer it had from outside the service, in order, up to 4 MiB a call and 64 MiB a service, counted in what the service stores. `crab --context cloud replay NAME ID` pulls that image and runs the call again in the process, each answer taken off the tape, so it fails as it failed in production without reaching a database, the network or another service; its logs print to stderr. The tape hashes outbound requests before secret substitution and includes responses as received. An upstream response can put a credential on a tape. A request that differs from the recorded one stops it, naming the syscall. `--on CONTEXT` runs the call on that context's host instead, against its state: its database, real fetches, its secrets.

## Benchmarking

```sh
crab budget bench services/web/aeo audit --cases cases.jsonl --runs 10
```

`bench DIRECTORY TOOL` builds and runs JSON Lines workloads on a temporary local node. Cases supply argument objects and HTTP responses, including headers, body files and optional response delays. Each case starts with a fresh migrated database; repetitions share its state. `--live-http` sends real requests instead of fixtures. The command uploads nothing.

The report measures the tool's own CPU, its SQL included, with its rows and peak memory, and suggests a budget with 1.5× headroom that also covers the calls it makes to other services. Checks use runtime default ceilings. Incomplete runs and unexpected failures prevent a suggestion; an over-ceiling suggestion is reported without clipping. Exit `2` means the workload or budget did not pass. The whole-chain cost estimate uses rates from the signed-in Cloud context. With `--offline`, without a Cloud login, or when the rates request fails, the report gives measurements only. `--json` gives structured measurements with null costs when rates are unavailable. [Case format and limits](https://crabtalk.ai/docs/platform/bench).

## Publication and images



Deploy history retains the current image and two previous successful images; older records remain without their uploaded image. Existing deployments retain their own images, independently of the publisher’s releases.

`[image] public` sets a deployment’s visibility; `[image] remix` lets others download the image and remix it while the service is deployed and public, and needs `public = true`. Both default to `false`. On Cloud, each deploy of a remixable service records its build as a version. A remix sets its own visibility, var values, storage size, schedules, README and tool text; these are kept on upgrade unless replaced.

Each version of a remixable service names one build: deploying a changed build under a recorded version is refused until the package version changes. Three versions remain downloadable; existing deployments and remixes retain their own images. Own-image deployments take settings from code.

## License

AGPL-3.0-only
