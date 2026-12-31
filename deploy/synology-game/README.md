# Synology Game preproduction deploy

`preproduction` is the only environment. `.github/workflows/synology-game-deploy.yml` deploys the native Game server to the internal Synology host. It runs only by `workflow_dispatch` from `main`, and the owner's approval of the GitHub environment `preproduction` is the human gate.

The workflow builds the Linux x86_64 binaries (`oteryn-game-server`, `oteryn-game-ops`, `oteryn-game-migrate`; the workflow installs only server and migrate) on a GitHub-hosted runner and passes them as an artifact; nothing is compiled on the NAS. On the `game-runners`/`oteryn-game` runner (`oteryn-synology-game`, runner user, no root, no sudo, no Docker) it installs them under `BASE`, runs `oteryn-game-migrate`, issues a launch authorization (`--supersedes <previous node id>`) before touching the service, restarts the single service, assigns the scope with `assignment replace` and waits for ready, both as root through the `oteryn-game-deploy-ops` wrapper and one sudoers rule.

`BASE=/volume1/oteryn/game-preprod` (root-owned; only its runtime subdirectories belong to the runner) and `ROOT_BASE=/volume1/oteryn/game-preprod-root` (root-owned, runner-unwritable).

`oteryn-game-ops` runs only as root (euid 0) and the runner is uid 1001, so the workflow never installs it. The owner installs and upgrades it, and its config, out of band under `ROOT_BASE`.

## One-time operator setup

Done once by the owner. The workflow never creates or changes it, and fails if it is missing. Commands marked **root** run as root on the NAS; **1001** run as the runner user.

1. **PostgreSQL 17 with TLS.** In Container Manager run a PostgreSQL 17 container with `ssl=on` and a server certificate whose name matches `tls_server_name`; its data volume is `BASE/db`. Create the database; the migration role is the schema owner, plus a control role in `oteryn_game_control` and a runtime role in `oteryn_game_runtime` (the role statements are in `tools/qualification/node_boot/run.sh`).
2. **Directory layout.**

   | Path | Owner | Mode | Content |
   | --- | --- | --- | --- |
   | `BASE` | root | 0755 | must stay root-owned: ops runs as root and rejects a non-root ancestor of `BASE/state` |
   | `BASE/bin`, `BASE/gameplay` | 1001 | 0755 | installed server and migrate binaries, `supervisor.sh`, staged content inputs |
   | `BASE/state` | root | 0755 (ancestors root too) | launch and S2 authorization files (ops hands each to uid 1001) |
   | `BASE/fence-parent` | root | 0755 | parent of the fence directory |
   | `BASE/fence-parent/fence` | 1001 | 0700 | Character fence directory |
   | `BASE/ops` | 1001 | 0700 | `migration-url` (one line, TLS-verified PostgreSQL URL), mode 0600 |
   | `BASE/node`, `BASE/node/secrets` | 1001 | 0700 | `node.toml` (0600), runtime `pg-password`, `db-ca.pem`, Platform and gameplay TLS files (each 0600) |
   | `BASE/run`, `BASE/log` | 1001 | 0700 | pid file, control socket, `current-node-id`, service log |
   | `BASE/projection` | 1001 | 0700 | `epoch-fence` (Character projection epoch fence F, 0600, 1001), outside the Character fence directory and its backups; no component of its path may be a symbolic link |
   | `BASE/db` | n/a | n/a | PostgreSQL volume |
   | `ROOT_BASE`, `ROOT_BASE/bin`, `ROOT_BASE/ops` | root | 0755 / 0755 / 0700 | `bin/oteryn-game-ops`, `ops/ops.toml` (0600), control `pg-password`, `projection-pg-password` (0600), `store-services-pg-password` (0600), `db-ca.pem` |

