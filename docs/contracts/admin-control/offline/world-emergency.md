# Offline world emergency operations

Owner decision 2026-12-07, recorded in [docs PR #3841](https://github.com/Oteryn/Oteryn-Game/pull/3841).
The GameNode emergency path runs through the existing root-only `oteryn-game-ops` tool when the node is down. World maintenance uses the Game admission flag, ADM command ledger, and world-state receipt used by the running node.

The root CLI sends the retained request through the local `offline_socket`.
Keep `database.username` in the CLI configuration equal to the legacy audited
actor so previously retained requests still reconcile. The CLI does not open
that database connection for offline commands.

Run the independent executor as a socket-activated root service. Point the
socket unit's `ListenStream` at the CLI socket path and use
`Accept=yes`, `SocketMode=0600`, and `SocketUser=root`. The corresponding
template service uses `StandardInput=socket`, `StandardOutput=journal`, and
`ExecStart=/usr/bin/oteryn-game-ops --config /etc/oteryn/offline-executor.toml offline-executor`.
The executor config has its own database login and private credentials.
List trusted relocation inputs in its top-level `offline_node_configs`;
paths are matched to the request before the worker reads the node config.

Before applying the executor migration, stop new connections for the old
offline logins and drain their backends and any prepared transactions. Grant
`oteryn_game_offline_executor` and database CONNECT only to the worker
principals. As database owner, register each worker login's role OID,
deployment, and legacy actor in `game_admin_offline_executor_actors`.
Keep the worker credentials separate from CLI, runtime, and control
credentials. Verify the old login's effective grants and recover a retained
receipt through the worker before activating the socket for operators.

A current assignment anywhere in the selected World prevents a new
operation, including a Channel or Instance that has not published
readiness. End a stopped node's current registration through the existing
fenced registration command. The worker owns a one-second database
transaction budget. Cross-World work can briefly wait on the admission
relations while a trusted worker is deciding a request.

Offline commands are enabled only for test and staging deployments. During database
provisioning, the database owner assigns a deployment-specific UUIDv7 with
`ALTER DATABASE <database> SET oteryn.offline_deployment = 'staging:<deployment-id>'`
and puts the same value in the CLI and executor configs' top-level
`offline_deployment` field. Use `test:` for test databases. A missing or mismatched identity refuses
the request, including receipt recovery. Production is disabled pending a
separate owner decision and invocation acknowledgment. Retained requests from
before deployment binding cannot be reused.

```text
oteryn-game-ops --config <path> offline status --world <world-id> --reason <reason> --request <file>
oteryn-game-ops --config <path> offline world maintenance-set --world <world-id> --expected-revision <revision> --reason <reason> --request <file>
oteryn-game-ops --config <path> offline world maintenance-clear --world <world-id> --expected-revision <revision> --reason <reason> --request <file>
```

Use the revision from the status report, or `0` for an unset flag. A maintenance receipt's operation ID is the new revision. Clearing maintenance opens the world. A separately closed world stays closed and refuses the maintenance transition.

Each invocation retains its complete request in the validated operator state directory before connecting to Game. Reuse the same filename and arguments to recover the original receipt or report. The report includes the database observation time. A fresh status observation takes a new filename. Status reads the Game admission flag and records the observation in the ADM ledger. The flag, maintenance receipt, and audit commit together. `NotIssued` means the requested effect was refused before commit, `ReadFailed` means the CLI could not obtain the required state, and `IssuedUnknown` means commit acknowledgement was lost. `Committed` carries the recorded receipt or report.

## Characters and sanctions

The same `offline` command accepts these actions. Each invocation also takes
`--world`, `--reason`, and `--request` as above.

- `character kick-release --character <id> --session <id> --generation <n>`
  terminally releases the specified session after verifying its revocation
  marker. `character force-logout` takes the same selectors and can release
  a stranded session without a prior kick. Both write the ordinary admission
  lifecycle receipt and an ADM audit row in the deciding transaction. Activity
  Instance sessions must first return through the activity recovery owner so their
  exit position and pending item obligations can be settled.
- `character relocate-temple --character <id> --channel <id> --character-revision <n>
  --lease-generation <n> --write-sequence <n> --node-config <path> --bundle-digest <hex>
  --recovery-event <hex>`
  resolves the home or default temple from the pinned World bundle and verifies it
  against the catalogue published by the current Channel at activation. It updates
  the saved position while preserving vitals and rest. The Character must have
  a matching saved position and be clear of active sessions and pending placement.
  Use the current Character recovery event from the retained recovery request.
- `sanction apply --profile ban-character --character <id> --stream <id>
  --revision <n> --effective-ms <unix-ms>` commits through Game Enforcement.
  The selected World must pass the offline custody check. Account bans are
  Platform-owned and arrive through the enforcement stream.
  `mute` takes both selectors and requires `--expires-ms`,
  `--policy-revision`, and `--reason-code`. `sanction revoke` takes the same
  profile and target selectors and uses `--prior <revision>` in place of the
  effective and expiry times. A mute revoke requires the policy revision and reason code. The
  returned Enforcement receipt reports the decision, including a durable rejection.

## Roll back the executor cutover

Stop the executor socket and service and block new connections from both
offline logins. Drain their backends and resolve any prepared transactions.
Before starting the previous binary, run `psql -v ON_ERROR_STOP=1 -f
restore-legacy-world-sql.sql` against its database as the database owner. This
restores the previous checked function bodies and grants and removes the 3689
ledger row in the same transaction. Keep the executor credentials disabled.
After the SQL succeeds, restore the previous CLI configuration and re-enable
the dedicated legacy login with its `oteryn_game_offline_admin` membership and
database `CONNECT` permission. Verify a status observation and retained receipt
before reopening legacy access. Keep the rollback SQL with the release artifacts
so it remains available after a source revert.

[Rollback SQL](restore-legacy-world-sql.sql)
