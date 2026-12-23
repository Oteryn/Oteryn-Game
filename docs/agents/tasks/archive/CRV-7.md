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

PC runs (focused; the lead runs the full tests and clippy on all branches together):

- Red against the unfixed source (85cb8d88be): 26 client and 3 client-ui new or changed tests failed; after the
  test set-ups were corrected, the quest, forge (2), level filter, short history, price, delivery,
  tracker rebuild and Kill Tracker cases failed again on their own assertions.
- Full client run at 608262357578: 4408 passed, 10 failed (eight CRV-7 test set-ups, two below).
- Green: client filtered set at 506b2135f5 576 passed with one faulty level test, replaced by an assertion in
  `item_equipment_filters_match_confirmed_attributes_and_player_stats`; final run of
  `layout_scroll_cases` and `cyclopedia_items` at 55a8d30111 20 passed, 0 failed.
- At 608262357578: full client-ui tests 0 failed; clippy (default and `bevy-shell`), `cargo fmt
  --check` and workspace architecture check passed; later commits change tests only.
- `chat::tests::export::message_menu_exports_to_chosen_path_with_append_or_overwrite` and
  `cgap_0066_refusal_detail` failed once in a full client run and passed in the filtered run.

Changed existing tests: the Cyclopedia history fixtures hold a full page of 20 rows, the analyser
caption reads "Highest heal", and the Bosstiary modal fixture registers the removal resource.

Round 2 (independent review of 1dcf5c59b3; b2f08284ef, cases in 31ddc213bf): a forge tab opened
while nothing is editable takes its operation before any quote or submit; Bestiary and Bosstiary
scroll positions are kept per page; a removal question is withdrawn on session, window or fee
change; Session, Loot and Supply copy text leaves out window feedback; an invalid search page keeps
its cursor. These changes and cases were never compiled or run on the PC (red or green); they are
tested by GitHub CI on the combined CRV pull request. The report text case no longer expects
feedback once in the panel text: the window appends it itself.

## Review and merge

The Bosstiary and delivery confirm paths were checked for a bypass. The Codex review and the merge
are with the coordinator.
