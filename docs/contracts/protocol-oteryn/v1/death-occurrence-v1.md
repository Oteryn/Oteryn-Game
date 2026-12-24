# Death occurrence V1

Bundle World sessions may negotiate capability 742, `DEATH_OCCURRENCE_V1`.
The capability extends the existing `ACTOR_VITALS_DELTA_V1` (domain 3, delta
type 1). It has no commands or domains of its own.

A lethal delta has zero health and positive maximum health. Its optional
Protobuf field 8, `death_occurrence_id`, contains exactly 16 bytes. The server
sends the lethal delta at once, with the occurrence the runtime minted with the
lethal hit; it does not wait for the settlement. The settlement that follows
commits the death receipt under the same occurrence, which commands 664 and
6331 then return. The delta precedes the respawn, and the respawn follows the
committed receipt, so a client queries the receipt only after the respawn.
(Proposed wording: until it is accepted, field 8 is defined as the occurrence
of the already committed receipt.)
A Tibiadrome defeat uses the fresh runtime occurrence with UUID version bits
set to 8. The receipt path accepts only UUIDv7 occurrences, so a Tibiadrome
id cannot identify a death receipt. The live cadence publishes a pending
defeat before a timed-out wave returns the player to the lobby. A session that
cannot commit a death, because it has no progression binding, sends the lethal
delta with zero health and omits field 8. If a settlement finds only afterwards
that it cannot commit, the announced occurrence never gets a receipt: no respawn
follows, the actor stays dead until the session ends, and the next admission
restores the Character.

The extension is emitted only for capability 742. The legacy payload and
snapshot schema on the wire retain their original encoding and 32-byte
bound. The negotiated delta bound is 50 bytes. Respawn and other living
vitals deltas omit the field.
