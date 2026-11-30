# Creatures and bosses content-gap audit

Audited tree `c942431e12ecf46eda1b2dbd79df1d809b09b321`. Scope is Tibia 15.30 Global as represented by Crystal `201189f871d23597b82caf88fd611454a2ddefb8`, Canary `47dfd51f45280a59a1d3e50ba7edd573d7234446`, and the repository's source universe. The audit is **partial**. The whole-domain denominators require a source-to-active-path join that the available checks could not complete. A dash means unmeasured. A lower bound counts adjudicated findings only.

| Domain item | In-scope total | Implemented | REAL gaps | OUT_OF_SCOPE | NO_SOURCE | CODE_BLOCKED |
|---|---:|---:|---:|---:|---:|---:|
| Creature definitions | — | 1,893 canonical definitions | — | — | — | — |
| Boss encounters and access | — | — | ≥2 | ≥3 | ≥3 | ≥2 |
| Static spawn points, audited held-group and unsupported-delta cohort | 440 | 0 | 337 | 3 | 0 | 103 |
| Loot | — | 1,304 native tables | — | — | — | — |
| Bestiary entries | — | 824 canonical blocks | — | — | — | — |
| Bosstiary entries | — | 306 canonical blocks | — | — | — | — |

The spawn row covers only the held ordinary groups and unsupported Crystal delta. The active index separately contains 88,487 authored points. Bundle placement and runtime activation can filter authored points. The boss row counts specific routes and mechanics. Enusat's missing placement appears in both rows. The journal and loot figures count local records at their respective provider boundaries. The scope excludes 15.40 and later content, deprecated or historical events, Dawnport placements and the owner-excluded W14 and S17 mechanics. The client staticdata and Lua registry counts use different units and identity sets, so their differences cannot measure missing entries.

## REAL and CODE_BLOCKED spawn findings

The pinned Crystal XML comparison passes. The old `held-groups.json` records the full skipped group even when only a few of its rows need weighted selection. The current `fill_links.spawn_core` pass against Crystal and the exact Game creature keys still holds weighted groups, and now accepts the formerly unbound Crate, Imp Minion and Enusat groups as source candidates. Those groups still reach the unconditional `continue` in production conversion. Single unweighted cells are independently representable. Weighted alternatives at the same cell require a weighted choice among creature definitions on startup and respawn. Crystal reads the weight and merges the choices at a cell. Oteryn's `SpawnPoint` stores one creature and one timer. [Held group packet](../../../imports/crystalserver/summer-update/map-content-linking/spawns/held-groups.json) · [Game converter](../../../tools/world-bundle-compiler/convert_spawns.py#L432) · [Oteryn spawn type](../../../tools/world-bundle-compiler/src/project.rs#L91) · [Crystal selector](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/src/creatures/monsters/spawns/spawn_monster.cpp#L461)

The table lists every REAL and CODE_BLOCKED row in the held group packet by group and absolute cell. Group IDs below take the prefix `oteryn:spawn.`. Each creature named for a weighted cell is a separate donor XML row, and a weighted cell still produces a single live occupant. Knight Familiar's donor world placements are OUT_OF_SCOPE because the Global actor is player-summoned. The pinned donor marks it as a familiar. [Donor familiar flag](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/monster/familiars/knight_familiar.lua#L53)

The Muglex group remains in scope at its Global XML position. The group also contains Corrupted Ghost and Corrupted Skeleton, and the retained observations place the Muglex creatures at Global locations.

