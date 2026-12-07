# sessionclient

Tiny `nixDockerBuild` test app for the OpenDeploy service account E2E cases.
It asks the session socket of its instance for a session, then creates a
space through `POST /v1/write` as the service account the deployment runs
as. It tries again every 3 seconds until the space is made or exists, and
logs each outcome once for a session, so a grant made while it runs shows as
`refused class=access` followed by `made`. It asks for another session after
the time the session states, and when the API answers 401.

Environment variables:

- `OPENDEPLOY_SESSION_SOCK_PATH`: set by OpenDeploy for a deployment that runs as a service account.
- `SESSION_SPACE_NAME`: name of the space it creates, default `sessionclient`.
- `SESSION_API_ADDR`: `host:port` to dial in place of resolving the host of the API origin, for a cluster whose Web UI hostname is in no DNS the container reaches.
- `SESSION_API_CA_B64`: base64 of a PEM CA to trust when the session states none.
- `SESSION_RENEW_SECONDS`: seconds after which it asks for another session, in place of the time the session states (6 hours).
- `SESSION_PRINT_TOKEN`: `true` logs the token of each session. It is a credential of the account: for a test cluster alone, where a case uses the token from outside the container.

Log lines, where `n` counts the sessions of the process from 1:

- `sessionclient session result=granted n=<n> origin=<origin> ca_stated=<bool>`
- `sessionclient session token=<token> n=<n>` (with `SESSION_PRINT_TOKEN=true`)
- `sessionclient session result=failed err=<temporary|refused>: <message>`
- `sessionclient write result=refused class=<malformed|group|access|stale|laws> space=<name> n=<n>`
- `sessionclient write result=made space=<name> n=<n>`
- `sessionclient write result=unauthorized n=<n>`
