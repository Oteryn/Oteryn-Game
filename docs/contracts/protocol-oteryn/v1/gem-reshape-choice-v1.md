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
