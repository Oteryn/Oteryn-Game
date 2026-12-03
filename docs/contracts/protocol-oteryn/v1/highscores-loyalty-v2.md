# Highscores Loyalty V2

Implemented for bundle Worlds under sw2-077. The native client advertises capability 667 and uses Loyalty V2 when the server selects it.

Capability 667 requires highscores capability 9 and is offered only in
`BUNDLE_WORLD_OFFERED_CAPABILITIES`. It adds no command or wire fields.
For category 13 on command 14 or command 6245, a session that selected 667
uses V2 even if it also selected 498. A session with only 498 uses V1.
Without either loyalty capability the server returns `NOT_SUPPORTED` (1200).
Command 6245 still requires 507 and applies its World type predicate.

## Source and ranking

The World snapshot uses Platform-projected loyalty points. Each eligible
account contributes its highest-level eligible non-hidden Character on that
World. Game excludes non-live and account-detached Characters from its eligible
source. The points projection carries no separate Platform profile-visibility
preference. Equal levels select the Character with the lowest CharacterId.
Accounts rank by descending loyalty points using standard competition rank.
Equal points are displayed in representative name order, then CharacterId order.

The World cutoff is the points value of the 300th account, including accounts
tied at that value. Vocation filters select from that World cut by the
representative's base vocation and retain World ranks. Each view serves a
maximum of six 50-row pages in the same deterministic order.

Global lets the player choose the displayed character; the chooser is a later Platform account setting, not in this slice.

The 300-account cap comes from
[the retained account manual](../../../reference/tibia-manual/accounts.md#74-loyalty-system)
(line 179) and the
[HIGHSCORES0 decision](../../../architecture/reviews/OTERYN_GAME_HIGHSCORES0_WORLD_HIGHSCORES_DECISION_2026-10-03.md#2-facts)
(line 72 onward). There is no external confirmation of the 300-account cap.
The archived TibiaWiki Loyalty System article states, “Players' loyalty is
recorded separately for every Game World, and the players with the most
points can be seen on their corresponding Highscores page.”
[Archived TibiaWiki Loyalty System](https://web.archive.org/web/20260910214844id_/https://tibia.fandom.com/wiki/Loyalty_System)

## Reply and consumers

The reply remains `HighscoresResultV1`. No AccountId is sent.
On the admitted World, `own_row` and `own_page` identify the admitted
account's representative in the selected view, including when the admitted
Character is an alt. Other Worlds omit both fields. The optional detail
fields follow the existing wire grammar.

V1 and V2 use distinct rankings and opaque snapshot token namespaces. The same
immutable World cut retains both versions. A token from the other version
returns `SNAPSHOT_EXPIRED` (1201). After deployment, the first V2 ranking is
available when the World publishes its next cut. Account detachment or a
change of a representative's World or account withdraws that representative
from retained replies without changing any World rank. Category 13 is excluded from
`OTERYN_GAME_PUBLIC_PROJECTIONS_V1`. The Character title world-leader reader
uses V1 snapshots.

The native client consumer is the Highscores panel
(`crates/client-ui/src/features/0009-highscores`) and its Loyalty category
selector (`crates/client-ui/src/features/0498-highscores-loyalty`). The V2 projection
(`crates/client-ui/src/features/0667-highscores-loyalty`) shows the account
representative and limits navigation to six pages.
