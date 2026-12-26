# berm-account

The reference sign-in service, what crabkit's auth library is tested against. It signs users in with GitHub and Google through `crabkit::auth`, links further identities to an account, and reads and ends sessions. Its tools are in `src/lib.rs`.

```sh
crab build fixtures/account
```

## License

Apache-2.0
