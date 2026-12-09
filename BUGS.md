# P15 bugs

- apps/client/src/features/0054-training/view.rs:26 — Expected Stop to be unavailable after reconnect reports a settled run with zero charges. The form still offered Stop. Fix commit: `9697a0b692831f694c403cffb9cb382f470ba1aa`.
