# Full-stack end-to-end qualification

The Compose stack runs the real Platform portal, worker, gateway, admission
listener and Game node. Each side uses its own disposable PostgreSQL 18.6
database. The Game operator sets up the node and character-service fixture.
Store and payment providers are disabled.

The workflow is informational. It runs nightly, on manual dispatch, and on
pull requests carrying the `full-stack-e2e` label. Manual runs can choose a
Platform branch, tag or full commit SHA. The default is Platform `main`. The
job summary records both the resolved SHA and the unchanged node-boot pin.
Pushes to Game `main` publish the two production runtimes to GHCR after both
builds succeed. Pull requests and manual dispatches build without publishing.

## Run locally

Use Docker with Compose v2, Python 3.12, Node 22, npm, OpenSSL and curl.
Check out the desired Platform revision separately. The runner builds Game's
`deploy/oracle/game.Dockerfile` and Platform's `deploy/oracle/staging.Dockerfile`
at their `runtime` targets from those two committed source trees. The Game
runtime includes the pinned World bundle, gameplay manifest and NPC inputs.
An exact clean Game checkout is the build context. Otherwise the committed
tree streams to Docker directly. CI builds both images once and loads them
from a shared artifact in each job. For local reuse, run `docker.sh build`
with the desired checkouts and set `FULL_STACK_PREBUILT=1` before starting
the stack.

```sh
python3 -m pip install -r tools/qualification/full_stack/requirements.txt
python3 -m playwright install chromium
export PLATFORM_SOURCE=/absolute/path/to/Oteryn-Platform
export COMPOSE_PROJECT_NAME="ofs-$$"
bash tools/qualification/full_stack/docker.sh up &&
  bash tools/qualification/full_stack/docker.sh test &&
  bash tools/qualification/full_stack/docker.sh down
```

`docker.sh test` can also create, test and remove its own stack. A successful
`up` leaves the stack available for inspection. A failed `up` and every
`test` run invoke teardown on exit. The runner refuses a project name
already present on the daemon. Teardown matches the exact project and
recorded run nonce on containers, networks and volumes and also removes
images tagged by that local run. Use the same
explicit project name across separate commands. The default for an individual
invocation is `ofs-$$`.

## Pull or update the GHCR images

Use the same Game and Platform checkouts as the selected images so the node
config and Platform fixtures match the runtime revisions. The runner checks
the images' OCI revision labels before starting the stack.

```sh
export PLATFORM_SOURCE=/absolute/path/to/Oteryn-Platform
export COMPOSE_PROJECT_NAME=ofs-registry
export FULL_STACK_IMAGES=ghcr
bash tools/qualification/full_stack/docker.sh up
```

The default tags are `latest`. To pin releases, set these variables before
`up`, substituting the full source commit SHA of each repository.

```sh
export FULL_STACK_GAME_IMAGE="ghcr.io/oteryn/oteryn-full-stack-game:<game-sha>"
export FULL_STACK_PORTAL_IMAGE="ghcr.io/oteryn/oteryn-full-stack-portal:<platform-sha>"
```

For an initialized project, use the generated Compose environment to refresh
its selected tags in place. It contains the project nonce, image references,
and mount paths. When moving to a release that changes the fixture inputs,
check out those source revisions and use `docker.sh down` followed by
`docker.sh up` to regenerate the fixture.

```sh
state_root="${XDG_RUNTIME_DIR:-${TMPDIR:-/tmp}}/oteryn-full-stack-$(id -u)"
source "$state_root/$COMPOSE_PROJECT_NAME/compose.env.sh"
stack=(docker compose -p "$COMPOSE_PROJECT_NAME" -f tools/qualification/full_stack/compose/compose.yml)
"${stack[@]}" pull && "${stack[@]}" up -d
```

`docker.sh down` preserves pulled images. Leave `FULL_STACK_IMAGES` unset
to build locally.

Docker allocates loopback host ports. To request specific ports, set
`FULL_STACK_HTTPS_PORT`, `FULL_STACK_GAME_PORT`, `FULL_STACK_INTERNAL_PORT`
or `FULL_STACK_GATEWAY_PORT` before `up`. The database ports stay on the
Compose network. The operator uses container UID 0 and a separate control
database role. Game uses the shipping runtime UID. Neither needs a host
system user or host elevation. Fixture files are rendered privately and
mounted read-only. Writable node state stays in project-scoped volumes.

