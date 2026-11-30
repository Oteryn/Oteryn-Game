# Raid and world-change admission evidence

Target is Tibia 15.30. Base is `afb49efefe2978a828eb14ed4ba2a63ad195d62a`.
The [2026-11-30 audit][audit] classifies these five entries as code-blocked.
At the pinned base, all three raid records have `active: false` and both
world-change records have `status: HELD`. An engine implementation alone
would still leave the following source gaps.

Here Crystal means `zimbadev/crystalserver@201189f871d23597b82caf88fd611454a2ddefb8`
and Canary means `opentibiabr/canary@47dfd51f45280a59a1d3e50ba7edd573d7234446`.
Both are `OTS_HYPOTHESIS_ONLY`. The Brazil and English wiki references are
`TIBIAWIKI_STRUCTURED`. Brazil revisions came from the MediaWiki API.
The English API denied access, so the English cross-check uses the retained
wiki wikitext and the repository's cited revision IDs.

## The Pale Count

English records wall opening at 4 minutes and ejection plus entry closure
at 15 minutes, both measured from the announcement. Both wikis describe
the first phase on floor 14 and a second phase downstairs. The Brazil
page gives map markers `(32964, 32421, 14)` and `(32973, 32420, 15)` for
the two areas. Crystal and Canary both start the boss at
`(32969, 32420, 15)`. Canary's area spans only its small floor-15 spawn
room. Its separate phase script spawns the second form on floor 15 and
does not manage the wall or ejection. [English raid][pale-en] ·
[Brazil boss][pale-br] · [Crystal raid][pale-cr] · [Canary raid][pale-ca] ·
[Canary phase callback][pale-phase]

**Hold** until the gate tiles, affected room bounds on both floors and
ejection destination can be bound to the native map, with a supported
first-phase spawn cell. The native map has ground at the Brazil floor-14
marker. That establishes a map location. The existing independent
Canary-derived boss spawn still uses the donor's provisional floor-15
cell. [Native floor-14 region][pale-region] ·
[Existing spawn declaration][pale-spawn]

## Zulazza the Corruptor and the Zzaion siege

The wikis agree on the breach at +20 minutes and the final boss warning
at +30 minutes. Brazil places Cublarc at the breach and Zulazza and
Chizzoron at +30 minutes. Brazil's Zzaion article says the gates stay
open until server save. English associates the physical gate and wall
effects with underground rat switches. The Crystal XML compresses the
breach to 90 seconds, places all three bosses at 120 seconds and contains
no switch or gate mutation. Its Zulazza cell `(33348, 31609, 1)` does
match the Brazil boss locator.
[English raid][zzaion-en] · [Brazil raid][zzaion-br] ·
[Brazil location][zzaion-place] · [Brazil boss][zulazza-br] · [Crystal raid][zulazza-cr]

**Hold** until the exact switch-to-gate bindings and their closed and
open states are sourced. The attack wave roster and timings do not by
themselves establish the switch events or their native map fixtures.

## Gaz'haragoth

English gives the durable rule: after Roshamuul's wall has been broken,
the initial encounter repeats at server save until the first defeat.
Subsequent firings are described as rare prison raids. Brazil confirms
the transition to prison-only raids after the first kill and locates the
prison encounter at `(33538, 32381, 12)`, which both pinned XMLs use. The
wikis list “Gaz'haragoth will shatter your dreams in a barrage of
nightmares!” and the XMLs instead give four different broadcasts.
[English boss][gaz-en] · [English raid][gaz-raid-en] ·
[Brazil quest][gaz-quest-br] · [Brazil raid][gaz-br] ·
[Crystal raid][gaz-cr] · [Canary raid][gaz-ca]

**Hold** until the World wall-unlock input, mountain spawn tile and rare
prison eligibility policy can be bound. The XML firing does not establish
a pre-defeat case or a first-defeat switch. A constant derived from the
legacy registry would be a donor hypothesis for the post-defeat frequency.

## Horse Station

Both wikis describe stabled and escaped states and groups of up to three
wild horses in three-hour windows from server save during the escaped
state. They describe rental and return triggers as “enough” and describe
automatic reset after four days without recovery (English says four or
more days). Crystal supplies the two stable spawn areas and domestic
counts, and a step-in for tile ID 31159 with a one-in-30 restoration
roll. Its local cancellation handle is initialized to nil and is never
assigned. Canary's two Lua raids both schedule successive groups of
three but use different minimum-gap and player-count policies, without
a stable transition binding.
[English spoiler][horse-en] · [Brazil world change][horse-br] ·
[Crystal startup][horse-spawn] · [Crystal step-in][horse-stable] ·
[Canary monster raid][horse-ca-monsters] · [Canary Thais raid][horse-ca-thais]

**Hold** until the rental and return thresholds and World-scoped
zero-horse start and termination conditions are sourced. The English
Wild Horse article also says that killing the loose domestic horses
does not trigger the spawn. A live-creature count alone would conflate
kills with stable returns. Crystal's random roll does not establish a
Global count threshold. [English creature article][horse-creature-en]

## The Mummy's Curse

