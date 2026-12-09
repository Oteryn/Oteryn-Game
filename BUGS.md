# S04c production defects

- `crates/gameplay/durability/src/durability/chat_public.rs:59` and `:425` required an empty loss epoch for public-chat access and Help target lookup. Expected a resumed session with a current transport to remain eligible. Actual result after a real Help mute and reconnect was a successful receipt replay followed by a missing Help room. Reconnect intentionally retains the historical epoch at `crates/gameplay/durability/src/durability/admission_journal.rs:481`. Fix `4f2ca0bc31b8472f3a0599610a6cf1514958ef64`.
