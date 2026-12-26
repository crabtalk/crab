# Hello

Hello answers a greeting. It keeps no state and calls no provider: the smallest service to call, or to read as a starting point.

```sh
crab call {{service}} hello '{"name":"crab"}'
```

It answers `{"message":"Hello, crab!"}`, and greets the world when `name` is left out. An agent can call it with no sign-in through its own [MCP server](https://crabtalk.ai/docs/platform/service-mcp).
