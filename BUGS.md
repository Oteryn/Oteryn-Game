# C13

- `crates/gameplay/spell/src/spell/companion_lifecycle.rs:489` expected a named Rat cast to select the first active registration, create one owned Rat, and charge 200 mana. The two active Rat registrations made the generic name lookup ambiguous, and the live route returned `TargetIllegal`. Fix commit `48e944eed9d9c9f60d6c73aea973352cc75a76d5`.