3. **Config.** Copy `ops.toml.template` to `ROOT_BASE/ops/ops.toml` (root, 0600), `report.toml.template` to `ROOT_BASE/ops/report.toml` (root, 0600) and `node.toml.template` to `BASE/node/node.toml` (1001, 0600) and fill the placeholders (see "NAS values"). No secret is in the repository or the workflow.
4. **Ops binary (root).** Install `oteryn-game-ops` from a release bundle: `install -o root -g root -m 0755 oteryn-game-ops ROOT_BASE/bin/`. Upgrade it the same way. Each deploy prints `OPS_SHA256_INSTALLED` and `OPS_SHA256_BUNDLE` in its summary and **fails before any install or migration** if the installed ops binary or wrapper differs from the bundle, so upgrade both as root before deploying a new bundle; compare with `sha256sum ROOT_BASE/bin/oteryn-game-ops` against the `bin/oteryn-game-ops` of the bundle you trust (the artifact `game-preprod-bundle`, whose `SHA256SUMS` lists it).
5. **Wrapper and sudoers (root).** Install the wrapper from the repository (it is also in the bundle as `deploy-ops.sh`, and a mismatch fails the deploy): `install -o root -g root -m 0755 deploy/synology-game/deploy-ops.sh ROOT_BASE/bin/oteryn-game-deploy-ops`, and create `ROOT_BASE/ops/scope.env` (root, 0600) with the three lines `WORLD_ID=<uuid>`, `CHANNEL_ID=<uuid>` (the scope in `node.toml`) and `NODE_IDENTITY=<subject of the runtime-status certificate, RFC 4514, e.g. CN=oteryn-preprod-node; the wrapper accepts exactly what `valid_node_identity` accepts: 1 to 256 ASCII alphanumerics and space . , = : _ - / @ +, no leading or trailing space>` (the value in `report.toml`). The wrapper takes only validated positional values (run id, attempt, node id, revision; `reconcile <run id> <attempt>` runs the ops tool's own `assignment reconcile` for a retained request, `reconcile-launch <run id> <attempt>` its `authorization reconcile`, and `check-setup` verifies the root-only config and scope files, which the runner cannot stat because `ROOT_BASE/ops` is 0700), fixes the binary, config, report config, node config, scope and node identity, and rejects extra arguments, so the runner cannot choose ops arguments. One file `/etc/sudoers.d/oteryn-game-deploy`, mode 0440, validated with `visudo -cf`:

   ```
   # runner uid 1001 may run the deploy wrapper's subcommands (`#1001` is the uid, not a comment)
   Cmnd_Alias OTERYN_DEPLOY = /volume1/oteryn/game-preprod-root/bin/oteryn-game-deploy-ops check-setup "", \
     /volume1/oteryn/game-preprod-root/bin/oteryn-game-deploy-ops issue *, \
     /volume1/oteryn/game-preprod-root/bin/oteryn-game-deploy-ops assign replace *, \
     /volume1/oteryn/game-preprod-root/bin/oteryn-game-deploy-ops reconcile *, \
     /volume1/oteryn/game-preprod-root/bin/oteryn-game-deploy-ops reconcile-launch *, \
     /volume1/oteryn/game-preprod-root/bin/oteryn-game-deploy-ops stage-world ""
   #1001 ALL=(root) NOPASSWD: OTERYN_DEPLOY
   ```

   `*` in sudoers matches spaces, so sudoers alone does not bound the arguments; the wrapper's strict regexes and argument counts do. DSM updates can reset `/etc/sudoers.d`; re-check with `sudo -n -l` as the runner user after each DSM update. The deploy fails early unless `sudo -n -l` permits every subcommand it uses (`check-setup`, `issue`, `assign replace`, `reconcile`, `reconcile-launch`, and `stage-world` when the World Bundle staging is ticked). The wrapper does not set `OTERYN_NATIVE_GAMEPLAY_MANIFEST`: only `content activate` reads it, and the deploy never runs that.
6. **Supervision without root.** The workflow installs `supervisor.sh` to `BASE/bin/supervisor.sh`. It starts `oteryn-game-server serve --config BASE/node/node.toml` detached, records `BASE/run/node.pid`, logs to `BASE/log/node.log` and checks the pid's command line before signalling. After a NAS reboot start it from a DSM Task Scheduler boot-up task as the runner user, with `OTERYN_NATIVE_GAMEPLAY_MANIFEST=BASE/gameplay/content/spells.manifest.json` set, or by hand.

## NAS values

Known: DB `transport_ip` 172.30.187.2, `port` 5432, `tls_server_name` "oteryn-game-postgres", BASE `/volume1/oteryn/game-preprod`, runner uid 1001.

| Placeholder | Where the value comes from |
| --- | --- |
| `<BASE>`, `<ROOT_BASE>`, `<RUNNER_UID>`, `<DB_IP>`, `<DB_PORT>`, `<DB_TLS_SERVER_NAME>` | the known values above |
| `<DB_NAME>` | the database the owner created in step 1 |
| `<CONTROL_ROLE>`, `<RUNTIME_ROLE>` | the login roles created in step 1 (members of `oteryn_game_control` and `oteryn_game_runtime`); passwords go only into the `pg-password` files, and the runtime password also into `ROOT_BASE/ops/store-services-pg-password` (root, 0600) for `character restore-services` |
| `<WORLD_ID>`, `<CHANNEL_ID>` | `[scope] world_id` / `channel_id` of `preprod-topology.toml`: issued once by the Platform Registry (UUIDv7, D855), distinct and permanent, never owner-chosen; the ops control role needs scope grants for exactly that pair (`game_control_scope_grants`, operations 1 to 4, as `run.sh` inserts) |
| `<LISTEN_ADDRESS>`, `<GAME_PORT>` | the NAS LAN address and the port the owner exposes for the Game client |
| gameplay `certificate_chain_file`, `private_key_file` | a TLS end-entity (not CA) certificate with `serverAuth` for the name clients use, placed by the owner as `BASE/node/secrets/gameplay.crt` and `gameplay.key` (0600) |
| `<READINESS_SOURCE_AUTHORITY>`, `<ROUTE_REVISION>`, `<RUNTIME_OBSERVATION_REVISION>`, `<RULESET_REVISION>`, `<CONTENT_REVISION>`, `<MAP_REVISION>`, `<WORLD_POLICY_REVISION>`, `<OFFER_REVISION>` | free-form revision tokens the node publishes in its readiness report; they must equal the values Platform pins for this scope. Every value is the manifest's `[readiness]` table (`route_revision` from the `native-route:publish` receipt, the rest Game-chosen, grammar `^[A-Za-z0-9._:-]{1,64}$`). `run.sh` uses `nb-` style tokens only for its disposable run |
| `<ASSIGNMENT_EPOCH>`, `<NODE_IDENTITY>` | manifest `[assignment] epoch` (declared by Game ops, starts at 1, never decreases) and `[node] identity` (the runtime-status certificate subject) |
| `<PLATFORM_ENDPOINT>`, `<PLATFORM_PEER_NAME>` | manifest `[nas] lan_address` plus `:` plus `[platform] internal_mtls_port` (a socket address, no scheme, in both `node.toml` and `report.toml`), and `[platform] peer_name` (`platform-internal.preprod.oteryn.internal`) |
| `<MIGRATION_ROLE>` | the schema-owner login from step 1; migration 0024 grants the projection resync function to no runtime or control role, so only this operator-only credential (password in `ROOT_BASE/ops/projection-pg-password`, root, 0600) can raise the epoch |
| `<PROJECTION_IDENTITY>`, `<PROJECTION_SOURCE_AUTHORITY>` | the Character projection certificate subject and the `source_authority` Platform pins for this host (`GAME_AUTH_NATIVE_ACCOUNT_CHARACTERS_IDENTITIES` and `_SOURCE_AUTHORITY`, `docs/contracts/OTERYN_GAME_LIST_CHARACTERS_FOR_ACCOUNT_PROJECTION_V1.md`). UNKNOWN until Platform preprod exists |
| `<UNIX_SECONDS_AT_SETUP>` | `date +%s` at setup; do not change it later without raising `descriptor_revision` (changed facts under an unchanged revision are refused at boot) |

### Topology manifest

`preprod-topology.toml` is the non-secret agreement with Platform (`docs/architecture/reviews/OTERYN_GAME_ARCH_PLATFORM_PREPROD_TOPOLOGY_2026-10-06.md`, sections 4 to 8 and 10). It holds the IDs, the route descriptor, the readiness and interpretation tokens, both source authorities, the epoch and the certificate subjects, and never a key, a certificate or a non-private address. Until the manifest PR of rollout step 6 fills the placeholders (angle brackets), every deploy refuses.

Install it as `ROOT_BASE/ops/preprod-topology.toml` (root, 0644; copy it from the merged repository file, and re-copy after every manifest PR). `deploy-ops.sh check-setup`, which the workflow runs before any install or migration, refuses when:

- the manifest has a placeholder, an invalid token, a non-private `lan_address`, an epoch below 1, a WorldId equal to the ChannelId, or equal readiness and platform `source_authority`;
- `scope.env`, `node.toml` (`[scope]`, `[listener]` port, every `[readiness]` token, `[platform]` source authority, endpoint and peer name, `[platform.runtime_status]` `assignment_epoch`) or `report.toml` (endpoint, peer name, `assignment_epoch`, `[[scope]]` ids) differ from it, or a compared key is missing or repeated.

**Revision tokens.** Saved characters are bound to the four `[interpretation]` tokens, so these are stable and never derived from the Game commit.

- An environment keeps the tokens it already runs. `ops character active-interpretation` (root, read-only) prints them as `character_interpretation=active revision=<n> profile=<p> ruleset=<r> content=<c> starter=<s>`, or `character_interpretation=none`. Copy the values into the manifest placeholders in `[interpretation]` and `[readiness]`, and into `node.toml`; never guess them. `ops` connects only when the database has exactly the migrations of that build, so read them with the ops binary that matches the running deployment, before upgrading it. An ops binary older than this command cannot print them; then a database administrator reads them with `SELECT profile_revision, ruleset_revision, content_revision, starter_template_revision FROM game_character_interpretations ORDER BY interpretation_revision DESC LIMIT 1;`.
- A new environment with no active interpretation chooses its own stable tokens once, before step 6 of the first start sequence.
- `profile_revision`, `ruleset_revision` and `content_revision` change only when the meaning of saved data changes. The owner decides that, on the coordinator's proposal, and an audited rebind of the existing characters must exist first. There is none yet, so do not run `ops character interpretation` with other values for these three on an environment whose characters must be kept. Only `starter_template_revision` advances by hand when its inputs change; configure it with `ops character interpretation` and update the manifest before the deploy.
- Use the same four manifest tokens in every Platform bootstrap intent (`oteryn-portal bootstrap-intent issue`: `profileRevision`, `rulesetRevision`, `contentRevision`, `starterTemplateRevision`). Platform checks only their format, not whether they equal Game's values.
- `deploy-ops.sh issue` compares the manifest with the active interpretation and issues nothing when they differ (`interpretation_mismatch`) or cannot be read (`interpretation_unreadable`). No active interpretation passes. The check is in `issue` and not in `check-setup` because `check-setup` runs before the migration, when a new ops binary cannot connect yet. The deploy then stops before it touches the running service, but the migration has already run.

`test-preprod-topology.sh` covers these cases; run it with `bash deploy/synology-game/test-preprod-topology.sh` (it is not yet wired into the build job, which is outside this change's owned paths).

Names: `platform-internal.preprod.oteryn.internal` (mTLS, LAN `:8543`) is the Game node's and ops' Platform peer; `node-1.preprod.oteryn.internal` is the route `tls_server_name`; `platform.` and `gateway.preprod.oteryn.internal` are client-facing (no mTLS) and not used by the node. The node connects by LAN address and verifies the name against the preproduction CA.

**Game operator runbook** (after the Platform operator has issued, published and redeployed; no deploy here is covered by this document, each needs owner approval at run time):

1. Install the Game-side certificates under `BASE/node/secrets` and `ROOT_BASE/ops` (subjects in the manifest `[certificates]`).
2. Render `node.toml`, `report.toml` and `ops.toml` from the templates (setup step 3) using the manifest values only, and write `scope.env` and the root manifest copy.
3. Run the one-time First start sequence by hand (steps 1 to 10). Step 6 takes the four `[interpretation]` tokens as `--profile`, `--ruleset`, `--content`, `--starter`; step 10 assigns the manifest World and Channel with the manifest epoch (through `report.toml`).
4. Confirm the node reports `ready`.
5. Per tester account, with a fresh UUIDv7 `OPERATION_ID`: on Platform run `game-auth:character-bootstrap-intent:issue` with the same four tokens (`--profile-revision`, `--ruleset-revision`, `--content-revision`, `--starter-template-revision`), then on the node `ops character bootstrap --socket BASE/run/control.sock --operation-id "$OPERATION_ID"`.
6. Record the `character_id` from `game_character_roots` as that tester's `OTERYN_CHARACTER_ID`.
7. Only then dispatch `synology-game-deploy.yml` with owner approval.

**Epoch raise.** After the first assignment `assign` is refused (`PredecessorMismatch`) and is never used again. Edit the manifest `[assignment] epoch`, then `node.toml`, `report.toml` and the root manifest copy, then run the owner-approved deploy, whose `assignment replace` reports the new epoch. The epoch never moves down. If the commit succeeded but the Platform report failed, the root owner runs `ops assignment report --report-config ROOT_BASE/ops/report.toml --node-config BASE/node/node.toml --node-identity <NODE_IDENTITY> --world <WORLD_ID> --channel <CHANNEL_ID>`, which re-reports without writing a new assignment.

### Platform

The Platform client certificate and key (`platform-client.crt`, `platform-client.key`), the node host's own runtime-status certificate and key (`runtime-status.crt`, `runtime-status.key`, a different identity from the evidence one; its subject is the `NODE_IDENTITY`), the Character projection certificate and key (`projection.crt`, `projection.key`, a third distinct identity and key; its subject is `<PROJECTION_IDENTITY>`) and the trust roots (`platform-roots.pem`) are files the owner places in `BASE/node/secrets`, mode 0600, owned by 1001. `oteryn-game-ops` loads the files named in `report.toml` as trusted input, which requires root ownership under a root-owned directory, so the owner also places root copies of `platform-roots.pem` and of the public `runtime-status.crt` in `ROOT_BASE/ops` (root, 0644; never the runtime-status key), and `report.toml` points at those copies. The ownership-authority certificate and key used by `ops` (`authority.crt`, `authority.key`) are files the owner places in `ROOT_BASE/ops`, root, 0600; the authority key must not share a public key with any node certificate. `node.toml` `[platform.runtime_status]` and `report.toml` carry file paths and the declared `assignment_epoch` (non-zero, the same in both), never key material. Nothing is fetched at deploy time. The node parses these files and the gameplay TLS pair at boot, so valid PEM files are required even before Platform exists. DERIVED from the code, not tested here: the node can start and register without a reachable Platform and wait in `awaiting_assignment`, but the scope assignment is reported to Platform, and character bootstrap and gameplay evidence need Platform, so reaching `ready` and real play are blocked until Platform preproduction exists and pins matching revisions.

The optional `[platform.recovery_locator]` publisher uses its own certificate and key under `BASE/node/secrets` and the epoch from `[platform.runtime_status]`. An invalid locator configuration or identity disables locator delivery while the node continues serving. Scope assignment, replacement, reconciliation and scope assignment reports can run with the locator files absent. Scope assignment reports use the dedicated authority identity from `report.toml`.

GPROD-BAZAAR also configures `character-commands.crt` / `character-commands.key` for the existing Character receipt route and the separate `bazaar.crt` / `bazaar.key` for the six Bazaar routes, all under `BASE/node/secrets` with the same private-file ownership and mode requirements. The shipped node template enables the configured Bazaar producer by default; explicitly setting `platform.bazaar.enabled = false` pauses new decisions while retained custody and receipts reconcile. Provision both distinct mTLS identities and the corresponding Platform peer allowlists before starting this template. No fixture key is a deployment credential. `CONTRACT-NOTES.md` records the exact paths, namespaces, caps and acknowledgement versions.


## First start sequence

Run once, after steps 1 to 6. `ops` below is `sudo env OTERYN_NATIVE_GAMEPLAY_MANIFEST=BASE/gameplay/content/spells.manifest.json ROOT_BASE/bin/oteryn-game-ops --config ROOT_BASE/ops/ops.toml`; the owner (root) runs everything marked root directly; the deploy sudo rule covers only the wrapper's `check-setup`, `issue`, `assign replace`, `reconcile` and `reconcile-launch`.

1. (1001) Download the `game-preprod-bundle` artifact of a build on `main`, verify it with `sha256sum --check SHA256SUMS`, and copy `bin/oteryn-game-server`, `bin/oteryn-game-migrate` and `supervisor.sh` into `BASE/bin` and `gameplay/` into `BASE/gameplay`. (The deploy workflow cannot be the first start: the node needs the S2 file and the first authorization below before it can boot.)
2. (1001) `OTERYN_GAME_MIGRATION_DATABASE_URL="$(cat BASE/ops/migration-url)" BASE/bin/oteryn-game-migrate`
3. (root) `ops authorization issue --file launch-initial.json --binding preprod-initial` (no `--supersedes`; `node.toml` already names `BASE/state/launch-initial.json`)
4. (root) `ops s2 issue --node-config BASE/node/node.toml --file s2-fresh-store.json --namespace preproduction --authorization <owner-authorization-text>`
5. (root) `ops character fresh-store --request fresh-store.json` (run twice; the second run is idempotent)
6. (root) `ops character interpretation --profile <p> --ruleset <r> --content <c> --starter <s>` after the fresh store; the four tokens are the Platform-agreed interpretation revisions
6a. (root, before the node first starts) create F: `printf 0 > BASE/projection/epoch-fence && chown 1001 BASE/projection/epoch-fence && chmod 0600 BASE/projection/epoch-fence`, then `ops projection resync --raise-epoch true`; it prints only the new epoch, which must now equal the content of F. The projection publisher refuses to send without a valid F or below F. This must be done, and Platform must show an accepted snapshot and watermark from this host, before Platform mode 33a (`GAME_AUTH_NATIVE_ADMISSION_UNVERIFIED_CHARACTER_OWNERSHIP`) is disabled. After any restore of the Character database: stop the node, restore, run `ops projection resync --raise-epoch true` (it refuses unless the new epoch is above F), then start the node; never edit or lower F by hand.
7. (root) before the node starts, grant the control role its scope rows (`game_control_scope_grants`), then `ops content activate --request content-1.json --world <WORLD_ID> --channel <CHANNEL_ID> --sequence 1 --previous empty`
7a. (root, only with a World Bundle, before the node first starts) `ops world-reset initialize --node-config BASE/node/node.toml`: it writes epoch 0 of the World from the bundle of `node.toml` and the content every Channel was issued in step 7. Without it the node boots with the warning `world_epoch_missing` and a World with Cyclopedia areas admits nobody.
8. (1001) Record the activated gameplay inputs: `(cd BASE && find gameplay -type f -print0 | sort -z | xargs -0 sha256sum | sha256sum | cut -d' ' -f1 > run/activated-gameplay.sha256)`.
9. (1001) `OTERYN_NATIVE_GAMEPLAY_MANIFEST=BASE/gameplay/content/spells.manifest.json BASE/bin/supervisor.sh start`, then `BASE/bin/supervisor.sh health` (it records `BASE/run/current-node-id`)
10. (root, first start only, right after step 9 reports `awaiting_assignment`; the node waits only `assignment_wait_ms`, 120 s) `ops assignment assign --report-config ROOT_BASE/ops/report.toml --node-config BASE/node/node.toml --node-identity <NODE_IDENTITY> --request assign-1.json --world <WORLD_ID> --channel <CHANNEL_ID> --node-id <node id from current-node-id> --revision <registration_revision from the awaiting_assignment log line>`

If the first start expires before step 10 (the node exits and the single-use initial authorization is consumed), recover as the root owner: `ops authorization issue --file launch-retry.json --binding preprod-retry --supersedes <node id from the exited incarnation's registered log line>`, point `authorization_file` in `node.toml` at `BASE/state/launch-retry.json`, repeat step 9 and then step 10.

The node logs `event=registering` before it commits its registration and `event=registered` after, so if the newest incarnation's log has a `registering` line without its `registered` line (a crash, kill or cancel in that gap, whether the process was still running or had already exited), the registration may be durable although the log does not show it. In that case the workflow writes `BASE/run/unreconciled-node` and fails closed, and later deploys refuse to run: the registration of that node cannot be ruled out. The root owner finds the node id of that incarnation in the database and writes it into `BASE/run/current-node-id` (the workflow moves that log to `BASE/log/node.log.unreconciled`, so the next deploy has no registered line to read and uses this file; `deploy/synology-game/test-supervisor-gap.sh` tests the gap check and runs in the build job). The owner issues no authorization by hand: the re-run issues its own, superseding exactly that id. Then the owner removes the marker and re-runs the deploy.

Steps 1 to 10 happen once by hand. Whenever the manifest or any pinned gameplay input changes, the owner first stages the new bundle's `gameplay/` outside `BASE/gameplay`, for example in `ROOT_BASE/staging/gameplay` (root-owned, from the verified `game-preprod-bundle` of the build), runs `ops content activate` against exactly those files (`OTERYN_NATIVE_GAMEPLAY_MANIFEST=ROOT_BASE/staging/gameplay/content/spells.manifest.json`, the next `--sequence`, the current one as `--previous`), and records the digest of the same staged files: `(cd ROOT_BASE/staging && find gameplay -type f -print0 | sort -z | xargs -0 sha256sum | sha256sum | cut -d' ' -f1) > BASE/run/activated-gameplay.sha256`. Then the deploy of that same bundle installs them. The deploy fails closed, before replacing any gameplay input, when the bundle's gameplay digest differs from that file.
 Every later deploy is fully automatic, with no manual root step: it migrates, issues the superseding authorization, restarts, waits for `awaiting_assignment`, runs `assignment replace` through the wrapper with the node id from `BASE/run/current-node-id` and the revision from the `awaiting_assignment` log line, then waits up to 120 s for `readiness ready=true` and fails if it does not come. If `assignment replace` ends with an unknown outcome, the workflow runs the wrapper's `reconcile` at once and treats only a committed result as success; the run id is kept in `BASE/run/pending-assignment`, so the next deploy reconciles that request, before it touches the service, and fails if the reconcile or its Platform report fails; an unknown `authorization issue` outcome is reconciled the same way with `reconcile-launch <run id> <attempt>` (the ops writer slot refuses new work while one is unreconciled). Until the Platform preproduction stack is deployed and the manifest placeholders are filled, the setup check refuses and the final wait cannot succeed (see Topology manifest and Platform).

### Several Channels in one node

`node.toml` may name further Channels of the same World as `[[channels]]` entries. All Channels of
one node share one process and one registration, so they start and stop together:

- One Channel that ends, or that loses its assignment, stops the whole node. A crash or a restart
  takes every Channel of the node.
- Each start registers a new node id, so every Channel needs `ops assignment replace` (or `assign`
  the first time) to that id. The node waits for all of them within the one `assignment_wait_ms`
  and serves none before the last one is there. If one is missing, the node exits.
- If a Channel was given to another node with `assignment replace`, this node stops. After a restart
  it waits for that Channel again, so the first Channel stays down too until the `[[channels]]`
  entry is removed.
- To move a Channel to a process of its own, change the configuration first: remove its
  `[[channels]]` entry, restart this node and assign the Channels that stay. Then start the other
  process with its own configuration and give it the moved Channel. The first Channel (`[scope]`)
  has no entry to remove; put another Channel in its place.

### Durability holder fence rollout

Set `database.holder_slot` to a stable integer for each logical node slot. Roots that
must run concurrently against one database need distinct slots, including the
offline operator root. The field is required; the templates use `0` for the node, `1`
for the ops root and `2` for the projection ops root.

On a slot’s first fenced rollout, stop the old unfenced binary and drain its
PostgreSQL sessions before starting the replacement. Set PostgreSQL
`max_prepared_transactions` to `0` for this database server.

### Durability read connections

`database.read_connections` (optional, default `6`, at most `32`) is the number of
connections a node opens for login reads beside its one write connection and its one
receipt-publisher connection. PostgreSQL `max_connections` must leave room for them for
every node on the server. `0` sends every read through the write connection again; it is
the way back if the read connections cause trouble. A binary from before this setting
refuses a configuration file that contains it, so remove the line before going back to one.

## Health check

`supervisor.sh health` waits up to 120 s for the process to stay alive and the log to show `awaiting_assignment` or `readiness ready=true`. `awaiting_assignment` is a reported state, not a failure.

## Step pacing receipts (opt-in, default off)

`OTERYN_STEP_WAIT_RECEIPTS` is the STEP-PACE-WIRE-1 rollout switch. Only exactly `1` in the `serve` process environment enables receipts. The process reads it once, so changing it requires a new server incarnation. When unset or any other value, all step results remain byte-identical, including capability 13 sessions. When enabled, only sessions that selected capability 13 `PACED_MOVEMENT_V1` receive `step_wait_ms` (field 2): the step duration on `MOVED`, the time left on `TOO_EARLY`, never on `BLOCKED` or `REJECTED`. Sessions without capability 13 retain receipt-less results. See [the wire contract](../../docs/contracts/protocol-oteryn/v1/world_spatial_v1.proto).

**Current owner decision.** [D1066–D1068](https://github.com/Oteryn/Oteryn-Game/pull/2135#issuecomment-6216594441) select the host marker and keep the code default off. The [owner's 2026-10-16 instruction](https://github.com/Oteryn/Oteryn-Game/pull/2135#issuecomment-6216813505) says to deploy immediately on **oteryn-vps**, superseding the wait for client #1942 and retirement of builds 9c/6c3. This changes the rollout gate, not decoder compatibility: those older capability 13 builds reject field 2 and stop the session. No client release or build retirement is claimed here.

**Active deployment boundary.** This section retains its historical location; it is not an instruction to deploy to Synology. Since [Game #2218](https://github.com/Oteryn/Oteryn-Game/pull/2218), Oracle Game operations and the durable incarnation controller belong to [Oteryn-Platform `deploy/oracle/`](https://github.com/Oteryn/Oteryn-Platform/tree/main/deploy/oracle). The old `supervisor.sh` implements `BASE/run/step-wait-receipts`: a regular, non-symlink file containing exactly `1` causes it to export `OTERYN_STEP_WAIT_RECEIPTS=1` on start. That implementation is historical evidence, not proof that the active VPS controller consumes the marker.

**Operational proof gap.** At Platform [`7552a5003cf637bee7798743b913d915dd55e825`](https://github.com/Oteryn/Oteryn-Platform/tree/7552a5003cf637bee7798743b913d915dd55e825/deploy/oracle) and at main `db6ba28f182b6760d824d12a4bff9569c2f21a34`, `game-runtime.compose.yml` starts `serve` directly and its Game environment has no `OTERYN_STEP_WAIT_RECEIPTS`; `game-supervisor.py` has no step-wait marker handling. [Oteryn-Platform #1652](https://github.com/Oteryn/Oteryn-Platform/pull/1652) (merged as `562d77bdf90ed6981ae7dac683fd18bd974c70a5`) adds the integration: for each new incarnation the controller exports `OTERYN_STEP_WAIT_RECEIPTS=1` only when `/opt/oteryn-game/run/step-wait-receipts` is a regular, non-symlink file holding exactly `1`, and `0` otherwise; it logs `oracle_game_step_wait_receipts=<0|1>` and sets container label `io.oteryn.step-wait-receipts`. Platform's deploy rewrites only the compose image lines and does not install `game-supervisor.py`, so both files were installed into `/opt/oteryn-oracle/` on oteryn-vps and the marker was set on 2026-10-16 (see the task record for the evidence). Writing the marker without them does nothing.

**Read-only oteryn-vps evidence (2026-10-16).** Host `oteryn-vps` (aarch64). The installed `/opt/oteryn-oracle/game-supervisor.py` has sha256 `2d978060a2d0760b4bd91f1a392af1ba1cccbf6256f9f01d29c2320af63710ba`, identical to Platform main (last changed in `95ad4600`), and contains no step-wait handling. The installed compose file has no `OTERYN_STEP_WAIT_RECEIPTS` and runs image `oteryn-game:24fc332f256638e3b784bff1b3c85b18e2665a76-arm64`; that Game revision contains the exact-`1` switch. The latest Platform release receipt is `62ebdaf80b031074e07ebdd04029ce349eebb01d`. `BASE` is `/opt/oteryn-game` (container `/volume1/oteryn/game-preprod`). `BASE/run` exists (mode 0700, service user), and `BASE/run/step-wait-receipts` is absent. The running container (cycle `7ba14b6dc2844be58b66f678d5556053`, node `01a14413-3eae-7ab5-9b91-0d1ffe0c98dd`, controller phase `ready`, readiness `ready=true`) has only `OTERYN_NATIVE_GAMEPLAY_MANIFEST` in its environment. Receipts are therefore off, and no host change was made.

**Post-rollout state (2026-10-16, recorded in the task record `docs/agents/tasks/archive/STEP-PACE-ENABLE-1.md`).** Platform #1652 is merged, its `game-supervisor.py` and `game-runtime.compose.yml` are installed in `/opt/oteryn-oracle/` on oteryn-vps (image lines unchanged), and the marker `/opt/oteryn-game/run/step-wait-receipts` holds `1`. The owner restarted through the durable controller (`systemctl restart oteryn-game.service`); the journal logged `oracle_game_step_wait_receipts=1` and `oracle_game_ready`, readiness was `ready=true`, and `docker inspect oteryn-oracle-runtime-game-1` shows the variable and label set to `1`, only on the `game` service.

Outstanding, not verified by live traffic: that receipts reach only capability 13 sessions, and byte identity of the off state. D1139 accepts the existing Game #2041 tests as the evidence for both and supersedes a live probe.

Rollback is an owner action: remove the marker and any effective switch environment setting through the same owning configuration (removing a marker alone does not unset an independently configured variable), restart through the controller to create a fresh incarnation, and verify the off state. The `.bak-20261016-210339` copies of the two installed files remain for a full revert.

## World Bundle (opt-in)

Without `[world_bundle]` the node serves the fixture room. To boot the pinned World instead (BUNDLE-BUILD-1): download the `world-bundle-<digest>` artifact of the `World bundle` job of a build on `main`, copy its `oteryn-<digest>.otwb` to `BASE/world/world.otbundle` (1001, 0644), set `enabled = true` and `map_revision = "<digest>"` (the bare 64-hex digest) in the root `preprod-topology.toml`, and append the manifest's `[world_bundle]` table (without `enabled`, `<BASE>` replaced) to `node.toml` with the same `map_revision`; `check-setup` refuses any difference from the pin, and the node logs `event=world_bundle state=booted`. `tools/qualification/login_local` does the same with `LOGIN_LOCAL_WORLD_BUNDLE=1`.

**Committed manifest (owner decision 2026-10-13).** The repository's `preprod-topology.toml` ships `[world_bundle] enabled = true`, `[readiness] map_revision` = the bare pinned digest and the Thais start `start_x = 32369`, `start_y = 32238`, `start_floor = -7` (equal to `content/world/pins/oteryn.json`; `test-preprod-topology.sh` fails if the digest or `enabled` drifts). The host still does its part by hand, outside the repository: install the manifest at `ROOT_BASE/ops/preprod-topology.toml`, stage the bundle (tick `stage_world_bundle` or copy it), and put the `[world_bundle]` table (without `enabled`, `<BASE>` replaced) and `map_revision = "<digest>"` into `node.toml`. The existing `OTERYN_NATIVE_GAMEPLAY_MANIFEST=BASE/gameplay/content/spells.manifest.json` that `supervisor.sh start` requires is unchanged and independent of the World Bundle; no new host secret or environment variable is needed.

**Staged by the deploy (opt-in, default off).** Run the workflow with `stage_world_bundle` ticked and it builds the bundle from the checked-out tree (`pin-check` fails unless it equals the `content/world/pins/oteryn.json` digest), puts it in the verified release bundle, and, before `check-setup`, copies it to the runner-writable `BASE/run/world-bundle.incoming` and runs `sudo oteryn-game-deploy-ops stage-world`. The wrapper takes no path. It first creates (root, 0755) or verifies `BASE` and every directory below it down to `BASE/world`: each must be a real directory (no symlink), owned by root, without group or other write, and not writable by the runner user 1001 (checked as that user, so owner, group, POSIX and DSM ACL grants all count); otherwise it refuses with `world_bundle_unsafe_dir` before it creates any file. It then copies that one file once, without following a symlink, into a root-owned temp file in `BASE/world`, computes the bundle digest (`sha256(format, 0x00, body)` with `OTERYN_WORLD_BUNDLE/v8` for a version 8 header and `OTERYN_WORLD_BUNDLE/v9` otherwise, which must also equal the 32-byte trailer), refuses with `world_bundle_digest_mismatch` unless it equals the root manifest's `[world_bundle] digest`, then sets owner 1001 and mode 0644 and renames it over `BASE/world/world.otbundle` atomically. With the box unticked nothing changes. Staging does not enable the World: `enabled`, the digest and `map_revision` stay owner-controlled in the root manifest. With `enabled = true`, `check-setup` now also fails closed on `world_bundle_missing`, `world_bundle_wrong_owner_or_mode` and `world_bundle_digest_mismatch`, so stage before the first deploy that enables it.

**Owner one-time ops (root, once).** (1) Install the current wrapper (`install -o root -g root -m 0755 deploy/synology-game/deploy-ops.sh ROOT_BASE/bin/oteryn-game-deploy-ops`). (2) Add the `stage-world ""` line to `OTERYN_DEPLOY` in `/etc/sudoers.d/oteryn-game-deploy` exactly as in setup step 5 (the line before it needs the trailing ` \`), validate with `visudo -cf`, keep mode 0440. (3) Make sure `BASE/run` is writable by the runner user (it already is for the deploy). (4) If `BASE/world` already exists (for example from a manual copy as 1001), make it root's and closed to the runner: `chown root:root BASE/world && chmod 0755 BASE/world`, and remove any ACL that lets 1001 write it or `BASE`; the file inside may stay 1001:1001 0644. The wrapper probes the runner's access with `sudo -n -u '#1001'` as root, which needs root's default `root ALL=(ALL) ALL` sudoers rule; if the probe cannot run it refuses. Nothing else: no secrets, no manual file copy. Re-check with `sudo -n -l ROOT_BASE/bin/oteryn-game-deploy-ops stage-world` as the runner user after each DSM update.

### Moving a World to another bundle or other gameplay content

A World with a reset epoch serves exactly the content that epoch names: bundle digest, map revision, server and client content and coordinate frame. A node that serves anything else refuses to boot before it registers (exit 24, `E2018 BOOT_WORLD_EPOCH_MISMATCH`; the log line `world_epoch_mismatch` names the first part that differs), and `ops content activate` refuses other content. The World moves by a cutover, a reset whose target is the new release. Characters, their items, depot, inbox, market, bank, guilds, Houses with their items and installed beds and the Cyclopedia pools stay; items on the ground are retired, as in every reset. Positions stay where the new map still has the tile.

1. Stop every node of the World and back up the database.
2. Install the new release (bundle, `node.toml` pins, gameplay inputs) and run the migration.
3. (root) `ops world-reset cutover --node-config BASE/node/node.toml --epoch <active epoch> --request cutover-<epoch>.json`. The active epoch is `reset_epoch` of the `world_epoch_mismatch` line, or `SELECT reset_epoch FROM game_world_reset_active`. The command uses the `[projection]` credential and writes in one transaction, or nothing.
   - `world_cutover=house_conflict` lines name every House that stops it. Resolve them in the release or evacuate the House; the command never moves an item. After a change of the release use a new `--request` name.
   - `a Character is still in an Instance of the World` or `an Instance of the World holds Ground items` means a killed node left a boss room or another activity open. Start the node of the old release once: it returns the players and clears the room. Stop it and repeat.
   - `a Channel of the World is ready` means a killed node left its guard open: `ops assignment revoke` or `replace` fences it, then repeat.
   - An unknown outcome: repeat with the same `--request`. It answers `published` or `already_published`.
4. Issue the launch authorization, start the new node and run `ops assignment replace` for every Channel.
5. The node retires the ground items and activates the next epoch by itself (`world_reset_activated`). A crash or a wait for assignments resumes at the next start.
6. (root) `ops content activate` once per Channel with the `--sequence` the activation wrote (the next one of that Channel) and the one before it as `--previous`. Until then House reads refuse; nothing is lost.

The command, `ops content activate` and the node must see the same gameplay manifest. Set `OTERYN_NATIVE_GAMEPLAY_MANIFEST` to the manifest of the new release and leave `OTERYN_WORLD_RESET_TARGET_MANIFEST` unset: after a reset the node and `world-reset cutover` prefer that second variable, `ops content activate` reads only the first.

Boot never starts a cutover, and a published one cannot be cancelled: finish it, or restore the backup of step 1. Going back after step 5 is another cutover, from the new epoch to the old bundle, with the new binary; the old binary runs only on the restored backup.

## NPC catalogue (staged by default)

A World Bundle carries its NPC placements, but the node turns them into NPC actors only when it also loads the NPC catalogue they were classified against (NPC-LOAD-1): `oteryn-game-server serve --config ... --npc-data-project <content/world> --npc-data-sha256 <sha256>`. Without it a non-production World logs `event=npc_actors state=skipped reason=no_catalogue` and shows no NPCs.

**What is staged.** `npc-data.pin.json` pins two digests of the checked-in tree: `project_sha256`, the canonical WorldProject digest the node recomputes and compares with `--npc-data-sha256` (the value `apps/game-server/tests/content_npc_catalogue.rs` measures), and `catalogue_sha256`, the digest of `content/npcs/definitions`, `content/dialogues/definitions` and `content/services` that the World Bundle records as `npcs.catalogue_sha256` and the node compares with it (`crates/world-bundle/src/npc.rs`). `stage_npc_data.py` copies into the release bundle (`npc-data/`, covered by `SHA256SUMS`) only what the node reads: `project.json`, `manifest.json`, `content.lock.json`, the eight documents the manifest lists (each checked against its sha256 and length), the catalogue files (checked against `catalogue_sha256`) and `PROJECT_SHA256`. The build fails unless the revision, every document and the catalogue equal the pin; `test_stage_npc_data.py` fails when the pin drifts from the repository (a content or World change refreshes `npc-data.pin.json` in the same PR).

**Installed by the deploy (default on).** The workflow input `stage_npc_data` is ticked by default. The deploy copies `npc-data/` to `BASE/run/npc-data` (runner-owned, so no sudoers entry and no wrapper change), refuses unless the installed tree equals the verified bundle's, and swaps it in by rename. `supervisor.sh start` passes `--npc-data-project BASE/run/npc-data/content/world --npc-data-sha256 <PROJECT_SHA256>` exactly when that directory exists, and refuses to start (instead of booting without NPCs) when it is not a plain directory, the pin is not 64 lowercase hex digits or the project root is missing (`test-supervisor-npc.sh`). The node loads the catalogue before it connects to the database or binds a socket and exits on any digest, schema or reference difference; a bundle compiled against another catalogue refuses the boot (exit 23, `E2017 BOOT_NPC_CATALOGUE_MISMATCH`), so install the World Bundle and the NPC data of one commit. A World Bundle that places no NPC for another reason fails the deploy: with it booted (`event=world_bundle state=booted`) and the input ticked, the final step requires `event=npc_actors state=placed` in the node log. Unticking the input removes `BASE/run/npc-data`, so that deploy starts without NPC data, as before.

**Owner ops.** None: no sudoers line and no wrapper reinstall. The catalogue is read from the runner-owned `BASE/run`, so its integrity rests on the node's own pinned-digest check at every boot, not on a root-staged copy as the World Bundle's does. The reference `node.toml` has no catalogue key (the node takes it as two flags); `node.toml.template` only notes that. This change adds no wrapper subcommand.
