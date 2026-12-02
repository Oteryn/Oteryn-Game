# CTGAP-CRINT content package PR1 · 2026-12-02

## Integration

The branch started at CTGAP-WIKICRE `14503bf7be56e7b2a677f626ad850e1404c25347`, based on main `2b59f53a31bf25a7de863a20ce16bcc29947fcc9`. The inputs below were merged in order as merge commits.

| Lane | Fetched tip | Merge commit |
| --- | --- | --- |
| `nhpkg` | `d6ff6c3811bd910ad967784cac4efff58ccce092` | `896b9269ecc14f0b27282e24052fee359a72fa35` |
| `ctgap-cre` | `f811e58aa9b589e6d11491b0fc0175fd5f99eb84` | `8ffd5e973342615f05d37107e839f4988b56520f` |
| `ctgap-npc` | `0804072b23c1e10b64c0c91c0a9a3eee9e1ca257` | `260d90cddfdf658bd2eb39b4fb397f9cbb608a6c` |
| `qint` | `3e40bd67cf7fb340f83d311792002b3baeaa3171` | `326a471a199301d4fa950e1807d3f2d7e28a389f` |
| `qwit` | `972e6c90e0ae71e303be50871fd1240068fbcf54` | `6e159afd0854f5e0b16451fa6a0d9e15915c02f4` |
| `crea-a` | `9348d55849cae7b6acb68120fc34fab2a926562b` | `6fa9f4c4142f50575af99aad108353f8763d8061` |
| `crea-b` | `aa6b3377f2376b8c7a2090bcadbcdebbbf39c9e2` | `467889656773ae382feb0f6658abaa67be512c8c` |
| `crea-c` | `1d095a827c93c739ad94c1f4a4f89ac8c02b4064` | `bf65afc41980a3595c4263ed6e2f3d2c7a002e90` |
| `crea-d` | `2c201ed861ad0724e29ab10556e4c72f7c95371d` | `e394909b09525fec5b37c42675f140a60ee74633` |
| `crev-a` | `1cfa7cf934701c2e5671f808d9eda3eab4e477bf` | `fd735a023196ff3f36a3d1fabeb122ad7aa5438d` |
| `crev-b` | `a4ad00b890663fea737e1279011f29fe07073ffe` | `e01cc39d63fb84490e86ae920876ada175b2ccb3` |
| `crev-c` | `c468bdb787cbc4ff6aa3c0c691879aed93ddb7b5` | `28fdc6e2e95d49d3e6dbec53a9845e9e985cb111` |
| `crev-d` | `b7a0e332baa25d8dc5bbd0546d016314368e94dd` | `ccd74436cf56ca800fe0901cd40e595e82bb4076` |
| `sd1202` | `2d67dc234fd3a7c68e537d540fca1120757484d0` | `c1f2ff7a1d2053e5901bacc3fc8f80608d555c90` |

The qint ancestry includes CTGAP-QUEST `770a5f570ce5c07989fa384be0c994e4c39b0c78`. Its merge conflicted in two derived files, `samples/binding_packets/index.json` and `samples/binding_packets/npc/quest-npc-dialogue-links.json` under Quest authoring. `quest_binding_authoring.py` regenerated both from the combined inputs, retaining WIKICRE's Creature changes and qint's Quest reconciliation. All other merges were clean.

The merge checkpoint was pushed and read back at `c1f2ff7a1d2053e5901bacc3fc8f80608d555c90`. The witness and refreshed Wiki sample checkpoint `cdb37100e29f9f53f4e4516437aa20dcb246b85b` passed World bundle `pin-check` before publication. The promotion checkpoint was pushed and verified at `c527acac9c1ff7617b0b1857c0b23934674829b8`.

A semantic conflict surfaced during Quest replay. NHPKG corrected the live Dawnport UID 6006 owner to Sanctuary of the Lizard God. The frozen SOURCE recipe replay retains its historical Newhaven Legion Helmet owner for that exact selector. The Quest generator now projects that historical owner during the frozen replay. The live RewardClaim keeps the corrected owner. Regeneration also preserves the frozen compiler hashes used by the qint and qwit receipts.

## Promotion and counts

