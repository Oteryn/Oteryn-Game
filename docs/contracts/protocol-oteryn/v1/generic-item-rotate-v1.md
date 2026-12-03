# Generic item rotate V1

Capability 693 requires capabilities 11 and 14. Command 6466 rotates the currently observed item to its content-declared successor.

## Request

Use exactly one length-delimited field, with the binary layout of the first two arms in the existing USE intent. Field 1 is a map target with a 40-byte placement (bundle digest, followed by the big-endian placement key identifying the tile and stack ordinal) in field 1, and the observed object revision as a varint in field 2. Field 2 is an item target with a nonzero varint item handle in field 1. Use the handles published for ground items and open container entries. The maximum payload is 55 bytes.

## Reply

The result payload carries one varint disposition at field 1. Codes are Committed (1), NothingToUse (2), StaleState (4), TooFar (5), Rejected (6), Exhausted (8), Locked (11) and NotPossible (17). A missing path returns TooFar. Changed definitions are published through the existing inventory, container and map views.
