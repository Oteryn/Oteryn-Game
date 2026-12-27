# Premium scroll grant V1

Status: Game-owned producer contract, default off. Platform has not implemented the route yet;
this document says what Game sends and which answers it accepts. It is no activation approval.

## Authority

Premium time belongs to Platform (`CHARACTER_AUTHORITY_PLATFORM_BOUNDARY.md`). A Premium scroll
(Item 14758; Crystal `data/scripts/actions/items/premium_scroll.lua`) is a Game Item. Its use
burns one scroll and asks Platform, once, for 30 days on the Character's account. Game never
changes its own Premium evidence: the days arrive with the next Premium snapshot, which is what
"relog to make it effective" tells the player.

## The use in Game

One transaction under the Character's current session fence burns one scroll (`ItemUseCause`
5300) and writes one row of `game_premium_scroll_grants` (migration 5300). Nothing is consumed:

- while the switch is off, or the holder is not on a Channel ("not possible");
- when Game has no accepted Premium evidence of the account, or that evidence is in conflict
  ("not possible");
- when more than 365 days are left ("You can not buy more than 365 days of premium account.").
  Days left are counted as Crystal counts them, plus 30 for every request that Platform has not
  answered yet and for every grant that is newer than Game's evidence.

Two Characters of one account that use a scroll at the same moment can both pass Game's check.
Platform decides last and may refuse either.

## Transport

`POST /internal/v1/products-entitlements/premium-scroll-grants` with
`Content-Type: application/json`, over the node's private mutual TLS 1.3 client builder (only the
Platform CA trusted, no proxy, no redirects, 5 seconds for the whole exchange).

| Variable | Value |
|---|---|
| `OTERYN_PLATFORM_PREMIUM_SCROLL_GRANTS_ENABLED` | `true` is on; unset or `false` is off; anything else stops the start |
| `OTERYN_PLATFORM_PREMIUM_SCROLL_GRANTS_CLIENT_IDENTITY_PEM` | PEM file: this client's own certificate chain and private key, distinct from every other Platform client identity of the node |
| `OTERYN_PLATFORM_STREAMS_URL`, `OTERYN_PLATFORM_STREAMS_PLATFORM_CA_PEM` | the origin and CA shared with the Platform streams |

An enabled node with a missing or invalid value does not start.

## Request

Fixture `fixtures/premium-scroll-grant-v1/request.json`. Every member is present, in this order:

| Member | Meaning |
|---|---|
| `schema` | `oteryn.premium_scroll_grant_request.v1` |
| `receipt_id` | UUIDv7 of the burn; the identity of the request |
| `account_id`, `character_id`, `world_id` | the account that gets the days, and the Character and World of the use |
| `item_instance_id` | the used stack; several requests may name one stack |
| `days` | `30` |

The body of one request has the same bytes on every attempt.

## Answers

Only a `200` with `application/json`, at most 512 bytes, the schema
`oteryn.premium_scroll_grant_answer.v1`, exactly the four members below and the `receipt_id` of the
request is a decision (fixtures `granted.json`, `refused.json`).

| `result` | `reason` | Game |
|---|---|---|
| `GRANTED` | `null` | final; the scroll stays consumed |
| `REFUSED` | `LIMIT_REACHED` or `ACCOUNT_NOT_ELIGIBLE` | final; the scroll is returned once |

Rules for Platform:

- The first decision of a `receipt_id` is stored and never changes. The same request again gets
  the same answer and adds no days.
- The same `receipt_id` with any other content is a conflict: `409`, nothing changes.
- An answer that is not decided yet is not a `200`.

Everything else is undecided for Game: a timeout, a transport failure, any other status (`409` and
other `4xx` included), another content type and a body outside this contract. The request stays
PENDING and is sent again with the same bytes after 30, 60, 120 ... seconds, at most one hour, for
as long as it takes. A conflict and an answer outside the contract also log
`premium_scroll_grant_alarm`. Game never concludes a refusal from a failure.

Several Channels share the outbox. A publisher takes a row and moves its next attempt before it
sends, so another one skips it; a duplicate send is still possible after a slow answer and is
harmless under the rules above.

## The return

A stored `REFUSED` mints one new scroll of the same definition into the Character's Inbox, in one
transaction with the row that remembers it. It needs no session, has no capacity limit, works for
an offline Character and goes to the World the Character is in then. A scroll that was bound to
the Character comes back bound.

## Restore

After a restore of the Game database, requests that were answered after the restore point are
PENDING again and get their stored answer. A burn that the restore undid is not requested again:
if Platform had granted it, the Character has both the days and the scroll. Platform's records name
every `receipt_id`, so an operator can compare them.

Turning the switch off keeps PENDING rows. They are sent after it is on again.
