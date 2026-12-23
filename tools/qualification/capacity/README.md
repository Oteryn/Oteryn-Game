# Oteryn capacity qualification on prebuilt runtimes

Runs a number of simulated players against one disposable, loopback-only stack (Platform, Gateway, one
Game channel) and reports how they got in and whether they could then move.

**A pass on a CI runner says nothing about the VPS.** The generator and the servers share one machine
there. No result of this tool is a certified capacity.

## Start modes

`CAPACITY_START_MODE` for `run_stage.sh`, `--start-mode` for `stage.py`:

| Mode | What happens | What it measures |
|---|---|---|
| `ramp` (default) | Sign-in, ticket, Gateway and Game one after another, paced | Movement with N players online. **Not** a login burst |
| `burst-full` | Everybody signs in first. One barrier then releases ticket, Gateway and Game for all players at once | The login as players see it, without the sign-in form |
| `burst-game` | Tickets and grants for all are fetched first. The driver then connects all players at one instant | Game alone, from connect to the first usable snapshot |

Both burst modes report, for all players and as p50, p95, p99 and max:

- `burst_to_grant_ready_ms` (only `burst-full`), `connect_to_in_game_ms` and `burst_to_in_game_ms`;
- how many players are in game, how many within 3000 ms, refusals by fixed code, disconnects;
- `start_spread_ms`, the time between the first and the last start, and `generator_lag_max_ms`, the
  largest lateness of either process during the logins.

"In game" means that the join returned its first complete snapshot. The dev-client API does this in one
call. The TLS connect and the moment of `ServerAccepted` are therefore **not** reported as phases of
their own.

`verdict`:

- `target_met`: at least 95% of all **requested** players in game within 3000 ms of the burst start, and
  nobody refused or disconnected. A player that failed is a miss and never missing data.
- `target_missed`: anything else.
- `invalid_generator`: spread or lag above 100 ms, or the machine was suspended during the run. The generator
  may have caused the result, so it is neither a pass nor a fail.

The process fails unless the verdict is `target_met` and the movement phase after it passed.

A burst stops early, with a fixed code, when the result could not mean anything:

| Code | Reason |
|---|---|
| `platform_admission_budget_below_players` | Platform admits fewer players per minute than requested |
| `platform_trusted_proxies_unset` | One source per player was asked for, but Platform would ignore it |
| `preparation_failed` | One player could not sign in; the code of the step is printed with it |
| `access_token_expired_before_burst` | A token has less than 30 s left. Access tokens live 1800 s |
| `grant_missing_before_burst`, `grant_too_old_for_burst` | `burst-game`: a grant is missing or older than 20 s |

## Limits it does not touch

- **Players.** Stages are 1 (smoke check), 10, 20, 50, 100, 200 and 250. Stages from 500 up fail early: one
  Game listener accepts at most 256 connections.
- **Platform admissions.** `PORTAL_NATIVE_ADMISSION_REQUESTS_PER_MINUTE` covers all players together and
  is 120 by default. The runner reads it from the running portal. Stage 200 needs a higher value: set
  `CAPACITY_PLATFORM_ADMISSIONS_PER_MINUTE` (1 to 600). It changes only this disposable stack.
- **Sign-in.** Platform limits sign-in per source address. All simulated players share one, so requests
  are paced at one per 3.3 s. Four requests per player make 13.2 s each. More than about 130 players
  cannot be prepared this way before the first access token runs out.
- `CAPACITY_SOURCE_PER_PLAYER=1` gives each player its own address (`X-Forwarded-For`, from the range
  198.18.0.0/15) and drops the pacing. It works only in the burst modes and only if the portal and the
  Gateway of this stack trust the proxy in front of them (`TRUSTED_PROXIES`, `GATEWAY_TRUSTED_PROXIES`).
  With this variable set, a capacity project trusts its own HTTPS edge and the host side of the Gateway
  port, and nothing else. The limits stay as they are.

The tool refuses every target that is not the loopback stack it was started with: the origins, the
project name and the run nonce are checked first.

## How it runs

- Game and Platform runtimes are loaded from build 50648438774, artifact 17377588665. The immutable
  inner archive SHA-256 is checked before loading, and the exact OCI source revisions after it. Docker
  engine versions can store image metadata differently and then show different local image IDs for the
  same verified archive. No public GHCR package and no new token are needed.
- That archive holds an old build, and the runner accepts only its two source revisions. It can never
  measure a later fix. To measure a new build, use `FULL_STACK_IMAGES=ghcr` with both images pinned by
  digest (`FULL_STACK_GAME_IMAGE` and `FULL_STACK_PORTAL_IMAGE`, each ending in `@sha256:...`), or run
  `full_stack/docker.sh build` here and set `CAPACITY_LOCAL_BUILD=1`, `FULL_STACK_PREBUILT=1`,
  `GAME_SOURCE_SHA` and `GAME_PLATFORM_REF`. The runner checks both revision labels.
- The only Rust target compiled here is the headless client example; neither runtime is rebuilt. Both
  databases are disposable and belong to the project.
- Provisioning uses the existing Platform and Game operator authority. Fixture bootstraps are serial,
  because Game tracks a global issuer revision floor. OAuth, roster, ticket, Gateway and session use the
  normal path. Secrets never go into command lines or published results. The cleanup removes only the
  project owned by the run.
- In a ramp, all requested players must be admitted before measurement, and the first failure ends the
  run. In a burst, all players finish or fail first; the movement phase runs only if nobody failed.
- The driver counts only accepted steps that moved the player. An open connection alone is not active
  play. This is movement, not combat or loot.
- The runner records the resource use of each container. The scheduler lag includes I/O and other work on
  the same machine, so it does not prove that the generator had room to spare. Run a stage several times
  before drawing a conclusion.
