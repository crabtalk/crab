# Hello

Hello answers a greeting. It keeps no state and calls no provider: the smallest service to call, or to read as a starting point.

```sh
crab call {{service}} hello '{"name":"crab"}'
```

It answers `{"message":"Hello, crab!"}`, and greets the world when `name` is left out. It takes calls with no account, from Crab or from an agent through [MCP](https://crabtalk.ai/docs/platform/mcp).
