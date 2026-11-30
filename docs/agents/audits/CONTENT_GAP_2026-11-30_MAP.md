# Oteryn map and world content gap audit

Audited `Oteryn/Oteryn-Game` main at `c942431e12ecf46eda1b2dbd79df1d809b09b321` on **2026-11-30 UTC**. The census is for the checked-in world bundle and its normal bundle-backed node path. All map checks used committed data or public donor files. Runtime conclusions come from source inspection.

## Count summary

**2,678 reference entries, 2,370 present, 254 partial (39 data-only), 54 missing.**

| Reference family | Total | Present | Partial incl. data-only | Of which data-only | Missing |
|---|---:|---:|---:|---:|---:|
| Cities and starter hubs | 23 | 22 | 1 | 0 | 0 |
| Other geography | 27 | 25 | 2 | 0 | 0 |
| Hunting places | 522 | 325 | 194 | 1 | 3 |
| Houses and guildhalls | 1,038 | 989 | 6 | 6 | 43 |
| Static teleport sites | 894 | 874 | 14 | 0 | 6 |
| Raid and event definitions | 171 | 134 | 35 | 30 | 2 |
| Named dynamic gates | 3 | 1 | 2 | 2 | 0 |
| **Total** | **2,678** | **2,370** | **254** | **39** | **54** |

The reference is a census of the reachable lists and the two pinned donor maps and registries. It includes donor-only candidates where the evidence cannot establish retail placement or scheduling. Each family counts its own unit. A city and a hunt can share a name and still exercise different checks. **PRESENT** means the evidence threshold for that family was met. **PARTIAL** means a material slice exists or evidence stops short of active coverage. **DATA-ONLY** means the local declaration or source binding exists without the audited gameplay, and is included in the partial total. **MISSING** means the named entry or donor map link has no matching evidence in the audited path.

## What the world bundle contains

