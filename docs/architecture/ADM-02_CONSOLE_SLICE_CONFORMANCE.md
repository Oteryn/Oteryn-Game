# ADM-02 first console slice conformance

These cases exercise the ratified ADM-01 poll and result bodies using the ADM-X1
signed envelopes. The Platform transport fixture sends each request once and
acknowledges results with the ratified `{"status":"recorded"}` body. Game
verifies the request and signs the result with a separate agent key. The
PostgreSQL cases require the repository's isolated PostgreSQL 18.6 test route.

| Operation | Game boundary and assertion |
|---|---|
| `ops.overview.get` | The agent reads Game's durable topology and online presence. The receipt contains the scoped World, its separate Channel ID, the ready node and the global online count. The signed result matches the retained idempotency body and ledger. |
| `player.search` | The agent queries the durable online-presence view through a bounded name-prefix search. It returns the expected Character with `online: true`. The signed result matches the retained idempotency body and ledger. The pinned request requires a filter and has no online-only selector. Listing all online Characters would require a versioned request with `online_only` accepted as a standalone filter. |
| `player.kick` v2 | The agent sends a Unix frame to Game's production request reader and executor. The test checks a stale generation refusal, a preview with null result and no revocation, and the committed security fence for the current generation. The signed result identifies the committed Game receipt and ledger. The activated Game authority snapshot and attempt receipt bind the exact resolved World, Channel and node. |
| `world.state.set` | The same socket path executes a maintenance preview and commit. The preview leaves admission open. Revoking the Game grant after preview returns a signed refusal backed by a sealed no-effect receipt, with no admission change. A new request under the restored grant commits. The commit persists the maintenance revision and the real Game admission trigger rejects transport replacement. The signed result identifies the committed Game receipt and ledger. |
| `ops.logs.tail` | The agent reads a configured diagnostic file containing native-format lines. The signed result contains the selected scoped warning and excludes out-of-scope lines, other levels and sensitive text. |
| `world.broadcast` | The signed catalog request passes ADM-01 verification when advertised. The channel returns signed `ADM_UNKNOWN_OPERATION` without a node route. The base lacks an active node operation and a dispatch arm in Game to deliver the message to the resolved audience and commit a receipt with `recipients`. |
| `world.save_now` | The signed catalog request passes ADM-01 verification when advertised. The channel returns signed `ADM_UNKNOWN_OPERATION` without a node route. With an environment trust and a node route the Game node flushes its Channel and commits a receipt with `save_receipt_id`, `saved_at` and `drain_receipt` (`docs/contracts/admin-control/v1/adm-g4r.md`). |

The socket fixture uses a single OS identity and starts at the frame reader.
Qualifying the production listener also requires distinct service UIDs and its
kernel peer admission. The kick case checks durable revocation and transport
replacement refusal. Observing a live client disconnect requires a running
gameplay transport. The transport fixture exercises the real agent channel
loop without Platform HTTPS/mTLS. The read executors use their production
PostgreSQL and diagnostic file paths directly.

The successful broadcast and save-now cases depend on **adm-g4r**. The command
cases provision the **gpo-0** authority snapshot and delivery owner. They check
the typed preview digest against the committed preview attempt and bind the
signed success to the authorized effect receipt. The maintenance case submits
a fresh operation ID after authority is restored. It verifies the signed
Game ledger cuts for both the no-effect and committed attempts. A fresh
attempt carrying the old preview receives `ADM_PREVIEW_STALE` and preserves
the committed revision.
Platform's proposed `world.broadcast.publish` is a separate contract entry from
ADM-01 `world.broadcast`.

## Overview fields that require a schema revision

The pinned result has `players_online` at the root and a closed World object
with `channels` as a string-ID array. It has no scheduler or pipeline
diagnostics fields. A versioned result would need these members:

| Proposed field | Required data |
|---|---|
| `worlds[].players_online` | Online count for the identified World. |
| `worlds[].channel_online_counts[]` | `channel_id` and `players_online` for each Channel in that World. Keep World and Channel IDs separate. |
| `scheduler_status[]` | `job`, `world_id`, nullable `channel_id`, `last_attempt_at`, `last_success_at` and `last_outcome` for raids, world changes, market, house rent and guild jobs. |
| `stream_lag[]` | `stream_id`, nullable `world_id` and `channel_id`, `source_watermark_at`, `applied_watermark_at`, `lag_seconds` and `observed_at`. |
| `outbox_lag[]` | `outbox_id`, nullable `world_id` and `channel_id`, `oldest_pending_age_seconds`, `pending_count` and `observed_at`. |
| `worker_lag[]` | `worker_id`, nullable `world_id` and `channel_id`, `last_progress_at`, `lag_seconds` and `observed_at`. |

The pinned overview schema is closed at the root and in each World. The
runtime status reporter publishes admission state and readiness. Scheduler
diagnostics emit pass-level events. A future overview revision needs bounded
snapshots from those job owners and independently observed stream, outbox and worker
progress. PostgreSQL replica replay age is a separate measurement. The
**adm-g9** and **adm-g14** telemetry lanes can provide signals for this follow-up
as their sources land.

[Overview v1 result schema](../contracts/admin-control/v1/ops.overview.get.result.schema.json) · [Runtime status](../../apps/game-server/src/node/runtime_status.rs) · [Scheduler diagnostics](../../apps/game-server/src/node/scheduler_diagnostics.rs)
