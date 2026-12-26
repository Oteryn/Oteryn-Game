# Game telemetry spool v1

ADM-G8 owns the Game database spool and its analytics consumer. ADM-G9 owns
session, death and level emission and the bounded asynchronous producer.
ADM-G14 reuses that producer for combat, quest, spell and loot telemetry.
This Game-internal contract implements the best-effort path in ADM-02 §4.
Durable economy and security evidence remains in its domain outboxes under
ANL-01. Spool success or failure has no effect on gameplay or ADM outcomes.

## Event envelope

A spool event is a closed JSON object. IDs are non-nil UUID strings. UUIDs
denote their named Game types and must be resolved from authoritative runtime
state. Every field in the table is present.

| Field | Type and meaning |
|---|---|
| `version` | Integer `1`. |
| `event_id` | UUID minted once for the observation, preserved on retry. |
| `occurred_at_ms` | Integer UTC Unix milliseconds, captured at the observation. |
| `kind` | Case-sensitive family name from the table below. |
| `actor` | Object with `account_id` and `character_id`, or null for actorless aggregates. |
| `session` | Object with `game_session_id` and `generation`, or null for actorless aggregates. Generation is the exact nonzero session-generation fence, encoded as a decimal string up to the unsigned 64-bit maximum. |
| `payload` | Closed family object as defined below. |

The storage envelope also carries `stream_id`, `node_id`, `world_id`,
`channel_id` and `sequence`. A stream is one fresh UUID per active producer
process and node/world/channel assignment. The producer registers immutable
Game NodeId, WorldId and ChannelId UUIDv7 values once per stream. WorldId and ChannelId are separate dimensions.
The spool assigns sequence on accepted append. Timestamps support bucketing
and never substitute for transport order. The database sequence orders events
within a stream only.

Actor and session are required for all individual observations. Emit from
accepted gameplay transitions using the actor and fence observed together.
Session start and end describe one character's playable interval at that
generation in that scope. A reconnect or transfer that replaces the fence or
scope ends the old interval and starts a new one. A late close keeps the old
fence and cannot close the replacement interval. Include both endpoints on
orderly logout, kick, handoff and shutdown through the same lifecycle path.
Missing endpoints remain missing evidence. Analytics never requests a runtime
mutation to repair gaps.

## Family payloads

Identifiers ending in `_key` use canonical Game content keys, 1–128 UTF-8
bytes. Other text fields are 1–64 bytes. Counts, levels and stage ordinals are
integer JSON numbers. Levels, party size and aggregate counts are positive,
stage ordinals and elapsed milliseconds are nonnegative. These numbers and
timestamps fit in the exact JSON integer range. Client version, when known,
is a release identifier supplied by the negotiated client contract. Its ASCII
characters are letters, digits, period, plus, underscore or hyphen.

| Kind | Payload fields |
|---|---|
| `SESSION_STARTED` | `client_version` (string or null). |
| `SESSION_ENDED` | `duration_ms` (elapsed monotonic milliseconds), `reason` (one of `LOGOUT`, `DISCONNECTED`, `KICKED`, `HANDOFF`, `SHUTDOWN`, `REPLACED`, `OTHER`). |
| `LEVEL_CHANGED` | `previous_level`, `level`. |
| `PLAYER_DIED` | `level` at death, `cause` (one of `CREATURE`, `PLAYER`, `ENVIRONMENT`, `OTHER`). |
| `CREATURE_KILLED` | `creature_key`, `level_band` (content or metric band key), `party_size`, `vocation_key`. |
| `QUEST_STAGE_CHANGED` | `quest_key`, `previous_stage`, `stage`. |
| `SPELL_CAST_AGG` | `spell_key`, `vocation_key`, `count`. |
| `LOOT_DROP_AGG` | `creature_key`, `item_key`, `count` (item units). |
| `CREATURE_KILL_AGG` | `creature_key`, `count` (kills). |

