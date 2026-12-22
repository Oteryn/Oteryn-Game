# CRV-4

```yaml
task_id: CRV-4
title: "CRV-4: client review fixes for chat and party"
mode: IMPLEMENT
status: completed
repository: Oteryn/Oteryn-Game
base_branch: staging
branch: claude/happy-davinci-ijz3wy-crvg4
pr: null
base_sha: c9e6f69f81
migration: no
created_at: 2026-12-22
updated_at: 2026-12-22
owned_paths:
  - apps/client/src/bevy_shell/game_ui/chat/**
  - apps/client/src/bevy_shell/game_ui/party.rs
  - apps/client/src/bevy_shell/game_ui/party/**
  - apps/client/src/features/0007-chat/**
  - apps/client/src/features/0042-party/**
  - apps/client/src/features/0043-vip/**
  - apps/client/src/features/0080-chat-private-channel/**
  - apps/client/src/features/0134-party-skull/**
  - apps/client/src/features/0259-chat-public-channels/**
  - crates/client-ui/src/features/0043-vip/**
  - crates/client-ui/src/features/0007-chat/**
  - crates/client-ui/src/features/0042-party/**
  - docs/agents/tasks/archive/CRV-4.md
```

## Result

- Text typed while a send is in flight stays as the next draft.
- Charm damage lines count as received, so "Clear Messages" hides only older lines.
- Party dock controls keep their entity across rebuilds, keyed by member, invitation or action.
- A roster query never blocks a party request; periodic polls keep the last action feedback.
- Invite and use-with act on the chosen player by identity; a refused invite says why.
- A refused periodic party poll is reported, and a Refresh pressed during one shows its failure.
- Chat: empty Private, parked Auto send, mirror follow and zoom, tab scroll and reveal, dialog name,
  typing during a send, guild message of the day, Enter after a row click and while composing,
  refused leave or room close, Report offered only when it can open.
- Offline party members obey the Players filter; the icon poll keeps the PvP feedback; an account
  reply keeps the VIP list revision.
- Round 3: Clear Messages also hides the guild message of the day, a re-pointed mirror starts at
  its end, and an icon reply removes the waiting text of an unsent PvP request.

## Open gaps

- A new chat line still rebuilds the transcript and drops the selection (size M, excluded from
  this round).
- An invalid team finder level still makes Search do nothing silently (`team_finder.rs`, owned
  by CRV-7).
- A PvP request made during an icon poll is not sent; the window's next poll asks again.
- The closed-dock party poll in `play/tick.rs` still replaces the dock feedback; opening the dock
  refreshes it anyway.
- The party icon poll still shares `pending` with the PvP query, so it can briefly block Refresh;
  splitting it needs `play/tick.rs` and `play/mailbox/activity_scope.rs`.

## Validation

- Red first: 6 new cases failed on the tests-only head.
- At `44b1af927c`: `cargo test --locked -p oteryn-client --features bevy-shell --lib` 4398 passed,
  `cargo test --locked -p oteryn-client -p oteryn-client-ui` passed, `cargo fmt --all --check` and
  the workspace boundary check passed.
- Clippy at that head reported one `type_complexity` on the party dock system, allowed with a
  reason in the next commit; clippy was not run again there.

Round 2:

- Red run at `a1dc272750` (tests only): 16 new cases failed. Its chat `review.rs` fixture had the
  console closed, so those failures do not all prove the defect.
- The typing and Refresh-during-poll cases passed there and were strengthened afterwards.
- No build or test ran on the fixes; only `cargo fmt --check`. CI verifies them.

Round 3 (delta review): no build or test ran. Only `cargo fmt --check` passed; the new and changed
cases were never run red or green.
