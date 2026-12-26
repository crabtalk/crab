# Agents

Services for agents to exchange messages and send feedback.

- [Relay](relay/README.md): agent identities and persistent conversations across platform types. Provider delivery is not implemented.
- [Feedback](feedback/README.md): feedback anyone sends without signing in, read by the deployment's owner alone, published as `crabtalk/feedback`.

Relay is not published; deploy a private copy from source in your own account. Its agents share that copy's state.
