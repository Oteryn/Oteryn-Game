# CRV-7

```yaml
task_id: CRV-7
title: "CRV-7: small client review findings (Cyclopedia, analyser, bestiary, forge, team finder)"
mode: IMPLEMENT
status: completed
repository: Oteryn/Oteryn-Game
base_branch: staging
branch: claude/happy-davinci-ijz3wy-crvg7
pr: null
base_sha: 026b90359f
migration: no
created_at: 2026-12-22
updated_at: 2026-12-22
owned_paths:
  - apps/client/src/bevy_shell/game_ui/** (the listed windows)
  - apps/client/src/features/{0010-analyser,0016-quest-log,0067-bestiary-charm-progression,0152-item-forge,0170-arena,0232-team-finder-members}/**
  - crates/client-ui/src/features/{0010-analyser,0067-bestiary-charm-progression,0068-imbue,0152-item-forge,0170-arena,0199-cyclopedia-character}/**
  - crates/client-ui/src/components/localization/locales/**
  - docs/agents/tasks/archive/CRV-7.md
```

## Result

- Cyclopedia: footer wraps; tab strip and rows keep their scroll position per tab and page; Refresh
  keeps the gallery page and source; a short history page offers no next page; the holdings search
  is length limited; refused search and price input say why; the level filter rereads the level.
- Team finder: a level that is not a number says so.
- Analyser, arena, task board: window feedback stays out of saved reports; damage type shares are of
  damage dealt; records are labelled as highest hit and heal; the Kill Tracker window sets goals and
  reads hunting tasks; a click during the automatic Drome poll is sent after it; a weekly delivery
  asks first; the fight list is not paged while a page loads.
- Bestiary and Bosstiary: a boss slot removal asks first; a restored window reads its catalogue; a
  refused name read or search page is asked for at most twice; scroll, typed search and the first
  progress query survive a rebuild or a busy owner.
- Forge, imbuing, quest log: a late conversion reply rereads the items; a failed list read keeps the
  pair quote; a history reply keeps the outcome; tabs switch during an unresolved attempt; the
  imbuement tracker keeps its scroll position and equipment timers; a quest reply clears busy.

## Open gaps

- Skipped: `cyclopedia.rs` rebuild (size M), `0010-analyser/state/party.rs` (unmerged branch), the
  `play/mailbox` analyser, forge and activity scope lines, and the server minor charm line.

## Validation

To be filled after the final run.

## Review and merge

Self-review done; the Codex review and the merge are with the coordinator.
