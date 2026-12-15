# Native client qualification

Use a running Game and Platform test stack with a seeded account and character. The Platform native login settings include `PORTAL_OAUTH_CONFIG`, `GATEWAY_NATIVE_LOGIN_ENABLED`, `GAME_AUTH_NATIVE_EVIDENCE_ENABLED`, and `PORTAL_NATIVE_PROTOCOL3_ENABLED`. Register `oteryn-game-client-staging` with `http://127.0.0.1/callback` so Platform accepts the client's OS-assigned loopback port. [Platform PR #2185](https://github.com/Oteryn/Oteryn-Platform/pull/2185)

Build the qualification client and install Playwright with Chromium. On Linux, make Xvfb and Mesa's lavapipe Vulkan driver available.

```sh
cargo build --locked --release -p oteryn-client --features bevy-shell,e2e-automation
python3 -m pip install playwright
python3 -m playwright install chromium
```

Set `OTERYN_PLATFORM_URL`, `OTERYN_GATEWAY_URL`, `OTERYN_DEV_ROOT`, and `OTERYN_ASSET_DIR` for that stack. Set `OTERYN_WORLD` and `OTERYN_CHANNEL` to pick a route when the directory offers multiple routes. Set `OTERYN_CHARACTER_ID` to preselect the seeded character. Supply `FSE2E_ACCOUNT_EMAIL` and `FSE2E_ACCOUNT_PASSWORD` through the runner's environment.

From the repository root, run

```sh
export OTERYN_OAUTH_CLIENT_ID=oteryn-game-client-staging
export BROWSER="$PWD/tools/qualification/full_stack/client/browser_shim.py"
export OTERYN_CLIENT_SCENARIO="$PWD/tools/qualification/full_stack/client/login.scenario.toml"
export OTERYN_CLIENT_EVENT_LOG="$PWD/client-events.jsonl"
profile="$(mktemp -d)"
XDG_CONFIG_HOME="$profile" WGPU_BACKEND=vulkan xvfb-run -a \
  target/release/oteryn-client --ui-assets "$PWD/apps/client/installer/ui-assets"
```

The sample stops after native admission. Append `await_snapshot` to wait for the desktop view to install the committed snapshot, optionally `move_one_tile` to send single steps (north, east, south, west, each after the server answered the previous one) until a server step reply is accepted and moved, then `logout` to wait for the server-confirmed logout. Each step declares its own positive `timeout_seconds`. TOML scenarios use `[[steps]]` tables with `kind` and `timeout_seconds`. JSON scenarios use a `steps` array with the same fields. Use `steps = []` for a login-screen smoke run.

The exit code reflects scenario success or failure. Save the JSON-lines event log alongside the client and server logs. The event log records milestone names, step outcomes, and failure categories.
