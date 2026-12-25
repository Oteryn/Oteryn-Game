# Basic Cyclopedia map v1

Owner option A, 2026-10-23; command ids 72–73, capability 57. WORLD-SRC,
2026-11-05, replaces placeholder membership with admitted native subarea masks
and adopts the sourced donation lifecycle. Existing bounded sampling and exact-tile
finding remain Oteryn defaults, not full Reference parity. The feature is offered
only when native Entry membership and a reachable candidate pool are admitted.
No new state domain. Generic CommandResult payloads carry the following bytes.

## Request

All multibyte scalars little endian. Command 72 uses an empty payload for the legacy discovery query; the opt-in
atlas and advance raid-warning queries are defined below. Command 73
has exactly 9 bytes: operation u8 (1 start, 2 shuffle, 3 find at server position,
4 donate), area u32 (1), amount u32 (1..10,000,000 for donate; zero otherwise).
The retained wire value 1 aliases the current canonical subarea resolved from the
server-owned position; it never names canonical main area 1 or grants remote access.
The server never accepts a position, world, epoch, Premium flag or respawn factor.

## Result

code u8, Character revision u64, discovered bool u8, found u8, area percent u8,
World pool u64,
reset epoch u64, respawn factor u8 (1 or 2), visible count u8, then count records
of x u16, y u16, Global floor i8 from 0 through 15. At most eight records. Code 0 success, 1 invalid,
2 historical Premium refusal, 3 already discovered, 4 historical no-exploration
refusal, 5 insufficient reachable pool, 6 insufficient funds, 7 area already improved
(donation refused before charging a fee). Area percent is the completed share of the current
main area's required discovery subareas, rounded down to an integer. A main area absent from
the discovery roster reports zero.
Only the requesting character's unfound same-floor POIs in its viewport are sent.
Committed intent and state-changing query receipts retain the exact result, including query-time facts, for retries.
New queries read current facts; progress survives session and process replacement.

## Durable fee source

CYCLOPEDIA0 §5.3 authorizes `FeeBurnCause::AreaDonation { world, area, occurrence }`
as an amendment to the closed gold-fee source set. Native SQL cause 4 and the
append-only `OneItemFeeBurnCauseV1.area_donation` tag 4 bind the same World,
server-resolved canonical main area and UUIDv7 occurrence to the Character receipt. The existing fee writer burns
direct backpack coins and debits the shortfall from the bank in that same
transaction. Its existing junior and activation gates remain binding.
Migration 0176 adds bidirectional fee/receipt and pool/state transaction guards.
The active bundle and catalogue digest pin durable interpretation. Migration 0963
preserves the original legacy progress as evidence, credits completed legacy state
to every canonical subarea, and enforces monotonic completed state. Geometry changes
invalidate unfinished canonical POIs without clearing completion. Legacy donation
pools and epochs remain source-only under area 0; the reviewed Entry parent's pool
imports their spendable balance once, guarded by a unique import constraint.

Each canonical main area owns its pool. At server save the World selects one donation
winner from the eligible areas with the highest pool of at least 10,000,000 gp,
with a deterministic draw for tied totals. The winning pool resets to zero.
All other pools carry forward in full.
With 33% probability a separate draw improves one of the remaining eligible areas.
Areas improved in the preceding epoch are ineligible for either draw. An improvement
doubles home spawn rates until the next server save. Both draws use the World ID and
epoch, with separate purposes for chance, area and tie. Selection, winning pool debit
and immutable epoch records commit together across Channels. Migration 3359 binds the
pool reset to the winning epoch record in the same transaction. Already-recorded
days remain effective on upgrade.

