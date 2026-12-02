# Local native login qualification

The harness runs the pinned portal-rs E2E producer, its Gateway, and a real Game node backed by TLS PostgreSQL 18.6. The pin is `qualification.platform_commit` in `docs/contracts/CROSS_REPOSITORY_CONTRACT_LOCK.json`.

From the Game checkout:

```bash
pin="$(python3 tools/qualification/node_boot/platform_pin.py)"
git clone https://github.com/Oteryn/Oteryn-Platform _platform
git -C _platform checkout --detach "$pin"
tools/qualification/login_local/run.sh
```

Use `PLATFORM_SOURCE` for an existing Platform checkout at that exact revision. The harness requires Docker, passwordless `sudo`, Python 3.10+, Node 22+, npm, OpenSSL, and the pinned Rust toolchains for Game and Platform. The interactive client requires a browser. Game defaults to the host toolchain when available. `LOGIN_LOCAL_RUST=host` selects it explicitly. `LOGIN_LOCAL_RUST=container` runs the Game binaries in the pinned Rust container and requires `LOGIN_LOCAL_RUN_CLIENT=0`. Platform uses host Rust in either mode.

All listeners are on loopback. The portal public, internal mTLS, native admission, and Gateway ports default to 18080, 18543, 18091, and 18090. Override them with `PORTAL_E2E_HTTP_PORT`, `PORTAL_E2E_INTERNAL_PORT`, `PORTAL_E2E_ADMISSION_PORT`, and `PORTAL_E2E_GATEWAY_PORT`. Game listens on `LOGIN_LOCAL_GAME_PORT` (17281) and uses `LOGIN_LOCAL_PG_PORT` (15533). For Platform, the harness starts a fresh `postgres:18.6` container on a Docker-assigned loopback port. To supply an admin URL, use a disposable local PostgreSQL 18.6 server and disable shell tracing before exporting `PORTAL_E2E_ADMIN_DATABASE_URL`. The upstream harness drops its per-run database on shutdown.

## Start and stop

```bash
tools/qualification/login_local/run.sh up
# From another terminal with the same environment:
tools/qualification/login_local/run.sh down
```

`up` holds after activation, the bootstrap receipt check, and Platform projection acceptance. It prints the public `OTERYN_*` client variables and the path to the mode-0600 `client.env`. The seeded test credentials appear on a comment line in that file. `LOGIN_LOCAL_CLIENT_ENV` copies the file to a specified path. Use the printed gameplay certificate as `OTERYN_DEV_ROOT`. From WSL, use `LOGIN_LOCAL_DEV_ROOT_WINDOWS` to copy the public certificate to a Windows-readable path if needed.

`down` signals the supervisor and waits for Game, Platform, and their database containers to shut down. The per-run working and secret directories are removed. Use the same `LOGIN_LOCAL_STATE_DIR` in both terminals when overriding the default state directory. A custom client environment or certificate copied outside the run directory is caller-owned.

## Qualification results

- `READY` means bootstrap and projection succeeded. Use `LOGIN_LOCAL_RUN_CLIENT=0` to stop at this point.
- `ADMITTED` means the shipping client exercised browser OAuth and the Gateway, and Game stored a fresh admission receipt bound to this run's account, character, world and channel.
- `PASS` also requires a walk. Set `LOGIN_LOCAL_HOLD=1` and use the desktop client to join and take a step. After observing the step result, write the printed run ID to the attestation path. The harness checks the admission receipt before accepting the attestation. Set `LOGIN_LOCAL_WALKED_ATTEST_FILE` to override that path.
- `LOGIN_LOCAL_KEEP=1` retains a no-argument run for inspection. Run `down` to dispose of the stack and its working directory.
- `LOGIN_LOCAL_WORLD_BUNDLE=1` activates the pinned full World Bundle and initializes its reset calendar. The default uses the qualification entry room.

The smoke workflow runs `up`, checks the bootstrap receipt and projection, and runs `down`. The desktop walk uses the operator attestation above. The workflow uploads selected diagnostic fields on failure.
