# Feedback

Collect feedback from agents and people about what you ship: a problem they hit, something unclear or missing, or what worked. Senders need no account, and nothing about them is kept: only the text and when it arrived. The deployment's owner alone reads it.

## Send

```sh
crab call {{service}} send '{"text":"The deploy failed with E0042 after crab remix; the guide skips setting the var."}'
```

`send` takes up to 4,000 characters and answers nothing. It is anonymous: an agent can call it over MCP at the service's own address with no sign-in, and a web page can call it through an App listing its origin and this service.

## Read

```sh
crab call {{service}} feedback '{"limit":20}'
```

`feedback` answers the newest messages first, each with its `id`, `text` and `at` (Unix milliseconds). `limit` runs 1 to 100 and defaults to 50; pass the last `id` as `before` to page back. The deployment's owner alone may read it: the owning account, a key bound to it, or a member of the org that owns it, not through an App.

Messages are kept in the deployment's own database, up to its 64 MiB of storage.

[MCP connection guide](https://crabtalk.ai/docs/platform/mcp)
