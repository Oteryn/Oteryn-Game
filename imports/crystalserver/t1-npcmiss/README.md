# NPC gap audit for Tibia 15.30

Compared the 1,156 Lua paths below Crystal's `data-global/npc/` with the 1,292 NPC definitions at Oteryn main `c942431e12ecf46eda1b2dbd79df1d809b09b321`. The comparison uses the native key suffix and Crystal NPC-file bindings, with punctuation removed and case folded in both. The 13 remaining registration files require the dispositions below. Alesar and Tereban function files contain no NPC registration. Lizard Prisoner was checked separately because neither donor tree has a file for that NPC. Crystal and Canary are donor hypotheses. Brazilian results came from the MediaWiki API. English results came from the retained Fandom wikitext archive. [Crystal tree][cr-tree] · [Canary tree][ca-tree] · [Brazilian API][br-api]

## Donor registrations

| Registration and source | Disposition |
| --- | --- |
| [`....lua`][cr-dots] | Main already has `oteryn:npc.ellipses`. Its placement matches the Crystal entry at (33449, 32805, 11). [Definition shard](../../../content/npcs/definitions/npcs-00000-00499.json) · [Placement shard](../../../content/world/npc-placements/placements-00000-00055.json) · [Crystal spawn][cr-spawn] · [BR revision 401843][br-dots] · [English archive, 2025-07-26][en-dots] |
| [`archery_rook.lua`][cr-archery] | Rook-themed donor ammunition vendor. The donor defines a royal spear offer. Neither wiki returned the named NPC, and neither donor's Global NPC XML gives a placement. Dawnport entries were excluded from authoring. [Canary script][ca-archery] · [Crystal spawn][cr-spawn] · [Canary spawn][ca-spawn] |
| [`captain_haba_open_sea.lua`][cr-haba] | The wikis corroborate Captain Haba's at-sea dialogue topics and the 50 gp bait sale. Crystal's NPC XML labels both cells Captain Haba and supplies no explicit Open Sea registration. Main places the Svargrond identity; the at-sea variant still needs a sourced contact cell and the hunt's quest effects. The existing quest packet records the donor callback obligations. [Quest packet](../../../tools/content-schema/quest-authoring/batches/quests4/the_hunt_for_the_sea_serpent.json#L710) · [Crystal spawn][cr-spawn] · [BR revision 393496][br-haba] · [English spoiler, 2025-10-06][en-haba] |
| [`death.lua`][cr-death] | Main already has `oteryn:npc.death_npc` with dialogue and the Crystal placement at (32570, 32574, 11). [Definition shard](../../../content/npcs/definitions/npcs-00000-00499.json) · [Placement shard](../../../content/world/npc-placements/placements-00000-00055.json) · [Crystal spawn][cr-spawn] · [English archive, 2025-07-30][en-death] |
| [`gnome.lua`][cr-gnome] | No Global placement or NPC dialogue evidence. The English page describes the race. The Brazilian title query returned no article. [English Gnome][en-gnome] · [Crystal spawn][cr-spawn] · [Canary spawn][ca-spawn] |
| [`guide_kroak.lua`][cr-kroak] | Both donors register the identity and focus module. Neither donor's Global NPC XML places it. Neither wiki supplied a named NPC article or dialogue. [Canary script][ca-kroak] · [Crystal spawn][cr-spawn] · [Canary spawn][ca-spawn] |
| [`harlow_trade.lua`][cr-harlow] | Registers the name Harlow. Main already has Harlow and Harlow (Vengoth) as separate contacts with placements. Both wikis describe Harlow's travel role. [Definition shard](../../../content/npcs/definitions/npcs-00500-00999.json) · [Placement shard](../../../content/world/npc-placements/placements-00500-00999.json) · [BR revision 413195][br-harlow] · [English Harlow][en-harlow] |
| [`hireling.lua`][cr-hireling] | A house-owned actor with player-selected placement. Main already exposes house hirelings through native house admission. [Main house hirelings](../../../crates/gameplay/dispatch/src/gameplay_transport/composed_admission/house_hireling_view.rs) · [BR Apprentice revision 389321][br-hireling] · [English Hireling, 2024-04-24][en-hireling] |
| [`jack_drone.lua`][cr-drone] | The donors describe a return service to Thais. No Global NPC position or service confirmation was found in either wiki. Neither donor's Global NPC XML places Jack; the travel destination in the script is a landing cell. [Canary script][ca-drone] · [Crystal spawn][cr-spawn] · [Canary spawn][ca-spawn] |
| [`jeronimo.lua`][cr-jeronimo] | The donor implements a server event shop with gold bars and points players to the server website. No Global shop, dialogue, or placement evidence was found in either wiki. [Crystal spawn][cr-spawn] · [Canary spawn][ca-spawn] |
| [`loot_buyer.lua`][cr-loot] | No Global shop, dialogue, or placement evidence was found in either wiki. Crystal's Global NPC XML has no registration for this shop. [Crystal spawn][cr-spawn] |
| [`nymph_challenging.lua`][cr-nymph] | The donors supply a focus handler. Neither wiki supplied a named NPC article, dialogue, or placement, and neither donor's Global NPC XML places this registration. [Crystal spawn][cr-spawn] · [Canary spawn][ca-spawn] |
| [`testserver_assistant.lua`][cr-test] | Test-server-only service according to both wiki sources. A permanent production placement would change its availability. [BR revision 395798][br-test] · [English archive, 2023-11-24][en-test] |

