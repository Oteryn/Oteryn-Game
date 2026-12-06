# Gem Atelier reshape choice

Capability 733 requires Gem Atelier v2 (483). On 6214, the existing request
pays once and records a choice. The response and the live 6210 query can carry
field 14 (length-delimited). Its 37 bytes are the offer ID, gem ID, current
modifier (big-endian u16), drawn modifier (big-endian u16) and modifier position
(1–3). Each ID occupies 16 bytes. Without 733, 6210 and 6214 retain the base 483
encoding and a fresh 6214 applies its draw immediately.

A character can have one pending offer. Offers have no expiry and remain
available after logout, death and restart. Repeating an already committed 6214
returns its retained outcome. While an offer is pending, a fresh 6214 is refused.

## Resolution

Command 6475 carries the 16-byte offer ID and one byte (0 for Keep, 1 for Take).
Its result byte is 0 for the committed choice or 1 for a rule refusal. A repeat
of the committed choice returns the same receipt. A conflicting choice is
rejected. No fee is paid at resolution. Take requires the gem and its custody
to match the offer. Keep is available even if the gem is gone.

## Rollout and recovery

Take a database snapshot before applying migrations 3606 and 3607. Apply both
migrations before replacing nodes. During the mixed-version window, the 3607
guard rolls back a fresh immediate reshape from a still-running pre-3606 node
while the character has a pending paid offer on any gem.

Applying 3606 alone makes the pre-3606 build's exact migration-count check
refuse startup. Recover by rolling forward with a repair, or by restoring the
pre-3606 database snapshot and starting the build the snapshot was taken on,
whose embedded migration ledger matches it. For a snapshot taken before #3765,
that is staging `4bd0325fe`. The #3765 squash `d93d6bf2` already embeds 3606.
Restoring the snapshot discards all writes made after it, including any paid
offers.

[Schema compatibility check](../../../../crates/gameplay/durability/src/durability/schema.rs#L105) ·
[DUR-02 migration recovery rules](../../../architecture/DUR-02_PERSISTENCE_V1_OWNER_BASELINE.md#L196-L197)
