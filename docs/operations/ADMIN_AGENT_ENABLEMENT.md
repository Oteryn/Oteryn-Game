# Admin agent enablement on staging

The systemd unit targets a Linux staging host with one local GameNode route.
Use a Game release that contains both this deployment and GPO-0's staging
environment trust and result delivery support. Use a Platform staging release
that accepts that Game build's operation versions and records results with
the GPO-0 acknowledgment. [ADM-01](../architecture/ADM-01_ADMIN_CONTROL_PLANE_CONTRACT.md) ·
[Platform wire ratification](https://github.com/Oteryn/oteryn-platform/blob/main/docs/contracts/ADMIN_CONTROL_AGENT_WIRE_RATIFICATION.md) ·
[GPO-0](https://github.com/Oteryn/Oteryn-Game/blob/93af12f7eb64e447d3363afd650d732a1935e59b/docs/contracts/ADMIN_CONTROL_AGENT_WIRE_RATIFICATION.md)

## 1. Prepare the staging identity

1. Register the agent ID, current owner epoch, and served World and Node IDs
   with Platform staging. Bind the certificate CN and verified DNS SAN in
   `PORTAL_ADMIN_CONTROL_AGENTS_JSON` for the internal mTLS listener. Use the
   registered World UUID for `world_id`. Keep the Channel ID in the
   GameNode's existing topology configuration. A GameNode registers under a new
   Node ID at every start, so set `nodes = []` in the agent config: the agent
   then looks up the Nodes that hold its Worlds for each request, and
   a restart needs no config change. A list with Node IDs keeps its exact
   meaning and has to be updated after every restart.
2. Obtain the dedicated mTLS client certificate for
   `oteryn-admin-agent/<agent_id>`, its private key, the staging ingress CA,
   and Platform's staging request-signing public keys and validity windows.
   Enroll the agent's own distinct result-signing public key and validity
   window against the same Platform binding. Keep all of these
   files in the staging provisioner's secret store. Provision separate keys
   and trust roots for test, pre-production and staging.
3. Apply the release's Game migrations through the existing owner migration
   route. Give the dedicated agent PostgreSQL login membership in
   `oteryn_game_admin_agent`. If enabling a query that uses `admin_read`,
   or if the agent runs with `nodes = []`,
   give a separate login membership in `oteryn_game_admin_read` and set
   `read_db_url_env_name` in the agent config. Use the same staging Game
   database for both connections. Keep these logins separate from the node
   runtime and migration owner.

## 2. Install files and accounts

Install the pinned release's `oteryn-admin-agent` binary at
`/usr/local/bin/oteryn-admin-agent` as root, mode `0755`. Create the service
accounts and install the templates from the Game release checkout.

```sh
sudo groupadd --system oteryn-admin-socket
sudo useradd --system --user-group --no-create-home --shell /usr/sbin/nologin oteryn-admin-agent
sudo install -d -o root -g oteryn-admin-agent -m 0750 /etc/oteryn/admin-agent/staging
sudo install -o root -g oteryn-admin-agent -m 0640 deploy/admin-agent/agent.toml.template \
  /etc/oteryn/admin-agent/staging/agent.toml
sudo install -o root -g oteryn-admin-agent -m 0640 deploy/admin-agent/policy.toml.template \
  /etc/oteryn/admin-agent/staging/policy.toml
sudo install -o root -g root -m 0644 deploy/admin-agent/oteryn-admin-agent.service \
  /etc/systemd/system/oteryn-admin-agent.service
```

Reuse the accounts on later deployments. Fill in `agent.toml` on the host with
the binding data, release revision and `[environment_trust]` result public key
and UTC Unix seconds. Install these files through the staging provisioner.

| File in `/etc/oteryn/admin-agent/staging` | Content | Owner and mode |
| --- | --- | --- |
| `client.crt.pem` | Agent client certificate in PEM | `root:oteryn-admin-agent` `0640` |
| `client.key.pem` | Agent mTLS private key in PEM | `root:oteryn-admin-agent` `0640` |
| `platform-ca.pem` | Staging ingress CA in PEM | `root:oteryn-admin-agent` `0640` |
| `result.seed` | Unpadded base64url of the 32-byte Ed25519 seed | `root:oteryn-admin-agent` `0640` |
| `database.env` | Systemd assignments for `OTERYN_ADMIN_DATABASE_URL` and, if configured, `OTERYN_ADMIN_READ_DATABASE_URL` | `root:root` `0600` |

In the host `policy.toml`, replace `signers = []` with one or two
`[[signers]]` entries. Each entry contains `key_id`, `public_key` (unpadded
base64url of the Ed25519 public key), and `not_before` and `not_after`
(quoted RFC 3339 timestamps). Put these entries before `[operations]`.
Keep `environment = "staging"` and leave `[operations]` empty for the first
boot. An absent operation rule is disabled. Keep generated config, trust
lists, private keys, DB credentials and certificates out of the checkout.

## 3. Provision the local socket when testing node operations

Install `deploy/admin-agent/oteryn-admin-socket.conf` as
`/etc/tmpfiles.d/oteryn-admin-socket.conf` and set the owner column to the
actual staging GameNode service user, distinct from the agent. Create the
directory and look up both UIDs.

```sh
sudo systemd-tmpfiles --create /etc/tmpfiles.d/oteryn-admin-socket.conf
id -u oteryn-admin-agent
stat -c '%a %u %G' /run/oteryn-admin
```

Expect mode `0750`, the node's UID and group `oteryn-admin-socket`. Only
the node owns and can modify the directory. The service unit grants group
access to the agent. Keep ancestors traversable and root-owned or node-owned,
with write access limited to their owner.

Add `deploy/admin-agent/node-admin.toml.template` to the GameNode's host
configuration and set `agent_uid` to the agent UID. Add the corresponding
`[node_admin]` table to `agent.toml`. Set `node_uid` to the node UID,
`socket_path` to the same path, and `world_id` to the local World. Set
`node_id` only when `nodes` lists the local Node; with `nodes = []` leave it
out. Keep the path distinct from the node bootstrap
socket. Restart the node through the staging node service and verify
`/run/oteryn-admin/node.sock` is a node-owned Unix socket. The node creates
the socket with mode `0666` inside the restricted directory and verifies
the peer UID before reading requests. The agent verifies the node UID
before sending a request. The node refuses a command that names another Node.

With `nodes = []`, a request for a Node that no longer holds one of the agent's
Worlds gets a signed, final `ADM_TARGET_NOT_FOUND`, and nothing is sent to the
node. Without the read connection a request that names a Node gets
`ADM_TARGET_UNAVAILABLE` and `node.list` is empty. A `[[diagnostics.metrics]]` or
`[[diagnostics.logs]]` source is matched by its World; its `node_id` is then only
a label. If several Nodes hold that World, the source is refused with
`ADM_TARGET_UNAVAILABLE`, because it can belong to any of them.

## 4. Start and verify

1. Have the Platform staging operator open the mTLS route and enable
   `PORTAL_ADMIN_CONTROL_ENABLED` for staging. Keep
   `PORTAL_ADMIN_CONTROL_PHASE2_OPERATIONS` unset for the read-only smoke test.
2. Run `sudo systemctl daemon-reload` and
   `sudo systemctl start oteryn-admin-agent.service`. Inspect
   `sudo journalctl -u oteryn-admin-agent.service -b` and confirm the
   registered agent has a current heartbeat on Platform. The empty
   operation allowlist refuses effects even if the build advertises an
   implemented operation.
3. To verify a signed response, add `[operations."admin.policy.get"]` with
   `min_risk_class = "R0"`, `allowed_permissions = ["game.ops.read"]`, and
   `worlds = []` (this is a global query). Restart the agent, issue the
   query from the staging console with `OTERYN_ADMIN_CONSOLE` enabled
   and confirm Platform records the signed result. For further staging tests,
   add only the Platform operation entries and Game operation and World rules
   needed for the test.
   Enable the service at boot with `sudo systemctl enable
   oteryn-admin-agent.service` after staging acceptance.

| Startup code | Check on the host |
| --- | --- |
| `ADM_SIGNER_UNTRUSTED` | Confirm the signer roster is populated and both the policy and agent profile are labelled staging. |
| `ADM_FORBIDDEN` | Check the private key modes and owners. Provision regular files. Use `0640` with the private agent group or `0600` if the agent owns the file. |
| `ADM_CONTROL_MISSING` | Install the Game policy at `policy_file_path`. |

The agent exits with status 3 on a startup refusal or supersession, which
prevents an automatic restart. The service retries status 1 failures after
10 seconds, including Platform transport errors and database connection failures.

Stop the unit to suspend staging activity. Remove operation rules and restart
to withdraw local enables. On supersession, reconcile the Platform owner
binding and unresolved deliveries before restarting. Keep each operation ID
and its recorded outcome. For result-key rotation, pause delivery and drain
and durably acknowledge the old key's results before replacing the host files
and Platform binding. For request-key rotation, add the next public key with
a validity window, restart, switch Platform to the next signer, then remove
the old key and restart again. Pin each change through a controlled restart.

## Production decisions

- The owner approves the production phase order and each operation and World
  enablement after the ADM-01 abuse tests and deployment security review.
- The owner decides the account-ban authority split between Platform and Game,
  and whether backups retain `pg_dump` or move to pgBackRest with point-in-time
  recovery before destructive operations.
- Signed fleet deployments and destructive world delete or merge require
  their own owner decisions. Host restart and deployment authority follow
  ADM-03 and use separate credentials. The test/staging host supervisor
  is installed separately, as `deploy/admin-host-lifecycle/README.md` describes.
  This agent neither starts it nor issues its delegations.
