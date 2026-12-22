# CRV-6

```yaml
task_id: CRV-6
title: "CRV-6: lit atlas binding, minimap colours and the hitch on every step"
mode: IMPLEMENT
status: completed
repository: Oteryn/Oteryn-Game
base_branch: staging
branch: claude/happy-davinci-ijz3wy-crvg6
pr: null
base_sha: 026b90359f
migration: no
created_at: 2026-12-22
updated_at: 2026-12-22
owned_paths:
  - apps/client/src/bevy_shell/scene/**
  - apps/client/src/features/local-world-view/**
  - apps/client/src/features/local-minimap/**
  - docs/agents/tasks/archive/CRV-6.md
```

## Result

- Lit scene: Bevy 0.20.1 binds a 2D material's texture only when it prepares the material, and does
  not order that after the image. `smooth.rs` now prepares the material again on every lit frame,
  so an atlas that grew (also in daylight or across a login) is the one that is drawn.
- Step hitch: `World::resolve_live_map` keeps the verified appearance index and the decoded sheets
  per asset root instead of reading the pack for every map window.
  Measured in one release run over 22 windows in Thais, each step loaded the old way and the new way
  directly after each other: median 317.5 ms before, 1.8 ms after; slowest later step 363.6 ms
  before, 65.7 ms after (a floor change that shows many new sprites). The first window after login
  still takes about 290 ms. The PC was also compiling other branches (load average 7.6 to 8.9).
- Minimap: terrain colours, markers and the own-position frame use the atlas that is drawn.

## Open gaps

- `apps/client/src/features/0451-personal-map-marks/scene.rs` (marks and caption) and
  `Scene::set_tile_px` in `apps/client/src/scene.rs` still take UVs from the base atlas.
- The GPU picture was not observed. Manual check: stand in the dark or near a light, let players
  with new names or outfits come into view, and compare the map before and after.
- The client now holds a second appearance index and up to 64 decoded sheets (about 37 MiB) next to
  the ones of `PresentationCache`. A window that needs more than 64 sheets decodes some again.

## Validation

- Red run on `ae2a96f2bb` (tests only): 4 failed, 1 passed, as intended.
- Green run on `82bffc3e65`: 108 focused client tests passed, 0 failed (`bevy-shell`; the filters
  `atlas_growth_tests minimap_ live_map:: scene::`), and the release timing passed. The digest of
  the drawn data over the 22 windows equals the one from the old code.
- The final head only removes the temporary timing test and adds this record; it was not built.
- Clippy and the full tests run once on all merged branches, by the coordinator.

## Review and merge

Self-review done; the Codex review and the merge are with the coordinator.
