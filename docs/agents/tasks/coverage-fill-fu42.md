# Coverage fill fu42

Base is staging at `cbda133873ae8ebf815207b29a9815c526ad3902`. Dispatch compilation and PostgreSQL execution are reserved for CI.

| Finding | Test filter | Expected regression signal |
| --- | --- | --- |
| A. Repeated NPC balance reply | `repeated_balance_commands_deliver_two_identical_npc_replies` | The peer verifies two separate balance commands. The old transcript shows one line and leaves the hidden NPC tab read. The fixed transcript shows both lines and marks the hidden tab unread. |
