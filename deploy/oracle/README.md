# Oracle Game operations

The owner-authorized Oracle migration is tracked in #2217 and Platform #1639.
Use `Oracle Operations` on protected main: `status` proves the exact Oracle
runner, ARM64, uid1001, absence of a Docker socket and host readiness; `deploy`
takes a full current protected-main SHA. The host independently requires that SHA
and its latest successful `game-gate`, loads the CI-built ARM64 image, backs up,
runs the owner-role migrator and restarts through the separately installed
durable Game incarnation controller. The workflow cannot replace host
controllers or secrets.

Host implementation and runner Compose are maintained in Oteryn-Platform's
`deploy/oracle/`. The private component-bound SSH key is constrained by a root-owned
forced command; it grants no shell, PTY, forwarding or access to another component.
The runner has no Docker socket or host runtime mount. Its existing game-runners
group remains repository-restricted; labels include oteryn-game, oteryn-oracle and
ARM64. Docker restart keeps the agent available after reboot.

## ARM64 image handoff

For `deploy`, a GitHub-hosted ARM64 runner builds from the exact source SHA
and uploads a one-day artifact named `oteryn-game-image-<sha>`. Its only
member is `image.tar` (up to 3 GiB), tagged `oteryn-game:<sha>-arm64`
with the matching OCI revision label.

The Oracle runner downloads the original artifact ZIP (up to 1 GiB) from
GitHub and sends its bytes on standard input to the host's forced command
`deploy-image <sha> <run_id> <run_attempt> <artifact_id>`. The GitHub token
stays on the runner. The host checks the artifact digest before loading the
image and uses its existing content mounts. `status` skips the image build.

Disable the retired `synology-game-deploy.yml` and
`synology-game-runner-acceptance.yml` in GitHub Actions before enabling the Oracle
runner. They retain historical x86_64/NAS contracts and are not Oracle deployers.
NAS writer and runner containers stay stopped with restart disabled.

World/content, canonical IDs, trust, independent floors and fencing are preserved.
No content activation, authority bootstrap, floor reset or schema rollback is part
of this workflow. Uncertain outcomes stay closed for explicit reconciliation.
Real native gameplay admission is a separate acceptance result from readiness.

## Baked inputs

The runtime image carries the node's pinned inputs under `/opt/oteryn-game`
(stage `node-inputs` of `game.Dockerfile`), built from the same source tree:

- `world.otbundle`: the bundle `pin-check` built and verified against
  `content/world/pins/oteryn.json`; `[world_bundle] path` in `node.toml`.
- `gameplay/`: `stage_gameplay.py` output for `content/spells.manifest.json`;
  the image sets `OTERYN_NATIVE_GAMEPLAY_MANIFEST` to its manifest.
- `npc-data/`: `stage_npc_data.py` output for `deploy/synology-game/npc-data.pin.json`;
  `serve` takes `--npc-data-project /opt/oteryn-game/npc-data/content/world
  --npc-data-sha256 <npc-data/PROJECT_SHA256>`.
- `INPUTS.sha256`: `sha256sum` of every file above, sorted by path.

The image build fails when any input differs from its pin.
`GAME_SOURCE_SHA` has no default: the build refuses anything but the full
40-character commit of the source archive.

Mount nothing over `/opt/oteryn-game`: a host mount there replaces the baked,
pinned inputs. With the baked `[world_bundle]`, `[readiness]` in `node.toml`
sets `map_revision` to the bundle digest and
`required_gameplay_capabilities = [11, 18, 30]`, the bundle world's mandatory
floor; the node refuses to boot a bundle world with `[]`.

## World chat relay

In the production `node.toml`, set `[chat_relay]` `keys_file` to the absolute
path of the host-mounted World relay key ring. The file must be owned by the
node user and readable only by that user. Use the same ring on every node of
the World. Each line contains the key ID, activation time in microseconds, and
a base64-encoded 32-byte key.

The database administrator grants the runtime login `SET` on
`log_parameter_max_length`, `log_statement`, and `log_min_duration_statement`
as documented in migration 0122. The node uses its configured PostgreSQL
endpoint and runtime login for the relay.

## N4P-4 staging channels

`staging-topology.toml` assigns Antica, Obscura and Pythera one node and one
Game ops assignment each on the existing staging World on oteryn-vps. The
existing `oteryn-staging-1` Registry entry and route remain in service. The
three new node configs share the WorldId and each use their own Registry-issued
ChannelId, published route revision, holder slot, control socket and launch
authorization. Install each node and assignment report config at its listed
path under the staging configuration directory.

1. Collect the Platform Registry and route publication receipts for the new
   channels and the existing channel. Record them as TOML tables
   `[route.oteryn-staging-1]`, `[route.antica]`, `[route.obscura]` and
   `[route.pythera]`. Each table has `world_id`, `channel_id`, `host`,
   integer `port`, `tls_server_name` and `route_revision` from the receipt. Set each node's
   `[readiness].route_revision` from its own route. Configure the edge
   to reach that node's gameplay listener and use the route's published
   `tls_server_name` for its gameplay certificate.
2. Provision each node's Platform evidence, runtime-status and dedicated
   locator certificates. Set `[platform.runtime_status]` and
   `[platform.recovery_locator]` in each node config. The locator section takes
   `client_certificate_file` and `client_key_file`. The node and its Game ops
   report config use the same Platform peer and assignment epoch. Set one
   `[[scope]]` entry in each report config with that scope and its assigned
   runtime-status DNS identity. Issue each assignment with
   `oteryn-game-ops assignment assign` for the exact scope and registered node
   incarnation, using the existing durable launch-authorization path.
3. Before activation, run
   `python3 deploy/oracle/check-staging-topology.py STAGING_CONFIG_DIR PUBLISHED_ROUTES_TOML EXISTING_NODE_CONFIG PLATFORM_CA_PEM`.
   Supply the active `oteryn-staging-1` node TOML and the Platform CA certificate
   that directly issued the node reporting certificates. The check requires OpenSSL.
   The check compares every staged node and report config to the supplied
   receipts and checks that the existing route is still represented. The
   operator supplies the real receipts, edge mapping and certificate paths.
   Apply protocol 3 and device-binding flags only after the §19 rollout gates.
