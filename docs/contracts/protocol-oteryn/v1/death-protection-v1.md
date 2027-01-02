# Death protection V1 (NX-8 C20c)

Capability 382, command 664. Read-only, available in bundle worlds. The current
admitted session fence is proved in the Character transaction; an old connection
cannot read another Character's receipt. The query changes no gameplay state.

## Request

Empty payload. The native client requests automatically at login and after
respawn, and on actual alive-vitals wire events so a coalesced death/respawn
still refreshes the receipt. Cached vitals republished after command replies do
not trigger queries; only one query is in flight. This response is death-correlated by the immutable occurrence, not by a
comparison of the current blessing inventory. The occurrence remains in the wire
and client model for correlation; the player notice displays consumed names. Reconnecting reads the same latest
receipt even after the pending respawn was consumed.

## Reply

`00` means no committed death. Otherwise: `01`, the 16-byte death occurrence,
a one-byte count (0–32), then for each consumed blessing a one-byte UTF-8 key length
(1–128) and key bytes. Keys are strictly increasing `oteryn:blessing.*` names.
All receipt replies use an RFC-variant UUIDv7 occurrence, including the
death report, its outcome extension, and the final-blow reply.
The result is at most 4146 bytes. Consumed means exactly `blessings_before` minus
`blessings_after` from that death's immutable receipt. A death with an empty
consumed set is distinct from no death. Twist of Fate is a normal named consumed
key; the client never infers its consumption from current holdings.

## Final-blow kind

Bundle-world capability 595 (requires 382) gates command 6352. This empty,
self-only request uses the same current session fence as command 664.
`00` means no committed death. Otherwise the reply is `02`, the same 16-byte
death occurrence as command 664, and one kind byte. Values are 0 for a receipt
without a recorded kind, 1 for environment (no attributed combatant at the
native lethal transition), 2 for creature and 3 for player. A player-owned
summon follows the native owner attribution. A creature field keeps the
creature kind when its source identity is unavailable. Recent damage and assists do not
classify the final blow. Command 664's wire format is unchanged.

## Death report

Capability 584 requires 382 and 503. Command 6331 uses the same empty request, current
session fence, and latest receipt. The 664 response remains byte-identical.
A report with no death is still `00`. For a committed death, append
`death_type:u8, experience_lost:u64le` to the complete 664 reply. The maximum is
4155 bytes. Type 1 means PvE and 2 means PvP, from the classification captured
at settlement. Type 0 means the retained receipt predates classification.
Experience lost is the nonnegative XP penalty actually committed after all
reductions and capping. The client does not recompute it from current holdings.

### Death outcome extension

Bundle-world capability 692 requires 584. It adds optional data to the reply for
command 6331, using the same occurrence and session fence. Command 6331 keeps
its request and command ID. A session without 692 receives the original bytes
above. A reply with no committed death is `00` for either selection.

With 692, the report is available once the death's pending respawn has been
consumed, which requires item settlement. The report appends the following to
the complete 584 reply. All multi-byte integers use little endian.

- `skill_count:u8` (0–8), then `family:u8, levels_lost:u16,
  progress_bps_lost:i16` per changed family, in ascending family order. Families
  0–7 denote magic, fist, club, sword, axe, distance, shielding, and fishing.
  Levels are the difference between the committed endpoints. Progress is the
  difference between their respective next-level percentages in hundredths
  of a percent, using the receipt's training formula. It can be negative
  across a level boundary. The value -32768 means that the original formula
  is unavailable for a historical receipt. Current deaths preserve skill and
  magic progress and have an empty skill list under D58/NIGHT-W1 decision 19.
- `item_count:u16` (0–115), then `instance:16 bytes, count:u8,
  backpack:u8, item_type_length:u16, item_type:utf8` per loss, sorted by
  instance bytes. Count is 1–100 and the type is the committed production
  key (1–512 bytes). The backpack flag is 1 for a drop from the main backpack
  slot and 0 otherwise. Dropping a backpack reports the root once and leaves
  its carried contents implicit. Individually dropped branches have their own
  entries. An amulet burned by the death is a lost item. These entries come
  from the completed death item operations and their immutable audit
  envelopes, including after pickup or retirement. If more than 115 losses
  were recorded, the reply includes the first 115 in instance byte order.

Empty lists mean there were no recorded losses of that kind. The total reply
is at most 65,378 bytes, within the command result limit of 65,536 bytes.
Payloads with trailing bytes, unordered or duplicate entries, or out-of-bounds
fields are rejected.

### Optional mitigation summary

With 584 and 692 selected, command 6331 accepts a single request byte 1.
For a present report the server prepends three bytes to the existing outcome
reply: version 2, whether any blessing was held before settlement (0 or 1),
and the whole percentage reduction for unfair combat (0 through 80, or 255
when the immutable receipt predates the measurement). The reduction records
the level ratio used at settlement. It does not include other protections.
Absence stays [0]. Empty requests and older clients retain their prior layout.
