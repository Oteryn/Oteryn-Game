# Offline world emergency operations

Owner decision 2026-12-07, recorded in [docs PR #3841](https://github.com/Oteryn/Oteryn-Game/pull/3841).
The GameNode emergency path runs through the existing root-only `oteryn-game-ops` tool when the node is down. World maintenance uses the Game admission flag, ADM command ledger, and world-state receipt used by the running node.

The configured database login needs its usual `oteryn_game_control` membership and an explicit grant of `oteryn_game_offline_admin`. Its authenticated login is the operator recorded with the required reason. Pass the WorldId in `--world`. A current assignment anywhere in that World prevents a new operation, including a Channel or Instance that has not published readiness. A stopped node that still has a current registration must first have that registration ended through the existing fenced registration command.

```text
oteryn-game-ops --config <path> offline status --world <world-id> --reason <reason> --request <file>
oteryn-game-ops --config <path> offline world maintenance-set --world <world-id> --expected-revision <revision> --reason <reason> --request <file>
oteryn-game-ops --config <path> offline world maintenance-clear --world <world-id> --expected-revision <revision> --reason <reason> --request <file>
```

Use the revision from the status report, or `0` for an unset flag. A maintenance receipt's operation ID is the new revision. Clearing maintenance opens the world. A separately closed world stays closed and refuses the maintenance transition.

Each invocation retains its complete request in the validated operator state directory before connecting to Game. Reuse the same filename and arguments to recover the original receipt or report. The report includes the database observation time. A fresh status observation takes a new filename. Status reads the Game admission flag and records the observation in the ADM ledger. The flag, maintenance receipt, and audit commit together. `NotIssued` means the requested effect was refused before commit, `ReadFailed` means the CLI could not obtain the required state, and `IssuedUnknown` means commit acknowledgement was lost. `Committed` carries the recorded receipt or report.
