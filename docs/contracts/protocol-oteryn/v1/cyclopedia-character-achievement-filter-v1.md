# Cyclopedia Character Achievement Filter V1

Capability 738 requires Cyclopedia Character V1 (199) and is offered on
bundle-world sessions. Command 6478 requires both selected capabilities.
Command 388 and the account-scoped command 6387 retain their existing grammars.

## Request

`completion:u8, page:u8[, target:[u8;16]]` (2 or 18 bytes). Completion is
0 for completed, 1 for not completed, or 2 for all visible achievements.
Pages are zero-based. Omit target to select the admitted Character.

The rich Character achievements recovery and session-generation fence applies.
A foreign target requires accepted same-world VIP consent from the viewer's
account. The read uses achievement facts with grant provenance for the
selected Character. When separate runs award the same key, each Character's
earliest retained grant determines that Character's completion time.

## Reply

On success, the
[rich Character achievement page](cyclopedia-character-v1.md#rich-character-achievement-pages) is
`128:u8, character:[u8;16], name_bytes:u8, name:UTF-8, AccountAchievementsResult`.
The result budget is 32,836 bytes.

Completed rows include earned secrets. Uncompleted rows come from the public,
active catalogue and carry `earned_at = 0`. The all filter returns both sets.
Rows sort by grade, name and key before paging at 64 rows per page. Fact count
and total points describe the selected Character's earned facts for every
filter. Unselected capability, malformed request or unreadable target receives
a rejected command with an empty payload.

Before replaying a retained page, the server verifies the original command's
capability selection, actor, durable generation and the selected Character's
current visibility. Revoked consent produces a sequenced rejected result with
an empty payload. A new negotiated request that reaches a stale durable transfer
guard also receives a sequenced rejection.
