# Character name lock stream V1

Status: Game-owned consumer contract, implemented with its switch off. Platform decides name
locks; Game refuses a locked Character (error 1128 `ADMISSION_CHARACTER_NAME_LOCKED`) and ends its
live session.

## Direction

Game pulls. Platform opens no connection to Game (`docs/architecture/ADM-01_ADMIN_CONTROL_PLANE_CONTRACT.md`)
and Game has no inbound HTTP route, so this is the fourth stream beside those of
`PLATFORM_SANCTION_LOYALTY_EXPORT_V1.md`, with the same transport: one `POST` with
`Content-Type: application/json` over private mutual TLS 1.3, no redirects, 5-second timeout.

`POST /internal/v1/support/character-name-locks/stream/read`

| Variable | Value |
|---|---|
| `OTERYN_PLATFORM_NAME_LOCK_STREAM_ENABLED` | `true` turns the stream on; unset or `false` is off; any other value refuses the start |
| `OTERYN_PLATFORM_NAME_LOCK_STREAM_CLIENT_IDENTITY_PEM` | the stream's own client identity (chain and key), shared with no other client |
| `OTERYN_PLATFORM_STREAMS_URL`, `OTERYN_PLATFORM_STREAMS_PLATFORM_CA_PEM` | shared with the other streams |

Turning the switch off stops the reads. Locks already stored stay in force.

## Request and page

Fixtures: `docs/contracts/fixtures/character-name-lock-stream-v1/`.

The request has `schema`, `after` (the last `next_cursor`, or `null` for the beginning) and
`limit` (1 to 500; Game asks for 200). The page has `schema`, `items` and `next_cursor`.

| Field of an item | Value |
|---|---|
| `character_id` | canonical lowercase UUIDv7 |
| `sanction_stream_id` | canonical lowercase UUIDv7; one lock for its whole life |
| `decision_revision` | 1 or more, rising within the stream |
| `state` | `ACTIVE` or `LIFTED` |
| `reason_code` | 0 to 65535 |
| `expires_at_ms` | Unix milliseconds, or `null` for a permanent lock; always present |

Unknown fields, a missing field, more items than asked for, or items without a `next_cursor`
refuse the whole page: Game stores nothing of it and asks again. Cursors are opaque, 1 to 256
printable ASCII bytes without spaces. A page with no items may have a `null` cursor; Game keeps
its own. A page is at most 262144 bytes.

## Rules

Delivery is at least once. For each item, against the stored event of its `sanction_stream_id`:

1. No stored event, or a higher revision for the same Character: the event is stored. The state
   of the highest revision holds, also when Game never saw the ones between.
2. The same revision with the same content: accepted, nothing changes.
3. A lower revision: accepted and ignored.
4. The same revision with other content, or a stream that names another Character at any
   revision: a conflict. Nothing changes, the event is kept in
   `game_platform_name_lock_conflicts`, the page log line counts it, and the rest of the page is
   processed. Platform corrects a conflict with a higher revision, or for another Character with
   a new stream.

A Character is locked while any of its streams is `ACTIVE` and not expired by Game's clock. A
name lock from the ADM control plane locks it as well; each is lifted by its own owner.

A new lock in force ends the Character's live session in the transaction that stores it, as a
Character ban does. The session cannot reconnect.

A rename that Game commits ends the locks stored at that moment. The same revision delivered
again does not lock the new name; a higher `ACTIVE` revision does. Platform should answer a
rename with a `LIFTED` revision.

Game keeps a lock for a Character it does not know, so a restored Game loses none.

## Reading everything again

A read with `after: null` starts from the beginning. Read to its end it returns at least the
latest revision of every stream that is `ACTIVE`, and of every `LIFTED` stream whose lift Game may
not have. It happens:

- at the first start, when Game has no cursor;
- after a restore of Game: the cursor is in the same database as the locks, so Game asks from the
  older cursor and Platform sends the rest again;
- after a restore of Platform: Platform answers a cursor it does not know with `410`. Game marks
  its stream to start again and asks with `after: null`. A lock revision that Platform lost and
  issues again with other content is a conflict (rule 4).

Repeats are harmless by the rules above.

## Failures

A timeout, a status other than `200` (and `410` with a cursor) or a refused page changes nothing.
Game retries with the growing delay of the other streams and honours `Retry-After`. When a page
is shorter than the limit Game asks again after 30 seconds.
