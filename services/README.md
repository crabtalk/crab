# Services

Each crate is a member of the root Cargo workspace. Deployable services build both a wasm image and a Rust library. Reusable libraries are available through [crabkit](../crates/crabkit/README.md).

## Catalogs

- [Agents](agents/README.md): agent identities and conversations.
- [Web](web/README.md): SEO checks, site audits, revenue attribution and docs for agents.

The catalog directories are `agents` and `web`. CrabTalk service images use the `crabtalk` account. See each service’s README for its deployment settings. A context supplies the server and credentials of the account it deploys to.

Call an accessible running deployment, or remix a remixable one as your own copy. Catalog membership does not make a deployment public. AEO and Analytics are configured as public services. Private copies can be built from source. Each service documents its setup and state ownership.

Tools declare their discovery classification with `catalog` in `#[tool]`. See the [Service catalog guide](https://crabtalk.ai/docs/platform/catalog) for categories, platform prefixes and job names.

Library-only packages live under [services/kits](kits/) and are listed in [crabkit](../crates/crabkit/README.md).

`crab build` operates on one service directory. `crab deploy [dir]` also accepts a catalog directory, selecting only its descendant services and skipping those that set `deploy = false`; the directory defaults to `.`. For example, run `crab deploy services/web` from the repository root or `crab deploy` inside `services/web`. No catalog-level `crab.toml` is needed. Use repeatable `-p <name>` to select services anywhere in the Cargo workspace instead. Agents call deployed tools through MCP.

To reuse a deployable service as a library, pin it to the same release tag as `berm-lang` and set `default-features = false`. This disables its standalone `tools` exports. Call the Rust functions from your own tools. `berm-build` inherits the dependency's credentials, host permissions and migrations, while its deployment name, logo, tool access, cron settings, variables and database sizing stay with its own deployment. A dependency keeping migrations needs a stable migration ID.

All linked code executes inside the consuming service and uses its secrets and database. Calling a separately deployed service instead uses that deployment's execution and state.

## Building from source

Calling an existing deployment or remixing one needs no local build. To modify a service or deploy your own copy from source, install [Crab](https://crabtalk.ai/docs/platform/quickstart#1-install-the-cli), clone this repository, and select the service directory:

```sh
git clone --branch main --single-branch https://github.com/crabtalk/crabtalk
cd crabtalk/services/web/aeo
crab auth login
crab deploy
```

Choose a service directory from a catalog, such as `services/web/aeo`. `crab deploy` builds the image, adds the WebAssembly target through rustup if needed, and asks for approval on Cloud. Set the credentials and variables documented in the service's README. AEO, Analytics, Docs and Watch need a Pro plan on Cloud: their tools declare more per call than Free allows.

For local development, start the node with `crab node start -d`, use `crab --context node deploy` in the selected service directory, set local credentials with `crab --context node secret fill <credential>`, and call tools as the default caller `local`. Use `--caller` to override it or `--anonymous` to call without a caller. See [local development](https://crabtalk.ai/docs/platform/local).

## Checking changes

From the repository root, `cargo nextest run` and `cargo clippy` check every workspace member.

Before publishing or requesting deployment, use `crab budget bench <service-directory> <tool> --cases cases.jsonl --runs 10` ([case format](https://crabtalk.ai/docs/platform/bench)) to profile the built WebAssembly image with representative and largest supported workloads, including error paths. Add headroom, check every budget key against the destination host's ceilings, then rebuild and repeat the workload under the chosen budgets. Native tests and image builds do not establish valid runtime budgets; `crab budget` suggestions do not check ceilings. See [Sizing a budget](https://crabtalk.ai/docs/platform/budgets#size-a-budget-before-deployment).

Generator Wasm export and schema coverage lives in `crab-openapi` with a local fixture.

## Documentation

Follow the [service README guide](README-guide.md) for READMEs displayed on crabtalk.ai. Rust integration examples for deployable services live in their `LIBRARY.md` files when provided.
