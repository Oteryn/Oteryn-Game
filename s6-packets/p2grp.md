Reasoning effort: medium. Single agent, no subagents.

NEW TASK (this replaces your previous task; that one is finished). Grouped P2 fix batch for the S6 client lane.

Base: origin/staging 65d1e639fae34d5a8b996bcb99cc7268b753ce8d (git fetch origin staging; check it out at exactly that SHA).
Branch: claude/happy-davinci-ijz3wy-s6-p2grp, created from that base. Commit as blakinio <75369544+blakinio@users.noreply.github.com>; git push origin claude/happy-davinci-ijz3wy-s6-p2grp. No PR, no force, no other branch.
Commit trailers (last lines of the message):
Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>
Claude-Session: https://claude.ai/code/session_01H5hdvQHdD9urMiX2Fn1KLN

Every item below is a P2 review finding from the merged PRs #3553, #3554 and #3557 (all on staging).

For each item:
1. Read the named code on the base first. If staging already fixed it, or the code is gone, change nothing and report "ALREADY FIXED file:line".
2. Otherwise fix it at the root.
3. Add or extend a unit test that fails before the fix and passes after it.

Touch only the named files, their sibling test files, and the localization catalog the client uses for item 10. No wire or protocol changes: no new capability, no new proto field, no new command. If an item needs a wire change, skip it and report "NEEDS WIRE: why".

Items (paths are relative to the repo root; check both the apps/client and crates/client-ui copies where both exist):

1. crates/client-ui|apps/client features/0117-boss-encounter/input.rs:65. Pity progress is fetched for only one selection path. Fetch it on every path that selects a boss.
2. apps/client/src/features/0512-channel-switch/input.rs:101. Dismissing the picker leaves other transient locks set. Clear every lock the picker took.
3. apps/client/src/bevy_shell/game_ui/item_details/widgets.rs:257. The consent panel has no deny or revoke action. Add deny/revoke wired to the existing request, if the existing protocol already has one. If it does not, report NEEDS WIRE.
4. features/0149-raid-schedule/protocol.rs:35 (client-ui/client-runtime/apps). A finished firing is presented as proof that no raid is scheduled. A finished firing must not clear or deny the schedule.
5. features/0165-hireling/view.rs:42. The Banker card labels any placed hireling. Label only a hireling that actually has the banker job.
6. features/local-minimap/input.rs:124. The marker icon is lost in the atlas/Satellite views (Skull maps to 0). Keep the icon id through those views.
7. apps/client/src/features/0451-personal-map-marks/scene.rs:84. Comma, slash and non-ASCII UTF-8 characters in a mark caption render as '?'. Render them correctly; a test covers all three.
8. features/0224-boss-rewards/protocol.rs:20. CollectWithPage rows are missing from the Analyser history. Record them.
9. crates/client-runtime 0224-boss-rewards protocol.rs:123. A follow-up browse discards a terminal session error. Surface that error.
10. crates/client-ui 0224-boss-rewards view.rs:18. New strings bypass localization. Route them through the existing localization mechanism.
11. crates/gameplay/dispatch/src/gameplay_transport/timed_item.rs:252 (and connection/routing/timed_item.rs). Two problems:
    - The Inspect refusal special-cases the hardcoded production key oteryn:item.tibia.i6530. Derive the refusal from the item's timed-item data instead.
    - `.ok()?` on a read error drops the reply. Send a Rejected refusal instead.
    Test it in the existing dispatch lib tests, not PostgreSQL.
12. apps/client/src/features/0039-timed-item/protocol.rs. timed_repair_retry stops only when the same revision comes back, so a revision that keeps changing retries without limit. Cap it at exactly one retry.
13. Corpse-count notice (search apps/client and crates/client-ui for "corpses"). Some(0) renders "from 0 corpses". Render Some(0) like None. The test covers None, Some(0), Some(1) and Some(2) in its own #[test].
14. crates/client-ui/src/features/0182-daily-reward/protocol.rs:65. The client computes the token balance after a remote collection and shows it as current (reward_wall/widgets.rs:191; the test at reward_wall/tests/access.rs:107 asserts that computed value). Show the balance the server reported, or mark the value pending until it arrives. Update the test to assert the server value.
15. crates/client-assets/src/world.rs:164. The depot town generator skips the shard digest check (compare apps/client/build.rs:90 with window.rs:84). Verify the digest the same way.
16. apps/client/src/bevy_shell/game_ui/journal/widgets.rs:235. The tracker cleanup label says "quests", but capability 577 removes individual missions. Fix the label.
17. apps/client/src/features/0182-daily-reward/view.rs:8 with reward_wall/tests/access.rs:56,80. The test negotiates capabilities 182 and 580 without 75, then injects the capability-75 countdown straight into the outbox. Negotiate 75 in that test; also add a test that a session without 75 shows no countdown.

Rules:
- No stubs, no todo!/unimplemented!, no #[ignore], no empty match arms, no placeholder data.
- Do not loosen or delete any existing assertion.
- Do not edit .github/**, .github/repository-policy.json or tools/repository/**.

Checks before pushing:
- cargo fmt --all -- --check
- cargo clippy -p <each touched crate> --all-targets -- -D warnings
- cargo test -p <each touched crate> --lib with the relevant filters
- For apps/client, the focused tests of the touched features.
If the disk fills up, clean your own target dir and use CARGO_BUILD_JOBS=2.

Never end a turn with only a status. End only after a push or a verbatim hard blocker.

Final reply:
- branch, pushed SHA, base SHA, diff stat
- for each of the 17 items: FIXED file:line plus the test name, or ALREADY FIXED / NEEDS WIRE with the reason
- the test commands you ran and their results
- the push output
