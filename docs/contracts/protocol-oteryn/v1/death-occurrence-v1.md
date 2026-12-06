# Death occurrence V1

Bundle World sessions may negotiate capability 742, `DEATH_OCCURRENCE_V1`.
The capability extends the existing `ACTOR_VITALS_DELTA_V1` (domain 3, delta
type 1). It has no commands or domains of its own.

A lethal delta has zero health and positive maximum health. Its optional
Protobuf field 8, `death_occurrence_id`, contains exactly 16 bytes. For a
committed death the server uses the occurrence from the committed receipt,
also returned by commands 664 and 6331. The delta precedes the respawn.
A Tibiadrome defeat uses the fresh runtime occurrence with UUID version bits
set to 8. The receipt path accepts only UUIDv7 occurrences, so a Tibiadrome
id cannot identify a death receipt. The live cadence publishes a pending
defeat before a timed-out wave returns the player to the lobby. If settlement
determines that the session cannot commit a death, the lethal delta carries
zero health and omits field 8.

The extension is emitted only for capability 742. The legacy payload and
snapshot schema on the wire retain their original encoding and 32-byte
bound. The negotiated delta bound is 50 bytes. Respawn and other living
vitals deltas omit the field.
