# Imbuement elapsed-time clock redesign

## Elapsed time and receipts

Use the authoritative monotonic combat timeline for each actor and session. Record the start when ATTACK-0 or PvP establishes a fight, record early ends at the owning transition, and use the recorded deadline for natural ends. Extensions of an active fight preserve its start. A hit after the deadline opens a new interval. Debit combat-only occurrences over the union of PvE and PvP fight intervals intersected with their online, worn, unsuspended intervals. Utility occurrences use the online, worn, unsuspended intervals. Settle spans at committed equipment and session lifecycle boundaries. Carry fractional milliseconds until they can be charged.

Settle elapsed time into per-occurrence debt before advancing the accounting cursor, even when a worn read fails or a receipt is pending. Keep each pending batch's transaction ID, occurrence identities and before/after values immutable. Replay confirms that batch only and retires its captured debt once. Later debt stays available for the next checkpoint. A write acknowledgement never advances the elapsed cursor or replaces later in-memory time. Equipment mutations and transfers settle or carry forward the same occurrence's debt under the current fence.

## Durability bound

For each occurrence, total charged use since the last confirmed durable value, including debt captured by unresolved writes, is capped at one checkpoint interval (`IMBFORGE0-RL-05`, 60 seconds). Suspend the affected slots on a failed write as required by IMBUE-FORGE0 §4.3. Other slots continue independently until their own remaining time or durability budget runs out. Enforce both deadlines before live effect reads, without a database round trip, so a delayed tick or blocked write cannot extend the effect. A suspended occurrence accrues zero use. It resumes from its retained remaining time once its write is confirmed and budget is available. The cap therefore bounds crash rollback per occurrence, including during repeated write failures.

## Worn state and expiry

Retain the last successful worn snapshot and live projection on a read error. A successful empty read establishes empty worn state. If the first read fails, defer installation until worn state is known. On error, keep applying local suspension and confirmed mutations to the retained state. Skill, capacity and combat readers use the same occurrence-level availability rules, preserving unrelated effects.

At zero, suppress the occurrence while its audited expiry is pending. On confirmed delete, remove that occurrence from the retained worn state and publish the recomputed projection before attempting the post-delete refresh. Recompute from the surviving sources so another source of the same effect stays active. Monster spell protection must see the removal before its next effect read.

## Regression tests

| Finding | Test and expected result |
| --- | --- |
| R1-P1 | `failed_checkpoint_suspends_only_pending_imbuement_occurrences` and the existing dispatch replay case below. A failed Featherweight checkpoint suspends its slot and preserves worn Slash. |
| R2-P1-1 | `imbuement_elapsed_dispatch_pauses_expires_replays_and_reloads` (existing). An idle utility failure followed by combat and repeated replay charges Snake Skin exactly once. |
| R2-P1-2 | `worn_imbuement_read_lock_timeout_preserves_installed_protection` (existing). A timed-out worn read preserves the prior projection. |
| R3-P1-a | `monster_hit_after_read_timeouts_charges_only_fight_overlap`. With a pending receipt and read timeouts, a monster hit just before recovery charges only the fight overlap, including an end at the recorded deadline. |
| R3-P1-b | `blocked_imbuement_writes_bound_snake_skin_crash_rollback` (mounted PostgreSQL) and `unconfirmed_imbuement_debt_stops_effect_at_one_interval` (unit). With reads succeeding and writes blocked for 90 seconds behind a receipt, live protection stops at the cap and reload restores at most one interval. |
| R3-P1-c | `committed_imbuement_expiry_removes_protection_when_refresh_times_out`. A successful delete followed by a refresh timeout removes protection from the next monster spell. |

Use dispatch unit tests with a controllable clock and injected failures where possible. Put PostgreSQL cases in mounted test directories and compile them in Cloud with `cargo check --tests`. Use the revision before each earlier fix for the R1 and R2 red checks and the verified base for the R3 red checks. Record red and green results for all findings. PostgreSQL execution belongs in the coordinator's validation lane.