- **One global world, all 16 floors.** I checked the indexed B3 shard hashes and decoded their 32×32 sector tile counts. There are **1,209** floor-specific chunks of 256×256 map coordinates across **124** distinct horizontal chunk positions, **31,120** occupied sectors and **19,374,019** stored tiles. Declared bounds are x 1340–34263 and y 1643–33812. These bounds include outlying maps and do not imply continuous terrain. B3 starts with the Crystal base at `00ce02a5` and adds scoped terrain, object and link corrections, including traversal from `201189f8`. The release map files contain **17,972,761** tiles in Canary v3.6.1 and **19,492,788** in Crystal `201189f8`. Their tile totals are useful for scale and depend on each donor's map composition. [Placements index](../../../content/world/placements/index.json) · [World declaration](../../../content/world/worlds/worlds-00000-00000.json)
- **Regions and settlements.** The source has **22** city rows, **443** region rows, **63** island rows and **445** hunting-place rows. All **149** named region records that carry a position resolve to a nonempty B3 tile, and **60** island anchors resolve. The three island groupings without an individual anchor are the Forbidden Islands, Ice Islands and Shattered Isles. The other **294** region rows lack a position in that shard. Several of those are confirmed separately using wiki or runtime coordinates, including Newhaven, Targuna, Salgadora and the Radiant areas. There are **19** city hometown declarations and two additional native tutorial hometown bindings, IDs 33 and 34. The street index is empty. City and region declarations feed the compiler's subarea table. Player discovery membership is built from selected masks and reachable terrain. Hunting-place and island files supply map evidence, while ordinary monster placement comes from the separate spawn family. [Areas](../../../content/world/areas) · [Subarea compiler](../../../tools/world-bundle-compiler/src/compile/subareas.rs#L93) · [Newhaven and Targuna bindings](../../../tools/world-bundle-compiler/src/compile/subareas/source_towns.rs#L4)
- **Population.** Counting the indexed shards gives **55,085** normal, boss and Crystal supplement spawn-source records with **88,487** point declarations, plus **1,162** NPC placement records. Compiler admission checks creature bindings, ground, floor changes, protection zones and teleport cells. Node activation realizes the admitted table, and the held spawn files are outside these numbers. A declaration count gives an upper bound on actors admitted by this path. [Spawn index](../../../content/world/spawns/index.json) · [NPC placement index](../../../content/world/npc-placements/index.json) · [Compiler checks](../../../tools/world-bundle-compiler/src/compile.rs#L420) · [Node activation](../../../apps/game-server/src/node/serve.rs#L3560)
- **Housing.** There are **995** declared properties, comprising **878** private houses, **66** guildhalls and **51** shops. The client property ID identifies a house across donors, and the local source house ID ties its declaration to the B3 house tag. The node embeds the shards and checks this physical join before projecting a public catalogue. The six footprint mismatches in the gap table retain property metadata but lack this join. [House shards](../../../content/houses) · [Public catalogue owner](../../../apps/game-server/src/node/serve/public_house_catalogue.rs#L51) · [House command routing](../../../crates/gameplay/dispatch/src/gameplay_transport/connection/routing/house.rs#L36)
- **Teleports.** All **880** distinct authored source coordinates have a matching B3 portal attribute and a B3 destination tile. **874** of those sites match one of the two comparison maps. The compiler checks map attribute and transition agreement, and the floor-movement owner consumes the resolved destination. A second path handles authored quest and world-state gates. [Transitions](../../../content/world/transitions) · [Compiler parity](../../../tools/world-bundle-compiler/src/compile.rs#L136) · [Movement owner](../../../crates/gameplay/world/src/map/floor.rs#L173)
- **Raids.** The main catalogue has **240** declarations, **138** marked active and **102** inactive. The **122** evidence receipts are supporting records with overlapping identities. The scheduler embeds the catalogue, selects active variants and conditions them on world state before submitting to the durable schedule owner. The mechanics-status task points to AUD1125, whose W04 marks the raid and wave runtime DONE. The older snapshot in the task predates that wiring. W05d still records the seasonal bridge/Hare gaps and W16 records incomplete Summer 2026 admission and quest coverage. [Raid catalogue](../../../content/encounters/raids/catalogue.json) · [Catalogue reader](../../../crates/gameplay/encounter-rules/src/raid/catalogue.rs#L290) · [Node scheduler](../../../apps/game-server/src/node/raid_scheduler.rs#L90) · [Current mechanics ledger](../../../docs/architecture/reviews/MECHANICS-STATUS-2026-11-25.md#L195) · [Ledger pointer](../tasks/MECHANICS_STATUS.md#L3)

The classic mainland clusters around Ab'Dendriel, Carlin, Kazordoon, Thais and Venore are represented, as are the Edron/Cormaya cluster, Ice Islands and Svargrond, Darama (including Ankrahmun and Darashia), Port Hope/Tiquanda, Vandura/Liberty Bay, Yalahar, Zao/Farmine, Oramond/Rathleton, Quirefang, Roshamuul, Kilmaresh/Issavi and Marapur. B3 anchors also confirm Dawnport, Rookgaard, Newhaven, Targuna, Northport, Isle of Ada, Salgadora, Thalassara and Radiant Unbound. The newer terrain can be present while its multi-floor entry, quest or seasonal sequence remains open. The 149 committed region anchors are listed below.

## How entries were joined

- **Cities and geography.** Used the Cidades city headings, Rookgaard, Dawnport and BR-documented Newhaven and Targuna. City presence requires a hometown binding and a populated temple tile when citizenship is evidenced. Krailos and Feyrist qualify as settlements on physical evidence. For other geography, took named `Geografia → Locais` rows and additions from the 15.30/15.32 release pages, excluding navigation rows and cities already counted. A nonempty tile at the reference or source anchor qualifies physical presence. A named event site with an unwired access owner stays partial. The named dynamic gate rows cover the three inspected rotating/raid-controlled accesses with repository and donor evidence.
- **Hunting places.** Merged the two wiki lists with the paginated main-namespace hunting category. Deduplicated by normalized name within the family, checked redirects and used named donor aliases where identifiable. Compared B3 geometry within 12 tiles of the cited anchor and a non-encounter-bound ordinary spawn on catalogued walkable ground within 24 tiles on that floor. An adjacent-floor match required a reference creature, exact donor placement and proximity within 18 tiles, at most two floors away. Where the wiki did not name a creature and a local named record exists, used at least two ordinary donor-matched species within 12 tiles on the same floor. Followed Terrain-to-Item pointers and checked the spawn cell for protection zone, floor change and static portal evidence. This establishes a terrain and population slice. Multi-floor topology, quest admission, spawn density and all creature types remain outside that threshold. Geometry with unverified population or admission is **PARTIAL**.
- **Houses.** Merged physical Canary and Crystal XML rows with the BR house and guildhall tables by client ID, then unique normalized name or title. The Harbour Place 4/Harbour Street 4 join counts once because both resolve to client ID 10602. Presence requires a declaration and at least one matching house-tagged tile within its declared footprint. Six declared properties fail this join. The wiki-only rows remain gaps in the scoped reference while the official property list is blocked.
- **Static teleports.** Decoded both OTBM files, using the source x/y/z as the site ID and retaining destinations that have tiles in the same donor. Excluded zero, self and tileless destinations. Merged by source coordinate. Of **894** sites, **13** have conflicting donor destinations. An Oteryn match to either sourced destination counts as present if the local map attribute and landing tile also agree. The retained low-coordinate donor sites are weak retail evidence and appear after playable-world gaps. Script-owned teleports have no complete comparable OTBM list.
- **Raids.** Parsed all **62** Canary and **159** Crystal XML registrations and committed Canary Lua registrations under `scripts/raids`. Merged shared regional IDs and inspected aliases such as Orc Backpack and the Plains of Havoc Undead Army. Counted differently registered location variants separately when they have their own source files and placements. Compared path, stable raid key or unambiguous name against local catalogue records. Used the BR regional raid pages for the named wiki-only additions and the documented Echo Raid behavior. **PRESENT** for a donor registration means a schedulable local definition and wave owner exist. It does not establish exact retail odds, announcement timing or access rules. Inactive wiki evidence and a boss creature definition are insufficient by themselves.

## Gap table by player impact

Access and world-event gates come first, followed by confirmed missing high-impact encounters or terrain, player housing and traversal, other hunt and raid slices, and low-confidence outlying donor routes. **S** is a single record, link or footprint binding. **M** is a population, access or encounter slice. **L** is a world-state owner, substantial terrain or a multi-stage quest and access chain. An unverified hunt has a provisional size based on the evidence still needed.

| Impact | Family | Name or source ID | Status | Size | Oteryn evidence / remaining gap | Reference |
|---:|---|---|---|:---:|---|---|
| 1 | Named dynamic gates | Fury Gates | DATA-ONLY | L | Ten anchors and entry rules are sourced. The held owner lacks layer composition, a return action ID and eligible callbacks | [Source](<https://www.tibiawiki.com.br/wiki/Fury_Gate>) |
| 1 | Named dynamic gates | Nightmare Isles | DATA-ONLY | L | Three anchors and shared dungeon exist in source data. The held owner lacks variant composition, return UID and fenced callbacks | [Source](<https://www.tibiawiki.com.br/wiki/Nightmare_Isles>) |
| 1 | Cities and starter hubs | Dawnport | PARTIAL | M | Temple 32064/31894/6 with B3 items, town ID 2. Ledger S16d excludes full trial rooms, doors and equipment | [Source](<https://www.tibiawiki.com.br/wiki/Dawnport>) |
| 1 | Other geography | Great Expedition Isle | PARTIAL | L | Area record and 625 same-floor tiles near 33932/31027/7. Annual access and the shared expedition lifecycle are absent | [Source](<https://www.tibiawiki.com.br/wiki/Great_Expedition_Isle>) |
| 1 | Other geography | Great Expedition Wharf | PARTIAL | L | Area record and 625 same-floor tiles near 32222/32495/7. Annual access and the shared expedition lifecycle are absent | [Source](<https://www.tibiawiki.com.br/wiki/Great_Expedition_Wharf>) |
| 1 | Raid and event definitions | Echo Raids | PARTIAL | L | Kill-origin portals, three outcome families and 10-minute child expiry are wired. The 30-minute per-subarea source was not found, Warden adds are 7–12 and the other outcome weights are assumed | [Source](<https://www.tibiawiki.com.br/wiki/Echo_Raids>) |
| 2 | Hunting places | Pantibian Course I | MISSING | L | No matched area/hunt record or B3 tiles at 33962/31647/15 | [Source](<https://www.tibiawiki.com.br/wiki/Pantibian_Course_I>) |
| 2 | Hunting places | Pantibian Course II | MISSING | L | No matched area/hunt record or B3 tiles at 34014/31622/15 | [Source](<https://www.tibiawiki.com.br/wiki/Pantibian_Course_II>) |
| 2 | Hunting places | Pantibian Course V | MISSING | L | No matched area/hunt record or B3 tiles at 33871/31633/15 | [Source](<https://www.tibiawiki.com.br/wiki/Pantibian_Course_V>) |
| 2 | Raid and event definitions | White Pale at Edron (edron.white-pale) | MISSING | L | Canary places this variant at 33264/31875/11. The Oteryn Darashia White Pale raid has a separate location | [Source](<https://github.com/opentibiabr/canary/blob/666a60f6fef803b043cbaf1c7b5fab219da9bfa9/data-otservbr-global/scripts/raids/bosses/white_pale.lua>) |
| 2 | Hunting places | Abandoned Headquarters | DATA-ONLY | L | Named record (Abandoned Headquarters) with no local B3 tiles at 33918/32109/15 | [Source](<https://www.tibiawiki.com.br/wiki/Abandoned_Headquarters>) |
| 2 | Raid and event definitions | abdendriel.chayenne (abdendriel/chayenne.xml) | DATA-ONLY | M | abdendriel.chayenne (raid:abdendriel.chayenne) has inactive catalogue entry | [Source](<https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/raids/abdendriel/chayenne.xml>) |
| 2 | Raid and event definitions | Gaz'haragoth (roshamuul/gaz_haragoth.xml) | DATA-ONLY | L | Gaz'haragoth (raid:roshamuul.gaz_haragoth) has inactive catalogue entry | [Source](<https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/raids/roshamuul/gaz_haragoth.xml>) |
| 2 | Raid and event definitions | Ghazbaran Raid in the Formorgar Mines (svargrond/ghazbaran.xml) | DATA-ONLY | L | Ghazbaran Raid in the Formorgar Mines (raid:svargrond.ghazbaran) has inactive catalogue entry | [Source](<https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/raids/svargrond/ghazbaran.xml>) |
| 2 | Raid and event definitions | Morshabaal near Edron | DATA-ONLY | L | Named inactive encounter has no resolved raid schedule or wave area | [Source](<https://www.tibiawiki.com.br/wiki/Morshabaal>) |
| 2 | Raid and event definitions | The Halloween Hare | DATA-ONLY | M | Inactive raid record holds immediate-post-save firing anchor. Halloween calendar alone does not schedule this raid | [Source](<https://www.tibiawiki.com.br/wiki/Invas%C3%B5es_em_Rookgaard>) |
| 2 | Hunting places | Adaean Crystal Mines | PARTIAL | M | 625 local B3 tiles near 33892/32128/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Adaean_Crystal_Mines>) |
| 2 | Hunting places | Adaean Shore | PARTIAL | M | 625 local B3 tiles near 33909/32186/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Adaean_Shore>) |
| 2 | Hunting places | Adaean Silver Mines | PARTIAL | M | 625 local B3 tiles near 33859/32200/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Adaean_Silver_Mines>) |
| 2 | Hunting places | Arean Outskirts | PARTIAL | M | 625 local B3 tiles near 33920/32135/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Arean_Outskirts>) |
| 2 | Hunting places | Asura Citadel | PARTIAL | M | Geometry near 33874/32678/8 with True Midnight Asura on B3 ground at 33872/32679/8, with the full quest or admission chain open in W16 | [Source](<https://www.tibiawiki.com.br/wiki/Asura_Citadel>) |
| 2 | Hunting places | Forbidden Gardens | PARTIAL | M | 625 local B3 tiles near 33873/32595/8. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Forbidden_Gardens>) |
| 2 | Hunting places | Moonstone Crater | PARTIAL | M | Geometry near 34141/32663/7 with Moonstone Excavator on B3 ground at 34136/32648/7, with the full quest or admission chain open in W16 | [Source](<https://www.tibiawiki.com.br/wiki/Moonstone_Crater>) |
| 2 | Hunting places | Radiant Ascendancy | PARTIAL | M | Geometry near 33991/32637/2 with Radiant Zealot on B3 ground at 33991/32640/2, with the full quest or admission chain open in W16 | [Source](<https://www.tibiawiki.com.br/wiki/Radiant_Ascendancy>) |
| 2 | Hunting places | Radiant Skyhold | PARTIAL | M | Geometry near 33991/32637/5 with Radiant Acolyte on B3 ground at 33984/32640/5, with the full quest or admission chain open in W16 | [Source](<https://www.tibiawiki.com.br/wiki/Radiant_Skyhold>) |
| 2 | Hunting places | Thalassara Surroundings | PARTIAL | M | Geometry near 34138/32543/7 with Moonspawn Blightspitter on B3 ground at 34141/32536/7, with the full quest or admission chain open in W16 | [Source](<https://www.tibiawiki.com.br/wiki/Thalassara_Surroundings>) |
| 2 | Raid and event definitions | A Piece of Cake | PARTIAL | M | Calendar and live raid run. W05d still flags source item 48227 for bridge access | [Source](<https://www.tibiawiki.com.br/wiki/A_Piece_of_Cake>) |
| 2 | Raid and event definitions | furyfate.furyosa (fury_gate/furyosa.xml) | PARTIAL | M | Wave is authored and scheduled conditionally. HELD Fury Gates prevents eligible firings | [Source](<https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/raids/fury_gate/furyosa.xml>) |
| 2 | Raid and event definitions | The Pale Count (darashia/the_pale_count.xml) | PARTIAL | L | Independent boss spawn exists. Timed lair exit and access gate hold the raid catalogue entry | [Source](<https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/raids/darashia/the_pale_count.xml>) |
| 3 | Houses and guildhalls | Greenshore Village 4 | MISSING | M | No house declaration matching the wiki name | [Source](<https://www.tibiawiki.com.br/wiki/Greenshore_Village_4>) |
| 3 | Houses and guildhalls | Greenshore Village 5 | MISSING | M | No house declaration matching the wiki name | [Source](<https://www.tibiawiki.com.br/wiki/Greenshore_Village_5>) |
| 3 | Houses and guildhalls | Lower Barracks 11 | MISSING | M | No house declaration matching the wiki name | [Source](<https://www.tibiawiki.com.br/wiki/Lower_Barracks_11>) |
| 3 | Houses and guildhalls | Lower Barracks 12 | MISSING | M | No house declaration matching the wiki name | [Source](<https://www.tibiawiki.com.br/wiki/Lower_Barracks_12>) |
| 3 | Houses and guildhalls | Lower Barracks 13 | MISSING | M | No house declaration matching the wiki name | [Source](<https://www.tibiawiki.com.br/wiki/Lower_Barracks_13>) |
| 3 | Houses and guildhalls | Lower Barracks 14 | MISSING | M | No house declaration matching the wiki name | [Source](<https://www.tibiawiki.com.br/wiki/Lower_Barracks_14>) |
| 3 | Houses and guildhalls | Lower Barracks 15 | MISSING | M | No house declaration matching the wiki name | [Source](<https://www.tibiawiki.com.br/wiki/Lower_Barracks_15>) |
| 3 | Houses and guildhalls | Lower Barracks 16 | MISSING | M | No house declaration matching the wiki name | [Source](<https://www.tibiawiki.com.br/wiki/Lower_Barracks_16>) |
| 3 | Houses and guildhalls | Lower Barracks 17 | MISSING | M | No house declaration matching the wiki name | [Source](<https://www.tibiawiki.com.br/wiki/Lower_Barracks_17>) |
| 3 | Houses and guildhalls | Lower Barracks 18 | MISSING | M | No house declaration matching the wiki name | [Source](<https://www.tibiawiki.com.br/wiki/Lower_Barracks_18>) |
| 3 | Houses and guildhalls | Lower Barracks 19 | MISSING | M | No house declaration matching the wiki name | [Source](<https://www.tibiawiki.com.br/wiki/Lower_Barracks_19>) |
| 3 | Houses and guildhalls | Lower Barracks 20 | MISSING | M | No house declaration matching the wiki name | [Source](<https://www.tibiawiki.com.br/wiki/Lower_Barracks_20>) |
| 3 | Houses and guildhalls | Lower Barracks 21 | MISSING | M | No house declaration matching the wiki name | [Source](<https://www.tibiawiki.com.br/wiki/Lower_Barracks_21>) |
| 3 | Houses and guildhalls | Lower Barracks 22 | MISSING | M | No house declaration matching the wiki name | [Source](<https://www.tibiawiki.com.br/wiki/Lower_Barracks_22>) |
| 3 | Houses and guildhalls | Lower Barracks 23 | MISSING | M | No house declaration matching the wiki name | [Source](<https://www.tibiawiki.com.br/wiki/Lower_Barracks_23>) |
| 3 | Houses and guildhalls | Lower Barracks 24 | MISSING | M | No house declaration matching the wiki name | [Source](<https://www.tibiawiki.com.br/wiki/Lower_Barracks_24>) |
| 3 | Houses and guildhalls | Magician's Alley 5d | MISSING | M | No house declaration matching the wiki name | [Source](<https://www.tibiawiki.com.br/wiki/Magician's_Alley_5d>) |
| 3 | Houses and guildhalls | Magician's Alley 5e | MISSING | M | No house declaration matching the wiki name | [Source](<https://www.tibiawiki.com.br/wiki/Magician's_Alley_5e>) |
| 3 | Houses and guildhalls | Nobility Quarter 6 | MISSING | M | No house declaration matching the wiki name | [Source](<https://www.tibiawiki.com.br/wiki/Nobility_Quarter_6>) |
| 3 | Houses and guildhalls | Nobility Quarter 7 | MISSING | M | No house declaration matching the wiki name | [Source](<https://www.tibiawiki.com.br/wiki/Nobility_Quarter_7>) |
| 3 | Houses and guildhalls | Nobility Quarter 8 | MISSING | M | No house declaration matching the wiki name | [Source](<https://www.tibiawiki.com.br/wiki/Nobility_Quarter_8>) |
| 3 | Houses and guildhalls | Nobility Quarter 9 | MISSING | M | No house declaration matching the wiki name | [Source](<https://www.tibiawiki.com.br/wiki/Nobility_Quarter_9>) |
| 3 | Houses and guildhalls | Outlaw Camp 10 | MISSING | M | No house declaration matching the wiki name | [Source](<https://www.tibiawiki.com.br/wiki/Outlaw_Camp_10>) |
| 3 | Houses and guildhalls | Outlaw Camp 11 | MISSING | M | No house declaration matching the wiki name | [Source](<https://www.tibiawiki.com.br/wiki/Outlaw_Camp_11>) |
| 3 | Houses and guildhalls | Outlaw Camp 12 (Shop) | MISSING | M | No house declaration matching the wiki name | [Source](<https://www.tibiawiki.com.br/wiki/Outlaw_Camp_12_(Shop)>) |
| 3 | Houses and guildhalls | Outlaw Camp 5 | MISSING | M | No house declaration matching the wiki name | [Source](<https://www.tibiawiki.com.br/wiki/Outlaw_Camp_5>) |
| 3 | Houses and guildhalls | Outlaw Camp 6 | MISSING | M | No house declaration matching the wiki name | [Source](<https://www.tibiawiki.com.br/wiki/Outlaw_Camp_6>) |
| 3 | Houses and guildhalls | Outlaw Camp 8 | MISSING | M | No house declaration matching the wiki name | [Source](<https://www.tibiawiki.com.br/wiki/Outlaw_Camp_8>) |
| 3 | Houses and guildhalls | Sorcerer's Avenue Labs 2d | MISSING | M | No house declaration matching the wiki name | [Source](<https://www.tibiawiki.com.br/wiki/Sorcerer's_Avenue_Labs_2d>) |
| 3 | Houses and guildhalls | Sorcerer's Avenue Labs 2e | MISSING | M | No house declaration matching the wiki name | [Source](<https://www.tibiawiki.com.br/wiki/Sorcerer's_Avenue_Labs_2e>) |
| 3 | Houses and guildhalls | Sorcerer's Avenue Labs 2f | MISSING | M | No house declaration matching the wiki name | [Source](<https://www.tibiawiki.com.br/wiki/Sorcerer's_Avenue_Labs_2f>) |
| 3 | Houses and guildhalls | Straycat's Corner 3 | MISSING | M | No house declaration matching the wiki name | [Source](<https://www.tibiawiki.com.br/wiki/Straycat's_Corner_3>) |
| 3 | Houses and guildhalls | Suntower (Guildhall) | MISSING | M | No house declaration matching the wiki name | [Source](<https://www.tibiawiki.com.br/wiki/Suntower_(Guildhall)>) |
| 3 | Houses and guildhalls | Tunnel Gardens 10 | MISSING | M | No house declaration matching the wiki name | [Source](<https://www.tibiawiki.com.br/wiki/Tunnel_Gardens_10>) |
| 3 | Houses and guildhalls | Tunnel Gardens 11 | MISSING | M | No house declaration matching the wiki name | [Source](<https://www.tibiawiki.com.br/wiki/Tunnel_Gardens_11>) |
| 3 | Houses and guildhalls | Tunnel Gardens 12 | MISSING | M | No house declaration matching the wiki name | [Source](<https://www.tibiawiki.com.br/wiki/Tunnel_Gardens_12>) |
| 3 | Houses and guildhalls | Upper Barracks 10 | MISSING | M | No house declaration matching the wiki name | [Source](<https://www.tibiawiki.com.br/wiki/Upper_Barracks_10>) |
| 3 | Houses and guildhalls | Upper Barracks 11 | MISSING | M | No house declaration matching the wiki name | [Source](<https://www.tibiawiki.com.br/wiki/Upper_Barracks_11>) |
| 3 | Houses and guildhalls | Upper Barracks 12 | MISSING | M | No house declaration matching the wiki name | [Source](<https://www.tibiawiki.com.br/wiki/Upper_Barracks_12>) |
| 3 | Houses and guildhalls | Upper Barracks 6 | MISSING | M | No house declaration matching the wiki name | [Source](<https://www.tibiawiki.com.br/wiki/Upper_Barracks_6>) |
| 3 | Houses and guildhalls | Upper Barracks 7 | MISSING | M | No house declaration matching the wiki name | [Source](<https://www.tibiawiki.com.br/wiki/Upper_Barracks_7>) |
| 3 | Houses and guildhalls | Upper Barracks 8 | MISSING | M | No house declaration matching the wiki name | [Source](<https://www.tibiawiki.com.br/wiki/Upper_Barracks_8>) |
| 3 | Houses and guildhalls | Upper Barracks 9 | MISSING | M | No house declaration matching the wiki name | [Source](<https://www.tibiawiki.com.br/wiki/Upper_Barracks_9>) |
| 3 | Static teleport sites | 34040/32441/14 → 34064/32439/14 (item 36973) | MISSING | M | No Transition for source coordinate and one or both B3 endpoint tiles absent | [Source](<https://github.com/opentibiabr/canary/releases/download/v3.6.1/otservbr.otbm>) |
| 3 | Static teleport sites | 34040/32477/14 → 34068/32472/14 (item 36973) | MISSING | M | No Transition for source coordinate and one or both B3 endpoint tiles absent | [Source](<https://github.com/opentibiabr/canary/releases/download/v3.6.1/otservbr.otbm>) |
| 3 | Static teleport sites | 34062/32441/14 → 33894/32356/9 (item 36973) | MISSING | M | No Transition for source coordinate and one or both B3 endpoint tiles absent | [Source](<https://github.com/opentibiabr/canary/releases/download/v3.6.1/otservbr.otbm>) |
| 3 | Houses and guildhalls | Lower Barracks 4 | DATA-ONLY | S | House declaration ID 30502 has no matching house ID on its declared B3 footprint | [Source](<https://www.tibiawiki.com.br/wiki/Lower_Barracks_4>) |
| 3 | Houses and guildhalls | Lower Barracks 5 | DATA-ONLY | S | House declaration ID 30504 has no matching house ID on its declared B3 footprint | [Source](<https://www.tibiawiki.com.br/wiki/Lower_Barracks_5>) |
| 3 | Houses and guildhalls | Lower Barracks 6 | DATA-ONLY | S | House declaration ID 30510 has no matching house ID on its declared B3 footprint | [Source](<https://www.tibiawiki.com.br/wiki/Lower_Barracks_6>) |
| 3 | Houses and guildhalls | Lower Barracks 7 | DATA-ONLY | S | House declaration ID 30512 has no matching house ID on its declared B3 footprint | [Source](<https://www.tibiawiki.com.br/wiki/Lower_Barracks_7>) |
| 3 | Houses and guildhalls | Theater Avenue 8a | DATA-ONLY | S | House declaration ID 20314 has no matching house ID on its declared B3 footprint | [Source](<https://www.tibiawiki.com.br/wiki/Theater_Avenue_8a>) |
| 3 | Houses and guildhalls | Theater Avenue 8b | DATA-ONLY | S | House declaration ID 20315 has no matching house ID on its declared B3 footprint | [Source](<https://www.tibiawiki.com.br/wiki/Theater_Avenue_8b>) |
| 3 | Static teleport sites | 32453/32507/7 → 32446/32502/7 (item 1949) | PARTIAL | S | Both B3 tiles exist. Static Transition absent | [Source](<https://github.com/opentibiabr/canary/releases/download/v3.6.1/otservbr.otbm>) |
| 3 | Static teleport sites | 32953/31486/6 → 32953/31483/6 (item 1959) | PARTIAL | S | Both B3 tiles exist. Static Transition absent | [Source](<https://github.com/opentibiabr/canary/releases/download/v3.6.1/otservbr.otbm>) |
| 3 | Static teleport sites | 32964/31477/2 → 32967/31481/2 (item 1949) | PARTIAL | S | Both B3 tiles exist. Static Transition absent | [Source](<https://github.com/opentibiabr/canary/releases/download/v3.6.1/otservbr.otbm>) |
| 3 | Static teleport sites | 32964/31482/2 → 32967/31476/2 (item 1949) | PARTIAL | S | Both B3 tiles exist. Static Transition absent | [Source](<https://github.com/opentibiabr/canary/releases/download/v3.6.1/otservbr.otbm>) |
| 3 | Static teleport sites | 33035/31115/15 → 33060/31121/14 (item 1949) | PARTIAL | S | Both B3 tiles exist. Static Transition absent | [Source](<https://github.com/opentibiabr/canary/releases/download/v3.6.1/otservbr.otbm>) |
| 3 | Static teleport sites | 33040/31080/15 → 33052/31085/14 (item 1949) | PARTIAL | S | Both B3 tiles exist. Static Transition absent | [Source](<https://github.com/opentibiabr/canary/releases/download/v3.6.1/otservbr.otbm>) |
| 3 | Static teleport sites | 33092/31079/15 → 33101/31086/14 (item 1949) | PARTIAL | S | Both B3 tiles exist. Static Transition absent | [Source](<https://github.com/opentibiabr/canary/releases/download/v3.6.1/otservbr.otbm>) |
| 3 | Static teleport sites | 33094/31120/15 → 33100/31116/14 (item 1949) | PARTIAL | S | Both B3 tiles exist. Static Transition absent | [Source](<https://github.com/opentibiabr/canary/releases/download/v3.6.1/otservbr.otbm>) |
| 3 | Static teleport sites | 33211/32701/13 → 33212/32698/14 (item 1949) | PARTIAL | S | Both B3 tiles exist. Static Transition absent | [Source](<https://github.com/opentibiabr/canary/releases/download/v3.6.1/otservbr.otbm>) |
| 3 | Static teleport sites | 33883/32739/8 → 33883/32739/7 (item 21741) | PARTIAL | S | Both B3 tiles exist. Static Transition absent | [Source](<https://github.com/opentibiabr/canary/releases/download/v3.6.1/otservbr.otbm>) |
| 3 | Static teleport sites | 33884/32741/7 → 33882/32740/8 (item 21739) | PARTIAL | S | Both B3 tiles exist. Static Transition absent | [Source](<https://github.com/opentibiabr/canary/releases/download/v3.6.1/otservbr.otbm>) |
| 3 | Static teleport sites | 33905/31636/9 → 33871/31533/7 (item 1949) | PARTIAL | S | Both B3 tiles exist. Static Transition absent | [Source](<https://github.com/opentibiabr/canary/releases/download/v3.6.1/otservbr.otbm>) |
| 3 | Static teleport sites | 33928/31638/9 → 33871/31533/7 (item 1949) | PARTIAL | S | Both B3 tiles exist. Static Transition absent | [Source](<https://github.com/opentibiabr/canary/releases/download/v3.6.1/otservbr.otbm>) |
| 3 | Static teleport sites | 34058/32406/14 → 33877/32399/10 (item 36973) | PARTIAL | S | Both B3 tiles exist. Static Transition absent | [Source](<https://github.com/opentibiabr/canary/releases/download/v3.6.1/otservbr.otbm>) |
| 4 | Raid and event definitions | Water Buffalo (venore/water_buffalo.xml) | MISSING | M | No corresponding active or inactive raid ID found | [Source](<https://github.com/opentibiabr/canary/blob/666a60f6fef803b043cbaf1c7b5fab219da9bfa9/data-otservbr-global/raids/venore/water_buffalo.xml>) |
| 4 | Raid and event definitions | Amazon Raid North of Carlin (carlin/amazons.xml) | DATA-ONLY | M | Amazon Raid North of Carlin (raid:carlin.amazons) has inactive catalogue entry | [Source](<https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/raids/carlin/amazons.xml>) |
| 4 | Raid and event definitions | Barbarian Raid in On Svargrond (svargrond/barbarians_svargrond1.xml) | DATA-ONLY | M | Barbarian Raid in On Svargrond (raid:svargrond.barbarianssvargrond1) has inactive catalogue entry | [Source](<https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/raids/svargrond/barbarians_svargrond1.xml>) |
| 4 | Raid and event definitions | Cobra Raid in Mountain Tomb (ankrahmun/cobras.xml) | DATA-ONLY | M | Cobra Raid in Mountain Tomb (raid:ankrahmun.cobras) has inactive catalogue entry | [Source](<https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/raids/ankrahmun/cobras.xml>) |
| 4 | Raid and event definitions | Dragon raid on Draconia (abdendriel/dragons.xml) | DATA-ONLY | M | Dragon raid on Draconia (raid:abdendriel.dragons) has inactive catalogue entry | [Source](<https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/raids/abdendriel/dragons.xml>) |
| 4 | Raid and event definitions | Dwarf Soldier raid in Cormaya | DATA-ONLY | M | Inactive Cormaya raid record lacks resolved schedule and wave area | [Source](<https://www.tibiawiki.com.br/wiki/Invas%C3%B5es_em_Edron>) |
| 4 | Raid and event definitions | Gargoyle Raid in Oasis Tomb (ankrahmun/gargoyles.xml) | DATA-ONLY | M | Gargoyle Raid in Oasis Tomb (raid:ankrahmun.gargoyles) has inactive catalogue entry | [Source](<https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/raids/ankrahmun/gargoyles.xml>) |
| 4 | Raid and event definitions | Giant Spider Raid on Plains of Havoc (venore/the_old_widow.xml) | DATA-ONLY | M | Giant Spider Raid on Plains of Havoc (raid:venore.the_old_widow) has inactive catalogue entry | [Source](<https://github.com/opentibiabr/canary/blob/666a60f6fef803b043cbaf1c7b5fab219da9bfa9/data-otservbr-global/scripts/raids/bosses/the_old_widow.lua>) |
| 4 | Raid and event definitions | Goblin Raid from Femor Hills (kazordoon/goblins.xml) | DATA-ONLY | M | Goblin Raid from Femor Hills (raid:kazordoon.goblins) has inactive catalogue entry | [Source](<https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/raids/kazordoon/goblins.xml>) |
| 4 | Raid and event definitions | Hunters and Wild Warriors in Edron | DATA-ONLY | M | Separate Edron-area entry has unresolved waves and schedule | [Source](<https://www.tibiawiki.com.br/wiki/Invas%C3%B5es_em_Edron>) |
| 4 | Raid and event definitions | Hunters Raid north of Green Claw Swamp (venore/hunters.xml) | DATA-ONLY | M | Hunters Raid north of Green Claw Swamp (raid:venore.hunters) has inactive catalogue entry | [Source](<https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/raids/venore/hunters.xml>) |
| 4 | Raid and event definitions | Lancer Beetles raid on Muggy Plains (farmine/the_blightfather.xml) | DATA-ONLY | M | Lancer Beetles raid on Muggy Plains (raid:farmine.blightfather) has inactive catalogue entry | [Source](<https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/raids/farmine/the_blightfather.xml>) |
| 4 | Raid and event definitions | Lesser Undead Raid on Ghostlands (carlin/lesser_undeads.xml) | DATA-ONLY | M | Lesser Undead Raid on Ghostlands (raid:carlin.lesserundeads) has inactive catalogue entry | [Source](<https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/raids/carlin/lesser_undeads.xml>) |
| 4 | Raid and event definitions | Nomad Raid near Ankrahmun (ankrahmun/nomads.xml) | DATA-ONLY | M | Nomad Raid near Ankrahmun (raid:ankrahmun.nomads) has inactive catalogue entry | [Source](<https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/raids/ankrahmun/nomads.xml>) |
| 4 | Raid and event definitions | oramond.ravenger (oramond/the_ravenger.xml) | DATA-ONLY | M | oramond.ravenger (raid:oramond.ravenger) has inactive catalogue entry | [Source](<https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/raids/oramond/the_ravenger.xml>) |
| 4 | Raid and event definitions | Orc Raid on Thais (thais/orcs.xml) | DATA-ONLY | M | Orc Raid on Thais (raid:thais.orcs) has inactive catalogue entry | [Source](<https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/raids/thais/orcs.xml>) |
| 4 | Raid and event definitions | Orcs raid on Zzaion (farmine/zulazza_the_corruptor.xml) | DATA-ONLY | M | Orcs raid on Zzaion (raid:farmine.zulazzathecorruptor) has inactive catalogue entry | [Source](<https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/raids/farmine/zulazza_the_corruptor.xml>) |
| 4 | Raid and event definitions | porthope.gorga (port_hope/gorga.xml) | DATA-ONLY | M | porthope.gorga (raid:porthope.gorga) has inactive catalogue entry | [Source](<https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/raids/port_hope/gorga.xml>) |
| 4 | Raid and event definitions | Quara Scout Raid on Liberty Bay Plantations (liberty_bay/quaras.xml) | DATA-ONLY | M | Quara Scout Raid on Liberty Bay Plantations (raid:libertybay.quaras) has inactive catalogue entry | [Source](<https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/raids/liberty_bay/quaras.xml>) |
| 4 | Raid and event definitions | Rotrender in Azzilon | DATA-ONLY | M | Inactive Azzilon raid record lacks resolved schedule and wave area | [Source](<https://www.tibiawiki.com.br/wiki/Invas%C3%B5es_em_Edron>) |
| 4 | Raid and event definitions | Serpent Spawn Raid in Deeper Banuta (port_hope/serpent_spawns.xml) | DATA-ONLY | M | Serpent Spawn Raid in Deeper Banuta (raid:porthope.serpentspawns) has inactive catalogue entry | [Source](<https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/raids/port_hope/serpent_spawns.xml>) |
| 4 | Raid and event definitions | Sir Leopold in Book World | DATA-ONLY | M | Inactive Book World raid record lacks resolved schedule and wave area | [Source](<https://www.tibiawiki.com.br/wiki/Invas%C3%B5es_em_Edron>) |
| 4 | Raid and event definitions | Terramite Raid near Ankrahmun (ankrahmun/terramites.xml) | DATA-ONLY | M | Terramite Raid near Ankrahmun (raid:ankrahmun.terramites) has inactive catalogue entry | [Source](<https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/raids/ankrahmun/terramites.xml>) |
| 4 | Raid and event definitions | Troll Raid North-West of Carlin (carlin/trolls.xml) | DATA-ONLY | M | Troll Raid North-West of Carlin (raid:carlin.trolls) has inactive catalogue entry | [Source](<https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/raids/carlin/trolls.xml>) |
| 4 | Raid and event definitions | Undead Raid on Ghostlands (carlin/undeads.xml) | DATA-ONLY | M | Undead Raid on Ghostlands (raid:carlin.undeads) has inactive catalogue entry | [Source](<https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/raids/carlin/undeads.xml>) |
| 4 | Raid and event definitions | War Wolf Raid on Ab'Dendriel (abdendriel/warwolves.xml) | DATA-ONLY | M | War Wolf Raid on Ab'Dendriel (raid:abdendriel.warwolves) has inactive catalogue entry | [Source](<https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/raids/abdendriel/warwolves.xml>) |
| 4 | Hunting places | Ancestorial Grounds | PARTIAL | M | 625 local B3 tiles near 33521/31166/15. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Ancestorial_Grounds>) |
| 4 | Hunting places | Ankrahmun Pharaoh Tombs (Ancient Ruins) | PARTIAL | M | 625 local B3 tiles near 33208/32591/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Ankrahmun_Pharaoh_Tombs_(Ancient_Ruins)>) |
| 4 | Hunting places | Ankrahmun Pharaoh Tombs (Curse) | PARTIAL | M | 623 local B3 tiles near 33033/32711/6. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Ankrahmun_Pharaoh_Tombs_(Curse)>) |
| 4 | Hunting places | Ankrahmun Pharaoh Tombs (Library) | PARTIAL | M | 625 local B3 tiles near 33142/32838/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Ankrahmun_Pharaoh_Tombs_(Library)>) |
| 4 | Hunting places | Ankrahmun Pharaoh Tombs (Mountain) | PARTIAL | M | 625 local B3 tiles near 33133/32568/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Ankrahmun_Pharaoh_Tombs_(Mountain)>) |
| 4 | Hunting places | Ankrahmun Pharaoh Tombs (Oasis) | PARTIAL | M | 625 local B3 tiles near 33133/32640/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Ankrahmun_Pharaoh_Tombs_(Oasis)>) |
| 4 | Hunting places | Ankrahmun Pharaoh Tombs (Peninsula) | PARTIAL | M | 625 local B3 tiles near 33027/32869/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Ankrahmun_Pharaoh_Tombs_(Peninsula)>) |
| 4 | Hunting places | Ankrahmun Pharaoh Tombs (Shadow) | PARTIAL | M | 625 local B3 tiles near 33255/32833/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Ankrahmun_Pharaoh_Tombs_(Shadow)>) |
| 4 | Hunting places | Ankrahmun Pharaoh Tombs (Stone) | PARTIAL | M | 625 local B3 tiles near 33282/32743/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Ankrahmun_Pharaoh_Tombs_(Stone)>) |
| 4 | Hunting places | Ankrahmun Pharaoh Tombs (Tarpit) | PARTIAL | M | 625 local B3 tiles near 33233/32704/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Ankrahmun_Pharaoh_Tombs_(Tarpit)>) |
| 4 | Hunting places | Bandit Caves | PARTIAL | M | 625 local B3 tiles near 32555/32678/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Bandit_Caves>) |
| 4 | Hunting places | Banor's Eye | PARTIAL | M | 625 local B3 tiles near 32246/31588/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Banor's_Eye>) |
| 4 | Hunting places | Banshee Temple | PARTIAL | M | 625 local B3 tiles near 32260/31905/13. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Banshee_Temple>) |
| 4 | Hunting places | Beregar | PARTIAL | M | 625 local B3 tiles near 32583/31445/9. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Beregar>) |
| 4 | Hunting places | Black Knight Villa | PARTIAL | M | 625 local B3 tiles near 32827/31961/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Black_Knight_Villa>) |
| 4 | Hunting places | Black Sphinx Estate | PARTIAL | M | 625 local B3 tiles near 32832/31675/8. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Black_Sphinx_Estate>) |
| 4 | Hunting places | Blue Valley | PARTIAL | M | 625 local B3 tiles near 33603/31469/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Blue_Valley>) |
| 4 | Hunting places | Bog Raider Cave | PARTIAL | M | 625 local B3 tiles near 33303/31784/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Bog_Raider_Cave>) |
| 4 | Hunting places | Cake Keep Isle | PARTIAL | M | 625 local B3 tiles near 33308/32083/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Cake_Keep_Isle>) |
| 4 | Hunting places | Candia | PARTIAL | M | 625 local B3 tiles near 33397/32137/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Candia>) |
| 4 | Hunting places | Central Steppe | PARTIAL | M | 625 local B3 tiles near 33813/31584/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Central_Steppe>) |
| 4 | Hunting places | Chyllfroest Island | PARTIAL | M | 625 local B3 tiles near 32049/31041/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Chyllfroest_Island>) |
| 4 | Hunting places | Chyllfroest Lost World | PARTIAL | M | 586 local B3 tiles near 32126/30996/8. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Chyllfroest_Lost_World>) |
| 4 | Hunting places | Claustrophobic Inferno | PARTIAL | M | 625 local B3 tiles near 34011/31014/9. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Claustrophobic_Inferno>) |
| 4 | Hunting places | Cobra Bastion | PARTIAL | M | 625 local B3 tiles near 33301/32647/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Cobra_Bastion>) |
| 4 | Hunting places | Cormaya | PARTIAL | M | 625 local B3 tiles near 33310/31998/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Cormaya>) |
| 4 | Hunting places | Corrupted Gardens | PARTIAL | M | 625 local B3 tiles near 33156/31118/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Corrupted_Gardens>) |
| 4 | Hunting places | Cosmic Chamber | PARTIAL | M | 625 local B3 tiles near 32816/32870/13. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Cosmic_Chamber>) |
| 4 | Hunting places | Crumbling Caverns | PARTIAL | M | 476 local B3 tiles near 33394/31834/10. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Crumbling_Caverns>) |
| 4 | Hunting places | Cults of Tibia (Prosperity) | PARTIAL | M | 544 local B3 tiles near 33264/32146/8. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Cults_of_Tibia_(Prosperity)>) |
| 4 | Hunting places | Cults of Tibia (The Barkless) | PARTIAL | M | 617 local B3 tiles near 32720/31464/8. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Cults_of_Tibia_(The_Barkless)>) |
| 4 | Hunting places | Cults of Tibia (The Humans) | PARTIAL | M | 625 local B3 tiles near 32351/31679/8. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Cults_of_Tibia_(The_Humans)>) |
| 4 | Hunting places | Cults of Tibia (The Minotaurs) | PARTIAL | M | 625 local B3 tiles near 31937/32465/8. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Cults_of_Tibia_(The_Minotaurs)>) |
| 4 | Hunting places | Darama Dragon Lair | PARTIAL | M | 625 local B3 tiles near 33265/32276/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Darama_Dragon_Lair>) |
| 4 | Hunting places | Daramian Mountain Scarab Lair | PARTIAL | M | 625 local B3 tiles near 33080/32545/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Daramian_Mountain_Scarab_Lair>) |
| 4 | Hunting places | Daramian Scarab Lairs | PARTIAL | M | 625 local B3 tiles near 33276/32582/8. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Daramian_Scarab_Lairs>) |
| 4 | Hunting places | Darashia Catacombs | PARTIAL | M | 625 local B3 tiles near 33281/32445/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Darashia_Catacombs>) |
| 4 | Hunting places | Dawnport Underground Dungeons South | PARTIAL | M | 625 local B3 tiles near 32042/31920/8. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Dawnport_Underground_Dungeons_South>) |
| 4 | Hunting places | Deathling Menace | PARTIAL | M | 551 local B3 tiles near 32366/32536/8. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Deathling_Menace>) |
| 4 | Hunting places | Deep Hub Crystal Dungeon | PARTIAL | M | 616 local B3 tiles near 33775/32205/14. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Deep_Hub_Crystal_Dungeon>) |
| 4 | Hunting places | Deep Hub Fungus Dungeon | PARTIAL | M | 610 local B3 tiles near 33837/32126/14. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Deep_Hub_Fungus_Dungeon>) |
| 4 | Hunting places | Deep Hub Magma Dungeon | PARTIAL | M | 614 local B3 tiles near 33832/32180/14. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Deep_Hub_Magma_Dungeon>) |
| 4 | Hunting places | Deeper Ingol | PARTIAL | M | 625 local B3 tiles near 33734/32526/10. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Deeper_Ingol>) |
| 4 | Hunting places | Deepling Mining Area | PARTIAL | M | 625 local B3 tiles near 33377/31260/14. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Deepling_Mining_Area>) |
| 4 | Hunting places | Deepling Outpost | PARTIAL | M | 576 local B3 tiles near 33511/31361/15. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Deepling_Outpost>) |
| 4 | Hunting places | Deepling Temple Complex | PARTIAL | M | 620 local B3 tiles near 33446/31281/14. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Deepling_Temple_Complex>) |
| 4 | Hunting places | Demon Forge (The Arcanum) | PARTIAL | M | 625 local B3 tiles near 33108/31770/15. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Demon_Forge_(The_Arcanum)>) |
| 4 | Hunting places | Demon Forge (The Battlefield) | PARTIAL | M | 625 local B3 tiles near 33294/31632/13. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Demon_Forge_(The_Battlefield)>) |
| 4 | Hunting places | Demon Forge (The Blood Halls) | PARTIAL | M | 625 local B3 tiles near 33360/31601/12. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Demon_Forge_(The_Blood_Halls)>) |
| 4 | Hunting places | Demon Forge (The Crystal Caves) | PARTIAL | M | 625 local B3 tiles near 33105/31776/13. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Demon_Forge_(The_Crystal_Caves)>) |
| 4 | Hunting places | Demon Forge (The Dark Path) | PARTIAL | M | 623 local B3 tiles near 33196/31718/13. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Demon_Forge_(The_Dark_Path)>) |
| 4 | Hunting places | Demon Forge (The Foundry) | PARTIAL | M | 625 local B3 tiles near 33360/31601/11. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Demon_Forge_(The_Foundry)>) |
| 4 | Hunting places | Demon Forge (The Hall of the Colossi) | PARTIAL | M | 625 local B3 tiles near 33230/31670/12. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Demon_Forge_(The_Hall_of_the_Colossi)>) |
| 4 | Hunting places | Demon Forge (The Hive) | PARTIAL | M | 625 local B3 tiles near 33198/31672/12. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Demon_Forge_(The_Hive)>) |
| 4 | Hunting places | Demon Forge (The Mirror Maze of Madness) | PARTIAL | M | 625 local B3 tiles near 33081/31780/12. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Demon_Forge_(The_Mirror_Maze_of_Madness)>) |
| 4 | Hunting places | Demon Forge (The Shadow Nexus) | PARTIAL | M | 625 local B3 tiles near 33114/31702/12. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Demon_Forge_(The_Shadow_Nexus)>) |
| 4 | Hunting places | Demon Forge (The Sunken Cave) | PARTIAL | M | 625 local B3 tiles near 33213/31756/13. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Demon_Forge_(The_Sunken_Cave)>) |
| 4 | Hunting places | Demon Forge (The Vats) | PARTIAL | M | 625 local B3 tiles near 33196/31764/12. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Demon_Forge_(The_Vats)>) |
| 4 | Hunting places | Demon Forge (The Well of Souls) | PARTIAL | M | 528 local B3 tiles near 33115/31620/11. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Demon_Forge_(The_Well_of_Souls)>) |
| 4 | Hunting places | Demon Forge Hub | PARTIAL | M | 625 local B3 tiles near 33168/31712/14. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Demon_Forge_Hub>) |
| 4 | Hunting places | Demonwar Dungeon | PARTIAL | M | 579 local B3 tiles near 33165/31649/13. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Demonwar_Dungeon>) |
| 4 | Hunting places | Dream Labyrinth (Summer Court) | PARTIAL | M | 625 local B3 tiles near 33693/32207/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Dream_Labyrinth_(Summer_Court)>) |
| 4 | Hunting places | Dream Scar | PARTIAL | M | 592 local B3 tiles near 32208/32065/13. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Dream_Scar>) |
| 4 | Hunting places | Drefia Spirit Grounds | PARTIAL | M | 625 local B3 tiles near 32834/32440/12. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Drefia_Spirit_Grounds>) |
| 4 | Hunting places | Drowned Library | PARTIAL | M | 443 local B3 tiles near 33462/31211/14. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Drowned_Library>) |
| 4 | Hunting places | Dwarf Bridge | PARTIAL | M | 625 local B3 tiles near 32617/31968/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Dwarf_Bridge>) |
| 4 | Hunting places | Dworc Camp | PARTIAL | M | 625 local B3 tiles near 32900/32792/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Dworc_Camp>) |
| 4 | Hunting places | Edron Forgotten Tomb | PARTIAL | M | 625 local B3 tiles near 33313/31719/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Edron_Forgotten_Tomb>) |
| 4 | Hunting places | Edron Hero Fortress | PARTIAL | M | 625 local B3 tiles near 33224/31651/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Edron_Hero_Fortress>) |
| 4 | Hunting places | Edron Mage's Tower | PARTIAL | M | 625 local B3 tiles near 33312/31837/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Edron_Mage's_Tower>) |
| 4 | Hunting places | Edron Northern Ruins | PARTIAL | M | 625 local B3 tiles near 33163/31636/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Edron_Northern_Ruins>) |
| 4 | Hunting places | Edron Orc Lands | PARTIAL | M | 625 local B3 tiles near 33168/31875/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Edron_Orc_Lands>) |
| 4 | Hunting places | Edron Undead Lairs | PARTIAL | M | 625 local B3 tiles near 33109/31721/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Edron_Undead_Lairs>) |
| 4 | Hunting places | Elemental Spheres | PARTIAL | M | 625 local B3 tiles near 33268/31835/10. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Elemental_Spheres>) |
| 4 | Hunting places | Emerald Gardens | PARTIAL | M | 625 local B3 tiles near 33846/32731/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Emerald_Gardens>) |
| 4 | Hunting places | Fading Isles | PARTIAL | M | 625 local B3 tiles near 33654/32768/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Fading_Isles>) |
| 4 | Hunting places | Fae Village | PARTIAL | M | 625 local B3 tiles near 33495/32237/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Fae_Village>) |
| 4 | Hunting places | Farmine | PARTIAL | M | 625 local B3 tiles near 33023/31532/10. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Farmine>) |
| 4 | Hunting places | Feyrist Mountains | PARTIAL | M | 625 local B3 tiles near 33546/32291/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Feyrist_Mountains>) |
| 4 | Hunting places | Feyrist Nightmare | PARTIAL | M | 625 local B3 tiles near 33584/32289/8. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Feyrist_Nightmare>) |
| 4 | Hunting places | Fibula | PARTIAL | M | 625 local B3 tiles near 32177/32408/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Fibula>) |
| 4 | Hunting places | Forbidden Lands of Tiquanda | PARTIAL | M | 625 local B3 tiles near 32975/32550/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Forbidden_Lands_of_Tiquanda>) |
| 4 | Hunting places | Formorgar Glacier Quara Caves | PARTIAL | M | 625 local B3 tiles near 32084/31093/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Formorgar_Glacier_Quara_Caves>) |
| 4 | Hunting places | Forsaken Mine | PARTIAL | M | 625 local B3 tiles near 32653/31732/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Forsaken_Mine>) |
| 4 | Hunting places | Frozen Trench | PARTIAL | M | 625 local B3 tiles near 32387/31394/11. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Frozen_Trench>) |
| 4 | Hunting places | Furious Crater | PARTIAL | M | 317 local B3 tiles near 33860/31833/3. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Furious_Crater>) |
| 4 | Hunting places | Gnomegate Crystal Dungeon | PARTIAL | M | 625 local B3 tiles near 33042/31924/12. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Gnomegate_Crystal_Dungeon>) |
| 4 | Hunting places | Gnomegate Fungus Dungeon | PARTIAL | M | 625 local B3 tiles near 33058/31932/10. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Gnomegate_Fungus_Dungeon>) |
| 4 | Hunting places | Gnomegate Golem Workshop | PARTIAL | M | 625 local B3 tiles near 32945/31955/10. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Gnomegate_Golem_Workshop>) |
| 4 | Hunting places | Gnomegate Magma Dungeon | PARTIAL | M | 625 local B3 tiles near 33060/31945/11. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Gnomegate_Magma_Dungeon>) |
| 4 | Hunting places | Greenshore | PARTIAL | M | 625 local B3 tiles near 32255/32070/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Greenshore>) |
| 4 | Hunting places | Grimlund | PARTIAL | M | 625 local B3 tiles near 32443/31077/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Grimlund>) |
| 4 | Hunting places | Grounds of Damnation (Tafariel) | PARTIAL | M | 625 local B3 tiles near 33453/32722/13. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Grounds_of_Damnation_(Tafariel)>) |
| 4 | Hunting places | Grounds of Deceit (Bazir) | PARTIAL | M | 625 local B3 tiles near 33647/32672/11. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Grounds_of_Deceit_(Bazir)>) |
| 4 | Hunting places | Grounds of Despair (Pumin) | PARTIAL | M | 614 local B3 tiles near 33464/32789/8. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Grounds_of_Despair_(Pumin)>) |
| 4 | Hunting places | Grounds of Destruction (Apocalypse) | PARTIAL | M | 625 local B3 tiles near 33411/32450/13. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Grounds_of_Destruction_(Apocalypse)>) |
| 4 | Hunting places | Grounds of Fire (Infernatil) | PARTIAL | M | 625 local B3 tiles near 33642/32674/14. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Grounds_of_Fire_(Infernatil)>) |
| 4 | Hunting places | Grounds of Plague (Verminor) | PARTIAL | M | 625 local B3 tiles near 33216/31456/11. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Grounds_of_Plague_(Verminor)>) |
| 4 | Hunting places | Grounds of Undeath (Ashfalor) | PARTIAL | M | 625 local B3 tiles near 33399/32352/13. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Grounds_of_Undeath_(Ashfalor)>) |
| 4 | Hunting places | Hatchery | PARTIAL | M | 625 local B3 tiles near 33563/31260/14. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Hatchery>) |
| 4 | Hunting places | Horned Fox Lair | PARTIAL | M | 625 local B3 tiles near 32463/31958/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Horned_Fox_Lair>) |
| 4 | Hunting places | Hunter Camp | PARTIAL | M | 625 local B3 tiles near 32900/32792/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Hunter_Camp>) |
| 4 | Hunting places | Infected Area | PARTIAL | M | 625 local B3 tiles near 32716/32351/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Infected_Area>) |
| 4 | Hunting places | Ingol | PARTIAL | M | 625 local B3 tiles near 33710/32602/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Ingol>) |
| 4 | Hunting places | Isle of Evil | PARTIAL | M | 625 local B3 tiles near 32726/31468/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Isle_of_Evil>) |
| 4 | Hunting places | Isle of Solitude | PARTIAL | M | 625 local B3 tiles near 32318/31935/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Isle_of_Solitude>) |
| 4 | Hunting places | Isle of the Mists | PARTIAL | M | 625 local B3 tiles near 32831/32295/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Isle_of_the_Mists>) |
| 4 | Hunting places | Kazordoon Dwarf Mines (Bright Ledge) | PARTIAL | M | 625 local B3 tiles near 32540/31941/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Kazordoon_Dwarf_Mines_(Bright_Ledge)>) |
| 4 | Hunting places | Kazordoon Dwarf Mines (Diggers Depths) | PARTIAL | M | 625 local B3 tiles near 32518/31966/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Kazordoon_Dwarf_Mines_(Diggers_Depths)>) |
| 4 | Hunting places | Kazordoon Dwarf Mines (Drunken Fellow) | PARTIAL | M | 625 local B3 tiles near 32494/31974/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Kazordoon_Dwarf_Mines_(Drunken_Fellow)>) |
| 4 | Hunting places | Kazordoon Dwarf Mines (Old Ore) | PARTIAL | M | 625 local B3 tiles near 32544/31908/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Kazordoon_Dwarf_Mines_(Old_Ore)>) |
| 4 | Hunting places | Kazordoon Dwarf Mines (Pick 'N Shovel) | PARTIAL | M | 625 local B3 tiles near 32548/31988/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Kazordoon_Dwarf_Mines_(Pick_'N_Shovel)>) |
| 4 | Hunting places | Kazordoon Dwarf Mines (Splintered Stone) | PARTIAL | M | 625 local B3 tiles near 32532/31913/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Kazordoon_Dwarf_Mines_(Splintered_Stone)>) |
| 4 | Hunting places | Kazordoon Underground | PARTIAL | M | 625 local B3 tiles near 32598/31938/10. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Kazordoon_Underground>) |
| 4 | Hunting places | Keeper's Lair | PARTIAL | M | 625 local B3 tiles near 33221/31101/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Keeper's_Lair>) |
| 4 | Hunting places | Kha'zeel Mountains | PARTIAL | M | 625 local B3 tiles near 33085/32595/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Kha'zeel_Mountains>) |
| 4 | Hunting places | Kharos | PARTIAL | M | 625 local B3 tiles near 32122/32689/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Kharos>) |
| 4 | Hunting places | Kilmaresh Puzzle | PARTIAL | M | 454 local B3 tiles near 33826/31632/9. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Kilmaresh_Puzzle>) |
| 4 | Hunting places | Krailos Mines | PARTIAL | M | 625 local B3 tiles near 33658/31790/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Krailos_Mines>) |
| 4 | Hunting places | Krailos Shipwreck | PARTIAL | M | 625 local B3 tiles near 33678/31600/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Krailos_Shipwreck>) |
| 4 | Hunting places | Lake Equivocolao | PARTIAL | M | 625 local B3 tiles near 32613/32652/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Lake_Equivocolao>) |
| 4 | Hunting places | Liberty Bay Fortress | PARTIAL | M | 543 local B3 tiles near 32402/32826/4. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Liberty_Bay_Fortress>) |
| 4 | Hunting places | Lore Keeper Ruins | PARTIAL | M | 625 local B3 tiles near 32941/32895/13. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Lore_Keeper_Ruins>) |
| 4 | Hunting places | Lower Glooth Factory | PARTIAL | M | 625 local B3 tiles near 33648/31960/14. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Lower_Glooth_Factory>) |
| 4 | Hunting places | Lower Glooth Factory East | PARTIAL | M | 625 local B3 tiles near 33630/31951/13. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Lower_Glooth_Factory_East>) |
| 4 | Hunting places | Lower Glooth Factory South | PARTIAL | M | 625 local B3 tiles near 33554/32047/13. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Lower_Glooth_Factory_South>) |
| 4 | Hunting places | Lower Glooth Factory West | PARTIAL | M | 625 local B3 tiles near 33463/31953/13. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Lower_Glooth_Factory_West>) |
| 4 | Hunting places | Marshland | PARTIAL | M | 625 local B3 tiles near 33049/32077/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Marshland>) |
| 4 | Hunting places | Meluna | PARTIAL | M | 625 local B3 tiles near 32075/32439/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Meluna>) |
| 4 | Hunting places | Mirrored Nightmare | PARTIAL | M | 625 local B3 tiles near 33937/31200/11. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Mirrored_Nightmare>) |
| 4 | Hunting places | Misguided Hideout | PARTIAL | M | 625 local B3 tiles near 32508/32362/8. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Misguided_Hideout>) |
| 4 | Hunting places | Moonfall | PARTIAL | M | 208 local B3 tiles near 33770/32775/5. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Moonfall>) |
| 4 | Hunting places | Nexus of Pain | PARTIAL | M | 625 local B3 tiles near 33074/31665/15. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Nexus_of_Pain>) |
| 4 | Hunting places | Nightmare Isles | PARTIAL | M | 625 local B3 tiles near 33259/32650/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Nightmare_Isles>) |
| 4 | Hunting places | Ogre Village | PARTIAL | M | 625 local B3 tiles near 33640/31670/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Ogre_Village>) |
| 4 | Hunting places | Oramond Mountain Hideout | PARTIAL | M | 625 local B3 tiles near 33649/31843/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Oramond_Mountain_Hideout>) |
| 4 | Hunting places | Orc Fortress (Rookgaard) | PARTIAL | M | 625 local B3 tiles near 31976/32158/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Orc_Fortress_(Rookgaard)>) |
| 4 | Hunting places | Pantibian Course III | PARTIAL | M | 625 local B3 tiles near 33870/31684/15. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Pantibian_Course_III>) |
| 4 | Hunting places | Pantibian Course IV | PARTIAL | M | 398 local B3 tiles near 34069/31669/15. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Pantibian_Course_IV>) |
| 4 | Hunting places | Pits of Damnation (Tafariel) | PARTIAL | M | 625 local B3 tiles near 32777/32238/15. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Pits_of_Damnation_(Tafariel)>) |
| 4 | Hunting places | Pits of Deceit (Bazir) | PARTIAL | M | 625 local B3 tiles near 32807/32347/15. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Pits_of_Deceit_(Bazir)>) |
| 4 | Hunting places | Pits of Despair (Pumin) | PARTIAL | M | 625 local B3 tiles near 32785/32292/15. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Pits_of_Despair_(Pumin)>) |
| 4 | Hunting places | Pits of Destruction (Apocalypse) | PARTIAL | M | 625 local B3 tiles near 32872/32279/15. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Pits_of_Destruction_(Apocalypse)>) |
| 4 | Hunting places | Pits of Fire (Infernatil) | PARTIAL | M | 625 local B3 tiles near 32878/32231/15. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Pits_of_Fire_(Infernatil)>) |
| 4 | Hunting places | Pits of Inferno Hub | PARTIAL | M | 625 local B3 tiles near 32824/32241/12. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Pits_of_Inferno_Hub>) |
| 4 | Hunting places | Pits of Plague (Verminor) | PARTIAL | M | 625 local B3 tiles near 32845/32347/15. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Pits_of_Plague_(Verminor)>) |
| 4 | Hunting places | Pits of Undeath (Ashfalor) | PARTIAL | M | 625 local B3 tiles near 32832/32276/15. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Pits_of_Undeath_(Ashfalor)>) |
| 4 | Hunting places | Port Hope Swamp Troll Den | PARTIAL | M | 625 local B3 tiles near 32662/32741/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Port_Hope_Swamp_Troll_Den>) |
| 4 | Hunting places | Rascacoon | PARTIAL | M | 624 local B3 tiles near 33839/31223/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Rascacoon>) |
| 4 | Hunting places | Rathleton Catacombs | PARTIAL | M | 625 local B3 tiles near 33467/31779/8. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Rathleton_Catacombs>) |
| 4 | Hunting places | Rathleton Slum | PARTIAL | M | 625 local B3 tiles near 33563/31957/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Rathleton_Slum>) |
| 4 | Hunting places | Rotten Wasteland | PARTIAL | M | 625 local B3 tiles near 33975/31044/11. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Rotten_Wasteland>) |
| 4 | Hunting places | Salamander's Cave | PARTIAL | M | 625 local B3 tiles near 32924/32148/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Salamander's_Cave>) |
| 4 | Hunting places | Schrödinger's Island | PARTIAL | M | 625 local B3 tiles near 32818/32433/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Schr%C3%B6dinger's_Island>) |
| 4 | Hunting places | Secluded Island | PARTIAL | M | 625 local B3 tiles near 33777/31056/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Secluded_Island>) |
| 4 | Hunting places | Secret Library Earth Section | PARTIAL | M | 625 local B3 tiles near 32560/32669/12. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Secret_Library_Earth_Section>) |
| 4 | Hunting places | Secret Library Energy Section | PARTIAL | M | 625 local B3 tiles near 32560/32669/12. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Secret_Library_Energy_Section>) |
| 4 | Hunting places | Secret Library Ice Section | PARTIAL | M | 625 local B3 tiles near 32560/32669/12. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Secret_Library_Ice_Section>) |
| 4 | Hunting places | Senja | PARTIAL | M | 625 local B3 tiles near 32168/31649/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Senja>) |
| 4 | Hunting places | Silent Waters | PARTIAL | M | 625 local B3 tiles near 33718/32719/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Silent_Waters>) |
| 4 | Hunting places | Silvertides | PARTIAL | M | 625 local B3 tiles near 33756/32848/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Silvertides>) |
| 4 | Hunting places | Southern Steppe | PARTIAL | M | 625 local B3 tiles near 33839/31711/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Southern_Steppe>) |
| 4 | Hunting places | Sparkling Lagoon | PARTIAL | M | 625 local B3 tiles near 33867/32836/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Sparkling_Lagoon>) |
| 4 | Hunting places | Stardance Mountains | PARTIAL | M | 625 local B3 tiles near 33760/32775/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Stardance_Mountains>) |
| 4 | Hunting places | Stonehome | PARTIAL | M | 625 local B3 tiles near 33303/31772/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Stonehome>) |
| 4 | Hunting places | Temporal Tides | PARTIAL | M | 625 local B3 tiles near 33511/31025/8. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Temporal_Tides>) |
| 4 | Hunting places | Thais Peninsula | PARTIAL | M | 625 local B3 tiles near 32490/32289/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Thais_Peninsula>) |
| 4 | Hunting places | The Cube | PARTIAL | M | 575 local B3 tiles near 33840/32508/14. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/The_Cube>) |
| 4 | Hunting places | The First Dragon's Lair | PARTIAL | M | 625 local B3 tiles near 33049/32758/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/The_First_Dragon's_Lair>) |
| 4 | Hunting places | The Neverending Abyss | PARTIAL | M | 625 local B3 tiles near 32431/31029/15. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/The_Neverending_Abyss>) |
| 4 | Hunting places | The Void (Edron) | PARTIAL | M | 625 local B3 tiles near 33192/31644/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/The_Void_(Edron)>) |
| 4 | Hunting places | Tiquanda Dwarf Mines | PARTIAL | M | 625 local B3 tiles near 32979/32660/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Tiquanda_Dwarf_Mines>) |
| 4 | Hunting places | Tiquanda Spider Caves | PARTIAL | M | 625 local B3 tiles near 32851/32870/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Tiquanda_Spider_Caves>) |
| 4 | Hunting places | Tortoise Cave | PARTIAL | M | 625 local B3 tiles near 32613/32703/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Tortoise_Cave>) |
| 4 | Hunting places | Trapwood | PARTIAL | M | 625 local B3 tiles near 32710/32900/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Trapwood>) |
| 4 | Hunting places | Troll-Goblin Peninsula | PARTIAL | M | 625 local B3 tiles near 33122/31809/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Troll-Goblin_Peninsula>) |
| 4 | Hunting places | Vandura Quara Caves | PARTIAL | M | 625 local B3 tiles near 32202/32886/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Vandura_Quara_Caves>) |
| 4 | Hunting places | Vega | PARTIAL | M | 625 local B3 tiles near 31978/31709/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Vega>) |
| 4 | Hunting places | Yalahar Arena Quarter | PARTIAL | M | 625 local B3 tiles near 32674/31231/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Yalahar_Arena_Quarter>) |
| 4 | Hunting places | Yalahar Factory Quarter | PARTIAL | M | 625 local B3 tiles near 32892/31276/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Yalahar_Factory_Quarter>) |
| 4 | Hunting places | Yalahar Magician Quarter | PARTIAL | M | 625 local B3 tiles near 32866/31084/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Yalahar_Magician_Quarter>) |
| 4 | Hunting places | Yalahar Sunken Quarter | PARTIAL | M | 625 local B3 tiles near 32905/31194/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Yalahar_Sunken_Quarter>) |
| 4 | Hunting places | Zao Mage's Tower | PARTIAL | M | 625 local B3 tiles near 33142/31530/7. Matching ordinary spawn or gated entry unverified | [Source](<https://www.tibiawiki.com.br/wiki/Zao_Mage's_Tower>) |
| 4 | Raid and event definitions | thais.wild-horses (wild_horses.lua) | PARTIAL | M | Stable horse placements and handler exist. Horse Station escape/expiry schedule is held | [Source](<https://github.com/opentibiabr/canary/blob/666a60f6fef803b043cbaf1c7b5fab219da9bfa9/data-otservbr-global/scripts/raids/monsters/wild_horses.lua>) |
| 5 | Static teleport sites | 17064/16897/7 → 32515/32537/12 (item 1949) | MISSING | M | No Transition for source coordinate and one or both B3 endpoint tiles absent | [Source](<https://github.com/opentibiabr/canary/releases/download/v3.6.1/otservbr.otbm>) |
| 5 | Static teleport sites | 17074/16897/7 → 32209/32300/6 (item 1949) | MISSING | M | No Transition for source coordinate and one or both B3 endpoint tiles absent | [Source](<https://github.com/opentibiabr/canary/releases/download/v3.6.1/otservbr.otbm>) |
| 5 | Static teleport sites | 17076/16897/7 → 32369/32241/7 (item 1949) | MISSING | M | No Transition for source coordinate and one or both B3 endpoint tiles absent | [Source](<https://github.com/opentibiabr/canary/releases/download/v3.6.1/otservbr.otbm>) |

## Present spot checks

Coordinates use donor floors. The live node converts them to native signed floors. These checks open the actual B3 payload, the corresponding content record or source pathway and its compiler or runtime consumer.

| Item | Evidence in the audited commit |
|---|---|
| Thais | Town ID 8 and PZ temple `32369/32241/7` with map item 410. [City declarations](../../../content/world/areas/cities/areas-00000-00021.json) · [Hometown dispatch](../../../crates/gameplay/dispatch/src/gameplay_transport/character_home_town.rs#L388) |
| Ab'Dendriel | Town ID 5, PZ temple `32732/31634/7` and map item 431. [City declarations](../../../content/world/areas/cities/areas-00000-00021.json) |
| Rookgaard | Town ID 3 and PZ temple tile `32097/32219/7` with item 410. [City declarations](../../../content/world/areas/cities/areas-00000-00021.json) |
| Newhaven | Source town 33 is admitted with PZ temple `32536/32514/7`. The actual B3 tile contains item 4405 and placed props. [Town admission](../../../tools/world-bundle-compiler/src/compile/subareas/source_towns.rs#L5) |
| Targuna | Source town 34 is admitted at PZ temple `31934/31925/7`. B3 contains the temple tile, source ground and item 19394. Its persisted citizenship binding survives changes to the World entry pin. [Town admission](../../../tools/world-bundle-compiler/src/compile/subareas/source_towns.rs#L5) |
| Salgadora | Wiki anchor `34042/32501/7` resolves to a B3 tile carrying items 1019 and 1517. [Salgadora](https://www.tibiawiki.com.br/wiki/Salgadora) |
| Thalassara | Geography anchor `34121/32555/7` contains item 38157. Thalassara Surroundings has Moonspawn Blightspitter at `34141/32536/7`. W16 still leaves the full admission chain open. [Thalassara](https://www.tibiawiki.com.br/wiki/Thalassara) |
| Isle of Ada | Raubritter Marksman point at `33872/32190/7` joins to B3 ground through item 4404. [Isle of Ada](https://www.tibiawiki.com.br/wiki/Isle_of_Ada) |
| Banuta | Kongra at `32808/32538/7` joins to ground item 1020 within the named hunt. [Banuta](https://www.tibiawiki.com.br/wiki/Banuta) |
| Venore Dragon Lair | Dragon at `32805/32148/7` joins to ground item 4394 near the hunt anchor. [Venore Dragon Lair](https://www.tibiawiki.com.br/wiki/Venore_Dragon_Lair) |
| Muglex Camp | Muglex Clan Footman at `32542/32442/7` joins to ground item 103 by Newhaven. [Muglex Camp](https://www.tibiawiki.com.br/wiki/Muglex_Camp) |
| Darklight Core | Darklight Matter at `34057/31875/14` joins to typed terrain item 42662. [Darklight Core](https://www.tibiawiki.com.br/wiki/Darklight_Core) |
| Castle of the Winds | Client house 40112, donor house 2628, matching B3 house tag at `32645/31572/8`. [Public catalogue join](../../../apps/game-server/src/node/serve/public_house_catalogue.rs#L83) |
| Underwood 9 | Client house 40109, donor house 2630 and matching tag at `32711/31662/7`. [House catalogue](../../../content/houses) |
| Admiral's Avenue 1 | Client house 63005, donor house 3437 and matching tag at `32301/32797/7`. [House catalogue](../../../content/houses/houses-00000-00499.json) |
| Static portal `31912/32355/8` | Transition and decoded portal attribute agree on `32627/32078/7`. Landing tile exists. [Transition shards](../../../content/world/transitions) |
| Static portal `31913/32713/12` | Transition and decoded portal attribute agree on `31914/32715/6`. Landing tile exists. [Floor movement owner](../../../crates/gameplay/world/src/map/floor.rs#L173) |
| Badger raid near Ab'Dendriel | `raid:abdendriel.badgers` is active with a 1,000 ms wave anchored in the map at `32633/31645/7`. The B3 area and registered creature both exist. [Raid catalogue](../../../content/encounters/raids/catalogue.json) · [Scheduler dispatch](../../../apps/game-server/src/node/raid_scheduler.rs#L90) |
| Orshabaal near Edron | `raid:edron.orshabaal` is active with its boss at `33118/31699/7` on ground item 103 at 400,000 ms. [Raid live effects](../../../crates/gameplay/dispatch/src/gameplay_transport/raid_live.rs#L507) |
| Ferumbras Raid | `raid:libertybay.ferumbras` is active, with a 1,200,000 ms wave at `32124/32687/4`. The spawn site is populated in B3. [Raid catalogue](../../../content/encounters/raids/catalogue.json) |

## Source access and limits

All accesses below occurred on **2026-11-30 UTC**.

- **Tibia Global.** The world map, houses, latest-news and winter teaser requests returned HTTP **403** with a Cloudflare challenge. [World map](https://www.tibia.com/library/?subtopic=worldmap) · [Houses](https://www.tibia.com/community/?subtopic=houses) · [News](https://www.tibia.com/news/?subtopic=latestnews) · [Winter teaser](https://www.tibia.com/news/?subtopic=newsarchive&id=8999)
- **TibiaWiki Fandom MediaWiki API.** The Geography/Hunting Places revisions request with `OterynContentAudit/1.0 (read-only map comparison; https://github.com/Oteryn/Oteryn-Game)` returned HTTP **402** with the body `{"message":"Please contact the site owner for access."}`. No account or challenge bypass was used. [API request](https://tibia.fandom.com/api.php?action=query&format=json&prop=revisions&rvprop=content&rvslots=main&titles=Geography%7CHunting_Places)
- **TibiaWiki BR.** Geography, cities, the hunting tables and category, named location and raid revisions via the public API, house and guildhall tables, and both release pages were reachable. The hunting category includes 529 main-namespace links. The counted hunt reference excludes seven `futuro` entries: Darkfire Gorge, Greed Dimension, Onyx Massif, Rattica Outskirts, Rattica Underbelly, Rattica Warrens and Red Gullet. The winter page was still labeled future, so live winter content could not be confirmed. The August Great Expedition was confirmed in the 15.32 notes. [Geography](https://www.tibiawiki.com.br/wiki/Geografia) · [Cities](https://www.tibiawiki.com.br/wiki/Cidades) · [Hunting Places](https://www.tibiawiki.com.br/wiki/Locais_de_Ca%C3%A7a) · [Category](https://www.tibiawiki.com.br/wiki/Categoria:Locais_de_Ca%C3%A7a) · [Houses](https://www.tibiawiki.com.br/wiki/Todas_as_casas) · [Guildhalls](https://www.tibiawiki.com.br/wiki/Todas_as_guildhalls) · [Raids](https://www.tibiawiki.com.br/wiki/Invas%C3%B5es) · [Summer 15.30](https://www.tibiawiki.com.br/wiki/Updates/15.30.a30dad) · [The Great Expedition 15.32](https://www.tibiawiki.com.br/wiki/Updates/15.32.fc9100) · [Winter listing](https://www.tibiawiki.com.br/wiki/Updates/futuro)
- **Canary.** Read `data-otservbr-global` at `666a60f6fef803b043cbaf1c7b5fab219da9bfa9`. Git main supplies world XML and raid XML/Lua, while the base `otservbr.otbm` is published as the v3.6.1 release asset. The downloaded SHA-256 is `a80de1dda6a9aca3956a9d5b7fb2e0caebb451570d26853fc21beb40d5f31da2`, matching the advertised asset digest. [World data](https://github.com/opentibiabr/canary/tree/666a60f6fef803b043cbaf1c7b5fab219da9bfa9/data-otservbr-global/world) · [Release map](https://github.com/opentibiabr/canary/releases/download/v3.6.1/otservbr.otbm) · [Raid XML](https://github.com/opentibiabr/canary/tree/666a60f6fef803b043cbaf1c7b5fab219da9bfa9/data-otservbr-global/raids) · [Raid Lua](https://github.com/opentibiabr/canary/tree/666a60f6fef803b043cbaf1c7b5fab219da9bfa9/data-otservbr-global/scripts/raids)
- **Crystal.** Found `zimbadev/crystalserver` at the requested `201189f871d23597b82caf88fd611454a2ddefb8` and read the world map, monster and house XML and raid registry directly. The Crystal OTBM SHA-256 is `c0549a4c94e1706861252a6cd7db7a3545cdd2f96259f405c5481e45d02a3f85`, matching Oteryn's traversal provenance. [World files](https://github.com/zimbadev/crystalserver/tree/201189f871d23597b82caf88fd611454a2ddefb8/data-global/world) · [Raids](https://github.com/zimbadev/crystalserver/tree/201189f871d23597b82caf88fd611454a2ddefb8/data-global/raids)
- **Oteryn.** Read content, the compiler, normal node and gameplay owners, and the linked mechanics register at the audited base. The earlier event audit provides provenance and describes areas to re-check, while current catalogue admission and node wiring govern the statuses above. No server was started. [Current mechanics register](../../../docs/architecture/reviews/MECHANICS-STATUS-2026-11-25.md) · [Earlier event audit](../../../docs/architecture/reviews/OTERYN_GAME_EVENTS_GAP_AUDIT_2026-11-01.md)

## Committed region anchors confirmed in B3

This register covers every region-shard row providing a source position. Coordinates are `x/y/floor`. Area ID is the 15.30 map-area ID. Additional wiki-anchored locations and dynamically composed layers have separate evidence in the audit above. [Region shard](../../../content/world/areas/regions/areas-00000-00442.json)

| Area | ID | Tile |
|---|---:|---|
| Ab'Dendriel | 1 | 32623/31712/7 |
| Ab'Dendriel City | 273 | 32664/31668/7 |
| Ab'Dendriel Surroundings | 55 | 32592/31723/7 |
| Adventurers' Guild | 307 | 32200/32303/7 |
| Amazon Camp | 69 | 32851/31925/7 |
| Ankrahmun Pharaoh Tombs | 81 | 33042/32716/7 |
| Ashta'daramai | 82 | 33102/32527/7 |
| Asura Palace | 235 | 32948/32681/7 |
| Banuta | 86 | 32811/32548/7 |
| Bittermor | 289 | 31972/31288/7 |
| Black Knight Villa | 70 | 32827/31961/7 |
| Carlin | 3 | 32364/31706/7 |
| Carlin City | 271 | 32340/31789/7 |
| Carlin Surroundings | 43 | 32302/31711/7 |
| Chazorai | 151 | 33076/31033/7 |
| Chyllfroest Chakoya Caves | 201 | 32028/31055/7 |
| Chyllfroest Icefire Caves | 202 | 32046/31037/7 |
| Cormaya | 286 | 33310/31998/7 |
| Corrupted Gardens | 149 | 33156/31118/7 |
| Cyclopolis | 61 | 33251/31696/7 |
| Daramian Minotaur Pyramid | 64 | 33306/32284/7 |
| Dark Cathedral | 74 | 32659/32341/7 |
| Draconia | 53 | 32803/31588/7 |
| Dragonblaze Peaks | 144 | 33231/31316/7 |
| Drefia | 66 | 33005/32425/7 |
| Edron | 7 | 33223/31784/7 |
| Edron Castle | 275 | 33205/31823/7 |
| Edron Dragon Lair | 60 | 33097/31701/7 |
| Edron Goblin Den | 58 | 33103/31852/7 |
| Edron Hero Fortress | 242 | 33224/31651/7 |
| Edron Orc Lands | 59 | 33168/31875/7 |
| Edron Surroundings | 63 | 33190/31705/7 |
| Edron Troll Den | 57 | 33121/31778/7 |
| Elvenbane | 54 | 32590/31651/7 |
| Emperor's Castle | 150 | 33075/31109/7 |
| Fae Village | 308 | 33495/32237/7 |
| Falcon Bastion | 319 | 33369/31341/7 |
| Femor Hills | 47 | 32576/31804/7 |
| Fenrock | 136 | 32542/31286/7 |
| Feyrist | 9 | 33512/32233/7 |
| Feyrist Meadows | 314 | 33439/32225/7 |
| Fibula | 35 | 32177/32408/7 |
| Fields of Glory | 40 | 32439/31665/7 |
| Folda | 39 | 32022/31564/7 |
| Forbidden Lands of Tiquanda | 90 | 32975/32550/7 |
| Formorgar Glacier | 114 | 32064/31195/7 |
| Ghostlands | 38 | 32201/31822/7 |
| Gloom Caverns | 239 | 32696/31951/7 |
| Goroma | 282 | 32101/32573/7 |
| Green Claw Swamp | 72 | 32769/32037/7 |
| Greenshore | 295 | 32255/32070/7 |
| Grimlund | 112 | 32443/31077/7 |
| Grimvale | 243 | 33339/31683/7 |
| Helheim | 111 | 32481/31184/7 |
| Hellgorge | 99 | 32065/32608/7 |
| Hive Pools | 167 | 33466/31256/7 |
| Hive Pyramids | 168 | 33559/31286/7 |
| Hive Secondary Structure | 169 | 33543/31232/7 |
| Hrodmir | 23 | 32126/31162/7 |
| Inukaya | 287 | 32483/31109/7 |
| Isle of Destiny | 120 | 32099/32000/7 |
| Isle of Evil | 138 | 32726/31468/7 |
| Isle of the Kings | 288 | 32174/31940/7 |
| Jakundaf Desert | 104 | 32636/32114/7 |
| Kazordoon | 14 | 32627/31887/7 |
| Kazordoon City | 272 | 32582/31911/7 |
| Kazordoon Surroundings | 50 | 32621/31898/7 |
| Kha'zeel Dragon Lairs | 84 | 33033/32667/7 |
| Kharos | 285 | 32122/32689/7 |
| Kilmaresh | 355 | 33855/31580/7 |
| Krailos | 16 | 33639/31653/7 |
| Krailos Ruins | 256 | 33578/31588/7 |
| Krailos Steppe | 254 | 33586/31674/7 |
| Krimhorn | 116 | 32022/31369/7 |
| Laguna Islands | 100 | 32457/32937/7 |
| Liberty Bay Surroundings | 95 | 32221/32737/7 |
| Lion's Rock | 217 | 33145/32363/7 |
| Lower Roshamuul | 198 | 33612/32492/7 |
| Malada | 284 | 32012/32714/7 |
| Marapur | 434 | 33791/32753/7 |
| Medusa Tower | 238 | 32867/32832/7 |
| Meluna | 291 | 32075/32439/7 |
| Meriana | 96 | 32337/32596/7 |
| Mistrock | 135 | 32588/31439/7 |
| Mount Sternum | 34 | 32483/32070/7 |
| Muggy Plains | 145 | 33257/31204/7 |
| Nargor | 97 | 31976/32853/7 |
| Nibelor | 109 | 32355/31051/7 |
| Northern Darama | 4 | 33172/32414/7 |
| Northern Darama Desert | 68 | 33137/32417/7 |
| Ogre Village | 303 | 33640/31670/7 |
| Okolnir | 110 | 32239/31415/7 |
| Oramond | 20 | 33615/31929/7 |
| Oramond Marshes | 213 | 33605/32025/7 |
| Oramond Minotaur Camp | 210 | 33704/31930/7 |
| Oramond Mountain Hideout | 209 | 33649/31843/7 |
| Orc Lands | 46 | 32861/31725/7 |
| Oskayaat | 475 | 33013/32928/7 |
| Outlaw Camp | 73 | 32641/32238/7 |
| Plains of Havoc | 75 | 32755/32248/7 |
| Port Hope Surroundings | 92 | 32739/32862/7 |
| Quirefang | 11 | 33528/31247/7 |
| Ragnir | 290 | 32133/31338/7 |
| Ramoa | 283 | 31929/32565/7 |
| Rathleton Slum | 208 | 33563/31957/7 |
| Rathleton Workshops | 214 | 33636/31964/7 |
| Razachai | 148 | 33075/31195/7 |
| Rorc Plains | 192 | 32804/31798/7 |
| Roshamuul | 22 | 33629/32423/7 |
| Roshamuul Mountains | 200 | 33556/32331/7 |
| Senja | 281 | 32168/31649/7 |
| Shadowthorn | 76 | 33091/32159/7 |
| Southern Darama | 2 | 33175/32707/7 |
| Southern Darama Desert | 85 | 33190/32674/7 |
| Spirittrails | 152 | 33225/31067/7 |
| Stonehome | 274 | 33303/31772/7 |
| Svargrond Surroundings | 117 | 32287/31062/7 |
| Talahu | 98 | 31952/32660/7 |
| Temple of Light | 293 | 31977/32043/7 |
| Thais | 24 | 32369/32241/7 |
| Thais City | 28 | 32369/32214/7 |
| Thais Surroundings | 29 | 32415/32103/7 |
| Thais Trolls' Cave | 33 | 32503/32284/7 |
| Travora | 292 | 32057/32368/7 |
| Treasure Island | 101 | 32150/32945/7 |
| Tyrsung | 113 | 32388/31264/7 |
| Ulderek's Rock | 106 | 32949/31771/7 |
| Upper Roshamuul | 195 | 33627/32371/7 |
| Vandura | 17 | 32274/32776/7 |
| Vandura Cultist Hideout | 94 | 32420/32764/7 |
| Vandura Quara Caves | 228 | 32202/32886/7 |
| Vega | 280 | 31978/31709/7 |
| Venore | 25 | 32939/32097/7 |
| Venore City | 276 | 32941/32099/7 |
| Venore Southern Swamp | 77 | 32927/32206/7 |
| Venore Surroundings | 78 | 33069/32091/7 |
| Yalahar | 27 | 32802/31208/7 |
| Yalahar Alchemist Quarter | 132 | 32686/31138/7 |
| Yalahar Arena Quarter | 133 | 32674/31231/7 |
| Yalahar Cemetery Quarter | 131 | 32777/31069/7 |
| Yalahar Centre | 299 | 32799/31204/7 |
| Yalahar Factory Quarter | 129 | 32892/31276/7 |
| Yalahar Foreigner Quarter | 134 | 32712/31291/7 |
| Yalahar Magician Quarter | 130 | 32866/31084/7 |
| Yalahar Sunken Quarter | 128 | 32905/31194/7 |
| Yalahar Trade Quarter | 127 | 32816/31326/7 |
| Zao | 8 | 33222/31342/7 |
| Zao Steppe | 142 | 33180/31445/7 |
| Zzaion | 143 | 33311/31559/7 |
