# CRV-8

```yaml
task_id: CRV-8
title: "CRV-8: small client review findings (HUD, options, local preferences and others)"
mode: IMPLEMENT
status: completed
repository: Oteryn/Oteryn-Game
base_branch: staging
branch: claude/happy-davinci-ijz3wy-crvg8
pr: null
base_sha: 026b90359f
migration: no
created_at: 2026-12-22
updated_at: 2026-12-22
owned_paths:
  - apps/client/src/bevy_shell/{audio,screenshots,game_ui}/** (not game_ui/hud_panes.rs, game_ui/hud/battle.rs, owner/options_draft.rs)
  - apps/client/src/features/{local-reference-preferences,0023-presentation,0165-hireling}/**
  - apps/client/tests/f_w23_citizenship.rs
  - apps/client/src/atomic_file.rs
  - apps/client/src/features/local-native-login/**
  - apps/client/src/bevy_shell/login/tests/resubmit.rs
  - crates/client-ui/src/**
  - docs/agents/tasks/archive/CRV-8.md
```

## Result

- HUD: floating module layout churn, taint badges, rest icons option, swapped mouse in the Skills
  menu, death report Dismiss, VIP copy result, blessing details wrap and scroll.
- Options and local preferences: skill order, options without a display greyed out, boxes without
  effect greyed out, Clear Bar applies on OK, screenshot backlog limit note, failed PvP save,
  numpad chat typing, loot click on a covered corpse, stale-writer merge, busy writer, record
  reset during a transfer, load failure message, Controls help names actions.
- Audio error recovery, achievement refusal, hireling summon, daily reward history.
- Login settings: a file held by another writer says so instead of blaming permissions, the worker
  waits 5 s for it, and the two-writer test no longer depends on disk speed.
- Not done: the text message receipt queue lives in `apps/client/src/play/**`.

## Validation

- Red (tests on the unfixed code): 24 oteryn-client lib failures, 2 oteryn-client-ui failures, and
  the busy login settings message test.
- Green at `a8db28584e`: 923 of 924 focused oteryn-client lib tests; the one failure pinned the
  removed hireling map pick and was rewritten afterwards (not run; CI runs it). oteryn-client-ui
  lib: 869 passed at `7846c7a333`.
- `f_w23_citizenship` alone: 100 of 100 passed; the CI `Elapsed` failure was not reproduced.
- The options_forget test pair: 10 of 10 parallel runs passed; no change.
- Not run: clippy, the full crate tests, and the audio device path in `0023-presentation/output.rs`.

Review fixes after `70c3512018` (not compiled or run; CI does): a plain loot click leaves a
creature, player or NPC its attack or greeting; a superseded waiting save keeps its completion;
hotkey and bar profiles merge per action; Harmony Combo is greyed out; a failed options load is
judged by the load alone; a later audio success no longer hides a failure in the same batch.
Declined: stopping the 30 s stamina query. Its reply also supplies the level read by the wheel
(`bevy_shell/game_ui/wheel.rs`), and the status text still prints the stamina.
