# ADM-03 direct host start and status

Owner decision 2026-12-07 (#3841) accepts ADM-03 for test/staging. Both use
the signed `test` value in ADM-03 v1. The executor refuses every lifecycle verb
in the installed production environment with `ADM_FORBIDDEN`.

`HostExecutor` is the agent entry point for direct signed `start` and `status`.
The caller must supply authenticated local host inventory and an in-window,
unrevoked, purpose-bound ops key. ADM-01 cannot send requests to this entry
point. Direct start and status retain their R2 contract validation. The ADM-03
dry-run receipt carries the signed impact. The ADM-01 result envelope is
unchanged.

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

The local supervisor must supply a private, durable journal directory and a
dedicated host receipt key. The journal serializes callers with a file lock,
persists accepted, in-progress and final receipts, and binds each command ID
to its unsigned request digest and sequence. Lost or ambiguous issuance is
reconciled to a failed receipt at the last safe point, blocks a fresh start,
and never automatically repeats the systemd call. The current journal
retains up to 1,024 command records and refuses fresh admission at capacity.

## Installed supervisor

The socket and service templates dispatch each authenticated connection to
`oteryn-host-supervisor`. The dedicated relay's configured UID, GID and
unified cgroup service path must match the socket peer. The socket is
root-owned and restricted to the relay group. The supervisor starts only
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

For the next launch, issue its bootstrap authorization. With the game unit
quiescent, stop `oteryn-host-supervisor.socket` and let active instances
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
existing sudoers fragment authorizes only the fixed command for callers
using the separately installed, restricted local executor account. The
relay account has no sudo access in either path. Both approved wire
environments share the narrow start/status execution path. Other verbs are
refused, and authenticated pre-admission refusals currently close the socket
and log the refusal code.

If systemd's enqueue outcome is ambiguous, the database retains the exact
launch attempt across supervisor exit. Registration retries while the binding
is fenced. The deployment owner can clear the attempt using
`admin_read.release_host_start_launch(binding, attempt)` after obtaining
positive evidence that the request was enqueued or that it can no longer
enqueue (for example, the host has rebooted since submission).
Use the attempt UUID recorded in `game_node_bootstrap_authorizations.host_start_attempt`
for that binding. A quiescent unit alone cannot establish the outcome.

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
special files and unlisted entries. The switch rechecks the complete
stage under the active-pointer lock. It atomically replaces
`activation/current` with a relative link to the verified directory and
syncs the containing directory. The prior and new digest provide the
host stage's effect evidence. The full deploy command must also verify
the signed release, confirm current drain/save evidence and unit exit
before calling the switch, and await a new runtime readiness attestation.

## Integration remaining

- The outbound ADM-03 relay and an end-to-end staging run with systemd
  remain pending. This branch supplies the local supervisor entry point.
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
- Stop, restart and deploy remain closed until their current drain/save
  fence and unit transition are composed. Delegation consumption,
  reconciliation clearance, host audit export and the other closed verbs
  also remain pending. Real infrastructure provisioning is outside ADM-03.