| Group | REAL, absent fixed placement | CODE_BLOCKED, weighted same-cell selection |
|---|---|---|
| `x32369_y32472_z6` | Lion Archer 32362,32468<br>Lion Knight 32368,32470 / 32363,32469 / 32371,32467<br>Lion Warlock 32368,32468 / 32375,32481<br>Usurper Archer 32369,32467 / 32369,32473 / 32370,32467 / 32370,32478 / 32371,32474<br>Usurper Knight 32368,32473 / 32367,32472 / 32363,32470 / 32361,32469 / 32370,32469 / 32370,32466 / 32373,32480 / 32374,32482 / 32376,32482 / 32376,32480 / 32376,32481<br>Usurper Warlock 32367,32471 / 32365,32469 / 32362,32471 / 32369,32470 / 32375,32482 | Lion Archer 32371,32480<br>Lion Knight 32369,32469 / 32369,32472<br>Lion Warlock 32369,32472<br>Usurper Knight 32368,32471 / 32368,32469 / 32369,32469 / 32371,32480<br>Usurper Warlock 32368,32471 / 32368,32469 |
| `x32376_y32477_z2` | Lion Archer 32383,32484 / 32384,32472 / 32384,32478<br>Lion Knight 32380,32473<br>Lion Warlock 32375,32476 / 32376,32475<br>Usurper Archer 32375,32477<br>Usurper Knight 32376,32479 / 32378,32483 | Lion Archer 32373,32479<br>Usurper Archer 32373,32479 |
| `x32385_y32478_z5` | Lion Knight 32379,32476 / 32387,32480 / 32389,32479<br>Lion Warlock 32376,32475<br>Usurper Archer 32385,32479 / 32395,32479 / 32390,32476<br>Usurper Knight 32384,32478 / 32380,32476 / 32378,32476 / 32389,32477 / 32389,32478 / 32390,32480 / 32391,32479<br>Usurper Warlock 32375,32475 / 32387,32479 | Lion Knight 32386,32479 / 32389,32480 / 32390,32481<br>Lion Warlock 32386,32478 / 32387,32478<br>Usurper Archer 32390,32481<br>Usurper Knight 32386,32478 / 32386,32479 / 32387,32478 / 32389,32480<br>Usurper Warlock 32386,32479 |
| `x32414_y32485_z5` | Lion Archer 32409,32482 / 32419,32489<br>Lion Knight 32410,32484 / 32428,32488 / 32416,32488 / 32417,32487 / 32418,32485 / 32419,32481<br>Usurper Archer 32408,32481 / 32427,32487 / 32418,32489<br>Usurper Knight 32410,32483 / 32410,32485 / 32409,32483 / 32414,32484 / 32416,32484 / 32416,32487 / 32418,32486 / 32419,32486 / 32421,32487 | Lion Archer 32420,32489<br>Lion Warlock 32420,32489<br>Usurper Archer 32420,32489 |
| `x32619_y32450_z7` | Corrupted Ghost 32610,32451<br>Corrupted Skeleton 32611,32456 / 32625,32454<br>Muglex Clan Assassin 32625,32450<br>Muglex Clan Footman 32620,32458 / 32621,32457 | Corrupted Skeleton 32620,32457<br>Muglex Clan Assassin 32620,32457 |
| `x32839_y31664_z11` | Bone Bear 32834,31667<br>Crypt Construct 32839,31668 / 32848,31661<br>Walking Dread 32836,31672 / 32840,31664 / 32842,31660 | Bone Bear 32834,31662<br>Haunted Hunter 32834,31662 |
| `x32851_y31711_z11` | Bone Bear 32850,31712 / 32846,31709<br>Crypt Construct 32845,31716<br>Haunted Hunter 32854,31716<br>Walking Dread 32852,31708 / 32852,31719 | Bone Bear 32849,31705 / 32854,31712<br>Haunted Hunter 32849,31705<br>Walking Dread 32854,31712 |
| `x32881_y31604_z11` | Bone Bear 32866,31605 / 32878,31600 / 32878,31607 / 32881,31602 / 32884,31599<br>Crypt Construct 32871,31608 / 32897,31607<br>Haunted Hunter 32874,31604 / 32881,31607 / 32883,31604<br>Walking Dread 32868,31611 / 32882,31611 | Bone Bear 32881,31605<br>Crypt Construct 32881,31605 |
| `x32902_y31728_z11` | Roaming Dread 32903,31728 / 32910,31736 | Cyclursus 32906,31735<br>Roaming Dread 32906,31735 |
| `x32914_y31417_z5` | Blind Monstrosity 32912,31420<br>Crate 32919,31416 | — |
| `x32921_y31655_z11` | Bone Bear 32913,31655 / 32921,31655 / 32922,31665 / 32925,31654<br>Crypt Construct 32920,31652 / 32909,31648 / 32926,31650<br>Haunted Hunter 32917,31654 / 32921,31658 / 32929,31657<br>Walking Dread 32909,31655 / 32908,31652 / 32934,31654 / 32935,31658 / 32923,31660 | Bone Bear 32925,31658<br>Walking Dread 32925,31658 |
| `x33801_y31548_z8` | Enusat the Onyx Wing 33801,31548 | — |
| `x33849_y32167_z6` | Raubritter Chastener 33850,32170 / 33860,32159 / 33861,32161 / 33851,32170<br>Raubritter Marksman 33848,32164 / 33839,32169 / 33839,32170 / 33835,32175 / 33834,32173 / 33847,32164 / 33847,32179 / 33846,32178 / 33844,32165 / 33844,32179 / 33843,32175 / 33842,32182 / 33840,32167 / 33840,32180 / 33862,32159<br>Raubritter Skirmisher 33848,32173 / 33845,32176 / 33842,32164 / 33841,32180 / 33849,32170 / 33850,32173 / 33851,32169 / 33855,32160 / 33856,32159 / 33857,32161 | Raubritter Chastener 33844,32168 / 33849,32167<br>Raubritter Skirmisher 33844,32168 / 33849,32167 |
| `x33866_y32153_z6` | Raubritter Chastener 33865,32153 / 33861,32158 / 33867,32154<br>Raubritter Marksman 33864,32155<br>Raubritter Skirmisher 33866,32149 / 33866,32153 / 33866,32156 / 33867,32151 / 33869,32153 | Raubritter Marksman 33863,32157<br>Raubritter Skirmisher 33863,32157 |
| `x33866_y32698_z9` | True Frost Flower Asura 33866,32699 | Silverfrost Sentinel 33866,32698<br>True Frost Flower Asura 33866,32698 |
| `x33880_y32160_z7` | Raubritter Chastener 33876,32159<br>Raubritter Marksman 33879,32157 / 33878,32159<br>Raubritter Skirmisher 33879,32161 / 33877,32160 / 33876,32160 / 33875,32162 / 33880,32160 / 33880,32161 / 33882,32159 / 33882,32157 / 33882,32162 / 33882,32163 / 33886,32163 / 33886,32166 | Raubritter Chastener 33878,32160<br>Raubritter Skirmisher 33878,32160 |
| `x33880_y32177_z5` | Raubritter Chastener 33892,32187 / 33889,32187<br>Raubritter Marksman 33875,32181 / 33872,32178 / 33871,32179 / 33890,32189 / 33893,32186 / 33884,32193 / 33886,32192 / 33888,32167 / 33889,32192<br>Raubritter Skirmisher 33879,32169 / 33879,32180 / 33864,32181 / 33878,32180 / 33877,32177 / 33877,32180 / 33872,32183 / 33871,32180 / 33871,32183 / 33880,32183 / 33881,32181 / 33881,32182 / 33894,32172 / 33895,32183 / 33895,32184 / 33883,32169 | Raubritter Marksman 33893,32187<br>Raubritter Skirmisher 33893,32187 |
| `x33892_y32151_z5` | Raubritter Chastener 33882,32155 / 33882,32156 / 33899,32136<br>Raubritter Marksman 33886,32164 / 33884,32165 / 33893,32166 / 33904,32140 / 33906,32140 / 33895,32166<br>Raubritter Skirmisher 33881,32166 / 33879,32166 / 33889,32156 / 33887,32160 / 33885,32164 / 33885,32165 / 33885,32159 / 33884,32161 / 33884,32158 / 33884,32159 / 33893,32156 / 33895,32136 / 33896,32151 / 33898,32149 / 33898,32155 / 33900,32148 | Raubritter Chastener 33898,32136<br>Raubritter Skirmisher 33898,32136 |
| `x33898_y32201_z6` | Raubritter Chastener 33896,32197 / 33896,32196 / 33895,32209 / 33892,32198 / 33892,32210 / 33898,32201<br>Raubritter Marksman 33896,32207 / 33896,32208 / 33898,32202 / 33899,32200 / 33899,32199 / 33899,32198 / 33899,32197 / 33899,32204 / 33899,32206 / 33900,32196 / 33900,32205<br>Raubritter Skirmisher 33897,32212 / 33888,32202 / 33887,32201 / 33896,32211 / 33895,32211 / 33895,32212 / 33894,32199 / 33891,32200 / 33891,32201 / 33890,32202 / 33899,32201 / 33899,32209 / 33908,32204 / 33900,32210 / 33901,32204 / 33902,32200 / 33902,32203 / 33904,32194 / 33904,32192 / 33906,32205 | Raubritter Chastener 33897,32201<br>Raubritter Marksman 33897,32201 / 33897,32202 / 33901,32201 / 33901,32206<br>Raubritter Skirmisher 33897,32201 / 33897,32202 / 33901,32201 / 33901,32206 |
| `x33899_y32157_z7` | Raubritter Chastener 33892,32163 / 33901,32161 / 33907,32166<br>Raubritter Marksman 33896,32156 / 33896,32155 / 33895,32154 / 33894,32163 / 33892,32164 / 33901,32155 / 33901,32162 / 33901,32163 / 33902,32155 / 33902,32151 / 33902,32161 / 33902,32163 / 33905,32156 / 33905,32157<br>Raubritter Skirmisher 33898,32159 / 33897,32157 / 33897,32160 / 33897,32161 / 33894,32164 / 33892,32162 / 33892,32165 / 33891,32163 / 33890,32165 / 33900,32162 / 33901,32157 / 33901,32160 / 33902,32162 / 33903,32156 / 33903,32155 / 33903,32159 / 33904,32163 | Raubritter Chastener 33894,32162 / 33893,32164<br>Raubritter Marksman 33898,32158 / 33894,32162<br>Raubritter Skirmisher 33898,32158 / 33893,32164 |
| `x33899_y32165_z7` | Raubritter Chastener 33905,32170<br>Raubritter Marksman 33906,32176 / 33906,32168<br>Raubritter Skirmisher 33906,32167 / 33906,32174 / 33908,32178 | Raubritter Marksman 33905,32168<br>Raubritter Skirmisher 33905,32168 |
| `x33900_y32125_z5` | Raubritter Chastener 33899,32133<br>Raubritter Marksman 33895,32125 / 33901,32123 / 33902,32123<br>Raubritter Skirmisher 33899,32126 / 33899,32127 / 33898,32129 / 33895,32122 / 33903,32121 / 33904,32124 / 33904,32123 / 33905,32127 / 33906,32124 / 33906,32126 | Raubritter Marksman 33897,32128 / 33896,32125<br>Raubritter Skirmisher 33897,32128 / 33896,32125 |
| `x33909_y32187_z7` | Raubritter Chastener 33908,32187<br>Raubritter Marksman 33908,32183 / 33908,32188 / 33909,32184 / 33909,32187 / 33909,32188 / 33910,32185 / 33910,32187 / 33910,32188<br>Raubritter Skirmisher 33908,32186 / 33909,32183 / 33911,32193 / 33912,32191 / 33912,32193 / 33914,32194 / 33915,32194 | Raubritter Chastener 33908,32184<br>Raubritter Marksman 33908,32184 |
| `x34024_y32329_z14` | Imp Minion 34024,32329 | — |
| `x34024_y32334_z14` | Imp Minion 34024,32334 | — |

