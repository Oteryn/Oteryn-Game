# CRV-6

```yaml
task_id: CRV-6
title: "CRV-6: lit atlas binding, minimap colours, step hitch and small picture findings"
mode: IMPLEMENT
status: completed
repository: Oteryn/Oteryn-Game
base_branch: staging
branch: claude/happy-davinci-ijz3wy-crvg6
pr: 4149
base_sha: 026b90359f
migration: no
created_at: 2026-12-22
updated_at: 2026-12-22
owned_paths:
  - apps/client/src/bevy_shell/game_ui/minimap.rs
  - apps/client/src/bevy_shell/game_ui/minimap/tests.rs
  - apps/client/src/bevy_shell/mod.rs
  - apps/client/src/bevy_shell/scene.rs
  - apps/client/src/bevy_shell/scene/**
  - apps/client/src/features/0006-world-spatial-entities/**
  - apps/client/src/features/0011-world-interaction/**
  - apps/client/src/features/0017-attack/**
  - apps/client/src/features/0019-world-light/view.rs
  - apps/client/src/features/0023-presentation/**
  - apps/client/src/features/0087-pvp-expert/**
  - apps/client/src/features/0451-personal-map-marks/**
  - apps/client/src/features/0502-actor-motion/tests/play.rs
  - apps/client/src/features/local-reference-preferences/tests/graphics.rs
  - apps/client/src/features/local-world-view/**
  - apps/client/src/features/local-minimap/**
  - apps/client/src/play/tick.rs
  - apps/client/src/scene.rs
  - docs/agents/tasks/archive/CRV-6.md
```

## Result

- Lit scene: Bevy 0.20.1 binds a 2D material's texture only when it prepares the material, and does
  not order that after the image. `smooth.rs` now prepares the material again on every lit frame
  and an empty render system puts the image before the material, so an atlas that grew (also in daylight or across a login) is the one that is drawn.
- Step hitch: `World::resolve_live_map` keeps the verified appearance index and the decoded sheets
  per asset root instead of reading the pack for every map window.
  Measured in one release run over 22 windows in Thais, each step loaded the old way and the new way
  directly after each other: median 317.5 ms before, 1.8 ms after; slowest later step 363.6 ms
  before, 65.7 ms after (a floor change that shows many new sprites). The first window after login
  still takes about 290 ms. The PC was also compiling other branches (load average 7.6 to 8.9).
- Minimap: terrain colours, markers and the own-position frame use the atlas that is drawn, and
  so do the personal marks, their caption and the backdrop after a resize.

Round 2, small picture findings:

- Light: the own light stays on the player and other actors' lights glide with them; the ground no
  longer changes brightness by a whole tile per step. Night does not darken the minimap.
- Walking: the black backdrop does not scroll (it left a strip), the own typing dots stay at the own
  name, and marks, frames and badges follow a gliding actor. A tick rebuilds the scene once.
- Actors: an unknown mount leaves its rider visible. Outfit, item and glyph cells survive an
  animation phase of the map; they start afresh at half the budget or with a new base atlas.
- Typing dots stay inside the top row of the view.
- Minimap: the layer knob moves with the floor, a background import keeps ground seen while it ran,
  and an own mark under a quest mark can be edited and removed.
- Input: a repeated smart click waits for the first instead of walking away; the battle and expert
  panels say that they wait for the server; hiding actors without a vocation can be saved.
- Sound: a device without a readable name no longer blocks the chosen one.

## Open gaps

- The GPU picture was not observed. Manual check: stand in the dark or near a light, let players
  with new names or outfits come into view, and compare the map before and after.
- The client now holds a second appearance index and up to 64 decoded sheets (about 37 MiB) next to
  the ones of `PresentationCache`. A window that needs more than 64 sheets decodes some again.

## Validation

- Red run on `ae2a96f2bb` (tests only): 4 failed, 1 passed, as intended.
- Green run on `82bffc3e65`: 108 focused client tests passed, 0 failed (`bevy-shell`; the filters
  `atlas_growth_tests minimap_ live_map:: scene::`), and the release timing passed. The digest of
  the drawn data over the 22 windows equals the one from the old code.
- Round 2 red run on `524ff7f4b3` (tests only): 19 failed, 184 passed, as intended.
- The round 2 fixes were never compiled or run: the PC queue ended before their turn, and the pull
  request CI is their first build. The tests for the preparation order and for a nameless sound
  device came with the fixes, so they have no red run either.
- Round 3 answers the independent review of `5270a96c36` (own light on a predicted step, the ordering
  test, type aliases, cells cleared or seen again during an import). It was not compiled or run
  locally either; the CI of PR #4149 is its first build.
- The test `walking_projection_keeps_touch_controls_fixed_and_moves_world_quads` had pinned the
  scrolling backdrop; it now requires a fixed backdrop and a scrolling actor.
- Clippy and the full tests run once on all merged branches, by the coordinator.

## Review and merge

Self-review done; the Codex review and the merge are with the coordinator.
