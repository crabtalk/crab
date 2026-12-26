# Documentation

- Update affected documentation in the same change as code, API, CLI, configuration, repository layout, or platform support changes. A change is unfinished while its documentation describes the previous behavior.
- Search the whole repository for affected concepts, commands, examples, paths, and claims before editing. Review the skills under `skills/`, the root and crate READMEs, and relevant guides and examples; update each affected source together.
- CrabTalk website guides live in `../crabtalk/www/site/content/docs/`. Check and update affected guides alongside repository docs.
- Verify documented behavior against the implementation. Update or remove stale instructions and claims, and check links and example paths after moves. Report documentation that needs updating outside this repository.
- Public documentation describes reusable services and Rust libraries. Do not present “kits” as a separate product or deployment model; retain literal crate and ABI names where the implementation requires them.

# Catalog classification

- When adding or changing a deployable service, check that every tool with `access` has an appropriate `catalog` job. Internal cron and webhook handlers remain unclassified.
- Verify platform prefixes and category assignments in `crates/sdk/catalog.toml`. Update the category and example-service tables in `../crabtalk/www/site/content/docs/platform/catalog.mdx` alongside registry or job changes.
- Run `cargo nextest run -p crabtalk-sdk --test catalog` after changing catalog metadata.

# Service OpenAPI sources

- Fetch provider OpenAPI documents at build time into `OUT_DIR`. Never check downloaded provider specs into the source tree; keep source URLs and reviewed revision or digest pins in code.
- Before opening or updating a PR, refetch services' upstream OpenAPI sources into a fresh temporary directory. Do not rely on cached downloads in `OUT_DIR`.
- Compare fresh downloads with the pinned revisions or digests. Review contract changes before updating pins, bindings, tests, or documentation; never refresh a digest without reviewing the diff.
- Run affected service API tests with `cargo nextest run -p <package>` and build its image with `crab build <service-directory>` using the reviewed inputs.

# Test scope

- CI runs `cargo nextest run` and `cargo clippy` over every member of the root `[workspace]`. Keep generator coverage in `crab-openapi` and handwritten service behavior in the owning service tests.
- Validate generated provider adapters explicitly when changing or publishing them; do not add per-provider Wasm export or schema snapshots to the default CI suite.
- A test never caps wall-clock time: compare against a run measured beside it, or drive time by hand. CI's shared runners stretch wall time unevenly.
- After changing a public signature, run `cargo nextest run --no-run` so every test target that calls it compiles.
- Run the `crab` binary by hand only with `HOME` set to a temporary directory and `XDG_CONFIG_HOME`, `XDG_DATA_HOME` and `XDG_RUNTIME_DIR` unset. `crab auth login` and `crab context` write `~/.crab/contexts.toml`, and `crab node` writes under `~/.local/share/crab`: the user's own.

# Runtime compatibility

- A deployed image is production data its owner can't rebuild for us. An image of any ABI version from `MIN_ABI_VERSION` keeps loading and running.
- Check what an image must meet when it is deployed. Loading an image that was already accepted refuses nothing it can run, and skips record kinds and fields it doesn't know.
- Host calls are append-only: a call's name and meaning never change. New behaviour takes a new name. A retired call keeps its name and answers `REFUSED`.
- A change that stops an old image from loading or running is a break. Fix the runtime, never the old image.
- `berm_abi::ABI_VERSION` is the version of the image format, written into every tool record. A deploy accepts any version from `MIN_ABI_VERSION`, refusing an image that declares a record or field this host doesn't know; a rollback (`Deploy::rollback`) skips those. A host loads and runs every version from `MIN_ABI_VERSION`, and loading refuses none.
- Bump `ABI_VERSION` only for a change an older image must be adapted to. The bump adds the adapter, and saves the new version's `fixture` and `keeper` images: copy each from `target/berm/` to `fixtures/fixture/compat/<sha256>.wasm` (git-ignored), add the version's row to `COMPAT` in `berm/build/src/fixture.rs`, and upload both files to the `compat` release with `gh release upload compat`.
- Raise `MIN_ABI_VERSION` only when no deployment runs an image of that version. Its adapter and its `COMPAT` row go in the same change; its files stay on the `compat` release.
- Run `cargo nextest run -p berm-fixture --test abi --test compat` and `cargo nextest run -p berm-api --test image` after touching `berm-abi`, `berm`, `berm-lang`, `berm-codegen` or `berm-api`'s manifest.
