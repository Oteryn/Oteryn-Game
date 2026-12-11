# Full-stack end-to-end qualification

FSE2E-1 exercises the browser against the real Platform portal, worker, gateway,
admission listener and a disposable PostgreSQL 18.6 database. It uses the shared
Game Platform lifecycle and leaves Store purchases off. It builds and verifies
the Game artifacts in Actions for later stack suites. The portal suite needs no
running Game node or Game database.

The workflow is informational. It runs nightly, on manual dispatch, and on
pull requests carrying the `full-stack-e2e` label. Manual runs can choose a
Platform branch, tag or full commit SHA. The default is Platform `main`. The
job summary records both the resolved SHA and the unchanged node-boot pin.

## Run locally

The local run requires Docker, OpenSSL, Node 22+, Python 3.12 and a Platform checkout.

```sh
python3 -m pip install -r tools/qualification/full_stack/requirements.txt
python3 -m playwright install --with-deps chromium
PLATFORM_SOURCE=/absolute/path/to/Oteryn-Platform \
  bash tools/qualification/full_stack/run.sh portal
```

The shared lifecycle builds `oteryn-portal` using Rust 1.100.1. To reuse a
binary built from the same checkout, set `FULL_STACK_PORTAL_BINARY` and,
optionally, its expected `FULL_STACK_PORTAL_SHA256`. `GAME_PLATFORM_REF`
defaults to the provided checkout's HEAD and can pin the expected revision.
The runner uses loopback ports 15436, 18080, 18090, 18091, 18100, 18443, 18465
and 18543. Set `FULL_STACK_ARTIFACTS` to choose the failure output directory.

## Browser coverage and evidence

- `test_account_create` submits the registration and consent forms, receives
  the real worker email through Platform's test SMTP sink, confirms the link,
  and signs in with the verified account. The disposable database enables
  Platform's signup policy and primes one offline password-range response,
  matching Platform's own browser fixture.
- `test_login_logout` signs in as seeded account A, opens its private overview,
  signs out, and checks that the overview sends it back to login.
- `test_store_off` checks the signed-in portal navigation for a Store entry and
  requires any entry to resolve to a refused route. It also checks that the
  Store purchase endpoint returns 503 to the Store-specific mTLS identity.

Each run submits at most three logins. HTTPS and authenticated SMTP terminate
on loopback using an ephemeral CA. Failure artifacts contain redacted logs,
masked screenshots and action-only Playwright traces, without request bodies,
DOM snapshots, raw mail, or identity configuration. Raw inputs are held in a
private temporary directory and removed by the runner's cleanup trap.

Run the pure helper checks with
`python3 -m pytest tools/qualification/full_stack/tests`.