CTGAP-CRE itself imported zero bodies. Its evidence identifies the existing `creature_admission_stage.py` WorldProject generator. CTGAP-CRINT uses its `Mapper` and `Stage` for definitions and dependency records, the native WorldProject writer for package serialization, and the existing native profile union for Creature and Presentation registration. The admission inputs are all 244 validated bundles from CREA-A/B/C/D and CREV-A/B/C/D. CREV-B already stored its authoring inputs under `content/creatures/authoring/ctgap-crev-b/`.

Chayenne's bundle corroborates the existing production identity. Its Wiki page binding is added to that identity and the source-backed donor body, including combat and loot, stays authoritative. Distinct archive pages attest 12 additional display-name aliases for historical phases and variants. Non-creature objects remain outside the admission input.

For the runtime projection, absent system eligibility flags are disabled and absent spawn rules use the converter's unrestricted time default. The Bestiary classes for Albino Dragon and Elder Forest Fury follow the cited Dragon and Magical taxonomy. Teneshpar's Bosstiary category uses the native lowercase spelling. Sampled zero-minimum loot with a positive roll chance uses a one-item minimum on success, because failure is represented by the chance. Three disabled zero-minimum entries are omitted from the runtime table. Source bundles retain the original observations.

The 243 new Creature bodies add 1,396 World reference records and 1,339 authoring profiles. The regenerated World and Bestiary counts and source document limits follow that inventory and retain the existing guard assertions. Five Creature shards plus one index require six documents. Bestiary entries increased from 824 to 834 and Bosstiary entries increased from 306 to 337. The Bestiary census groups the authored `Harmless`, `Trivial`, `Easy` and `Very Rare` spellings with their existing lowercase categories, following their verified threshold and point tuples. Creature source bindings increased from 1,909 to 2,153 because Chayenne has both a donor and a Wiki receipt. The source qualification checks verify the 244 distinct Wiki page IDs and targets. The native Creature schedule census grows by 220 slots from the new source bodies.

The runtime coverage test measured 85 new generic melee and 74 new generic spell admissions. Ten authored attack slots retain the generic spell parser’s `UnsupportedShape` result. These are Anmothra’s fire fields, Furious Fire Elemental’s second ability, Murmillion’s and Skyrr’s paralyze, Somewhat Beatable Dragon’s fire bomb, the Banuta, Chazorai and Warzone Timedisplaced Anomalies’ summons, Tjured Creature’s polymorphing snowballs and Undead Jester’s musical bomb. The admitted source definitions retain all ten slots.

The native loader requires a separately qualified illusion binding for an illusionable outfit. For 15 Creature profiles, the runtime registration disables illusion targeting and keeps the display outfit. The canonical definitions and Wiki bundles retain the authored flags. The runtime appearance gate passed on the regenerated provider.

The baseline index counts below are the same at `2b59f53a` and `14503bf7`.

| Inventory | Baseline | Merged lane tips | After promotion |
| --- | ---: | ---: | ---: |
| Creature definitions | 1,893 | 1,893 | 2,136 |
| NPC definitions | 1,292 | 1,292 | 1,292 |
| Quest definitions | 352 | 352 | 352 |
| Quest definition-ready | 43 | 57 | 57 |
| Quest waiting for data | 241 | 227 | 227 |
| Quest waiting for native bindings | 68 | 68 | 68 |
| Staticdata creature races | 833 | 845 | 845 |
| Staticdata Bestiary classes | 21 | 21 | 21 |
| Staticdata bosses | 447 | 453 | 453 |
| Staticdata quest lines | 102 | 104 | 104 |
| Staticdata houses | 995 | 995 | 995 |
| Staticdata achievements | 368 | 380 | 380 |
| Staticdata proficiencies | 443 | 443 | 443 |
| Staticdata weapon proficiency bindings | 666 | 666 | 666 |
| Staticdata map areas | 465 | 465 | 465 |
| Staticdata map subareas | 1,157 | 1,157 | 1,157 |
| Staticdata map markers | 1,270 | 1,270 | 1,270 |

The qint overlay resolves a SOURCE claim item-semantics hold for Draconia. The completion-matrix test now expects the four remaining native lowering holds and still verifies the live RewardClaim owner is implementation-pending. The reviewed qint overlay also changes the 373-title Source fidelity golden from 152 clear and 221 held to 259 clear and 114 held. The schema addition accepts native witness pointers into RewardClaim shards. It preserves the existing file and entry verification and the identifier pattern for `pg_case`.

