# C17d production defects

- `crates/gameplay/dispatch/src/gameplay_transport/native_combat_cast/prepare.rs:767`. Challenge should leave an adjacent native summon without a focus override. The PostgreSQL case observed the summon forced to the caster until owner time 16,000 ms. Dispatch now checks the native summon master link when classifying targets. Fix commit `30cf4a11e8aa36ac48720a942a9180b7fd43708e`.
