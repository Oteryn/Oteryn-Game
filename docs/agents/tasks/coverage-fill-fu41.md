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
| P20 purchase retransmission | `renewal_before_relocation_publication_and_stale_purchase_replay_settle_once`, `promotion_receipt_recovers_after_lost_reply_and_premium_expiry_for_exactly_one_fee` | Save the exact original wire confirmation. On the purchase connection assert DuplicateReplay and one debit, then retransmit those saved bytes on the resumed later session and require StaleConnectionGeneration. The lost-reply case injects a failed frame write at the committed reply and checks the original durable receipt. |

For CI, run each named filter with the PostgreSQL URL and again with it unset. Run `bundle_gates_tests` and dispatch test Clippy. For red controls, keep the regression assertions and restore the old guard or fixture behavior described in the table on a disposable checkout. No dispatch builds or red/green runs were performed in Cloud under the owner's execution rule.

## PR #3955 round-one repair

The repair starts at `a46cde67720a5f6f8a2ee5dafb3450ba6e16b124`, which already exposes the direct-companion predicate to the rune bridge.

- `convince_checks_level_and_support_cooldown_before_empty_tile` uses a level-15 caster with matching durable and runtime facts, and a level-50 caster with a frozen support cooldown. The pre-fix no-target shortcut should fail both cases. Keep `convince_checks_skull_and_magic_level_before_empty_tile` as the three existing controls.
- The M02 tests leave the live session ingress idle while the stale predecessor continues under a test-owned stream. They require a real same-session resume to publish the matching successor before checking the cancelled walk and retry.
- The Task Board test installs an active native generation and matching runtime content. It still checks the absent quest catalogue before installing it for the nine guard rows.
- The rune cleanup test calls the shared offensive rune case through its real transport, holds the peer after it validates the USE reply, and checks the fixture database after the shared serving timeout. Success-only cleanup should leave the database visible and fail the assertion.
- P20 maps the duplicate-reply decoder error explicitly. The exact-frame replay and lost-reply assertions stay in place.

The owner kept dispatch and PostgreSQL red/green runs in CI. Local non-dispatch checks passed for the three spell-rule spatial legality tests and 32 NPC-service protocol tests.