The dated Wiki-only sample was regenerated from the pinned Canary and Crystal trees and the December imports. It increased from 64 to 76 records, retaining prior preparation metadata.

## December client name and race ID comparison

Compared every authored display name against the creature and boss manifest shards using case-folded NFKD names stripped of non-alphanumeric characters. Race IDs came from bundle observations, canonical race facts, and manifest source IDs attached to the creature identity. Look-only comparator IDs were excluded.

Across 244 bundles, 56 display names matched a client table and 188 were unlisted. The bundles had 54 name-and-ID matches, 17 asserted IDs absent from the December tables, one ID assigned to a different client name, and 172 bundles without an asserted ID. Mindmasher Weak and invincible Devovorga share names with client records for other phases. Despor's archived ID 2466 resolves to Dragon Pack in the client. These observations do not allocate or change client race IDs.

| Lane | Bundle | Display name | Bundle IDs | Client name matches | Result |
| --- | --- | --- | --- | --- | --- |
| crea-a | `abominable_servant` | abominable servant | — | — | name unlisted |
| crea-a | `abominable_spawn` | abominable spawn | — | — | name unlisted |
| crea-a | `abomination_cultist` | abomination cultist | — | — | name unlisted |
| crea-a | `amarie_creature` | Amarie | 538 | — | name unlisted. ID 538 unlisted |
| crea-a | `ancient_ugly_monster` | ancient ugly monster | — | — | name unlisted |
| crea-a | `angry_elemental` | angry elemental | — | — | name unlisted |
| crea-a | `angry_plant_thing` | angry plant thing | — | — | name unlisted |
| crea-a | `bad_thought` | bad thought | — | — | name unlisted |
| crea-a | `benevolent_iks_spirit` | benevolent Iks spirit | — | — | name unlisted |
| crea-a | `blasting_flame` | blasting flame | — | — | name unlisted |
| crea-a | `blight_bug` | blight bug | — | — | name unlisted |
| crea-a | `blight_spitter` | blight spitter | — | — | name unlisted |
| crea-a | `bloodjaw` | bloodjaw | — | — | name unlisted |
| crea-a | `blue_soul_stealer` | blue soul stealer | — | — | name unlisted |
| crea-a | `bound_ape` | bound ape | — | — | name unlisted |
| crea-a | `bound_cave_spider` | bound cave spider | — | — | name unlisted |
| crea-a | `bound_iks_aucar` | bound iks aucar | — | — | name unlisted |
| crea-a | `bruton` | Bruton | — | — | name unlisted |
| crea-a | `carnivorous_butterfly` | carnivorous butterfly | — | — | name unlisted |
| crea-a | `cellar_rat` | cellar rat | — | — | name unlisted |
| crea-a | `charged_imp` | charged imp | — | — | name unlisted |
| crea-a | `crultor` | Crultor | — | — | name unlisted |
| crea-a | `death_reaper` | death reaper | 1062 | — | name unlisted. ID 1062 unlisted |
| crea-a | `despor` | Despor | 2466 | — | name unlisted. ID 2466 assigned to Dragon Pack (bosses) |
| crea-a | `drowned_deck_hand` | drowned deck hand | — | — | name unlisted |
| crea-a | `empty` | empty | — | — | name unlisted |
| crea-b | `enraged_morshabaal` | Enraged Morshabaal | 2119 | — | name unlisted. ID 2119 unlisted |
| crea-b | `fear` | Fear | — | — | name unlisted |
| crea-b | `fireling` | Fireling | — | — | name unlisted |
| crea-b | `fleeting_thought` | Fleeting Thought | — | — | name unlisted |
| crea-b | `frenzied_plant_thing` | Frenzied Plant Thing | — | — | name unlisted |
| crea-b | `frost_spider` | Frost Spider | — | — | name unlisted |
| crea-b | `furious_morshabaal` | Furious Morshabaal | 2120 | — | name unlisted. ID 2120 unlisted |
| crea-b | `ghost_of_a_planegazer` | Ghost of a Planegazer | 1564 | — | name unlisted. ID 1564 unlisted |
| crea-b | `ghostly_apparition` | Ghostly Apparition | — | — | name unlisted |
| crea-b | `greed_worm` | Greed Worm | — | — | name unlisted |
| crea-b | `greedok` | Greedok | — | — | name unlisted |
| crea-b | `green_soul_stealer` | Green Soul Stealer | — | — | name unlisted |
| crea-b | `grodrik_creature` | Grodrik | 539 | — | name unlisted. ID 539 unlisted |
| crea-b | `guardian_golem` | Guardian Golem | — | — | name unlisted |
| crea-b | `hazard_golem` | Hazard Golem | — | — | name unlisted |
| crea-b | `holy_bog_frog` | Holy Bog Frog | — | — | name unlisted |
| crea-b | `horror` | Horror | — | — | name unlisted |
| crea-b | `hunger_worm` | Hunger Worm | — | — | name unlisted |
| crea-b | `hungry_menace` | Hungry Menace | — | — | name unlisted |
| crea-b | `imp_warden` | Imp Warden | — | — | name unlisted |
| crea-b | `innocent_soul` | Innocent Soul | — | — | name unlisted |
| crea-b | `instable_lavaling` | Instable Lavaling | — | — | name unlisted |
| crea-b | `lab_assistant` | Lab Assistant | — | — | name unlisted |
| crea-b | `lavaling` | Lavaling | — | — | name unlisted |
| crea-b | `lost_ghost_of_a_planegazer` | Lost Ghost of a Planegazer | — | — | name unlisted |
| crea-b | `magma_fiend` | Magma Fiend | — | — | name unlisted |
| crea-b | `magmaoid` | Magmaoid | — | — | name unlisted |
| crea-c | `maliz` | Maliz | — | — | name unlisted |
| crea-c | `massive_magmaoid` | massive magmaoid | — | — | name unlisted |
| crea-c | `mean_termite` | mean termite | — | — | name unlisted |
| crea-c | `megasylvan_sapling_creature` | megasylvan sapling | — | — | name unlisted |
| crea-c | `mental_nexus` | mental-nexus | — | — | name unlisted |
| crea-c | `mindmasher_weak` | Mindmasher | — | Mindmasher (bosses 855) | client ID available. no bundle ID stated |
| crea-c | `murderous_ghost` | murderous ghost | 1057 | — | name unlisted. ID 1057 unlisted |
| crea-c | `museum_stone_golem` | museum stone golem | — | — | name unlisted |
| crea-c | `museum_stone_rhino` | museum stone rhino | — | — | name unlisted |
| crea-c | `mystic_jaguar` | mystic jaguar | 1720 | — | name unlisted. ID 1720 unlisted |
| crea-c | `necromantic_energy` | necromantic energy | — | — | name unlisted |
| crea-c | `phobia` | phobia | — | — | name unlisted |
| crea-c | `pirat_guard` | pirat guard | — | — | name unlisted |
| crea-c | `pirat_patrol` | pirat patrol | — | — | name unlisted |
| crea-c | `planedweller` | planedweller | — | — | name unlisted |
| crea-c | `quara_saboteur` | quara saboteur | — | — | name unlisted |
| crea-c | `red_soul_stealer` | red soul stealer | — | — | name unlisted |
| crea-c | `rotten_plant_thing` | rotten plant thing | — | — | name unlisted |
| crea-d | `shimmying_butterfly` | shimmying butterfly | — | — | name unlisted |
| crea-d | `slippery_northern_pike` | slippery northern pike | — | — | name unlisted |
| crea-d | `solitary_frost_dragon` | solitary frost dragon | — | — | name unlisted |
| crea-d | `strange_rat` | strange rat | — | — | name unlisted |
| crea-d | `sulphur_menace` | sulphur menace | — | — | name unlisted |
| crea-d | `thaian_s_ghost` | Thaian's Ghost | — | — | name unlisted |
| crea-d | `the_fettered_shatterer` | The Fettered Shatterer | 1164 | — | name unlisted. ID 1164 unlisted |
| crea-d | `thief` | thief | 374 | — | name unlisted. ID 374 unlisted |
| crea-d | `thorn_lily` | thorn lily | — | — | name unlisted |
| crea-d | `toxic_swarm` | toxic swarm | — | — | name unlisted |
| crea-d | `tunnel_devourer` | tunnel devourer | — | — | name unlisted |
| crea-d | `venerable_foam_stalker` | venerable foam stalker | — | — | name unlisted |
| crea-d | `vengar` | Vengar | — | — | name unlisted |
| crea-d | `vicious_lich` | vicious lich | — | — | name unlisted |
| crea-d | `vile_destroyer` | vile destroyer | — | — | name unlisted |
| crea-d | `vilear` | Vilear | — | — | name unlisted |
| crea-d | `wandering_prospector` | wandering prospector | — | — | name unlisted |
| crea-d | `worker_imp` | worker imp | — | — | name unlisted |
| crea-d | `wounded_cave_draptor` | wounded cave draptor | — | — | name unlisted |
| crev-a | `angry_king_chuck` | Angry King Chuck | 1846 | — | name unlisted. ID 1846 unlisted |
| crev-a | `annoying_dog` | annoying dog | — | — | name unlisted |
| crev-a | `baby_pet_of_chayenne` | baby pet of Chayenne | — | — | name unlisted |
| crev-a | `blissful_times` | blissful times | — | — | name unlisted |
| crev-a | `bloom_of_doom` | bloom of doom | — | — | name unlisted |
| crev-a | `bolfrim_creature` | Bolfrim | — | — | name unlisted |
| crev-a | `bot_creature` | bot | — | — | name unlisted |
| crev-a | `celebrating_orger` | celebrating orger | — | — | name unlisted |
| crev-a | `chayenne_creature` | Chayenne | — | — | name unlisted |
| crev-a | `cheeky_sugar_cube` | cheeky sugar cube | — | — | name unlisted |
| crev-a | `community_manager_creature` | community manager | — | — | name unlisted |
| crev-a | `count_tofifti_creature` | Count Tofifti | — | — | name unlisted |
| crev-a | `craban_creature` | Craban | — | — | name unlisted |
| crev-a | `delany_creature` | Delany | — | — | name unlisted |
| crev-a | `denson_larika_creature` | Denson Larika | — | — | name unlisted |
| crev-a | `devovorga_invincible` | Devovorga | — | Devovorga (bosses 645) | client ID available. no bundle ID stated |
| crev-a | `domestikion` | domestikion | — | — | name unlisted |
| crev-a | `eating_dog` | eating dog | — | — | name unlisted |
| crev-a | `fat_porker` | fat porker | — | — | name unlisted |
| crev-a | `food_wagon` | food wagon | — | — | name unlisted |
| crev-a | `ghost_rat` | ghost rat | — | — | name unlisted |
| crev-a | `giant_spider_7_4` | giant spider 7.4 | — | — | name unlisted |
| crev-a | `giant_spider_7_6` | giant spider 7.6 | — | — | name unlisted |
| crev-a | `giant_spider_8_1` | giant spider 8.1 | — | — | name unlisted |
| crev-a | `giant_spider_brood_7_4` | giant spider brood 7.4 | — | — | name unlisted |
| crev-b | `giant_spider_brood_7_6` | giant spider brood 7.6 | — | — | name unlisted |
| crev-b | `giant_spider_brood_8_1` | giant spider brood 8.1 | — | — | name unlisted |
| crev-b | `giant_spider_drone_7_4` | giant spider drone 7.4 | — | — | name unlisted |
| crev-b | `giant_spider_drone_7_6` | giant spider drone 7.6 | — | — | name unlisted |
| crev-b | `giant_spider_drone_8_1` | giant spider drone 8.1 | — | — | name unlisted |
| crev-b | `giant_spider_hatchling_7_4` | giant spider hatchling 7.4 | — | — | name unlisted |
| crev-b | `giant_spider_hatchling_7_6` | giant spider hatchling 7.6 | — | — | name unlisted |
| crev-b | `giant_spider_hatchling_8_1` | giant spider hatchling 8.1 | — | — | name unlisted |
| crev-b | `giant_spider_warrior_7_4` | giant spider warrior 7.4 | — | — | name unlisted |
| crev-b | `giant_spider_warrior_7_6` | giant spider warrior 7.6 | — | — | name unlisted |
| crev-b | `giant_spider_warrior_8_1` | giant spider warrior 8.1 | — | — | name unlisted |
| crev-b | `gloombringer` | gloombringer | 571 | — | name unlisted. ID 571 unlisted |
| crev-b | `great_timedisplaced_anomaly` | great timedisplaced anomaly | — | — | name unlisted |
| crev-b | `grimrat` | Grimrat | — | — | name unlisted |
| crev-b | `grims_little_hamster` | Grims little hamster | — | — | name unlisted |
| crev-b | `harbinger_of_darkness` | harbinger of darkness | 574 | — | name unlisted. ID 574 unlisted |
| crev-b | `hard_times` | hard times | — | — | name unlisted |
| crev-b | `hoodinion` | hoodinion | — | — | name unlisted |
| crev-b | `lagatos` | Lagatos | — | — | name unlisted |
| crev-b | `lionet` | Lionet | — | — | name unlisted |
| crev-b | `lucky_dragon` | lucky dragon | 2161 | — | name unlisted. ID 2161 unlisted |
| crev-b | `lyxoph` | Lyxoph | — | — | name unlisted |
| crev-b | `major_bug` | major bug | — | — | name unlisted |
| crev-b | `major_timedisplaced_anomaly_fiehonja` | major timedisplaced anomaly | — | — | name unlisted |
| crev-b | `major_timedisplaced_anomaly_issavi` | major timedisplaced anomaly | — | — | name unlisted |
| crev-b | `major_timedisplaced_anomaly_rascacoon` | major timedisplaced anomaly | — | — | name unlisted |
| crev-c | `mearidion` | mearidion | — | — | name unlisted |
| crev-c | `minion_of_skyrr` | minion of Skyrr | — | — | name unlisted |
| crev-c | `minor_bug` | minor bug | — | — | name unlisted |
| crev-c | `minor_timedisplaced_anomaly_ankrahmun` | minor timedisplaced anomaly | — | — | name unlisted |
| crev-c | `minor_timedisplaced_anomaly_greenshore` | minor timedisplaced anomaly | — | — | name unlisted |
| crev-c | `minor_timedisplaced_anomaly_rookgaard` | minor timedisplaced anomaly | — | — | name unlisted |
| crev-c | `mint_drop` | mint drop | — | — | name unlisted |
| crev-c | `mirade` | Mirade | — | — | name unlisted |
| crev-c | `moohtant_wallbreaker` | moohtant wallbreaker | — | — | name unlisted |
| crev-c | `murmillion` | murmillion | — | — | name unlisted |
| crev-c | `muse_of_penciljack` | Muse of Penciljack | — | — | name unlisted |
| crev-c | `noble_pet_of_chayenne` | Noble Pet of Chayenne | — | — | name unlisted |
| crev-c | `orc_cook` | orc cook | — | — | name unlisted |
| crev-c | `penciljack` | Penciljack | — | — | name unlisted |
| crev-c | `queen_nostalgia_1` | Queen Nostalgia | — | — | name unlisted |
| crev-c | `queen_nostalgia_2` | Queen Nostalgia | — | — | name unlisted |
| crev-c | `queen_nostalgia_3` | Queen Nostalgia | — | — | name unlisted |
| crev-c | `queen_nostalgia_4` | Queen Nostalgia | — | — | name unlisted |
| crev-c | `queen_nostalgia_5` | Queen Nostalgia | — | — | name unlisted |
| crev-c | `rampaging_beer_elemental` | rampaging beer elemental | — | — | name unlisted |
| crev-c | `rejana` | Rejana | — | — | name unlisted |
| crev-c | `scissorion` | scissorion | — | — | name unlisted |
| crev-c | `siramal` | Siramal | — | — | name unlisted |
| crev-c | `skyrr` | Skyrr | — | — | name unlisted |
| crev-d | `slime_puddle` | slime puddle | — | — | name unlisted |
| crev-d | `sloth_wraith` | Sloth Wraith | — | — | name unlisted |
| crev-d | `somewhat_beatable_dragon` | somewhat beatable dragon | — | — | name unlisted |
| crev-d | `soul_spark` | soul spark | — | — | name unlisted |
| crev-d | `spawn_of_despair` | spawn of despair | 572 | — | name unlisted. ID 572 unlisted |
| crev-d | `spawn_of_devovorga` | spawn of Devovorga | — | — | name unlisted |
| crev-d | `spawn_of_the_schnitzel` | spawn of the schnitzel | — | — | name unlisted |
| crev-d | `spirit_of_light` | spirit of light | 575 | — | name unlisted. ID 575 unlisted |
| crev-d | `spoiler` | spoiler | — | — | name unlisted |
| crev-d | `time_travelling_tourist` | time travelling tourist | 2162 | — | name unlisted. ID 2162 unlisted |
| crev-d | `timedisplaced_anomaly_banuta` | timedisplaced anomaly | — | — | name unlisted |
| crev-d | `timedisplaced_anomaly_chazorai` | timedisplaced anomaly | — | — | name unlisted |
| crev-d | `timedisplaced_anomaly_warzone` | timedisplaced anomaly | — | — | name unlisted |
| crev-d | `tin_lizzard_of_lyxoph` | Tin Lizzard of Lyxoph | — | — | name unlisted |
| crev-d | `tjured_creature` | Tjured | — | — | name unlisted |
| crev-d | `toxic_tibia_troll` | toxic tibia troll | — | — | name unlisted |
| crev-d | `truffle_worker` | truffle worker | — | — | name unlisted |
| crev-d | `undead_pet_of_chayenne` | Undead Pet of Chayenne | — | — | name unlisted |
| crev-d | `unexpected` | unexpected | — | — | name unlisted |
| crev-d | `uninvited` | uninvited | — | — | name unlisted |
| crev-d | `unsolicited` | unsolicited | — | — | name unlisted |
| crev-d | `unwanted` | unwanted | — | — | name unlisted |
| crev-d | `used_food_wagon` | used food wagon | — | — | name unlisted |
| crev-d | `vulnerable_cocoon` | vulnerable cocoon | — | — | name unlisted |
| crev-d | `yellow_toilet_paper_man` | Yellow Toilet Paper Man | — | — | name unlisted |

