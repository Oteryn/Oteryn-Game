# CRV-11

```yaml
task_id: CRV-11
title: "CRV-11 group 11: one owner for every request a refused logout stops"
mode: IMPLEMENT
status: completed
repository: Oteryn/Oteryn-Game
base_branch: staging
branch: claude/happy-davinci-ijz3wy-crvg11
pr: null
base_sha: 6f97a2c9b5241f45d979a061dbc17b0c933a6468
migration: no
created_at: 2026-12-22
updated_at: 2026-12-22
owned_paths:
  - crates/session/src/**
  - crates/client-runtime/src/**
  - crates/client-ui/src/**
  - apps/client/src/**
  - docs/contracts/protocol-oteryn/v1/registry/capabilities/0025-appearance-v1.json
  - docs/agents/tasks/archive/CRV-11.md
```

## Result

- A reply already on its way when the player asks to log out is delivered. The fence stops only the
  next first write, because the server can still refuse the logout.
- Every command that never reached the server settles its own request in one place,
  `play/mailbox/logout/unsent.rs`. The match over the command type has no wildcard, so a new command
  does not compile until it is settled. A command that was certainly not sent says "Not sent. Try
  again."; one that may have reached the server says "Outcome unknown. Refresh to check." and is
  never sent again.
- One route table, `play/session_loop/routes.rs`, says which panel owns a raw command. The reply and
  the dropped command both follow it.
- A refused logout keeps confirmed data: catalogues, blessings, the map, charms, the imbuement quote,
  market filters and Quick Loot rows. It clears only what was waiting.
- Automatic refreshes that were dropped are asked again, and a panel opened while the logout was
  pending is read after the refusal.
- A click that waits behind another request (tracker, arena) is dropped with the refusal and is not
  sent later.
- A walk that waits cancels the chase once, not on every tick. A step that was not sent is drawn at
  its origin again.
- A map resync keeps the pushed rescue pair and the code of a server error.
- Contract 0025: a supplied item dictionary must contain the item of an item look.

## Changed existing tests

These tests pinned the old behaviour or a state that the session loop cannot reach.

- `late_prey_refresh_does_not_replace_the_panel` is now `a_late_prey_refresh_fills_the_panel`: the
  reply was on its way, so it is delivered.
- `held_paid_imbue_result_is_visible_after_logout_refusal`: the confirmed quote stays.
- `gift_of_life_chat_namespace_and_session_end_fence_status`: a refused logout is not a session end;
  the status read still counts after it.
- `f_read_preserves_registry_owned_cleanup_slots`: it marked panels without any request; now only the
  panel of the registered read is marked. The assertions are unchanged.
- `a_death_after_a_refused_logout_can_be_acknowledged`: it took a query from the queue and never
  answered it; now the query is answered or interrupted.

- The `63 market` row of `routes.rs` asked for a book without an item, so it could never send a
  request. The row now selects an item first; its assertions are unchanged.

## Follow-up of the independent review

A worker command can read again after its change was answered. A logout that stops this read no
longer locks the panel and no longer turns the answered change into an unknown outcome.

- Market list and book (`a_market_refresh_the_logout_stopped_frees_the_market`).
- Guild change (`an_accepted_guild_change_keeps_its_result`) and guild message
  (`a_saved_guild_message_is_not_offered_again`).
- Prey (`an_accepted_prey_change_asks_for_the_current_state`) and boss rewards
  (`a_boss_reward_collection_keeps_its_receipt`).
- Forge preview after a map use (`forge_world_open_frees_the_preview_a_logout_stopped`).

## Open gaps

- An activity change during a map resync can still end the session
  (`crates/session/src/replacement_snapshot.rs`). The map answer must first accept a scope change and
  retire the command that waits, which needs its own transfer fixture.
- A channel or instance change still clears the hunt session and an unresolved forge retry
  (`apps/client/src/play/mailbox.rs`, `reset_scope_state`). A refused logout does not.
- The arena fields `queued` and `polling` exist only on the CRV-7 branch. `ArenaPanel::request_dropped`
  must clear both when the branches are merged.

## Validation

- No test of this change was run, red or green, and nothing was compiled. The PC run was queued and
  never started; the owner moved the package to GitHub CI. The first CI run of the package is the
  first compile and the first test run of this branch.
- By reading: every field path, method and type used by the new code and tests was checked against
  its definition, and every existing test that asks for a logout was checked against the new rules.
- `cargo fmt --all --check`, `git diff --check`, `python3 tools/agents/validate_governance.py`, the
  registry fragment checks and `tools/contracts/tests/test_registry_fragments.py` pass.

## Review and merge

- The coordinator merges this branch into the client fix package and opens the one PR for it.
