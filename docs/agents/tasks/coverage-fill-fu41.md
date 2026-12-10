# Coverage fill fu41

Scope is the eight P1s from #3944 and #3945 round one. P2s are deferred to the backlog. The owner moved all dispatch compilation and PostgreSQL execution to CI. The red/green entries describe expected outcomes for CI to confirm.

| Finding | Test filter | Expected regression signal |
| --- | --- | --- |
| Convince refusal order | `convince_checks_skull_and_magic_level_before_empty_tile` | Red on the original positional bridge's early NoTarget. Green with Rejected for black skull, RequirementNotMet for magic level 4, and NoTarget for an eligible caster. All three preserve mana, charge, and ownership. |
