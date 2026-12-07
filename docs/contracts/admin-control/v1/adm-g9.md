# ADM-G9 local analytics spool v1

[ADM-02 §4 and §8](../../../architecture/ADM-02_ADMIN_CONSOLE_DESIGN_AND_DELIVERY_PLAN.md#4-analytics-data-path)
assign Game ownership of best-effort observations. This slice covers committed
runtime player deaths and level decreases recorded in the same death receipt.

## Producer and delivery

The Game node offers observations only after the existing session-fenced death
transaction commits. A receipt replay, refused write, failed read, or unknown
commit acknowledgement produces no observation. A death that committed before
its acknowledgement was lost can be absent from analytics. A later death-item
projection failure leaves the earlier telemetry observation valid.

The dispatch producer offers records to a 1,024-entry, non-blocking, in-process
queue. The local sender serializes each observation to a UTF-8 JSON datagram of
at most 512 bytes. Each record gets one send attempt. A submitted datagram can
still be lost before ingestion. Queue saturation can admit a death without its
level change. The collector must treat every window as potentially incomplete.

Set `OTERYN_ADM_G9_SPOOL_SOCKET` to an absolute path to the local collector's
Unix datagram socket in an approved test environment. Use a service-owned
directory with access restricted to the Game node and collector. The unset
default disables the producer. This v1 datagram is a local collector handoff.
Production collection and ingestion require ADM-G8 plus an accepted ANL-01
event registry and retention policy. A process exit can lose queued observations.

The node emits cumulative `event=analytics_spool_counts` diagnostics once per
minute and when the queue closes. `enqueued` counts accepted observations and
`delivered` counts successful local socket submissions. `dropped_full` counts
queue overflow and `dropped_unavailable` counts closed-queue, clock, encoding
and socket failures. These are process-local counts with no player labels.

## Closed datagram fields

All fields listed for the selected event are required. Consumers must reject
unknown members, event names or versions.

| Field | Type and source |
|---|---|
| `version` | Integer literal `1`. |
| `event` | `PLAYER_DIED` or `LEVEL_CHANGED`. |
| `occurred_at_ms` | Unsigned integer UTC epoch milliseconds observed after commit. |
| `world_id` | Canonical UUID string for the death receipt's World. |
| `channel_id` | Canonical UUID string for the owning Channel, including for a death in its activity Instance. |
| `node_id` | Canonical UUID string for the owning node registration. |
| `cause` | `PLAYER`, `CREATURE`, or `UNKNOWN`. Present on `PLAYER_DIED` only. Unknown provenance remains unknown. |
| `level` | Unsigned 32-bit integer, the pre-death level. Present on `PLAYER_DIED` only. |
| `level_before`, `level_after` | Unsigned 32-bit integers, the distinct levels from the committed receipt. Present on `LEVEL_CHANGED` only. |

The observation omits player, account, session, occurrence and item identifiers
and user-supplied text. It carries no pseudonym or case evidence. Sample
datagrams are pinned in [fixtures/adm-g9](fixtures/adm-g9/).

The Platform operation catalog and ADM-03 host lifecycle do not consume this
node-local handoff. The death writer uses its existing durable receipt.

Session starts, session ends and XP-driven level gains need their own producer
boundaries. GPO-0 has no dependency in this slice.
