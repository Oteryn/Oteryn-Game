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
  - crates/client-ui/src/features/0042-party/**
  - docs/agents/tasks/archive/CRV-4.md
```

## Result

- Text typed while a send is in flight stays as the next draft.
- Charm damage lines count as received, so "Clear Messages" hides only older lines.
- Party dock controls keep their entity across rebuilds, keyed by member, invitation or action.
- A roster query never blocks a party request; periodic polls keep the last action feedback.
- Invite and use-with act on the chosen player by identity; a refused invite says why.

## Open gaps

- The closed-dock party poll in `play/tick.rs` still replaces the dock feedback; opening the dock
  refreshes it anyway.

## Validation

- Red first: 6 new cases failed on the tests-only head.
- At `44b1af927c`: `cargo test --locked -p oteryn-client --features bevy-shell --lib` 4398 passed,
  `cargo test --locked -p oteryn-client -p oteryn-client-ui` passed, `cargo fmt --all --check` and
  the workspace boundary check passed.
- Clippy at that head reported one `type_complexity` on the party dock system, allowed with a
  reason in the next commit; clippy was not run again there.
