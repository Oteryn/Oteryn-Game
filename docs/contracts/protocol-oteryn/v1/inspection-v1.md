# INSPECT-1 native inspection v1

Status: candidate for INSPECT-1; acceptance is effective after operator review, CI and protected integration.

Capability 132 (`INSPECTION_V1`) requires item views (4) and exact entity references (6).
Command 153 (`INSPECTION`) is read-only. Responses use the command result payload.
Domain 97 is allocated to inspection, with no unsolicited snapshot or delta in v1.
No durable state, audit cause, writer or SQL migration is introduced; migration 0262 remains unused.
Game owns item and equipment truth; World and Channel identities stay distinct.

## Request

Strict protobuf subset: exactly one of the following fields, no duplicate or unknown fields.

| Field | Wire type | Meaning |
| --- | --- | --- |
| 1 | bytes | Existing extended LOOK payload selecting an ItemHandle only |
| 2 | bytes | Existing extended LOOK payload selecting an exact player EntityRef only |
| 3 | uint32 | Trade leaf index shifted left one, with counter-offer flag in bit zero |
| 4 | uint32 | Nonzero active-generation item definition index (catalogue details) |
| 5 | bytes | Permission action submessage: field 1 uint32 action, field 2 bytes extended LOOK player target |
| 6 | bytes | Bounded public catalogue query (O077 extension below) |
| 9 | bytes | Same exact player LOOK target as field 2, requesting public description text |

Maximum 128 bytes. A handle must still resolve in the session table and in current owner
facts after the durable metadata read. Ground uses current native map visibility, not
pickup adjacency. Trade inspection uses the live trade owner's current pair, same-floor
range (two cells), sight and fence/custody checks before and after metadata I/O. The current
trade owner admits leaves only, so an index other than zero is unavailable. Counterpart
items require both sides to have offered; no arbitrary player inventory read is exposed.
Player targets must be shown with their exact generation and still visible at the read.
Permission actions are 1 request inspection, 2 grant, 3 revoke, 4 enable allow-all,
5 disable allow-all, 6 poll pending requests, 7 share allocated wheel points with an
individual grantee and 8 withdraw that wheel share. Actions 1 through 3, 7 and 8 require
a player target. Actions 4 through 6 reject a target. The target receives pending exact player references by polling,
filtered to its current session visibility. Requests expire after 60 seconds.
Another player's equipment requires an individual grant or that target's allow-all setting.
Both grant endpoints bind to exact actor generations and logical GameSessions. Session release
forgets incoming/outgoing requests and grants; channel transfer or actor replacement does not
inherit permission. Allow-all is session-local; a native client may resend its preference on
admission. The reply contains equipment and the main backpack item, never bag entries.
At most 32 pending requests and 32 individual grants per owner, and 1,024 owners per Channel.
LOOK and inspection share the existing ten-per-sliding-second GameSession budget, retained
across resume/transfer. Malformed commands or unselected capabilities are rejected.

## Reply

Field 1 uint32 is the status: 1 success, 2 unavailable/stale, 3 not visible, 4 out of range,
5 rate limited, 6 permission denied, 7 request queued, 8 permission acknowledgement.
Field 2 is a repeated inspected-item submessage. Field 3 is repeated bytes carrying extended
LOOK player targets, only in status 8 replies to a pending-request poll (at most 32).
For a field 9 request only, a successful player inspection can include one
field 5 containing the public LOOK text as 1 to 1,024 UTF-8 bytes without NUL.
The server checks permission before reading and rechecks the viewer,
target generation, session, and grant after reading. If public LOOK is
unavailable, equipment can still be returned without the description.
Field 2 requests retain the original response format. The client clears
the displayed description on each new request.

Only an explicit action 7 permits a field 9 response to include read-only Wheel of
Destiny points in field 5. The viewer must already have an individual equipment
grant. Allow-all alone never shares a wheel. Granting equipment again or revoking
access clears the wheel share. Action 8 withdraws only wheel access and works even
when the viewer has left sight. Session release also clears the share.
The server rechecks the exact pair of sessions and visible entity generations after
reading. It displays current nonzero slots numbered from one, or zero points for
an empty allocation. If no current allocation is available or the combined text
exceeds the field limit, it omits the wheel. Presets, gem data, account information
and internal identifiers are never included. The separate UUID lookup 6378 still
rejects every request.