For native login and relogin, set `FULL_STACK_CLIENT_BINARY` to an existing
Linux client built with `bevy-shell,e2e-automation` and set
`OTERYN_ASSET_DIR` to its pinned assets. The runner uses Xvfb and Mesa with
the desktop automation scenario for account B. It requires an admitted
session, a committed snapshot, one one-tile move that the server accepts and a
clean logout on both attempts. The move passes only on the server's step reply
(accepted and moved, recorded as `move_accepted` with its command id and server
sequence); it tries north, east, south and west in turn, one step per server
reply, and fails the run if none moves. The logout passes only on the server's
accepted logout, which ends the session. The
separate account leaves the Portal scenario on its never-admitted fixture.

In Actions, choose **Full-stack end-to-end (informational)**, then **Run workflow**
on the branch to qualify. Set `platform_ref` to the exact Platform commit or
leave it at `main` to resolve main once. The Portal matrix entry always runs.
To add the client entry, set `client_artifact_run_id` to a run in this
repository with a `full-stack-native-client` artifact containing
`oteryn-client` and `assets/`. Both entries call `docker.sh test`.

For a build timing comparison, dispatch the same Game ref and `platform_ref`
twice. Set `cold_build=true` on the first run to bypass cache reads and seed
the caches. After the image build job completes, dispatch with
`cold_build=false` and compare the two runtime build steps and their cache logs.

