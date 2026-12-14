# Weapon proficiency receipt V1

Capability 736 (`WEAPON_PROFICIENCY_RECEIPT_V1`) requires capability 448 and is offered
on bundle worlds with the native proficiency owner. Command 6476 is available only
when 736 was selected. Select and modification command payloads and replies retain
their existing layouts.

## Original submission key

With 736 selected, the command 732 `WEAPON_PROFICIENCY_STATE` accepted payload
appends `actor_placement`, an opaque 16-byte value, after the existing state payload.
Without 736, command 732 sends its original payload. Before submitting a selection
or modification, the client can retain this placement value with the current
`game_session_id` and the command's ID. After a new placement, obtain the new
placement value before making new submissions. Retain the original key when
recovering an earlier submission.

The GameSession is the command ID namespace. A resumed connection advances the
connection generation within that GameSession and continues its command IDs.
A fresh GameSession can start command IDs again and must query with the original
GameSession ID. The retained key supplies lookup operands only. The query itself
uses a new command ID on the current authenticated, generation-fenced connection.

## WEAPON_PROFICIENCY_RECEIPT (6476)

The ClientCommand payload is exactly 41 bytes, in this order.

| Field | Type | Meaning |
| --- | --- | --- |
| `actor_placement` | 16 opaque bytes | Placement that issued the submission |
| `original_session` | 16-byte UUIDv7 | GameSession that issued the submission |
| `original_command_id` | nonzero big-endian u64 | Select or modify command ID |
| `submission` | u8 | 1 for select (378), 2 for any modification (379, 380, 392–395) |

The accepted CommandResult payload starts with a u8 discriminant. The following
bytes use the existing [weapon proficiency reply layouts](weapon-proficiency-v1.md).

| Discriminant | Suffix |
| --- | --- |
| 0 (`NotFound`) | Empty |
| 1 (`Selected`) | Original `SelectPerkReply` |
| 2 (`Modified`) | Original `ModificationReply` |

The server reads the persisted selection or modification outcome, including the
modification's durable `REVISION_CHANGED` terminal. Unknown keys, keys owned by
another Character and outcomes without persisted evidence return `NotFound`.
The query does not execute a submission or change proficiency, costs or live
projections. Invalid requests and unavailable or fenced owners return a rejected
CommandResult.
