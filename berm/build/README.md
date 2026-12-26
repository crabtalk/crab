# berm-build

Builds a [CrabTalk](https://crabtalk.ai) service from its Rust crate into the WebAssembly image a host runs. It is what `crab build` calls.

To build a service, use the [`crab` command](https://crabtalk.ai/docs/platform/quickstart). Use this crate to build one from your own Rust program:

```rust
use std::path::Path;

let image = berm_build::build(Path::new("services/notes"), None)?;
println!("{}", image.display());
```

`build` takes the service's directory, or a workspace's directory with the name of the package to build. It installs Rust and the `wasm32-unknown-unknown` target when they are missing, runs `cargo`, adds what the service's `crab.toml` declares, and returns the path of the image, `<target directory>/berm/<library name>.wasm`. A host refuses an image that `cargo build` made alone.

## License

AGPL-3.0-only