Refusals and permission replies carry no items. An empty equipment success is valid. At most ten items and 65,536 encoded bytes.

An inspected item has singular uint32 fields 1 slot (0 single item, 1–9 existing native equipment slots, 10 main backpack),
2 definition index (nonzero), 3 quantity (nonzero), 4 stored tier (0–10); field 5 is its
nonempty UTF-8 display name. Repeated field 6 carries label/value pairs, whose fields
1 and 2 are nonempty UTF-8 strings. At most 64 pairs, 1,024 bytes per string; NUL is refused.
No item-instance identity, account identity or internal production key is returned.
The command does not move items, grant durable authority or checkpoint active timers.
Unknown content facts are omitted rather than fabricated. Stored metadata is never a
custody witness and cannot authorize writes.

The active content pin supplies name, description, weapon/protection attributes, known
requirements, container capacity and physical weight. Instance reads supply current
stored forge tier, imbuements and timed charges/budget. Container Total Weight includes
the whole graph (4,096 nodes, path length 32), rejecting cycles/overflow/unknown weights.
Catalogue reads do not invent applied imbuements or instance tier.

## Reference evidence and remaining parity

[Canary protocol](https://github.com/opentibiabr/canary/blob/47dfd51f45280a59a1d3e50ba7edd573d7234446/src/server/network/protocol/protocolgame.cpp)
and [Canary descriptions](https://github.com/opentibiabr/canary/blob/47dfd51f45280a59a1d3e50ba7edd573d7234446/src/items/item.cpp)
separate opcode 0xCD inspection from LOOK; item details are label/value pairs.
[Crystal protocol](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/src/server/network/protocol/protocolgame.cpp)
provides the same item and self-equipment projection. Canary's `parseInspectPlayer` consumes
requests without implementing the consent exchange; Crystal has no such handler at this pin.
[Tibia's official announcement](https://www.tibia.com/news/?id=3910&subtopic=newsarchive)
confirms takeable-item details and requires permission before other-player equipment is shown.
[TibiaWiki inspection hints](https://tibia.fandom.com/wiki/Random_Hints) describe weight,
body position, imbuements and remaining charges. Reference-only numeric values and exact
formatting are **not verified against Global**, under owner decision 22.

Tier labels include the pinned default Onslaught/Momentum/Ruse/Transcendence/Amplification
percentages by admitted item category. Those display values do not become combat authority.
An augment can carry optional source-qualified `ProjectV2AugmentBinding.inspection` text;
absent text remains unknown. It is nonempty UTF-8, at most 1,024 bytes, without NUL, and omitted
from canonical serialization when absent, preserving existing content bytes. Inspection joins
known augment descriptions under the `Augments` label. Current production profiles contain no
augment bindings. Generic candidate fields are not interpreted as display or gameplay rules.
General character summary/outfit are outside this equipment-only projection. Duration wording
uses native stored time rather than Canary's `brand-new` placeholder. Unknown native facts,
including absent source flags for some optional description labels, remain omitted. These
qualification limits are retained in INSPECT-1-FINAL.md.

## Compatibility and decision scope

This additive extension is **server-first-safe**: older clients do not select capability 132
and cannot send command 153. The server sends no inspection payload without selection.
The Game server produces replies; the future native client consumes this one Game-owned
schema. Rollback withdraws the offer and rejects the command; it requires no item-state
rollback or Platform deployment. No cross-repository identity/session contract changes.

The native request/reply and consent boundary must be decided now to implement INSPECT-1
without disclosing another player's equipment by visibility alone. The compatibility burden
is this capability's schema and allocated numbers. Published Global behavior, a concrete
privacy defect or consumer interoperability evidence can justify a versioned replacement.
Client UI, persistent client preferences, future trade-container support and combat effect
rules are deliberately not selected here. Independent byte-level golden cases accompany
round-trip/malformed/limit tests; shared client/server codecs are not the sole wire oracle.

## O077 public catalogue extension

Request field 6 is a length-delimited catalogue query, still within the existing
128-byte request budget. Its first byte chooses a strict bounded layout:

- `1, after:u32le, category:u8, search:utf8[0..64]`: public Item templates in
  ascending active-generation definition-reference order. Category zero means
  all; positive categories index the current sorted taxonomy list (at most 64).
  Name matching is case-insensitive and literal.
  Setting bit 7 of the category byte requests alphabetical order. The lower
  seven bits retain the same 0 through 64 bound. Sort by Unicode lowercase
  name and then by ascending reference. The exclusive cursor identifies the
  last returned reference in this filtered order. Changing a filter starts
  a new query at zero. Legacy requests keep reference order.
  Public summaries may include the active appearance ID and maximum forge
  tier. Their own tier stays zero because there is no inventory instance.
  A field 4 detail may include NPC offers from the admitted trade book, with
  the NPC name, trade direction from the NPC perspective, quoted price,
  currency and any count or subtype. These labels do not authorize a trade.
- `2, reference:u32le, after:u16le`: base creature drop sources of one public
  Item template. The reference is nonzero and the exclusive canonical race
  cursor is at most 1024.

Both use the existing inspection reply. Browse pages contain at most ten public
unit-template summaries (name and category); field 4 fetches complete Item attributes. Their first item carries `Catalogue categories` (pipe-separated
sorted taxonomy names) and, when more matches exist, `Catalogue next` (the last
returned definition reference). Empty pages have no continuation. Drop pages
contain the selected template, up to six qualified source creature names in
`Drop sources`, and optional `Catalogue drop next`. These control attributes
are consumed by the catalogue UI; `Category` and `Drop sources` remain visible.
The existing item, attribute, text and total reply budgets are unchanged.

The current session, actor lease and content pin are checked before projection.
Only active, materializable Item templates and admitted native loot rows are
published. This extension neither reads private player inventories nor grants
custody, inspection permission, discovery or market authority. Market links use
the existing read-only Market browse command with the same definition reference.

## Public catalogue paging (T078)

Command 153 additionally accepts singular field 8, a catalogue query submessage:
field 1 uint32 `after` (zero starts the catalogue), field 2 UTF-8 name search
(at most 48 bytes), field 3 UTF-8 category (at most 32 bytes). Empty filters are
valid; NUL, unknown fields, missing fields and duplicate singular fields are refused.
Search is a case-insensitive name substring; category matches a published category,
weapon type or body position. It uses the same selected capability and session rate
budget as inspection. The request never addresses an item instance or another player.

A successful catalogue reply has optional field 4 containing page metadata: optional
field 1 uint32 `next` (nonzero last scanned definition), and repeated field 2 category
names (at most 64 distinct nonempty strings of at most 32 bytes). Only catalogue replies
include this metadata. Catalogue items are strictly ascending public definition refs,
slot zero, quantity one, tier zero, without instance attributes. The existing ten-item
and 65,536-byte reply limits remain unchanged.

Each query scans at most 256 definitions of the admitted content pin, including entries
without public presentation metadata. An empty page with a continuation cursor is valid;
it does not mean the catalogue ended. A missing cursor ends the scan. Clients preserve
the last confirmed page on rejection, reset pagination when filters change, and do not
interpret an old single-template response as a catalogue page. Continuation refs are
session-local content indices and are never persisted as durable identities.

### Item acquisition sources

Singular request field 7 is a source-query submessage: field 1 uint32 is the nonzero
public item definition ref, and field 2 uint32 is the last scanned creature row (zero
starts the scan). Both fields are required and singular. This is a separate cursor
space from item catalogue paging. It shares capability 132, command 153, the content
pin check, and the existing inspection rate budget.

A successful source reply contains one public template (slot zero, quantity one,
tier zero) with the requested definition ref and name. Its label/value pairs are
`Dropped by` and the public creature name, at most ten matching creatures per page.
The existing field 4 page metadata carries a creature continuation cursor and no
category names. At most 256 pinned creature profiles are scanned per query. The source
list follows admitted loot tables, including nested entries, the current item revision,
and nonzero probabilities; unknown or unadmitted loot facts are omitted. An empty
source page is not a claim that an item is unobtainable. No private inventory, instance,
quest, account or player inspection data is part of the source response.

Clients correlate the one returned item with the requested definition and retain the
confirmed item page independently of the creature cursor. Market sources use the
existing read-only capability-63 Browse operation with the same definition ref; source
navigation must never create, accept or cancel a market offer.

The paged protobuf query uses field 8 to coexist with the field-6 compact query.
For compatibility, legacy field-6 protobuf pages are still decoded: compact
queries begin with opcode 1 or 2; protobuf pages begin with their required field-1
tag (8). Multiple request alternatives remain rejected.
