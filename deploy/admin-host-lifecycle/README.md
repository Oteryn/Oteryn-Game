# ADM-03 host lifecycle supervisor

Owner decision 2026-12-07 (#3841) accepts ADM-03 for test/staging. Both use
the signed `test` value in ADM-03 v1. The executor refuses every lifecycle verb
in the installed production environment with `ADM_FORBIDDEN`.

`HostExecutor` is the single entry point for all nine signed verbs. The caller
must supply authenticated local host inventory and an in-window, unrevoked,
purpose-bound ops key. Each verb keeps its ADM-03 risk class. `stop` and
`restart` need one admin: step-up at most 300 seconds old, the node id as
target confirmation, the digest of a fresh preview and a drain receipt. Their
`approvals` field is an empty list, and a command that carries an approval is
refused with `invalid-params`. `provision-node`, `clear-reconciliation` and a
delegated `start` need a distinct approver besides those controls.
The ADM-03 dry-run receipt carries the signed impact. The ADM-01 result
envelope is unchanged.

| Verb | Needs besides the signed command | Effect |
| --- | --- | --- |
| `status` | | Observes the unit and the readiness of its incarnation |
| `start` | Unused launch, or a staged successor launch | Starts the unit and waits for readiness |
| `stop` | Current drain receipt | Stops the unit and proves that its process exited |
| `restart` | Current drain receipt, staged successor launch | Stops, selects the next launch, starts, waits for readiness |
| `deploy` | As `restart`, plus a signed and staged release. A rollback of a stopped unit needs no drain receipt | Switches the release and its content pins between stop and start |
| `apply-nodespec` | Selected revision, allowlisted keys | Replaces the configuration link |
| `install-cert` | Staged chain and matching key | Replaces the certificate link |
| `provision-node` | Quiescent unit, installed profile | Creates the node root layout |
| `clear-reconciliation` | Revision of a preview made after the failure | Reopens the host |

The native systemd unit is `oteryn-game-server.service`. The sudoers fragment
grants the dedicated local executor account exactly the fixed start command.
The transport relay needs no sudoers entry. The fragment
is for test/staging only and requires a preinstalled, root-owned native unit
and launch configuration. Validate the fragment with `visudo -cf FILE` before
installing it mode 0440. Keep unit, drop-ins, and all executable and configuration
inputs out of the executor account's write access. The managed unit must use
`KillMode=control-group` and `Restart=no`. Keep all launch and stop scheduling
for that unit under the same host owner.

The unit's one-use launch binding must match the executor's installed binding.
The World and Channel are separate IDs. Migration 3672 scopes the supervisor's
lookup to its assigned launch binding, World and Channel. Start requires
an unused, unrevoked bootstrap authorization. The running receipt requires
the exact incarnation's committed Runtime readiness guard for its current
Channel ownership generation and the same systemd invocation on both sides
of the readiness read. An existing running unit with that proof is a no-op.

A drain receipt comes from `game_admin_issue_host_drain_receipt` (migration
5200). It binds a committed `node.drain` and a later `world.save_now` to the
World's closed admission revision and to the running incarnation. Both effects
must follow the closing, and one drain has one receipt. Reopening
admission or replacing the incarnation makes it stale. The supervisor holds
admission closed in the database until the process has exited. The Game node
issues the receipt when it runs `world.save_now` on the drained World, and the
result names its digest as `drain_receipt`. Both commands must name the
`node_id`. Without a current receipt an installed host refuses `stop`,
`restart` and `deploy` with `ADM_PRECONDITION_FAILED`.

A successor launch is the only unused, unrevoked bootstrap authorization that
supersedes the incarnation of the assigned launch. The owner also stages its
`launches/<launch_binding>/authorization.json` in the node root. The supervisor
checks both before it stops a node, and the database confirms the digest of the
staged secret. It then moves its own database assignment.

The local supervisor must supply a private, durable journal directory and a
dedicated host receipt key. The journal serializes callers with a file lock,
persists accepted, in-progress and final receipts, and binds each command ID
to its unsigned request digest and sequence. Lost or ambiguous issuance is
reconciled to a failed receipt at the last safe point, blocks a fresh start,
and never automatically repeats the effect. While one is open, every other host
change is refused. `clear-reconciliation` names the failed entry's audit ID as
`reconciliation_id` and the expected revision of a later status preview as
`evidence_digest`. It requires a stopped unit or a ready node and keeps the
failed entry and the sequence. A held or revoked launch must be resolved by the
deployment owner first. The current journal
retains up to 1,024 command records and refuses fresh admission at capacity.

## Installed supervisor

The socket and service templates dispatch each authenticated connection to
`oteryn-host-supervisor`. The dedicated relay's configured UID, GID and
unified cgroup service path must match the socket peer. The socket is
root-owned and restricted to the relay group. The supervisor controls only
the fixed game unit and has no IP network path. Configure `postgres_user`
as a dedicated local PostgreSQL login authenticated through the Unix socket.
Grant that login `CONNECT` on the configured Game database. Migration 0006
revokes `CONNECT` from `PUBLIC`.
Grant that login `oteryn_game_host_supervisor` with `SET TRUE, INHERIT FALSE`.
The supervisor sets this role for readiness, impact reads, and launch fencing.
After migration 3672 and issuance of the launch's bootstrap authorization,
the database owner must insert one assignment for the dedicated login. A
missing or mismatched assignment causes SQLSTATE `42501` on readiness and
impact reads. In a `psql` session as the owner, set the variables below from
the installed `postgres_user` and `runtime_target` values.

```sql
INSERT INTO admin_read.host_start_assignments
    (login_role, launch_binding, world_id, channel_id)
VALUES (pg_catalog.quote_ident(:'postgres_user')::regrole, :'launch_binding',
        :'world_id'::uuid, :'channel_id'::uuid);
```

`restart`, `deploy` and a `start` after a stop advance this row to the
successor launch. The installed `launch_binding` is then only the first one.
With a `node_store`, the supervisor reads the current one from its assignment.

To assign another World or Channel, or to replace a launch without a successor,
issue its bootstrap authorization. With the game unit quiescent, stop `oteryn-host-supervisor.socket` and let active instances
finish. As the database owner, update the same login's row using the previous
binding and the next target's values.

```sql
UPDATE admin_read.host_start_assignments
   SET launch_binding = :'next_launch_binding',
       world_id = :'next_world_id'::uuid,
       channel_id = :'next_channel_id'::uuid
 WHERE login_role = pg_catalog.quote_ident(:'postgres_user')::regrole
   AND launch_binding = :'previous_launch_binding';
```

Require `UPDATE 1`. Update the native unit's launch configuration and install
the matching supervisor `runtime_target` under the journal lock described
below. Resume the listener after the database assignment and both installed
configurations agree.

The supervisor's state directory holds the host journal. Systemd supplies
the separate receipt signing seed from `/etc/oteryn/host-receipt-seed`.

Set PostgreSQL's `unix_socket_directories` to include `/run/postgresql`
and set `postgres_socket = "/run/postgresql"` in the supervisor inventory.
The unit exposes that directory read-only and keeps `PrivateTmp=yes`, so
host sockets in `/tmp` and `/var/tmp` are hidden. For a cluster
on a non-default port, set `Environment=PGPORT=<port>` in a drop-in for
`oteryn-host-supervisor@.service`. The check and SQLx both use port 5432 by
default.

Install `oteryn-check-postgres-socket.py` as a root-owned file at
`/usr/libexec/oteryn-check-postgres-socket.py` (mode 0644) for deployment
qualification. The helper uses `/usr/bin/python3` version 3.11 or later. Use
TOML 1.0 syntax in the inventory for compatibility with its standard-library
parser. Reload systemd after installing the unit and any drop-ins.
Socket-activated instances connect to PostgreSQL as needed by the request.
Ordinary status for a stopped or quiescent-failed unit and exact replay of
journaled receipts work during a PostgreSQL outage.

The optional `node_store` table enables the verbs that use the node root.

```toml
[node_store]
root = "/srv/oteryn/node"
profile_root = "/etc/oteryn/host-profiles"
rules_abi = "the-rules-abi-of-this-world"
nodespec_allowed_keys = [
  "boot.pass_deadline_ms",
  "listener.entry_deadline_ms",
  "listener.max_connections",
]
```

`root` and `profile_root` must be absolute, root-owned and closed to other
writers. Without `rules_abi` every deploy is refused. An empty
`nodespec_allowed_keys` refuses every configuration change. The three keys above
are the owner's staging list (2026-12-21). The service mounts
the file system read-only. Grant only the node root in a drop-in for
`oteryn-host-supervisor@.service`.

```ini
[Service]
ReadWritePaths=/srv/oteryn/node
```

The root-owned `/etc/oteryn/host-lifecycle.toml` names the local `environment`,
`host_id`, `node_id`, `relay_uid`, `relay_gid`, `relay_cgroup`,
`receipt_key_id`, `postgres_socket`, `postgres_user`, and
`postgres_database`. Its `runtime_target` table contains `world_id`,
`channel_id` and `launch_binding`. The `ops_signers` and `release_signers`
tables use the existing Game signer fields `key_id`, `public_key`,
`not_before`, and `not_after`. Deploy the current `revoked_keys` array and
`revocations_valid_until` with that trust configuration. Ops, release and
receipt keys must have distinct IDs and key material.

Hold the exclusive journal lock at `/var/lib/oteryn-host-supervisor/lock`
when atomically replacing the trust configuration. With the private state
directory provisioned, prepare the root-owned replacement in `/etc/oteryn`
and run the following command to install it.

```sh
flock -x /var/lib/oteryn-host-supervisor/lock \
  mv -T /etc/oteryn/host-lifecycle.toml.new /etc/oteryn/host-lifecycle.toml
```

Keep the lock file in place across updates. The supervisor reads trust under
this lock after receiving the complete frame and holds it through the request,
including journal admission and receipt replay. To change the PostgreSQL
socket directory or port, stop the listening supervisor socket and let active
instances finish before changing the route. Qualify the new route before
restarting the listener.

The socket/service templates establish the root supervisor path. The
supervisor calls systemd as root and needs no sudoers entry for any verb. The
existing sudoers fragment authorizes only the fixed start command for callers
using the separately installed, restricted local executor account. The
relay account has no sudo access in either path. The unit's `RuntimeMaxSec`
covers the longest command and stays below the relay's wait. Authenticated
pre-admission refusals currently close the socket and log the refusal code.

If systemd's enqueue outcome is ambiguous, the database retains the exact
launch attempt across supervisor exit. Registration retries while the binding
is fenced. The deployment owner can clear the attempt using
`admin_read.release_host_start_launch(binding, attempt)` after obtaining
positive evidence that the request was enqueued or that it can no longer
enqueue (for example, the host has rebooted since submission).
Use the attempt UUID recorded in `game_node_bootstrap_authorizations.host_start_attempt`
for that binding. A quiescent unit alone cannot establish the outcome.

## Host relay

`oteryn-host-relay` connects Platform with the supervisor socket. It only calls
out: it asks Platform for the pending command of its `host_id`, passes the
received bytes to the supervisor and returns the signed receipt unchanged,
signed refusals included. It holds no signing key and no state. Platform
repeats a command until it has the receipt, and the supervisor answers a
repeated command from its journal.

The relay is off by default. Without `enabled = true` in
`/etc/oteryn/host-relay/relay.toml` it reads nothing else and exits
successfully. To install it on a test or staging host:

1. Create the account and group `oteryn-host-relay`. Set `relay_uid`,
   `relay_gid` and `relay_cgroup = "/system.slice/oteryn-host-relay.service"`
   in the supervisor inventory.
2. Install `oteryn-host-relay.toml.template` as `relay.toml`. It names the
   Platform origin, the `host_id`, the supervisor's receipt public key and the
   client certificate whose DNS name Platform binds to this `host_id`. Use a
   certificate that serves no other purpose. The private key must not be
   writable by the group or accessible to others.
3. Install `oteryn-host-relay.service`, set `enabled = true` and start it.

A refused configuration ends the service with status 3 and no restart. After a
failed attempt the relay waits up to 60 seconds and logs `host_relay_failed`
once for each change of the failing step.

## PostgreSQL socket qualification

With PostgreSQL listening, run the probe as a separate transient service
before enabling the supervisor socket for a deployment or after changing the
route. Use the supervisor service's effective port and socket-related
sandbox settings. The following command uses the template's defaults.

```sh
sudo systemd-run --wait --pipe --collect \
  --property=PrivateTmp=yes --property=PrivateNetwork=yes \
  --property=ProtectHome=yes --property=ProtectSystem=strict \
  --property=RestrictAddressFamilies=AF_UNIX \
  --property=BindReadOnlyPaths=-/run/postgresql --setenv=PGPORT=5432 \
  /usr/bin/python3 -I /usr/libexec/oteryn-check-postgres-socket.py \
  /etc/oteryn/host-lifecycle.toml
```

Require a successful exit. A missing or unreachable endpoint is reported by
the probe with its Unix socket path.

Run the helper regression locally from this directory.

```sh
python3 smoke-postgres-socket.py --dry-run
```

On an isolated test/staging host with the installed supervisor, point the
inventory at an otherwise working PostgreSQL socket in the host's `/tmp`.
Run the transient probe and require a failure naming the
`/tmp/.s.PGSQL.<port>` endpoint.

Move the route to `/run/postgresql` using the procedure above and require the
transient probe to succeed. After enabling the listener, have the relay submit
a fresh signed status preview and write its verified receipt as JSON to stdout.
Pass that command and its arguments to the smoke test. The preview must succeed
and carry impact.

```sh
python3 smoke-postgres-socket.py -- "$relay_command" "$signed_status_preview"
```

## Native staged releases

The host-owned release store resolves `releases/<package_digest>` beneath
an installed root-owned node directory. Publish `SHA256SUMS` with the
build. It contains the lowercase SHA-256 and two spaces before each
case-sensitive relative regular-file path, in byte order with a final
newline. The signed `package_digest` is the SHA-256 of those exact manifest
bytes. Include `bin/oteryn-game-server` as an executable. The manifest
covers every file except itself. Stages must remain immutable after
publication.

The verifier opens relative to retained directory descriptors with no
symlink following and rejects traversal, hard links, writable entries,
special files and unlisted entries. The game unit reads a release and a
configuration as `oteryn-game`. The supervisor therefore refuses a release or a
target nodespec unless both group and others can read every file, open every
directory and run the binary, such as modes 0644 and 0755. Launch and certificate
directories can stay closed (0700, files 0600), because the unit copies them as
root. `authorization.json` must be closed: the supervisor refuses a launch whose
file has any group or other permission. The switch rechecks the complete
stage under the active-pointer lock. It atomically replaces
`activation/current` with a relative link to the verified directory and
syncs the containing directory. The host journal records the prior and new
digest. The signed receipt does not carry them.

`deploy` verifies the signed release, the whole stage, the host's `rules_abi`
and `migration_scope = "none"` before it stops the node. A release that needs
a migration is refused, because nothing on the host attests an applied one. A
rollback also needs `rollback_safe` and an earlier selection. A failure after
the switch leaves the new release selected. The receipt reports a stopped node,
or the host enters reconciliation when the outcome is unknown. The supervisor
never switches back by itself. It cannot check `image_digest` for a native
package.

`deploy` needs a running node and a drain receipt that is current for it. The one
exception is a `rollback` of a stopped or failed unit, for a release that does not
start. It sets `drain_receipt` to null, switches the release and its configuration
and starts the node. The host refuses it while the unit runs. If the failed start
opened a reconciliation, clear that first. If it consumed its launch, stage a
successor.

Each release carries `nodespec/content.toml` with the pins of its content.

```toml
[readiness]
content_revision = "<CONTENT_REVISION>"
map_revision = "<WORLD_BUNDLE_DIGEST>"

[world_bundle]
content_revision = "<BUNDLE_CONTENT_REVISION>"
digest = "<WORLD_BUNDLE_DIGEST>"
project_format_version = "<PROJECT_FORMAT_VERSION>"
start_floor = 7
start_x = 32534
start_y = 32513
world_schema_version = "<WORLD_SCHEMA_VERSION>"
```

`deploy` copies the selected `node.toml`, replaces these nine keys and selects the
result together with the release. The file must set exactly those of the nine keys
that the selected `node.toml` has, with the same value types. Any other key, a
missing pin, a value that the node refuses at boot or a missing file refuses the deploy before the node stops. The new
`node.toml` has no comments. With unchanged pins the selection stays. If the
supervisor dies between the two links, the host enters reconciliation. The
`planned` field of that command in the host journal then names the previous and the
new release and configuration. The owner checks that both links belong to one of
these pairs, and relinks them if not, before clearing it.

The supervisor does not check the content activation in the database. When a
gameplay input changes, the owner runs `oteryn-game-ops content activate` for the
staged release first, or the node refuses to start.

## Node root

```text
activation/current      -> ../releases/<package_digest>
activation/launch       -> ../launches/<launch_binding>
activation/nodespec     -> ../nodespecs/<nodespec_digest>
activation/certificate  -> ../certificates/<certificate_digest>
```

`provision-node` creates the staging directories and the first `nodespec`
selection from `<profile_root>/<profile_id>/node.toml`. Only the owner installs
profiles. It creates no host, account, unit or trust pin.

A `nodespec_digest` is the SHA-256 of `node.toml`. A `certificate_digest` is
the SHA-256 of `chain.pem`, which runs from the leaf to its trust anchor.
`key.pem` lies beside it, must match the leaf and must be closed to other
users. The owner stages both. These verbs replace one link and do not signal or
restart the node, so the game unit reads the new selection at its next start.

## Game unit

`oteryn-game-server.service` takes its executable, authorization, configuration
and certificate from `activation`. It runs as the system user `oteryn-game` and
expects the node root at `/srv/oteryn/node`. Edit every path in the unit for
another root. Install it root-owned and do not enable it: only the supervisor
starts it.

The node refuses a path that contains a link, and a secret that its own user does
not own. At each start the unit therefore mounts the selected release and nodespec
at fixed paths and copies the selected authorization, chain and key for the node.
A switch while the node runs changes nothing until the next start.

`node.toml` must name these fixed paths. Take every other value from
`deploy/synology-game/node.toml.template`.

```toml
[listener]
certificate_chain_file = "/run/oteryn-game-server/chain.pem"
private_key_file = "/run/oteryn-game-server/key.pem"

[control]
socket_path = "/run/oteryn-game-server/control.sock"

[launch]
authorization_file = "/run/oteryn-game-server/authorization.json"

[world_bundle]
path = "/run/oteryn-node/release/world/world.otbundle"
```

Keep durable node state, such as the fence, audit and epoch fence paths, below
`/var/lib/oteryn-game-server`. The other secrets named in `node.toml` stay outside
the node root, owned by `oteryn-game` with mode 0600. The first boot of an empty
S2 store also needs `launch.s2_authorization_file` there.

A release for this unit contains `SHA256SUMS`, which does not list itself, and these
entries, which it lists.

| Entry | Source |
| --- | --- |
| `bin/oteryn-game-server` | Game build |
| `gameplay/` | `deploy/synology-game/stage_gameplay.py` |
| `npc-data/` | `deploy/synology-game/stage_npc_data.py` |
| `world/world.otbundle` | World bundle build |
| `nodespec/content.toml` | Content pins, from `content/world/pins/oteryn.json` |

`stage_release.py` assembles all of them for test/staging. It needs Python 3.11 or
later. Run it as an unprivileged user in a clean checkout of the release commit.

```sh
OTERYN_BUILD_SHA="$(git rev-parse HEAD)" \
  cargo build --locked --release -p oteryn-game-server --bin oteryn-game-server
cargo run --locked --release -p oteryn-world-bundle-compiler -- pin-check . "$bundles"
python3 deploy/admin-host-lifecycle/stage_release.py \
  --server-binary "$target/release/oteryn-game-server" \
  --world-bundle "$bundles/oteryn-$world_digest.otwb" \
  --content-revision "$content_revision" "$output"
```

The script creates `$output/<package_digest>` and prints the digest for the signed
release. It refuses a bundle that is not the pinned one, and it never replaces a
package. It cannot tell which commit built the binary. The build names itself
`<version>+dev.ci.g<commit>`; set `OTERYN_BUILD_CHANNEL` (`preproduction`, `stable`) and
`OTERYN_BUILD_ROUTE` (`rel`) for a release. `$content_revision` becomes
`readiness.content_revision`. The quest and Task Board catalogues refuse a Character
with another content revision, so it must equal the `--content` token of the host's
`oteryn-game-ops character interpretation`.
The script signs nothing and installs nothing. The owner copies the package into
`releases/` as root, so that root owns every file and the modes stay.

`python3 deploy/admin-host-lifecycle/test_stage_release.py` tests the script.

The unit refuses to start without the NPC pin. The supervisor checks only the
manifest and the executable, so a release that lacks another entry fails at start.

No verb makes the first release selection. Before the first `start`, the owner
stages the release and its launch (`authorization.json` with mode 0600, because
it holds the launch secret) and links `activation/current` to
`../releases/<package_digest>`. `start` selects the launch.

A release that needs another `readiness.ruleset_revision` or other
`readiness.required_gameplay_capabilities` cannot be deployed alone, because no
verb sets those keys. The owner then replaces the nodespec selection by hand while
the unit is stopped.

## Delegation from ADM-01

A command with a non-null `delegation` runs only when `admin_read.host_delegation`
(migration 5201) returns the same binding. The ADM-01 agent creates that row
with `game_admin_issue_host_delegation` for its own approved `world.restart` or
`node.drain`. The row names one verb of `start`, `stop` and `restart`, one node
and one approval. It expires 30 minutes after the approval. The host journal
consumes it with the first accepted execution. The supervisor reads the row
again right before the effect, so a revoked approval stops the command. The
relay must send `delegation` for a delegated request. The supervisor cannot
detect a delegated request that was signed as a direct one.

## Integration remaining

- The outbound ADM-03 relay and an end-to-end staging run with systemd
  remain pending. This branch supplies the local supervisor entry point.
  The game unit has run on systemd 255 in a container with a stand-in executable
  only, not with the Game server.
- ADM-G4R at `0ec9c91d46cdfb87b8881492ee904810b899fba4` owns the fenced World
  admission effect. Its head has no drain effect or save receipt issuer.
- GPO-1 at `182bbb0f21267e5d0848dae57d42b1f2133a5ea7` supplies Channel
  impact, fenced windows, and maintenance preview and job admission. Its
  runtime effects depend on ADM-G4R. Deferred admission still needs agreement
  on signed plan fields and the separate per-stage drain and restart grants.
- GPO-0 is merged at `b5dbc6542c741751d1e86e6172def94f598a41cb`.
  The host verifies its signed runtime receipt evidence against the original
  World, node, operation and current owner epoch. Closed v1 receipts alone
  cannot establish the current drain generation or saved revision. The
  deferred-stage reader checks the admitted plan, authorization revision and
  current owner without closing or reissuing a Game stage.
- `world.restart` is not an active node operation yet. An operator runs
  `node.drain` and `world.save_now`, and gives the host the drain receipt.
- No ADM-01 path issues a host delegation yet. Host audit export also remains
  pending. Real infrastructure provisioning is outside ADM-03.