The floor is encoded in each group ID. Enusat requires the existing fixed boss respawn policy to reach the bundle. The Imp Minion niches are donor XML actors. The native Arbaziloth fire owner creates the hazard directly, so that mechanic does not populate the niches. [Boss policy check](../../../tools/world-bundle-compiler/src/compile.rs#L475) · [Arbaziloth fire owner](../../../crates/gameplay/dispatch/src/gameplay_transport/encounter_phases.rs#L560) · [Crystal niche and phase](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/scripts/quests/no_rest_for_the_wicked/arbaziloth_fight.lua#L134)

| CODE_BLOCKED delta actor | Missing placement behavior | Evidence |
|---|---|---|
| Cobra Assassin | Shared timed Cobra Flask state read at world spawn. The donor reduces initial health and emits the spawn effect while the Flask state is active. | `g03919`, `g03920`, `g03924` in the unsupported delta. [Cobra spawn hook](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/scripts/lib/monster_functions.lua#L1) |
| Cobra Scout | Shared timed Cobra Flask spawn hook. | `g02368`, `g03926` in the unsupported delta. [Cobra spawn hook](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/scripts/lib/monster_functions.lua#L1) |
| Quara Kindler | Hostile world-creature faction targeting against Rootthings. The native AI removes faction from the projected behavior and keeps only the default-faction predicate. | `g26102`, `g26128`, `g26136`, `g26137`, `g26138`, `g26140`, `g26170`, `g26175`, `g26191`, `g26192`. [Donor factions](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/monster/aquatics/quara_kindler.lua#L4) · [AI projection](../../../crates/gameplay/monster-ai/src/ai_think/behaviour_profile.rs#L134) |
| Rootthing Conservator | Reciprocal hostile world-creature faction targeting against Quara. | `g26131`, `g26132`, `g26135`, `g26161`, `g26164`, `g26169`, `g26172`, `g26174`, `g26176`, `g26177`, `g26179`. [Donor factions](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/monster/plants/rootthing_conservator.lua#L4) · [AI projection](../../../crates/gameplay/monster-ai/src/ai_think/behaviour_profile.rs#L134) |

The delta IDs take the prefix `oteryn:spawn.crystal_201189f8.`. The compiler loads the `spawns-` shards, leaving the unsupported and held files outside the bundle input. [Unsupported delta](../../../content/world/spawns/unsupported-crystal-201189f8.json) · [Bundle input](../../../tools/world-bundle-compiler/src/source.rs#L274)

## REAL and CODE_BLOCKED boss findings

| Disposition | Boss or route | Missing behavior and evidence |
|---|---|---|
| REAL | Enusat the Onyx Wing, `oteryn:creature.enusat_the_onyx_wing` | The Crystal definition, Bane block and native loot link exist. The donor's fixed spawn stays in the old unbound group even though the key is now admitted. The production converter skips the group before attaching a boss policy. [Crystal XML](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/world/world-monster.xml#L58501) · [Game converter](../../../tools/world-bundle-compiler/convert_spawns.py#L432) |
| REAL | The Ravager, `oteryn:creature.the_ravager` | Both donors supply the Dark Trails lever, party positions, boss spawn and Canopic Jars. Oteryn has the actor, loot link and encounter death rule, but the Dark Trails room has no admitted lever entry. The separate `raid:oramond.ravenger` hold is the periodic XML substitute. Native activity admission uses qualified room templates. [Crystal lever](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/scripts/quests/dark_trails/actions_lever_the_ravager.lua#L24) · [Encounter data](../../../content/encounters/definitions/encounters-00000-00107.json) · [Dark Trails data](../../../content/quests/dark-trails.json) · [Room catalogue publication](../../../apps/game-server/src/node/serve/channel_boot.rs#L133) |
| CODE_BLOCKED | The Pale Count, `raid:darashia.thepalecount` | The encounter needs a raid-owned damage-threshold phase transition coupled to room access and timed exit. The catalogue explicitly holds the access and exit rule, and the live raid driver refuses inactive rows. Canary supplies the spawn and the health-triggered replacement. [Canary transition](https://github.com/opentibiabr/canary/blob/47dfd51f45280a59a1d3e50ba7edd573d7234446/data-otservbr-global/scripts/creaturescripts/monster/the_pale_count_kill.lua#L2) · [Raid hold](../../../tools/content-migration/raid_catalogue.py#L500) · [Live gate](../../../crates/gameplay/dispatch/src/gameplay_transport/raid_live.rs#L576) |
| CODE_BLOCKED | Ferumbras Mortal Shell, `oteryn:encounter.ferumbras_mortal_shell` crystal reset | The chosen Ferumbras route has the final guardian and reward. Its per-character seals and passages omit the donor's room-wide crystal reset on entry. The missing engine owner must reset the global crystal state together with the room crystal objects. [Canary lever](https://github.com/opentibiabr/canary/blob/47dfd51f45280a59a1d3e50ba7edd573d7234446/data-otservbr-global/scripts/quests/ferumbras_ascension/actions_ferumbras_lever.lua#L42) · [Completion omission](../../../tools/content-schema/encounter-authoring/prepare_encounter_completion.py#L21) · [Game programme](../../../tools/content-schema/quest-authoring/questpc7_ferumbras_programme.py#L64) |

Other adjudications in the boss table concern the specific routes. Morshabaal near Edron, Rotrender in Azzilon and Sir Leopold in Book World are **NO_SOURCE** for executable access, timing and spawn waves. Client boss IDs and creature definitions where present establish identity only. The catalogue reports unresolved waves, schedule and donor identity for those raids. The deprecated Darashia demonic raid, historic Community Manager raid and unavailable Chayenne raid are **OUT_OF_SCOPE**. [Raid catalogue](../../../content/encounters/raids/catalogue.json) · [Client boss manifest](../../../imports/cipsoft-staticdata/bosses/manifest.json)

Rottie's inactive Wiki rows have active native routes under `raid:rookgaard.rottietherotworm1` and `raid:rookgaard.rottietherotworm2`. Thul and Old Widow have qualified Grizzly rooms. Gorga has a static boss policy. Koshei's held example-map point coexists with the active mainland spawn. The old Soul War pool omission has a live production health callback and a tile-step settlement owner. The other held boss points and inactive raids need remaining owner, reward or exact Global-source adjudication, including the Blightfather and Ghazbaran timeline conflicts, the Zzaion gate and Gaz'haragoth's first-defeat/server-save policy. They are outside the confirmed counts above. [Grizzly rooms](../../../content/quests/grizzly-boss-rooms.json) · [Grizzly runtime](../../../crates/gameplay/dispatch/src/gameplay_transport/grizzly_boss.rs#L129) · [Crystal delta spawns](../../../content/world/spawns/spawns-crystal-201189f8.json) · [Cloak blood owner](../../../crates/gameplay/dispatch/src/gameplay_transport/soul_war_cloak_blood.rs#L25) · [Step settlement](../../../crates/gameplay/dispatch/src/gameplay_transport/soul_war_cloak_blood/step.rs#L74)

## Random gameplay trace

**10 of 10 held** on static tracing. The draw was without replacement from adjudicated REAL placements and the Ravager route. Enusat was already in the placement rows. All sampled records happened to be static spawns. For each sample the exact pinned Crystal XML row matches its centre and offset. The hold takes the group's early `continue` at `convert_spawns.py:437`. The point is absent from the `spawns-` shards consumed by `source.rs:277`, and none of the sampled cells is a destination in the later map relinks or in the admitted world-change spawn source table. The Channel boot call at `channel_boot.rs:402` uses the bundle and the separate admitted world-change sources in `serve.rs:3566` and `:3578`. Owner activation at `serve.rs:3661` reaches `spawn_realization.rs:594`, which admits only the points supplied to it. The Arbaziloth fire path was checked separately for the sampled Imp Minion. This establishes a missing spawn path on the audited tree through code and data inspection.

| Creature | Absolute cell | Held group suffix | Crystal `world-monster.xml` line |
|---|---|---|---:|
| Raubritter Skirmisher | `33895,32122,5` | `x33900_y32125_z5` | 12418 |
| Raubritter Skirmisher | `33906,32124,5` | `x33900_y32125_z5` | 12423 |
| Raubritter Skirmisher | `33898,32149,5` | `x33892_y32151_z5` | 12531 |
| Raubritter Skirmisher | `33872,32183,5` | `x33880_y32177_z5` | 12602 |
| Usurper Archer | `32395,32479,5` | `x32385_y32478_z5` | 12977 |
| Lion Knight | `32387,32480,5` | `x32385_y32478_z5` | 12978 |
| Raubritter Marksman | `33835,32175,6` | `x33849_y32167_z6` | 19468 |
| Raubritter Marksman | `33843,32175,6` | `x33849_y32167_z6` | 19469 |
| Raubritter Skirmisher | `33909,32183,7` | `x33909_y32187_z7` | 40709 |
| Imp Minion | `34024,32329,14` | `x34024_y32329_z14` | 182923 |

## Tools run

Commands are relative to the audited Game tree. Donors and refreshed artifacts are under `/tmp/raud-creatures`. The population tool's built-in Crystal pin is a different older Summer revision, so its generator and formal coverage belong to that cohort. The pinned Crystal XML delta, parity packet, lever capture and Soulpit receipt supply the requested Crystal revision evidence.

| Command | Summary or terminal diagnostic |
|---|---|
| `git rev-parse HEAD` before branch publication | `c942431e12ecf46eda1b2dbd79df1d809b09b321` |
| `git -C /tmp/raud-creatures/crystal rev-parse HEAD HEAD:data-global/monster` | `201189f871d23597b82caf88fd611454a2ddefb8` and `74f70c05e8a740ce9ca4104635574dbb1e8bc1ee` |
| `git -C /tmp/raud-creatures/canary rev-parse HEAD` | `47dfd51f45280a59a1d3e50ba7edd573d7234446` |
| `export OTERYN_AUTO_START=0; source /workspace/oteryn-env/env.sh; bash /workspace/oteryn-env/start.sh --help; printf 'start.sh exit=%s\n' "$?"` | `start.sh exit=2` from its argument guard. The functional startup modes invoke database lifecycle operations. |
| `python3 tools/content-census/source_universe.py --output /tmp/raud-creatures/source-universe.json --manifest-output /tmp/raud-creatures/source-universe-manifest.json` | `full-content-source-discovery: PASS live_pages=9322 protected_items=6918 requests=1049 snapshot=b6c8b3e9240ef064138d9b054044866d951cb776b81c72d4f6f63855daac6f55` |
| `python3 tools/content-census/stage_tibiawiki_creatures.py --g3 /tmp/raud-creatures/g3.zip --g4 /tmp/raud-creatures/g4.zip --fields /tmp/raud-creatures/fields.zip --output /tmp/raud-creatures/wiki-creatures` | `FileNotFoundError: [Errno 2] No such file or directory: '/tmp/raud-creatures/g3.zip'`. The documented Actions artifact lookups returned `gh: Not Found (HTTP 404)`. The retained staged shards remain available. |
| `jq -r '.files[]\| "\(.sha256)  imports/tibiawiki/facts/creatures/\(.path)"' imports/tibiawiki/facts/creatures/manifest.json \| sha256sum -c` | `imports/tibiawiki/facts/creatures/creatures-02000-02148.json: OK` and each earlier shard reported `OK`. |
| `jq -c '{record_count,field_counts}' imports/tibiawiki/facts/creatures/manifest.json` | `{"record_count":2149,"field_counts":{"exp":1861,"hp":1750,"immunities":2051,"mitigation":835,"name":2148,"pushable":2112,"pushobjects":2110,"speed":834}}` |
| `python3 tools/content-census/stage_staticdata_creatures_bosses_quests.py --check` | `staticdata creatures/bosses/quests staging check: ok (12 files)` |
| `python3 tools/content-census/stage_staticdata_creatures_bosses_quests.py --output /tmp/raud-creatures/staticdata` followed by `jq -c '{family,record_count}' /tmp/raud-creatures/staticdata/{creatures,bosses,bestiary-classes}/manifest.json` | `{"family":"Creature","record_count":833}`, `{"family":"Boss","record_count":447}`, `{"family":"BestiaryClass","record_count":21}` |
| `PYTHONPATH=tools/content-schema/monster-authoring python3 -B -c 'from pathlib import Path; import population_census as p; p.INDEX = Path("/tmp/raud-creatures/population-index.json"); p.main()' --canary /tmp/raud-creatures/canary --crystal /tmp/raud-creatures/crystal-census --out /tmp/raud-creatures/population.json --bundles /tmp/raud-creatures/bundles` | `ModuleNotFoundError: No module named 'lupa'`. The module's index output was redirected to scratch. |
| `PYTHONPATH=tools/content-migration python3 -B -c 'import json; from pathlib import Path; import crystal_creature_parity as p; packet, digest = p.read_packet(Path(".")); print(json.dumps({"definitions": len(packet["definitions"]), "schedules": len(packet["schedules"]), "sha256": digest}))'` | `{"definitions": 27, "schedules": 84, "sha256": "9da774dcc55617abda12f95cea1a572924cffb183478dcc665913c29fa6d6c22"}` |
| `python3 tools/content-schema/monster-authoring/verify_source_coverage.py --canary /tmp/raud-creatures/canary --crystal /tmp/raud-creatures/crystal-census --out /tmp/raud-creatures/source-coverage.json` | Summary fields `"unclassified": [], "invalid_destinations": [], "accounted_paths": 242, "passed": false, "evidence_kind": "FRESH_PINNED_REGISTRAR", "schema_complete": false`. The fresh registrar API check flags Canary `skull`. |
| `python3 tools/content-schema/encounter-authoring/prepare_encounter_completion.py --reference-engine /tmp/raud-creatures/canary --crystal /tmp/raud-creatures/crystal-census --stage docs/agents/evidence/monster-server-import-20261002/creature-admission-stage.json --index tools/content-schema/monster-authoring/samples/population-bundles-canary-47dfd51f.json --output /tmp/raud-creatures/encounter-completion` | `ModuleNotFoundError: No module named 'lupa'` |
| `python3 tools/content-schema/encounters/import_boss_levers.py --source-root /tmp/raud-creatures/crystal --native-profiles content/creatures/definitions/spell-native-profiles.json --output /tmp/raud-creatures/boss-levers.json` | `{"records": 59, "complete_literal_layouts": 45, "output_sha256": "5fa3dfd07ed11647db7465ad2da33d170cf580b3b3c6a5f21a0494ea3d5d2f46"}`. `cmp -s /tmp/raud-creatures/boss-levers.json content/encounters/bosses/crystal-lever-candidates.json` returned `lever-capture cmp exit=0`. Literal structure does not establish an active room, callback or reward. |
| `python3 tools/content-migration/group_encounter_callbacks.py --check` | `GROUP_ENCOUNTER_SHARED_OWNER_VERIFIED oteryn:quest-callback/annihilator-entry` |
| `python3 tools/content-migration/raid_catalogue.py content --check` and `jq -c '.totals' content/encounters/raids/catalogue.json` | `raid catalogue check: ok`. Boss field `"boss":{"active":70,"total":88}` counts catalogue rows. |
| `python3 tools/content-migration/refresh_season_creature_inventory.py --check` | `PASS source-qualified seasonal Creature, schedule, Bestiary and raid pins` |
| `python3 tools/content-schema/monster-authoring/verify_runtime_readiness.py --world-project content/world --out /tmp/raud-creatures/runtime-readiness.json` | `ValueError: boundary player_owner_cast: expected one 'pub fn cast(' in /workspace/Oteryn-Game/crates/gameplay/spell/src/spell/cast.rs`. Its read-only inventory function still ran separately. |
| `python3 tools/content-schema/monster-authoring/capture_soulpit_bestiary.py --source /tmp/raud-creatures/crystal --out /tmp/raud-creatures/crystal-roster.json --rust-out /tmp/raud-creatures/crystal-roster.rs` | `ModuleNotFoundError: No module named 'lupa'`. The retained exact-tree receipt independently matched the embedded source roster. |
| `python3 tools/world-bundle-compiler/convert_spawns.py --check --verify-delta-xml /tmp/raud-creatures/crystal/data-global/world/world-monster.xml && printf 'spawn conversion and pinned Crystal delta check: PASS\n'` | `spawn conversion and pinned Crystal delta check: PASS` |
| `jq -c '{point_count,record_count,held_groups:.held_groups.point_count,held_bosses:.held_bosses.point_count,unsupported_delta:.unsupported_crystal_delta.point_count}' content/world/spawns/index.json` | `{"point_count":88487,"record_count":55085,"held_groups":417,"held_bosses":24,"unsupported_delta":26}` |
| `python3 tools/content-schema/map-content-linking/fill_links.py --check` | `candidate differs from exact source re-derivation`. Fresh read-only generator counts and the current Crystal rescan follow below. |
| `/workspace/oteryn-env/target/debug/oteryn-world-bundle-compiler parity . >/tmp/raud-creatures/world-parity.json && jq -c '.spawns \| del(.held)' /tmp/raud-creatures/world-parity.json` | `format: subarea admission: entry_start floor` using the retained binary. |
| `cargo run --offline --locked -p oteryn-world-bundle-compiler -- parity . >/tmp/raud-creatures/world-parity.json && jq -c '.spawns \| del(.held)' /tmp/raud-creatures/world-parity.json` | `error: failed to select a version for the requirement serde_jcs = "=0.3.0" (locked to 0.3.0)`. The local cache has `0.2.0`. |
| `python3 -m unittest discover -s tools/world-bundle-compiler/tests -p test_convert_spawns.py` | `Ran 13 tests in 4.581s`, `OK` |

### Read-only inventory and arithmetic

The following commands used the repository's existing parser and generator functions. JSON projections preserve their evidence units. They provide counts for the table and explain the stale or blocked results.

```sh
PYTHONPATH=tools/content-schema/monster-authoring python3 -B -c 'import json; from pathlib import Path; import verify_runtime_readiness as v; p=Path("content/world/definitions"); d=json.loads((p/"declarations.json").read_bytes()); r=v.inventory({"records":json.loads((p/"reference.json").read_bytes())["records"],"declarations":d["records"],"authoring_profiles":d["authoring_profiles"]}); Path("/tmp/raud-creatures/runtime-inventory.json").write_text(json.dumps(r)); print(json.dumps(r["counts"],sort_keys=True))'
jq -r '["creatures="+(.counts.creatures|tostring),"dependency_problems="+(.counts.creatures_with_dependency_problems|tostring),"runtime_qualified="+(.counts.runtime_qualified_creatures|tostring)]|join(" ")' /tmp/raud-creatures/runtime-inventory.json
# creatures=1893 dependency_problems=0 runtime_qualified=0
jq -sc '[.[].records[]] | {canonical:length,bestiary:(map(select(.authoring.profile.details.bestiary!=null))|length),bosstiary:(map(select(.authoring.profile.details.bosstiary!=null))|length),loot:(map(select(.definition.loot!=null))|length)}' content/creatures/definitions/creatures-*.json
# {"canonical":1893,"bestiary":824,"bosstiary":306,"loot":1303}
PYTHONPATH=tools/content-schema/native-gameplay python3 -B -c 'from pathlib import Path; from build_full_spell_artifact import refresh_loot_tables; print(refresh_loot_tables(Path("/tmp/raud-creatures/loot-tables.json")))'
# 030ccfddb5a8ab0a2c26807112dcdf09c068a19a5a9e2d4dbe96fda33a76f337
cmp -s /tmp/raud-creatures/loot-tables.json tools/content-schema/native-gameplay/loot-tables.json && printf 'registered loot provider: byte-identical\n'
# registered loot provider: byte-identical
jq -c '{loot_tables:(.tables|length),creature_loot_links:(.creature_loot|length)}' tools/content-schema/native-gameplay/loot-tables.json
# {"loot_tables":1304,"creature_loot_links":1904}
PYTHONPATH=tools/content-schema/monster-authoring python3 -B -c 'import hashlib, json; from pathlib import Path; import capture_soulpit_bestiary as c; d=json.loads(Path("docs/reference/content-prep/soulpit/source-bestiary-201189f.json").read_bytes()); assert c.git(Path("/tmp/raud-creatures/crystal"),"rev-parse","HEAD:data-global/monster").decode().strip()==d["source_monster_tree"]; assert hashlib.sha256(c.canonical(d["runtime"])).hexdigest()==d["roster_sha256"]; Path("/tmp/raud-creatures/retained-roster.rs").write_text(c.rust_catalogue(d)); print(json.dumps({"registry":len(d["runtime"]["monsters"]),"bestiary_race_ids":len(d["runtime"]["bestiary_indices"]),"bestiary_with_stars":sum(d["runtime"]["monsters"][i]["stars"]>0 for i in d["runtime"]["bestiary_indices"])}))'
# {"registry": 1875, "bestiary_race_ids": 819, "bestiary_with_stars": 807}
rustfmt --edition 2024 /tmp/raud-creatures/retained-roster.rs && cmp -s /tmp/raud-creatures/retained-roster.rs crates/gameplay/domain/src/domain/soulpit/source_bestiary_catalogue.rs && printf 'pinned Soulpit receipt matches embedded roster\n'
# pinned Soulpit receipt matches embedded roster
PYTHONPATH=tools/content-schema/map-content-linking python3 -B -c 'import json; import fill_links as f; outputs, report = f.generate(); open("/tmp/raud-creatures/fill-links-report.json","w").write(json.dumps(report)); print(json.dumps({k: v for k,v in report.items() if k.endswith("counts") or k in ("spawns","schema")}, sort_keys=True))'
jq -c '.primary_Crystal_spawn' /tmp/raud-creatures/fill-links-report.json
# {"raw_groups":54713,"raw_points":88261,"candidate_groups":54692,"candidate_points":87849,"held_groups":21,"held_points":412}
PYTHONPATH=tools/content-schema/map-content-linking python3 -B -c 'import json; from pathlib import Path; import fill_links as f; known = {r["definition"]["identity"]["key"] for p in Path("content/creatures/definitions").glob("creatures-*.json") for r in json.loads(p.read_bytes())["records"]}; _, held, counts = f.spawn_core(Path("/tmp/raud-creatures/crystal/data-global/world/world-monster.xml").read_bytes(), known); Path("/tmp/raud-creatures/current-spawn-holds.json").write_text(json.dumps({"records": held})); print(json.dumps(counts, sort_keys=True))'
# {"raw_groups": 55112, "raw_points": 88944}
jq -c '[.rooms[]|select(.qualified and (.name=="Thul" or .name=="Old Widow"))|.name]' content/quests/grizzly-boss-rooms.json
# ["Thul","Old Widow"]
jq -c '[.records[]|select(.active and (.key|test("rottie")))|.key]' content/encounters/raids/catalogue.json
# ["raid:rookgaard.rottietherotworm1","raid:rookgaard.rottietherotworm2"]
cut -f1 /tmp/raud-creatures/boss-adjudications.tsv | sort | uniq -c
#       2 CODE_BLOCKED
#       3 NO_SOURCE
#       3 OUT_OF_SCOPE
#       2 REAL
```

Boss adjudications are the four rows in the boss finding table and the six named raid observations immediately following it. The spawn overlap and sample use the following projections from the tool packets. Save the filter in `/tmp/raud-creatures/held-spawn-review.jq`.

```jq
def slug: ascii_downcase | gsub("[^a-z0-9]+";"_") | sub("^_";"") | sub("_$";"");
def triplet: [.x,.y,.floor];
def id($creature;$cell): [$creature,$cell] | tojson;
(reduce (.[].records[].declaration.points[]) as $p ({}; .[id($p.creature;($p.cell|triplet))] = true)) as $active
| [$held[0].records[] as $g
   | ($g.raw_attributes | [.centerx,.centery] | map(tonumber)) as [$cx,$cy]
   | ($g.raw_points | group_by([.x,.y,.z]))[] as $cell
   | $cell[]
   | ("oteryn:creature." + (.name|slug)) as $creature
   | [$cx + (.x|tonumber),$cy + (.y|tonumber),(.z|tonumber)] as $at
   | {group:$g.key, cell:$at, name, creature:$creature, disposition:
       (if $active[id($creature;$at)] then "ACTIVE_SAME_CELL"
        elif .name == "Knight familiar" then "OUT_OF_SCOPE"
        elif ($cell|length) > 1 or has("weight") then "CODE_BLOCKED"
        else "REAL" end)}]
```

```sh
jq -cs --slurpfile held imports/crystalserver/summer-update/map-content-linking/spawns/held-groups.json -f /tmp/raud-creatures/held-spawn-review.jq content/world/spawns/spawns-*.json > /tmp/raud-creatures/held-spawn-reviewed.json
jq -c 'group_by(.disposition)|map({disposition:.[0].disposition,points:length})' /tmp/raud-creatures/held-spawn-reviewed.json
# [{"disposition":"CODE_BLOCKED","points":77},{"disposition":"OUT_OF_SCOPE","points":3},{"disposition":"REAL","points":337}]
jq -c '.records | group_by(.point.creature)|map({creature:.[0].point.creature,points:length})' content/world/spawns/unsupported-crystal-201189f8.json
# [{"creature":"oteryn:creature.cobra_assassin","points":3},{"creature":"oteryn:creature.cobra_scout","points":2},{"creature":"oteryn:creature.quara_kindler","points":10},{"creature":"oteryn:creature.rootthing_conservator","points":11}]
jq -c '{in_scope: (([.[]|select(.disposition!="OUT_OF_SCOPE")]|length)+($delta[0].records|length)),real:([.[]|select(.disposition=="REAL")]|length),outside:([.[]|select(.disposition=="OUT_OF_SCOPE")]|length),blocked:(([.[]|select(.disposition=="CODE_BLOCKED")]|length)+($delta[0].records|length))}' --slurpfile delta content/world/spawns/unsupported-crystal-201189f8.json /tmp/raud-creatures/held-spawn-reviewed.json
# {"in_scope":440,"real":337,"outside":3,"blocked":103}
jq -c '{implemented:([.[]|select(.disposition=="ACTIVE_SAME_CELL")]|length),no_source:([.[]|select(.disposition=="NO_SOURCE")]|length)}' /tmp/raud-creatures/held-spawn-reviewed.json
# {"implemented":0,"no_source":0}
{ jq -rc '.[]|select(.disposition=="REAL")|[.name,(.cell|join(",")),.group]|@tsv' /tmp/raud-creatures/held-spawn-reviewed.json; printf 'The Ravager\t33487,32079,8\toteryn:encounter.the_ravager\n'; } | shuf -n 10 | tee /tmp/raud-creatures/spot-sample.tsv
# Sample identities and cells appear in the trace table above.
awk -F '\t' -f /tmp/raud-creatures/spot-lines.awk /tmp/raud-creatures/spot-sample.tsv /tmp/raud-creatures/crystal/data-global/world/world-monster.xml | tee /tmp/raud-creatures/spot-source-lines.tsv
# sample pinned XML matches=10/10
jq -r '.points[]|select(.move_to!=null)|.move_to|join(",")' tools/world-bundle-compiler/spawn-map-slice-3.json | sort -u >/tmp/raud-creatures/moved-spawn-cells.txt
cut -f2 /tmp/raud-creatures/spot-sample.tsv | sort -u | comm -12 - /tmp/raud-creatures/moved-spawn-cells.txt | wc -l
# 0
jq -rc '.spawn_sources[].point.cell|[.x,.y,.floor]|join(",")' content/encounters/world-changes/credited-kills.json | sort -u >/tmp/raud-creatures/world-change-spawn-cells.txt
cut -f2 /tmp/raud-creatures/spot-sample.tsv | sort -u | comm -12 - /tmp/raud-creatures/world-change-spawn-cells.txt | wc -l
# 0
```

The fixture used to print XML source line numbers was `/tmp/raud-creatures/spot-lines.awk`.

```awk
NR==FNR {split($2,p,","); z=$3; sub(/^.*spawn.x/,"",z); split(z,g,/_y|_z/); a[$1 SUBSEP (p[1]-g[1]) SUBSEP (p[2]-g[2]) SUBSEP p[3] SUBSEP g[1] SUBSEP g[2]] = $0; next}
match($0,/centerx="[0-9]+" centery="[0-9]+"/){v=substr($0,RSTART,RLENGTH); split(v,m,/"/); cx=m[2]; cy=m[4]}
match($0,/name="[^"]+" x="-?[0-9]+" y="-?[0-9]+" z="[0-9]+"/){v=substr($0,RSTART,RLENGTH); split(v,m,/"/); k=m[2] SUBSEP m[4] SUBSEP m[6] SUBSEP m[8] SUBSEP cx SUBSEP cy; if(k in a){print FNR "\t" a[k] "\t" $0; seen[k]=1}}
END {print "sample pinned XML matches=" length(seen) "/" length(a)}
```
