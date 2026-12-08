# Offline world emergency operations

Owner decision 2026-12-07, recorded in [docs PR #3841](https://github.com/Oteryn/Oteryn-Game/pull/3841).
The GameNode emergency path runs through the existing root-only `oteryn-game-ops` tool when the node is down. World maintenance uses the Game admission flag, ADM command ledger, and world-state receipt used by the running node.

Configure a dedicated database login with CONNECT and membership in `oteryn_game_offline_admin`. Keep control and runtime credentials separate from this login. Its authenticated login is the operator recorded with the required reason. Pass the WorldId in `--world`. A current assignment anywhere in that World prevents a new operation, including a Channel or Instance that has not published readiness. A stopped node that still has a current registration must first have that registration ended through the existing fenced registration command.

Offline commands are enabled only for test and staging deployments. During database
provisioning, the database owner assigns a deployment-specific UUIDv7 with
`ALTER DATABASE <database> SET oteryn.offline_deployment = 'staging:<deployment-id>'`
and puts the same value in the root CLI config's top-level `offline_deployment`
field. Use `test:` for test databases. A missing or mismatched identity refuses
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