## Wiki-only candidate

Lizard Prisoner is absent from main and both donor NPC trees. Both wiki pages describe three silent prisoners, no shop, and the Lizard Snakecharmer appearance. Both identify the same map marker at (33261, 31159, 7). The English quest spoiler confirms the group at the cage wall. The marker does not establish all three actor cells, facing, or movement. [BR revision 394615][br-lizard] · [English archive, 2019-05-25][en-lizard] · [English quest spoiler, 2026-02-06][en-revolution] · [Crystal spawn][cr-spawn] · [Canary spawn][ca-spawn]

## Admission and validation

No NPC qualifies for a complete addition on the available evidence. The candidate validator passed all 16 existing bundles with `python3 -I tools/content-schema/npc-authoring/validate_npc.py tools/content-schema/npc-authoring/samples/bundles`. No new candidate bundle or production shard was generated.

[cr-tree]: https://github.com/zimbadev/crystalserver/tree/201189f871d23597b82caf88fd611454a2ddefb8/data-global/npc
[ca-tree]: https://github.com/opentibiabr/canary/tree/47dfd51f45280a59a1d3e50ba7edd573d7234446/data-otservbr-global/npc
[cr-spawn]: https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/world/world-npc.xml
[ca-spawn]: https://github.com/opentibiabr/canary/blob/47dfd51f45280a59a1d3e50ba7edd573d7234446/data-otservbr-global/world/otservbr-npc.xml
[cr-dots]: https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/npc/....lua
[cr-archery]: https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/npc/archery_rook.lua#L59-L71
[ca-archery]: https://github.com/opentibiabr/canary/blob/47dfd51f45280a59a1d3e50ba7edd573d7234446/data-otservbr-global/npc/archery_rook.lua
[cr-haba]: https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/npc/captain_haba_open_sea.lua
[cr-death]: https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/npc/death.lua#L48
[cr-gnome]: https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/npc/gnome.lua
[cr-kroak]: https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/npc/guide_kroak.lua
[ca-kroak]: https://github.com/opentibiabr/canary/blob/47dfd51f45280a59a1d3e50ba7edd573d7234446/data-otservbr-global/npc/guide_kroak.lua
[cr-harlow]: https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/npc/harlow_trade.lua#L1-L6
[cr-hireling]: https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/npc/hireling.lua#L1-L14
[cr-drone]: https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/npc/jack_drone.lua#L53-L71
[ca-drone]: https://github.com/opentibiabr/canary/blob/47dfd51f45280a59a1d3e50ba7edd573d7234446/data-otservbr-global/npc/jack_drone.lua#L53-L64
[cr-jeronimo]: https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/npc/jeronimo.lua#L59-L104
[cr-loot]: https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/npc/loot_buyer.lua#L86-L98
[cr-nymph]: https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/npc/nymph_challenging.lua
[cr-test]: https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/npc/testserver_assistant.lua
[br-api]: https://www.tibiawiki.com.br/api.php?action=query&format=json&titles=Archery_Rook%7CGnome%7CGuide_Kroak%7CJack_Drone%7CJeronimo%7CLoot_Buyer%7CNymph_Challenging
[br-dots]: https://www.tibiawiki.com.br/index.php?oldid=401843
[br-haba]: https://www.tibiawiki.com.br/index.php?oldid=393496
[br-harlow]: https://www.tibiawiki.com.br/index.php?oldid=413195
[br-hireling]: https://www.tibiawiki.com.br/index.php?oldid=389321
[br-test]: https://www.tibiawiki.com.br/index.php?oldid=395798
[br-lizard]: https://www.tibiawiki.com.br/index.php?oldid=394615
[en-dots]: https://tibia.fandom.com/wiki/...
[en-haba]: https://tibia.fandom.com/wiki/The_Hunt_for_the_Sea_Serpent_Quest/Spoiler
[en-death]: https://tibia.fandom.com/wiki/Death_(NPC)
[en-gnome]: https://tibia.fandom.com/wiki/Gnome
[en-harlow]: https://tibia.fandom.com/wiki/Harlow
[en-hireling]: https://tibia.fandom.com/wiki/Hireling
[en-test]: https://tibia.fandom.com/wiki/Testserver_Assistant
[en-lizard]: https://tibia.fandom.com/wiki/Lizard_Prisoner
[en-revolution]: https://tibia.fandom.com/wiki/Children_of_the_Revolution_Quest/Spoiler
