# Staging PostgreSQL bisect

Task base: origin/staging at `6c5cdf32d7fa20b5473647230f2a36064816e19f`. Local PostgreSQL 18.6, Rust 1.100.1. The focused build uses the dispatch secondary test configuration with the two relevant PostgreSQL family mounts. The tests execute with the installed SQLx migrations.

| Case | fbd7fc43 | 17c445d1 | 6c5cdf32 | First-parent boundary |
| --- | --- | --- | --- | --- |
| equipment_effects_owner_committed_moves | Refused(Rejected), expected Committed | Same | Same | #3605 pending adjacent-run confirmation |
| account_deletion_dispatch_kicks | Active, expected Terminal | Same | Same | 7c53c7fe pass, 9316773d fail (#3671) |
| activity_player_death_postgres_partial_loss_recovers_through_empty_origin_lifecycle | Err(Read(Database(Database(None)))) | Same | Pass | 83f8d617 pass, d913eed2 fail (#3845) |
| activity_player_death_postgres_partial_loss_resumes_only_after_proven_owner_loss | Pass | Pass | Pass | Passes on both baselines |

The account closure fixture creates a committed actor without binding the admitted character lease. The logout PvP refresh introduced in #3671 requires the runtime to have that lease. The equipment refusal occurs in the imbuement checkpoint, which also checks the actor's lease.

For the departed-process test, #3845 passed empty request bytes to the offline logout preparer. PostgreSQL logged `ERROR: invalid input syntax for type json` and `DETAIL: The input string ended unexpectedly.` at the JSON assignment in migration 3673. The activity fixture in the task base includes #3867's valid canonical request and passes the original custody assertion.