## Checks

| Check | Result |
| --- | --- |
| Cloud Rust and PostgreSQL preflight at `14503bf7` | Passed |
| Full `validate_monster` authoring validation | 244 passed |
| December staticdata staging checks and staging self-tests | Passed |
| Count Creature, NPC, and Quest shard records and verify all 11 staticdata manifest counts and SHA-256s | Passed |
| `cargo test --locked -p oteryn-gameplay-world-change --lib --quiet` | 23 passed |
| Protocol and resource-limit fragment validators and unit tests | Both validators and seven tests passed |
| Quest overlay smoke test (`test_qc_overlays.py`) | Two tests passed |
| Quest index pin assertion after regeneration | Passed |
| Wiki-only sample generator `--check` | 76 records, passed |
| Targeted native witness and completion-matrix pytest | 20 passed, including the three RewardClaim path cases |
| Native WorldProject canonicalizer, promotion preview | 11 documents, 2,136 Creature definitions, passed |
| Quest donor source replay | 21,543 files checked and 54,457 source components captured, passed |
| qint offline validators (`run_checks.py --part checks`) | All 44 passed |
| Complete Quest authoring pytest | 1,295 passed. The one optional donor test passed separately with the three exact Canary fixture files. |
| Definition-ready Quest coverage and PostgreSQL replays | Three passed, including two live reward replays. The coverage test verified 57 definition-ready quests, 97 unique RewardClaim keys and 99 source placements. |
| QCHK-5 live PostgreSQL replays | Five passed, including the Sanctuary of the Lizard God Dawnport claim. Both replay filters used dispatch shard `14/18` and one build job. |
| `cargo fmt --all --check` | Passed |
| Clippy on the touched Rust crates with `-D warnings` | Passed |
| World bundle `pin-refresh .` and `pin-check` | Passed with bundle `bc9d8022c1ac8c65156c5d3367156b7bce8584bdc3f16fccf5b20b400ae08137` |
| Successor WorldProject and content-tree validation | Passed with 2,153 Creature source bindings and 1,292 NPC definitions |
| WorldProject, NPC catalogue and NPC service model Rust integrations | 15 passed |
| REST content integration | 123 passed. The historical-source test checks the CTGAP import separately, retaining its 34-batch historical assertion. |
| Native loader smoke test after illusion qualification | Passed |
| Bestiary and Bosstiary content tests and native Item closure | Seven Bestiary and Bosstiary tests and one native Item closure test passed |
| Native combat coverage and Monster AI schedules | One attack census and two AI schedule tests passed |
| Bestiary durability and progression | Eight durability and seven progression tests passed |
| Client World assets and Quest binding boot verification | Six client asset tests and one Quest binding test passed |
