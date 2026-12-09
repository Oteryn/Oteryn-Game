# C17d production defects

- `crates/gameplay/dispatch/src/gameplay_transport/native_combat_cast/prepare.rs:768`. Challenge should leave an adjacent native summon without a focus override. The PostgreSQL case observed the summon forced to the caster until owner time 16,000 ms. The Challenge route now checks the native summon master link when classifying targets. Fix commit `30cf4a11e8aa36ac48720a942a9180b7fd43708e`. Scoped to Challenge in `b1939c3aa602bffa5e433883694b24be1a444a2a`.
