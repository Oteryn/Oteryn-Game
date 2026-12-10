# Coverage fill fu41

Scope is the eight P1s from #3944 and #3945 round one. P2s are deferred to the backlog. The owner moved all dispatch compilation and PostgreSQL execution to CI. The red/green entries describe expected outcomes for CI to confirm.

| Finding | Test filter | Expected regression signal |
| --- | --- | --- |
| Convince refusal order | `convince_checks_skull_and_magic_level_before_empty_tile` | Red on the original positional bridge's early NoTarget. Green with Rejected for black skull, RequirementNotMet for magic level 4, and NoTarget for an eligible caster. All three preserve mana, charge, and ownership. |
| Conjure failed skull read | `conjure_retries_the_same_occurrence_after_a_failed_skull_read` | Red when the aborted query settles as Rejected. Green when the same occurrence remains pending and commits exactly once after the table is restored. |
| Hidden Rat clock | `offensive_rune_use_dispatch_skips_native_invisibility_on_the_tile` | Removing the clock freeze should fail the owner-time equality across fixture setup. With the freeze, the original empty-tile and successful-hit assertions run at the same owner instant as invisibility application. |
| Rune cleanup failure exit | `rune_fixture_drops_its_database_after_serving_timeout` | Success-only cleanup leaves the database registered and fails the leak assertion. The current wrapper should remove it and propagate the original timeout error. |
| M02 mid-walk fencing | `new_generation_fences_the_old_pending_door_use`, `new_generation_fences_pending_door_use_during_the_retry_cooldown` | Pause the predecessor after the chosen step, complete a real resume, and assert that the successor fence agrees in PostgreSQL and runtime before releasing the walk. Removing the per-step controller check should let the predecessor move at the first boundary. |
| Task Board ingress catalogue | `task_board_rejects_invalid_ingress_without_creating_board_or_receipt` | The nine guard rows assert catalogue availability and preserve the zero-write checks. A separate valid request with the catalogue absent retains the fallback control. The wrong-command rows supply the relevant capability. |
| Task Board receipt binding | `task_board_rejects_when_the_ingress_cannot_bind_the_receipt_owner` | A test-only rendezvous signals a successful fee pre-read and holds receipt binding until ingress is forgotten. CI should verify Rejected with zero durable rows and confirm removing the binding check breaks the assertion. |