Both wikis give five shared jars, a one-hour retry after failure and
one persistent boss entry per broken jar. English specifies any jar
order and estimates 10–80 attempts, without giving an exact chance.
Brazil locates the portal at `(32942, 32780, 12)`; the boss page
describes ten minutes inside the encounter. The two donor jar scripts
instead use ordered stages, a 30-minute retry and one-in-ten success
on the first four jars. The last-jar branch spawns Horestis immediately
and queues another Horestis after 45 seconds at a different tile.
Its dialogue and restoration calls give incompatible barrier timers
and two different barrier item IDs.
[English spoiler][mummy-en] · [Brazil world change][mummy-br] ·
[Brazil boss][horestis-br] · [Crystal jars][mummy-cr] · [Canary jars][mummy-ca]

The native placement snapshot contains item 1603 at the four donor
barrier cells. The donor removes 3514 there, so its removal call does
not match the native starting fixtures. The transition shard gives
two entry candidates at `(32942, 32782, 12)` and `(32943, 32782, 12)`,
with corresponding destinations at y=32786 and return transitions
to y=32780. These are static map facts. [Native placements][mummy-region] ·
[Native transitions][mummy-transitions]

**Hold** until the exact jar success policy and the ordering and timing
of the barrier, portal and owned boss effects are sourced. The donor's
duplicate summons and restoration calls cannot establish those mechanics.

[audit]: https://github.com/Oteryn/Oteryn-Game/blob/b331c00e86ce9ae4e29082b887dbbe3d35ce6c52/docs/agents/audits/CONTENT_GAP_TOOLS_2026-11-30_world.md#L56-L60
[pale-en]: https://tibia.fandom.com/index.php?curid=20158&oldid=1135815
[pale-br]: https://www.tibiawiki.com.br/index.php?oldid=404890
[pale-cr]: https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/raids/darashia/the_pale_count.xml#L3-L4
[pale-ca]: https://github.com/opentibiabr/canary/blob/47dfd51f45280a59a1d3e50ba7edd573d7234446/data-otservbr-global/scripts/raids/bosses/the_pale_count.lua#L1-L23
[pale-phase]: https://github.com/opentibiabr/canary/blob/47dfd51f45280a59a1d3e50ba7edd573d7234446/data-otservbr-global/scripts/creaturescripts/monster/the_pale_count_kill.lua#L1-L12
[pale-spawn]: ../../../../../content/world/spawns/spawns-boss-spawn1.json
[pale-region]: ../../../../../content/world/placements/region-z14-x128-y126.b3
[zzaion-en]: https://tibia.fandom.com/index.php?curid=42576&oldid=1107853
[zzaion-br]: https://www.tibiawiki.com.br/index.php?oldid=436870#Invasão_de_Orcs_-_Zzaion
[zzaion-place]: https://www.tibiawiki.com.br/index.php?oldid=442581
[zulazza-br]: https://www.tibiawiki.com.br/index.php?oldid=400683
[zulazza-cr]: https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/raids/farmine/zulazza_the_corruptor.xml#L4-L12
[gaz-en]: https://tibia.fandom.com/index.php?curid=66065&oldid=1181615
[gaz-raid-en]: https://tibia.fandom.com/index.php?curid=84386&oldid=889809
[gaz-br]: https://www.tibiawiki.com.br/index.php?oldid=319272
[gaz-quest-br]: https://www.tibiawiki.com.br/index.php?oldid=428136
[gaz-cr]: https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/raids/roshamuul/gaz_haragoth.xml#L4-L10
[gaz-ca]: https://github.com/opentibiabr/canary/blob/47dfd51f45280a59a1d3e50ba7edd573d7234446/data-otservbr-global/raids/roshamuul/gaz_haragoth.xml#L4-L10
[horse-en]: https://tibia.fandom.com/index.php?curid=54702&oldid=502074
[horse-creature-en]: https://tibia.fandom.com/wiki/Wild_Horse
[horse-br]: https://www.tibiawiki.com.br/index.php?oldid=404829
[horse-spawn]: https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/scripts/globalevents/spawn/horse_station_world_change.lua#L1-L62
[horse-stable]: https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/scripts/globalevents/others/horse_station.lua#L1-L76
[horse-ca-monsters]: https://github.com/opentibiabr/canary/blob/47dfd51f45280a59a1d3e50ba7edd573d7234446/data-otservbr-global/scripts/raids/monsters/wild_horses.lua#L1-L27
[horse-ca-thais]: https://github.com/opentibiabr/canary/blob/47dfd51f45280a59a1d3e50ba7edd573d7234446/data-otservbr-global/scripts/raids/thais/wild_horses.lua#L1-L27
[mummy-en]: https://tibia.fandom.com/index.php?curid=55049&oldid=1084983
[mummy-br]: https://www.tibiawiki.com.br/index.php?oldid=410014
[horestis-br]: https://www.tibiawiki.com.br/index.php?oldid=418529
[mummy-cr]: https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/scripts/actions/worldchanges/the_mummys_curse/horestis_jars.lua#L1-L122
[mummy-ca]: https://github.com/opentibiabr/canary/blob/47dfd51f45280a59a1d3e50ba7edd573d7234446/data-otservbr-global/scripts/actions/worldchanges/the_mummys_curse/horestis_jars.lua#L1-L122
[mummy-region]: ../../../../../content/world/placements/region-z12-x128-y127.b3
[mummy-transitions]: ../../../../../content/world/transitions/teleports-00000-00499.json