The separate node-boot qualification retains its privileged mode for the
production operator and file-ownership tests. That lane checks the root
operator against a distinct node identity and exercises bad config ownership
and permissions. See [the operator UID check](../../../apps/game-server/src/bin/oteryn-game-ops.rs#L1914)
and [the node-boot negative cases](../node_boot/run.sh#L1335).

## Browser coverage and evidence

- `test_account_create` submits the registration and consent forms, receives
  the real worker email through Platform's test SMTP sink, confirms the link,
  and signs in with the verified account. The disposable database enables
  Platform's signup policy and primes one offline password-range response,
  matching Platform's own browser fixture.
- `test_login_logout` signs in as seeded account A, opens its private overview,
  signs out, and checks that the overview sends it back to login.
- `test_native_game_ticket` exchanges a real Portal OAuth code with PKCE for a Game ticket.
- `test_store_off` checks the signed-in portal navigation for a Store entry and
  requires any entry to resolve to a refused route. It checks the public Shop
  preview and direct checkout entrances for purchase controls, and verifies that
  the Store purchase endpoint returns 503 to the Store-specific mTLS identity.
- `test_character_services_rename_refusal` starts with the live roster
  of seeded account A. It signs in, confirms the password for sensitive actions,
  and submits a rename. It checks the Game refusal, the release of the exact
  Coin reservation, and the unchanged name and balance.
- `test_character_services_delete_restore` schedules deletion, observes the
  Game-confirmed retention deadline, and restores the character to its available
  state under its original name. DELFIX-1 tracks deletion for characters that
  have never entered Game. This test runs as a strict expected failure, so a
  successful deletion and restore will fail the job until the marker is removed.

The Portal suite submits at most six logins. The optional client adds two.
The HTTPS proxy and authenticated SMTP sink use a per-run CA. Failure artifacts contain redacted logs,
masked screenshots and action-only Playwright traces, without request bodies,
DOM snapshots, raw mail, or identity configuration. Raw inputs are held in a
private temporary directory and removed by the runner's cleanup trap.

Run the pure helper checks with
`python3 -m pytest tools/qualification/full_stack/tests`.

## Character services settings

The runner exports `FULL_STACK_E2E=1` and `FULL_STACK_STORE=0`. Only this profile
adds the audited `coin-credit` seed for account A. It carries 200 test Coins and
uses product `full-stack-e2e.rename`, revision 1, with a 70-Coin reservation.
This profile's [Game command gate](../../../crates/gameplay/native-admission-source/src/character_commands.rs#L38)
enables deletion scheduling and cancellation. Until Game enables Portal rename,
the test expects `CHAR_CMD_UNSUPPORTED` and the release of the reservation.
The Game client credentials and Portal mTLS identities come from the Platform
harness report.

| Settings | Source and value |
| --- | --- |
| `OTERYN_CHARACTER_COMMANDS_V2_ENABLED` | Game `apps/game-server/src/node/config.rs`, enabled for the lane's node and operator. The commands, services and account-roster tables use separate peer certificates and the services and account-roster tables share an epoch fence. |
| `OTERYN_CHARACTER_SERVICES_ENABLED`, `OTERYN_CHARACTER_SERVICES_SCHEDULE_ENABLED`, `OTERYN_CHARACTER_SERVICES_CANCEL_ENABLED`, `OTERYN_CHARACTER_SERVICES_RENAME_ENABLED`, `OTERYN_CHARACTER_SERVICES_PROJECTION_ENABLED`, `OTERYN_CHARACTER_SERVICES_EXCHANGE_ENABLED` | Platform `deploy/oracle/CHARACTER_SERVICES.md` and `portal-rs/crates/characters/src/services/browser.rs`, all enabled. |
| `OTERYN_CHARACTER_COMMANDS_ENABLED`, `PORTAL_CHARACTER_COMMANDS_ENABLED`, `PORTAL_CHARACTER_SERVICES_EXCHANGE_ENABLED`, `PORTAL_CHARACTER_SERVICES_PROJECTION_ENABLED`, `PORTAL_GAME_RESTORE_NOTICE_ENABLED`, `OTERYN_LCFA_ENABLED` | Platform `deploy/oracle/CHARACTER_SERVICES.md` and `portal-rs/e2e/test.env`, all enabled. |
| `OTERYN_CHARACTER_SERVICES_COMMAND_AUTHORITY`, `OTERYN_CHARACTER_COMMAND_SOURCE_AUTHORITY`, `PORTAL_CHARACTER_COMMAND_SOURCE_AUTHORITY`, `PORTAL_GAME_RESTORE_NOTICE_SOURCE_AUTHORITY`, `OTERYN_LCFA_SOURCE_AUTHORITY` | Platform `portal-rs/e2e/test.env` supplies the test authority `oteryn-game-e2e`. |
| `OTERYN_CHARACTER_SERVICES_PROJECTION_AUTHORITY`, `PORTAL_CHARACTER_SERVICES_PROJECTION_AUTHORITY` | Game node validation requires a distinct service projection authority, set to `oteryn-game-e2e-services` on both sides. |
| `OTERYN_CHARACTER_SERVICES_CLOCK_UNCERTAINTY_SECONDS`, `PORTAL_CHARACTER_SERVICES_CLOCK_UNCERTAINTY_SECONDS`, `PORTAL_CHARACTER_SERVICES_FRESHNESS_SECONDS` | Platform character-services deployment contract, 5 seconds of clock uncertainty and 30 seconds of freshness. |
| `OTERYN_WALLET_ENABLED`, `OTERYN_CHARACTER_RENAME_PRODUCT_ID`, `OTERYN_CHARACTER_RENAME_PRODUCT_VERSION`, `OTERYN_CHARACTER_RENAME_PRICE` | Platform `portal-rs/crates/characters/src/services/mod.rs` requires an enabled Wallet and a positive price. Values are `true`, `full-stack-e2e.rename`, `1`, and `70`. |
| `OTERYN_ACCOUNT_CREDENTIALS` | Platform `portal-rs/crates/identity/src/navigation.rs` enables the recent-password confirmation form. |
| `PRODUCTS_ENTITLEMENTS_STORE_PURCHASE_ENABLED`, `PRODUCTS_ENTITLEMENTS_STORE_DELIVERY_ENABLED`, `OTERYN_SHOP_ENABLED`, `OTERYN_SHOP_TOP_UPS_ENABLED`, `OTERYN_SHOP_TEST_PAYMENTS_ENABLED`, `OTERYN_PAYMENTS_ENABLED`, `OTERYN_STRIPE_ENABLED` | Platform Store and payment switches, all disabled. The seed plan omits the catalogue. |

## Game PostgreSQL faults

The informational `pg_chaos` job runs nightly and on manual dispatch. Each
scenario starts a fresh Compose stack. Use the same checkout and browser
prerequisites as the Portal suite, then run
`bash tools/qualification/full_stack/docker.sh pg_chaos S2` with the same environment.
S1 restarts Game PostgreSQL with an active Portal account session. S2 terminates
Game-role backends in the project's Game PostgreSQL container during
control-socket reads. S3 drops traffic from the Game UID to that database's
private address and checks the DROP counter before restoring traffic. The probes use the Game node's Character bootstrap command. Recovery
requires a fresh Portal sign-in, the existing character, and a new Game durable
receipt. Each failure preserves redacted node logs and a Game-role
`pg_stat_activity` snapshot in `FULL_STACK_ARTIFACTS`.
S3 verifies removal of its tagged DROP rules from Game's network namespace.
The runner repeats the cleanup on exit, before destroying the namespace.
An unverified removal fails the run. The toolbox uses container-scoped
network administration.
The [control command deadline](../../../apps/game-server/src/node/serve.rs#L130)
is 30 seconds. Recovery has 36 seconds, based on the
[five-second holder window](../../../crates/gameplay/durability/src/durability/db.rs#L42)
and the [one-second maintenance cadence](../../../apps/game-server/src/node/serve.rs#L114).
