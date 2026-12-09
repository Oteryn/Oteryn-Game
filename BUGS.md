# P08 coverage findings

- **Nonretryable shaping refusal leaves an obsolete draft.** Submit reshape choice 2
  and apply the recorded one-byte modification refusal payloads for StaleRevision
  (`05`) and NoOffer (`0f`) to independent panels. Expected the choice values
  `[2, 0]`: retain the draft for retry after revision refresh and clear it when
  the offer is gone. Actual `[2, 2]`: both responses invalidate the revision
  and schedule a refresh, but the nonretryable response retains the choice.
  `crates/client-ui/src/features/0195-weapon-proficiency/protocol.rs:308-324`.
  Reproduced with `cargo test -p oteryn-client-ui --test f_p08_draft_probe`;
  the failing probe was excluded from the commit.
