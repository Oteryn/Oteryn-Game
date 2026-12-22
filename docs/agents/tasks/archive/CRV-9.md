# CRV-9

```yaml
task_id: CRV-9
title: "CRV-9: fix the small market, trade, stash and NPC shop findings of the client review"
mode: IMPLEMENT
status: completed
repository: Oteryn/Oteryn-Game
base_branch: staging
branch: claude/happy-davinci-ijz3wy-crvg9
pr: null
base_sha: cada44713e321dee2549c6d25456c6168c437ea0
migration: no
created_at: 2026-12-22
updated_at: 2026-12-22
owned_paths:
  - apps/client/src/bevy_shell/game_ui/market/**
  - apps/client/src/bevy_shell/game_ui/stash.rs
  - apps/client/src/bevy_shell/game_ui/stash/**
  - apps/client/src/bevy_shell/game_ui/trade.rs
  - apps/client/src/bevy_shell/game_ui/trade/**
  - apps/client/src/features/0062-stash/**
  - apps/client/src/features/0063-market/**
  - apps/client/src/features/0081-npc-shop/**
  - crates/client-ui/src/components/localization/locales/**
  - crates/client-ui/src/features/0060-player-trade/**
  - crates/client-ui/src/features/0063-market/**
  - crates/client-ui/src/features/0081-npc-shop/**
  - crates/client-ui/src/features/0590-player-trade-artwork/**
  - docs/agents/tasks/archive/CRV-9.md
```

## Result

- Market: Current Offers and Details open the item book from My Offers and History; a selected
  offer and typed quantity follow only the unchanged offer; a purchase confirmation stays while
  the quoted offer is listed unchanged; unusable filters are reported; "my level/vocation" waits
  for a pending read; the gold balance is dropped after a confirmed trade; the page number changes
  only with its reply; a failed weapon lookup is retried on the next filter use; the forge-tier
  filter survives an activity reset; an unavailable first coin confirmation no longer blocks
  reviews; the single-price range bar stays visible.
- Stash: a refused refresh after a container stow is not repeated; an unrelated update keeps the
  amount dialog and row menu.
- Trade: another partner cannot be chosen during an active trade; picker rows show artwork.
- NPC shop: a trade that is not sent no longer stays "Trade pending".

## Open gaps

- A coin trade does not drop the shown gold balance.
- The activity reset still clears `coins.pending` (finding F02 P1-1, another task).

## Validation

- `cargo fmt --all --check`, `git diff --check`, governance validation and locale key equality: pass.
- The new tests were never run, neither red nor green: by owner decision the PC run was ended
  while queued and testing moved to GitHub CI on the combined CRV PR.

## Review and merge

An independent review of `ff7cb50ab3` found no P0 or P1; its four P2 findings are fixed with tests (not
run yet; CI of draft PR #4149).

Lead: combine with the other CRV branches into one PR, run CI and the required review.
