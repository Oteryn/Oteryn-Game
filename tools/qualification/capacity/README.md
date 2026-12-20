# Oteryn capacity qualification on prebuilt runtimes

The pilot branch normally starts an isolated **10-player, one-channel movement** run. Its checked-in stage may temporarily be 1 for an admission diagnostic, which is not a capacity measurement.
The optional one-player stage is a smoke check. The stage choices are 10,
20, 50, 100 and 250 on the pinned build. Requests for 500, 750, 1000, 1250 or 1500 fail early because the exact Game listener hard limit is 256 sockets. A newly added manual workflow
is dispatchable through the Actions UI only once GitHub recognizes it on the
default branch; the pilot has an isolated push trigger so that it does not
require landing anything on main or staging.

- Game and Platform runtimes are loaded from build 50648438774, artifact
  17377588665. Before using them, verify the immutable inner archive SHA-256 and exact OCI source revisions
  after loading. Docker engine versions can reserialize image metadata and
  expose different local image IDs for the same verified archive.
  This does not require making GHCR public or obtaining a new PAT.
- The only Rust target compiled here is the headless client example; neither
  runtime is rebuilt. Both databases are disposable and project-scoped.
- Provisioning uses the existing Platform and Game operator authority.
  Fixture bootstraps are serial because Game tracks a global issuer revision
  floor. OAuth, character roster, ticket, Gateway and session use the normal path.
  All network URLs must be loopback fixture endpoints. Secrets never go
  into command lines or published results. The cleanup trap only tears
  down the nonce-owned project via the existing full-stack runner.
- All requested players must be admitted before measurement. The driver
  services liveness before that barrier and counts only accepted/moved
  server step receipts. It does not claim that a connection is active play.
- Identity login requests are paced at one budgeted request per 3.3
  seconds; existing rate limits remain active. This is not a login-burst
  benchmark. With four requests per player, 1500 admissions alone take
  about 5.5 hours, plus bootstrap and measurement. This highest stage is
  not guaranteed to fit a standard hosted job; use a runner with enough
  time while retaining the same policy, or report a setup/time limit.
- Admitted count, minimum sustained cohort, accepted actions and latency,
  server movement pacing, failures, disconnects, and co-located scheduler
  lag are exported separately. The runner captures per-container resource
  usage. The client scheduler lag includes I/O and co-location; these
  results do not independently establish generator headroom. Do not equate
  pilot success with a capacity certification or with live VPS performance.
- This is movement first, not combat/loot capacity. Provisioning time and
  login failures are not gameplay throughput. Run the same stage multiple
  times and calibrate load generation separately before purchasing hardware.
