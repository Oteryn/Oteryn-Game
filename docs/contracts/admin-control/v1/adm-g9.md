# ADM-G9 death and progression observation source

[ADM-02 §4](../../../architecture/ADM-02_ADMIN_CONSOLE_DESIGN_AND_DELIVERY_PLAN.md#4-analytics-data-path)
assigns Game ownership of best-effort observations. The dispatch owner hands
off `PLAYER_DIED` on a fresh runtime death commit and `LEVEL_CHANGED` when the
same receipt records a level decrease. Both observations bind to the death
occurrence inside Game. The source supplies the receipt's World and the
runtime owner's Channel and node. Cause is the known player or creature
class, or unknown when the runtime lacks that evidence.

The existing death writer checks the session generation and scope at commit.
Dispatch observes the successful commit after the death effect and its receipt
are durable. Exact receipt replay, conflict, stale generation, failed read
and unknown commit acknowledgement produce no observations. A later
death-item projection failure leaves the earlier observation valid.

The optional spool adapter is supplied by node composition. It must accept
observations without waiting on capacity, storage or a consumer.
ADM-G8 owns the spool envelope, ordering, idempotency, drop counters and
deployment configuration in `docs/contracts/admin-analytics/spool-v1.md`.
The default node configuration leaves the adapter absent. There is no
Platform operation or ADM-03 host action in the observation path.

Session start, session end and XP-driven levels need their own producer
boundaries. GPO-0 is independent of this source.
