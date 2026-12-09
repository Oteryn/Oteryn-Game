# Fix package

Base `5d3d301f9c8036bb981e48b2cb075c38b4fa9f8d` from `origin/staging`.

## f-c04

- Kept `crates/session/src/session_exchange.rs`. Decode the existing negotiated spell-refusal payload so a refusal completes the indexed spell exchange. `indexed_cast_releases_the_exchange_and_reconnect_preserves_the_countdown` failed with `ActorSpell(Malformed)` with the decoder change removed.
- Open in [BUGS.md](BUGS.md). The server still omits protection-zone detail from indexed cast refusals.
- Verification. The indexed cast replay and all 360 session library tests passed. `cargo check --all-targets` passed for `oteryn-session`, `oteryn-client-runtime`, and `oteryn-gameplay-dispatch`.
- All 5 new PostgreSQL cases passed on the local cluster. The refusal fixture uses a level-eligible Cure Electrification cast for the premium gate. The strike fixture initializes the already-admitted premium projection before the initial vitals snapshot. All assertions were preserved.
