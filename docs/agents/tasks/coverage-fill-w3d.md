# Wave 3 coverage fill (w3d)

## S03 guild bank and war

- `crates/gameplay/dispatch/src/gameplay_transport/guild_bank.rs:188` at `cb75fecacb0fce140a1d111804f3f0ad32fe6ff5`. Expected a committed withdrawal with a lost acknowledgement to reconcile its ordinal and replay the durable reply. PostgreSQL committed command 68, ordinal 4, but the original reservation remained non-resumable. Fix `2d6ecbdf58a0acd98b6de436efeaa62300ea3882` and `ed94ed224c6ff5a3bb76edfee20ff16b0cff9dc5`.
- `apps/client/src/features/0055-guild-bank/protocol.rs:88` at `cb75fecacb0fce140a1d111804f3f0ad32fe6ff5`. Expected a transport refusal while refreshing the same guild to preserve the confirmed ledger page. The panel showed an empty summary instead of personal balance 20,000, guild balance 19,000, and the previously displayed ledger entries. Fix `9892028629239eddca5d4ecfc8dac73550b31bf1`.

### Existing verification failure

- `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/guild_bank.rs:757`. The existing case expects a stale connection to close before its bank intent receives a reply. The exchange returns a command result. The same assertion fails with the bank implementation from the pinned base and with the receipt fix applied.

### Verification

- Verified locally (non-dispatch) `recorded_settlement_and_ledger_pages_match_guild_panels_and_refusals_keep_the_view` failed at `apps/client/tests/f_s03_client_replay.rs:257` because the confirmed summary was empty. It passed with `ec8f17b51`.
- Unverified, needs CI. The dispatch build stopped before the lost withdrawal acknowledgement case ran. Run the case with the isolated receipt fix reverted, then on the candidate head. The expected proof is one durable debit and the replayed original response.

## S07 beds

- **NOT FIXED** `crates/gameplay/dispatch/src/gameplay_transport/connection/serve/house_hireling/mod.rs:707` and `crates/gameplay/dispatch/src/gameplay_transport/connection/serve/house_hireling/map.rs:14`. Revoking House access after the bed skill modal opens should return an empty `Rejected` result and preserve the active session and reservation. PostgreSQL reproduced `early eof` before the bed answer reply. Keeping the connection alive requires handling access loss in the shared House map refresh, outside S07. The unchanged reproducer is `served_bed_modal_rechecks_acl_at_answer_time` from `247359145`.

## S09 logout and inactivity

- `crates/gameplay/dispatch/src/gameplay_transport/connection/serve/inbound.rs:272` — Expected idle logout to return `Busy` while the durability holder was checked out, keep the session active, and retry with the original warning and deadline. The probe timed out after two seconds and the peer received `unexpected end of file`. Fix commit `b791a160b8ef1335f45a0b7d42ec357673e285df` defers idle release when the durability holder is busy.

Kept the staging holder-exhaustion fix from `1a1e671f4`. The staged logout path gives the PvP holder checkout a 1 s retry budget and returns `Busy` before the outer deadline. The new idle-path assertions still need CI.
