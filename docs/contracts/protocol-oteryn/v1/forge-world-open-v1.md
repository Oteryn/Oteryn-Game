# Exaltation Forge world open v1

## Request

Command 6391 is exactly eight bytes in order. It carries x (u16), y (u16),
z (u8), stack index (u8), and item type ID (u16). Both coordinates and the
item type ID are little-endian. The stack index is zero-based in the
published tile item list, and the item type ID is its map appearance ID.
The session must select FORGE_WORLD_OPEN_V1 (675) and ITEM_FORGE_V1 (152).

## Reply

The command result payload is exactly one byte for a handled request.

| Value | Status | Meaning |
| --- | --- | --- |
| 0 | Opened | The indicated item is a Forge object within use reach. |
| 1 | NotAForge | The tile and stack index do not identify a Forge object of the indicated type. |
| 2 | OutOfReach | The tile is on another floor or more than one tile away along either axis. |
| 3 | Busy | The client may retry with a new command ID. |
| 4 | Unavailable | The session lacks one or both required capabilities. |

On Opened, the client opens the Forge window and uses the existing ITEM_FORGE
(181) and FORGE_DUST_QUERY (668) commands. A malformed request receives a
Foundation Rejected result with an empty payload when both capabilities are selected.
