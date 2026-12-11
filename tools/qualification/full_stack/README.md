# Full-stack end-to-end qualification

The portal suite exercises the real Platform portal, worker, gateway, and
admission listener, then starts a Game node for the character services journey.
Each side uses its own disposable PostgreSQL 18.6 database. The lane uses the
shared Platform lifecycle, the verified Game artifacts and the ordinary Game
operator commands. Store and payment providers are disabled.

The workflow is informational. It runs nightly, on manual dispatch, and on
pull requests carrying the `full-stack-e2e` label. Manual runs can choose a
Platform branch, tag or full commit SHA. The default is Platform `main`. The
job summary records both the resolved SHA and the unchanged node-boot pin.

## Run locally

The local run requires Docker, OpenSSL, Node 22+, Python 3.12, a Platform checkout,
and passwordless `sudo` to run Game operations and create a disposable node user.
Pass the unpacked `default` prebuilt bundle for the current Game checkout.

```sh
python3 -m pip install -r tools/qualification/full_stack/requirements.txt
python3 -m playwright install --with-deps chromium
PLATFORM_SOURCE=/absolute/path/to/Oteryn-Platform \
  FULL_STACK_GAME_PREBUILT_DIR=/absolute/path/to/game-bundles \
  bash tools/qualification/full_stack/run.sh portal
```

The shared lifecycle builds `oteryn-portal` using Rust 1.100.1. To reuse a
binary built from the same checkout, set `FULL_STACK_PORTAL_BINARY` and,
optionally, its expected `FULL_STACK_PORTAL_SHA256`. `GAME_PLATFORM_REF`
defaults to the provided checkout's HEAD and can pin the expected revision.
The runner uses loopback ports 15433, 15436, 17181, 18080, 18090, 18091, 18100,
18443, 18465 and 18543. Set `FULL_STACK_ARTIFACTS` to choose the failure output directory.

## Browser coverage and evidence

- `test_account_create` submits the registration and consent forms, receives
  the real worker email through Platform's test SMTP sink, confirms the link,
  and signs in with the verified account. The disposable database enables
  Platform's signup policy and primes one offline password-range response,
  matching Platform's own browser fixture.
- `test_login_logout` signs in as seeded account A, opens its private overview,
  signs out, and checks that the overview sends it back to login.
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

Each run submits at most five logins. HTTPS and authenticated SMTP terminate
on loopback using an ephemeral CA. Failure artifacts contain redacted logs,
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
scenario starts a fresh disposable stack. Use the same checkout, prebuilt and
browser prerequisites as the portal suite, then run
`bash tools/qualification/full_stack/run.sh pg_chaos S2` with the same environment.
S1 restarts Game PostgreSQL with an active Portal account session. S2 terminates
Game-role backends during control-socket reads. S3 drops Game-user packets to
the published Game PostgreSQL port and checks the DROP counter before restoring
traffic. The probes use the Game node's Character bootstrap command. Recovery
requires a fresh Portal sign-in, the existing character, and a new Game durable
receipt. Each failure preserves redacted node logs and a Game-role
`pg_stat_activity` snapshot in `FULL_STACK_ARTIFACTS`.
S3 verifies removal of its tagged DROP rules before teardown. If removal
cannot be verified, the run fails and reserves the disposable Game user ID.
The [control command deadline](../../../apps/game-server/src/node/serve.rs#L130)
is 30 seconds. Recovery has 36 seconds, based on the
[five-second holder window](../../../crates/gameplay/durability/src/durability/db.rs#L42)
and the [one-second maintenance cadence](../../../apps/game-server/src/node/serve.rs#L114).
