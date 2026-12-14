# NPC shop and bed receipt queries

Capability 745 (`NPC_SHOP_RECEIPT_V1`) requires 81 and extends command 97.
Capability 746 (`BED_RECEIPT_V1`) requires 450 and extends command 736.
The original query, shop intent, and modal answer replies keep their original bytes.
The new requests have exactly 25 bytes:

| Field | Encoding |
| --- | --- |
| Variant | One byte, 0 for the NPC shop and 2 for the bed receipt |
| Original GameSessionId | Wire UUIDv7, 16 bytes |
| Original CommandId | Nonzero big-endian u64 |

The client can capture the original key before submission. The lookup uses a new
command ordinal and the current authenticated controller. It reads only original
evidence for the admitted Character and World. It cannot execute a sale, acquire a
shop quote, submit a modal answer, or opt into terminal modal acknowledgements.

A rejected lookup yields no receipt and leaves the connection usable. An accepted
lookup has one of the following exact payloads. Trailing bytes are invalid.

- NPC shop `00` means no matching sell-all receipt. `01` precedes sold units
  (big-endian u32) and total gold paid (big-endian u64).
- Bed `00` means no matching sleep receipt. `01` precedes the committed sleep
  time in Unix milliseconds (big-endian u64). The historical result has no
  effect on the current session.

A missing receipt does not authorize automatic resubmission. A same-session
resume retains its original capability selection.
