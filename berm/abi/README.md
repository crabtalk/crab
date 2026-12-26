# berm-abi

The contract between a [CrabTalk](https://crabtalk.ai) service and the host that runs it: the names of the host calls, how their requests are framed, and the sections of a service's WebAssembly image.

You need this crate only to write a host, or a tool that reads images.

- To write a service, use [`berm-lang`](https://crates.io/crates/berm-lang), which wraps these calls in Rust functions and macros.
- To read the tools and settings an image declares, use [`berm-api`](https://crates.io/crates/berm-api).
- To build and run a service, use the [`crab` command](https://crabtalk.ai/docs/platform/quickstart).

An image keeps running as the contract grows: a host call's name and meaning never change, and new behavior takes a new name. `ABI_VERSION` is the version written into new images, and `MIN_ABI_VERSION` the oldest a host still runs.

## License

Apache-2.0
