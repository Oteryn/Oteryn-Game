# Game Admin mutation prerequisites

## Commit-time authority

ACCEPTED for test, pre-production and staging. A deployment starts at revision
zero. New mutation owners use the strict API with an authenticated ADM command
and the exact targets they resolved under their domain locks. Each target
contains the signed selectors, with additional resolved scope fields where
applicable. World and Channel are separate fields. Legacy ADM-01 executors
enforce the fence after the first Game authority snapshot is installed.

Game control installs a snapshot using
`game_admin_replace_effect_authority(environment, revision, grants)`.
Revisions advance monotonically and bind a database to one environment.
Each grant has the closed shape
`{admin_id, operation, version, permission, target}`. Its target must equal
the owner's resolved target. Replace the snapshot without a grant to revoke
that grant. An empty snapshot revokes every grant. Platform sends signed
requests through the existing channel. Game control provisions the Game
authority snapshot.

The effect transaction holds a shared lock on the authority revision until
commit. Snapshot replacement takes the conflicting lock, so a revocation
ordered first denies the effect. The decision records the revision, requester,
approver, permission and resolved targets with the effect and its receipt.
Database time controls expiry, including a deferred commit check. A missing
snapshot or missing grant returns `ADM_FORBIDDEN`. An elapsed deadline returns
`ADM_EXPIRED`. These refusals are terminal for that execution attempt.

R4 execution requires both actors to have the current operation grant for each
resolved target. The R4 approval profile additionally binds the signed evidence
to the execution intent and preview.

ready: authorize_effect at crates/gameplay/durability/src/admin_effects.rs:15

## Commands, attempts and owner epochs

In the activated profile, the agent reserves a delivery in the same Game
transaction that journals it. The command fixes the issuer, logical operation
ID, canonical command digest and route. The attempt retains the exact signed
envelope, request ID, claimant and epoch. An exact registration replay is
idempotent. Reusing the command with different intent or reusing a request ID
with different signed bytes returns `ADM_IDEMPOTENCY_CONFLICT`.

Game control advances the owner using
`game_admin_set_effect_owner(route, agent_id, epoch)`. The route is
`world/<signed World UUID>` or `global` for commands without a signed World.
The durable effect owner locks and checks the original delivery at execution
and writes its receipt with the effect. A stale owner receives
`ADM_AGENT_SUPERSEDED`. A recorded attempt is read-only. Platform still
dispatches a command once.

ready: register_effect_attempt, lock_effect_attempt, record_effect_attempt at crates/gameplay/durability/src/admin_effects.rs:77