The Global Cyclopedia reference states “The area with the most gold donated (above
10kk) at the Server Save will have its spawn increased.” It also documents the
separate 33% random boost and the ban on consecutive boosts.
[Cyclopedia, Improved Respawn Rate](https://tibia.fandom.com/wiki/Cyclopedia#Improved_Respawn_Rate)

The retained Global interface reference specifies “Tie at highest donation = random
winner; winning area's gold resets to 0, others carry their gold forward.”
[Tibia interface reference](../../../reference/tibia-manual/interface.md#322-cyclopedia-map)

## Automatic discovery and POI reset (T186/T187, 2026-11-09)

Every admitted subarea is active for every character without Start or Premium.
The first current-location query or accepted STEP materializes the character's
private POIs; an initializing query advances the Character revision atomically.
Accepted movement finds POIs at the server-owned position. Intent 3 remains a
compatible explicit position check. Legacy Start initializes an absent run and is
idempotent while one is active. Sampling prefers spaced points outside the current
viewport; inside points and relaxed spacing allow seven POIs in dense, bounded
subareas.

Shuffle resets POIs, found count and completion. A same-transaction typed reset
receipt permits the affected canonical subarea to lose completion; other progress
regressions remain rejected. The server derives one completion roster from the
admitted bundle. It includes source discovery mains with at least one subarea that
supports a native seven-POI discovery run and counts only those supported subareas.
A roster main is complete when every required subarea is complete. The area meter,
discovery speed, milestone grants, and exploration title census use this roster.
Titles use canonical completion evidence. The first successful map action that
materializes missing legacy completion advances the Character revision, retains the
original legacy evidence, and records a replayable receipt. A successful Shuffle
reconciles eligible milestone grants from pre-reset progress in the reset transaction.
Discovery speed is derived from persisted completion.

The seventh accepted STEP queues the completion banner through the existing
capability-31 status-text channel. The capability-57 client presents completion
and labels Shuffle as Reset POIs.

### Discoverer reward contract

This W12 rule supersedes the Charos claim and 10/15/20 thresholds in
[CYCLOPEDIA-0 §4.5](../../../architecture/reviews/OTERYN_GAME_CYCLOPEDIA0_MAP_DISCOVERY_AND_AREA_DONATIONS_DECISION_2026-10-03.md#45-grants-and-consumers).
The server grants the Discoverer outfit for both appearances at the first completed main,
addon 1 at 50 percent of the admitted roster, and addon 2 at 100 percent. On the
20-main roster those milestones are 1, 10, and 20 completed mains. The first main
also grants *Widely Travelled*. Full completion grants *Measuring the World*.

The grants follow Crystal 201189f8 `data/scripts/discovery_system.lua:528–559`.
They are automatic and account-wide. Find and STEP share the same fenced writer.
A successful Query or Find also reconciles missing grants for existing completion.

### Discovery speed query

Command 6178, capability 57, has an empty request and a two-byte little-endian
u16 reply containing the earned discovery speed bonus, even outside fully discovered areas.
The client queues it after current-location map actions and shows the confirmed
value alongside discovery status in the native map window. Legacy 72/73 layouts
and receipt replay remain unchanged.

Owner decision 2026-11-25 adopts the T187 interpolation and the
`OWNER_DECIDED` endpoints in `content/cyclopedia/discovery-speed.json`. For n fully discovered
areas among N discoverable areas, the bonus is
`minimum + floor((maximum-minimum)*(n-1)/(N-1))`; N=1 uses maximum.
The contribution applies only inside a fully discovered area. The existing actor
speed owner adds it once alongside condition and equipment contributions. Actual
movement refreshes it before stepping and after arrival/completion; reset refreshes
it immediately. Runtime values are rebuilt from fenced PostgreSQL progress, never
used as an independent source of completion truth. Official news 8834 establishes
the 100–195 envelope. The interpolation is Oteryn's owner-decided rule.

## Public atlas extension (O078)

Command 72 additionally accepts the explicit nine-byte opt-in body `ff 01`,
`area:u32`, `floor:i8`, `after:u16`, all multibyte scalars little endian.
The reserved selector 127 lists the admitted region's children (`area=0` lists top-level regions),
using an exclusive page offset at most 1024. Global floors 0..15 request the
selected area's geometry; `after` then identifies a 1024-span page, starting at 0.
No position, discovery completion, Premium state, POI pool or donation authority
is supplied by this read-only extension.

Atlas replies have their own strict codec and an absolute 10,264-byte bound.
Legacy empty queries and the basic-map reply retain the same shape. The transport projects retained receipt floors into Global z before encoding a reply.

- Kind 1: parent:u32, offset:u16, next:u16 (0=end), count:u8 (at most 16), then
  area records: id:u32, parent:u32 (0=root), name length:u16 and 1..256 UTF-8 bytes.
  Records are unique and sorted by id; every record belongs to the requested parent.
- Kind 2: area:u32, floor:i8, page:u16, next:u16 (0=end), total:u32,
  bounds `(min_x,min_y,max_x,max_y):u16[4]`, count:u16, then at most 1024
  records `(y:u16, begin:u16, end:u16, subarea:u32)`. Horizontal spans are
  half-open, sorted and disjoint. Bounds cover the complete selected area/floor,
  not just the current page. Empty geometry has total zero and zero bounds.

Only the actual server bundle's admitted membership masks are projected after
checking the current actor/session and content pin. Root regions include their
admitted subareas; a subarea filter includes only its own spans. The client retains
at most the bundle's 262,144-span bound and validates stable bounds, totals and
contiguous pages before appending. Its normal play tick requests the next page
without blocking. Scope changes and terminal session paths discard the atlas.

The native atlas paints these real spans north-up, with region/subarea selection,
floor filters, independently visible region and POI layers. POIs still come only
from the existing current-location query, preserving its same-floor viewport and
discovery gates. An atlas region selection never redirects exploration actions or
charges a donation. Resource entries `O078-ATLAS-*` register all new byte, string,
page and retained-geometry budgets.


## T079 atlas query extension

Existing command 72 / capability 57 also accepts nine bytes: selector128, native
floor:i8 (127 selects the current floor), origin x:u16/y:u16 little-endian
(both65535 center on the current actor), zoom:u8 (0..8; cell step=2^zoom),
marker page:u16 little-endian. Empty query and command73 operations stay unchanged.
No new capability, command or movement authority is added.

The bounded reply (at most32768 bytes) starts with the resolved nine-byte query,
World digest32, available-floor bitmask:u16 (bit -floor), legacy-progress length:u8
and its unchanged payload (length0 means exploration unavailable at the current
position), then marker total:u32. It carries exactly64x40 u32
membership cells (0 unknown), area count:u8 followed by id:u32,parent:u32 and
UTF-8 name (length:u8,1..128), then marker count:u8 followed by kind:u8,x:u16,y:u16
and label in the same text layout. Areas and markers are each bounded64. Marker
kinds are NPC1, passage2 and visible exploration POI3; marker paging is64.
All scalars are little-endian. Unknown/trailing/truncated data is rejected.

Each overview cell selects the canonical first intersecting admitted subarea;
it is an overview raster, never walkability or a route. Labels come from pinned
World membership, NPCs from public actors in the current runtime context (private
hirelings excluded), passages from the admitted floor/teleport owners. POIs remain
restricted to the existing same-floor viewport visibility result. Query execution
reuses the current Character/session/node/recovery/equipment fences and exploration
read owner. The atlas is cleared at activity handoff. Client pan, zoom, floors and
layer toggles do not mutate discovery, position, Premium, or donation authority.

### Read-only native atlas pages

Intent operation 5 retains the nine-byte request layout (`operation=5`, legacy
area alias `1`, `amount=after`). Zero starts a fresh atlas; the continuation is
an offset into the admitted world's ordered subarea runs. It has no donation,
Premium, progress or inventory effect. The normal admission, activity scope,
owner fence and character control checks apply before reading the atlas.

The reply is `ATL1`, `next:u32` (zero means end), `area_count:u16`,
`run_count:u16`, then areas (`id:u32`, `parent:u32` with zero for regions,
`name_bytes:u16`, UTF-8 name), then runs (`subarea:u32`, `begin:u16`, `end:u16`,
`y:u16`, `floor:i8`). All integers are little endian. Ends are half-open.
A page carries at most 64 exact runs, their subareas and parent regions (at most
128 areas), names of at most 256 bytes, and at most 40,000 bytes total. Unknown
coverage stays empty; the client must not fill gaps between runs. This atlas
contains static region geometry, independently of the viewport-restricted
exploration POIs in the existing result. A new activity scope clears cursors.


## Advance raid warnings (capability 626)

Command 72 accepts the one-byte selector 129 only when both CYCLOPEDIA_MAP_V1
and CYCLOPEDIA_RAID_WARNINGS_V1 were selected. Existing requests and replies
keep their wire layouts. The read-only reply contains a little-endian
`count:u16` followed by up to 1024 pairs `area:u32, subarea:u32`. Pairs are
unique and sorted in ascending order. An area ID is nonzero. A zero subarea
marks the area itself. A nonzero subarea identifies a child of that area.
Native client negotiation and rendering await the Cyclopedia Map integration.
The consumer will refresh while the map is open and clear its overlay on a
zero count or activity handoff. A failed advisory read rejects only the
warning query.

The server returns warnings only after the character completes all subareas
of the affected area. The current World and Channel's committed raid plan supplies
the first wave time and the pinned map supplies area membership. For a
first-wave placement with no mask on its spawn floors, the projection uses
overlapping ground-floor masks. The server includes the area when the first
wave is within the next hour. During the last 15 minutes, it also includes
the affected subarea if any part of it reaches ground floor.
A firing leaves the projection at its first wave or on cancellation. Firings
without a committed pre-wave interval carry no advance warning. This observation
shares the current Character, session, node, bundle and scope fences and creates
no raid or discovery state. [Global reference](https://tibia.fandom.com/wiki/Raid)