Aggregates have null actor and session. They close once per stream, UTC minute
and complete payload dimension tuple. Their occurrence time is the start of
that minute, divisible by 60,000. ADM-G14 emits spell counts per completed
minute. There is no individual spell-cast record. The Game emits
`LOOT_DROP_AGG` and `CREATURE_KILL_AGG` when it settles a kill. The loot counts
as dropped whether a player takes it or not, and corpses are not loot. A kill
that settles again counts once. `CREATURE_KILLED` stays reserved for a consumer
that needs its bands; ordinary kills are too frequent for one event each.
The analytics consumer adds both families to daily sums and keeps no raw facts. Family additions require a
documented payload and a consumer rollout before producers enable them.
Names, network addresses, chat, device identifiers, arbitrary payload strings
and credentials are prohibited. Treat the Game spool as restricted operational
storage. Pseudonymise operational IDs before writing ordinary analytics facts.

## Append, replay and acknowledgement

1. A Game tick or gameplay transaction offers the immutable event to a bounded
   FIFO with a nonblocking enqueue. One asynchronous publisher per stream
   drains in FIFO order. Bound the in-memory queue and batch by bytes and
   records. An event is at most 4 KiB as UTF-8 JSON. Submit at most 1,000 events
   per append, with no duplicate event IDs in a batch.
2. The spool serializes append and acknowledgement on the stream row.
   Accepted events receive consecutive positive signed 64-bit sequences in
   their batch order. Sequences become visible with the append commit, and
   the consumer reads by `(stream_id, sequence)`. Each stream holds at most
   10,000 unacknowledged events. A capacity rejection leaves the batch
   unassigned and is counted in the same transaction.
3. The idempotency key is `(stream_id, event_id)`. A retry of an unconfirmed
   append reuses the same event IDs and identical JSON values. The publisher
   may retry one unconfirmed batch without sending a later batch first.
   Identical retained events reuse their original assignment. A retained ID
   with a changed envelope is a conflict. If an ambiguous append was already
   acknowledged, an identical event may be assigned a later sequence. The
   analytics consumer deduplicates it using the same idempotency key. Keep
   deduplication evidence at least as long as the stream can replay; never
   republish an old stream's batch under a new stream ID.
4. The worker commits facts, deduplication evidence and the highest
   consecutively processed spool sequence together in `oteryn_analytics`.
   Only after that commit may it acknowledge that sequence and prune the
   acknowledged prefix in Game. A lost acknowledgement can be repeated.
   Consumers record unsupported or invalid events as quality loss before
   advancing. A missing sequence is a source gap, never evidence of an
   empty interval. Facts and checkpoints can be replayed without duplicating
   accepted observations.

## Loss and freshness

A stream carries cumulative `queue_full`, `spool_full` and `publish_failed`
drop counts. Each counter counts events, starts at zero and is monotone for
the stream lifetime. `queue_full` counts events rejected at local enqueue,
`spool_full` counts events rejected by spool capacity, and `publish_failed`
counts events abandoned after exhausted retries or rejected by validation.
Confirmed duplicate events do not increment drop counts. If an outcome stays
ambiguous when a publisher gives up, count it as possible loss. Consumers
must treat counter increments as degraded coverage.

The publisher submits cumulative local counters even with no events and
attempts a heartbeat at least every minute during normal operation. An append
carries optional `observed_through_ms` in the same transaction. It is an
exclusive UTC minute boundary. Advance it only after all earlier observations
and closed aggregates have been enqueued and every earlier event is accounted
for in the spool prefix or in the published drop counts. It is monotone.
While draining an older batch, keep the old boundary or omit it. A clean
shutdown drains the queue, publishes counters and marks the stream closed.
A missing heartbeat, lost process, drop increment or unsupported event
prevents a complete claim for the affected coverage. Zero counters by
themselves say nothing about the completeness of an absent stream. Track
consumer rejections and checkpoint lag outside the producer drop counts.
Metrics labels may identify the family or bounded reason only.

This contract adds no ADM operation, modifies no signed envelope and
introduces no protocol capability or gameplay command.

## PostgreSQL producer interface

Migration 3669 installs the restricted `game_analytics_spool` schema in Game.
A runtime connection calls `register(stream_id, node_id, world_id, channel_id)`
once and can repeat the same registration. It calls
`append(stream_id, events_json_array, queue_full, publish_failed, observed_through_ms, close)`
with cumulative local counters. An empty array publishes heartbeat and progress.
Only an empty append can close the stream. The database counts capacity
rejections. A false return settles that batch as dropped, including retries
of the last capacity-rejected batch. The worker has read access to the stream
and event columns and calls `acknowledge(stream_id, sequence)` after its
analytics commit. Game code has execute-only access to the producer functions.
