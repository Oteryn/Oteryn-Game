# Highscores catalogue V1

Capability 507 requires 9. It is additive; query 14 is unchanged.

## Request

Command 6244 has an empty request. Command 6245 has a World type byte followed
by the unchanged HighscoresQueryV1 (at most 46 bytes total). Type 0 means any,
1 Optional PvP, 2 Open PvP, 3 Hardcore PvP, 4 Retro Open PvP, 5 Retro Hardcore
PvP. Other values are invalid. The World selection, type, vocation and category
are conjunctive. An absent World retains query 14's admitted-World meaning.
Category 13 requires 498 or 667. Capability 667 takes precedence and uses the
[Loyalty V2 rules](highscores-loyalty-v2.md). A requested type requires the
selected World to appear in the current catalogue with that type. With no type filter, the
existing public World query semantics are retained, including a World whose
type has not been published.

## Reply

6244: count:u16le (0..256), then count entries of WorldId (16 bytes) and type:u8
(1..5), ordered by WorldId, strictly unique, with no trailing bytes. The server
projects Channel scopes through the independently validated current
admission guards and control-published field World policies, including offline
Worlds. This metadata grants no live PvP authority. Missing policies
supply no invented type; conflicting current Channel types fail closed.
The current gameplay rules publish Optional, Open and Hardcore PvP. Retro types
are reserved for Worlds whose owning policies implement those rules.
World labels may be resolved from the login catalogue; ids remain authoritative.
6245 returns the existing HighscoresResultV1 with its persisted snapshot, rank,
page and own row semantics for the negotiated ranking version. Queries retain
the admitted session's authority.
Both commands are refused without 507. No persistent data is written.

## BattlEye catalogue

Capability 583 requires 507. Command 6329 has an empty request and uses
the same current-session and public World policy gates as 6244. The 6244
and 6245 wire formats remain unchanged.

The 6329 reply has the same count and sorted World entries as 6244, with
one extra `battleye_status:u8` per entry, for at most 4610 bytes. Status 0
means unpublished, 1 unprotected, 2 protected (yellow), and 3 protected
since launch (green). State comes from the control-published World policy
at the admitted Channel guard's World policy revision. Conflicting current
Channel statuses fail closed for 6329. This field is descriptive and grants no
anti-cheat or transfer authority. The display categories follow the
[Tibia Fandom archive](https://tibia.fandom.com/wiki/BattlEye).
