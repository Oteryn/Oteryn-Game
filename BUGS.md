# C05 production defects

- `crates/gameplay/spell/src/spell/find_person_execution.rs:210` at the base misread native floor -6 relative to caster floor -7. Expected “Fixture Watcher is above you.” Actual “Fixture Watcher is below you.” Fix commit `1de4b3f8214a24ab2ff13caae3bd159a7ed45249`. The real PostgreSQL parity case passed after the fix.
