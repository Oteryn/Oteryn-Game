# Global content gap audit

Audited Game main `c942431e12ecf46eda1b2dbd79df1d809b09b321`. Donor scope is Global 15.30 at Crystal `201189f871d23597b82caf88fd611454a2ddefb8` and Canary `47dfd51f45280a59a1d3e50ba7edd573d7234446`, within the repository's admitted source universe.

| Domain item | In-scope total | Implemented | REAL gaps | OUT_OF_SCOPE | NO_SOURCE | CODE_BLOCKED |
|---|---:|---:|---:|---:|---:|---:|
| NPC definitions, native inventory | — | 1,292 | — | — | — | — |
| NPC placements, checked authoring scope | 1,163 | 1,162 | 0 | — | 1 | 0 |
| NPC shops, native trade service inventory | — | 326 | — | — | — | — |
| NPC dialogues, native definition inventory | — | 855 | — | — | — | — |
| Raids and linked encounters, checked catalogue | 213 | 138 | 20 | 6 | 52 | 3 |
| World changes, owner catalogue | 43 | 16 | 0 | 0 | 25 | 2 |
| Houses, client and donor ID join | 995 | 995 | 0 | 0 | 0 | 0 |
| House furniture, unresolved rotation-target cohort | 3 | 0 | 0 | 0 | 3 | 0 |
| World traversal, checked Crystal corrections | 4 | 4 | 0 | 0 | 0 | 0 |
| Game systems, ledger server rows applicable to this scope | 182 | 173 | — | 19¹ | — | — |
| Game systems, ledger client rows applicable to this scope | 178 | 176 | — | 19¹ | — | — |

¹ The same excluded ledger rows apply to both sides. A dash indicates that the available check did not establish that count. “Implemented” identifies checked records for the content rows, scheduler-admitted definitions for raids, owner-qualified recipes or traced production paths for world changes, and the ledger's own DONE status for systems. The rows use different units and include overlapping features. They have no meaningful grand total.

### Scope and evidence limits

- **NPCs.** The placement generator rebuilds from the scoped candidates, regional contacts, overrides, native contacts and adjusted cells. Doctor Marrow is the sole hold in that scope, classified NO_SOURCE for an admitted Global NPC cell. Crystal supplies a cell and the retained quest reference supplies a conflicting prison cell. The owner disposition holds both, and the creature definition carries a different role. The donor XML screening below is a check for follow-up candidates. It matches on both identity and cell, including documented adjustments. Variants, alternate donor maps, conditional spawns and definition aliases still need source arbitration. For example, the name-only miss “Death” has an explicit `death_npc` contact with the same source cell. See [placement scope](../../../tools/content-schema/npc-authoring/npc_placement_scope.json), [mainland contacts](../../../tools/content-schema/npc-authoring/mainland_contacts.json) and [placement decision](../../architecture/reviews/OTERYN_GAME_NPC_PLACE1_NPC_PLACEMENTS_DECISION_2026-10-06.md).
- **NPC definitions, trade and dialogue coverage.** The native indices count base shards. Quest offers, regional and seasonal trade, and NPC conversational callbacks have additional owners under `content/npcs/`, `content/quests/npc-offers/`, `content/quests/npc-callbacks/` and `content/dialogues/`. The source packet replay verifies custody and candidate staging with current native records. It has older scope and cannot establish missing Global runtime behavior. The full shop and dialogue denominator remains unverified. The committed Crystal population census uses `ff7ede59`, and the authoring converter's Crystal pin is that older revision. The installed Python environment also lacks the converter's LuaJIT bridge. [NPC authoring](../../../tools/content-schema/npc-authoring/README.md) · [NPC nonquest audit and current disposition](../../../content/npcs/S10-AUDIT.md)
- **Raids.** The freshly checked catalogue reconciles retained Crystal executable sources, roster evidence and native map bindings. The admission report's explicit alias crosswalk removes duplicate wiki identities only when the canonical counterpart is active in today's index. REAL ordinary raid rows are established events whose pinned donor program can fire and whose Oteryn catalogue entry is barred from the scheduler. Their source disagreements concern exact quantities, timing or broadcasts. The classification records the missing firing and preserves those disagreements. Ravager denotes the missing quest trigger. The audit does not request public random spawning for that boss. Canary's independently scripted Widow was checked directly. The catalogue checker does not provide an exhaustive crosswalk of Canary-only raid scripts.
- **World changes.** The owner catalogue is the denominator. The audited runtime supersedes its old holds for Bank Robbery, Flower Month, Fury Gates and Nightmare Isles. Bank Robbery has a scheduler and current banker suspension, announcement and bag-return paths (`apps/game-server/src/node/raid_scheduler.rs:206`, `crates/gameplay/durability/src/durability/world_event/bank_robbery.rs:440,532,642`). Flower Month has an active calendar-backed Dryad record. Fury Gates and Nightmare Isles compose epoch-bound selections and their map markers are consumed by movement (`crates/gameplay/world-change/src/bindings.rs:70`, `crates/gameplay/dispatch/src/gameplay_transport/quest_callbacks.rs:2480`, `crates/gameplay/dispatch/src/gameplay_transport/daily_world_gates.rs:90`). The remaining source holds below describe the source facts still needed in the owner inventory.
- **Houses and traversal.** The house builder enforces the exact client/donor ID set and reproduces the catalogue. The XML from the requested Crystal pin also reproduces the retained house sample byte for byte. The metadata validator covers the retained teleport index and source capture. The traversal check also covers the embedded map changes in its correction cohort. Raw unset destinations can belong to scripted travel or inert objects. Off-map or absent destination tiles in the older base capture provide no confirmed playable endpoint. These raw exclusions do not establish gaps. [House builder](../../../tools/content-schema/house-authoring/build_catalogue.py) · [World metadata](../../../tools/content-schema/world-authoring/samples/source-capture-v1.json)
- **Game systems.** The linked AUD1125 ledger is a historical snapshot. Its own raw totals and task-scope counts appear in the command log. The owner exclusion for S17 supersedes the ledger's in-scope status. W14 is already excluded. The remaining PARTIAL rows mix qualification, UI, content and code. They do not form a set of donor-proven gaps. In particular, the old W17 substitute-pool claim is stale. The live wave loop now selects native roles and calls native scaling at `crates/gameplay/dispatch/src/gameplay_transport/tibiadrome.rs:709`, while exact creature registrations and room qualification are still open in the retained W17 evidence. The W18 target-source gaps and W05d calendar holds are counted under their content domains. [Current ledger pointer](../tasks/MECHANICS_STATUS.md) · [W17 evidence](../../reference/content-prep/arena-rules-content-1/README.md)

## REAL and CODE_BLOCKED gaps

Paths beginning `data-global/` below refer to the pinned Crystal donor. The Oteryn disposition and source pointers for raid entries are in `content/encounters/raids/catalogue.json`, keyed by the exact ID shown. The shared production firing path is `apps/game-server/src/node/serve/supervision.rs:159` → `apps/game-server/src/node/raid_scheduler.rs:220` → `apps/game-server/src/node/raid_scheduler.rs:99` → `crates/gameplay/encounter-rules/src/raid/catalogue.rs:326`, which filters out every inactive row before proposing a firing.

| Class | Name or ID | Missing gameplay | Donor evidence |
|---|---|---|---|
| REAL | `raid:abdendriel.dragons` | Draconia dragon invasion cannot fire. Dragon Lord quantities differ between sources. | `data-global/raids/abdendriel/dragons.xml` |
| REAL | `raid:abdendriel.warwolves` | Wolf and War Wolf invasion cannot fire. Wave counts differ between sources. | `data-global/raids/abdendriel/warwolves.xml` |
| REAL | `raid:ankrahmun.cobras` | Mountain Tomb cobra raid cannot fire. The Global timeline cannot be aligned to the donor's waves. | `data-global/raids/ankrahmun/cobras.xml` |
| REAL | `raid:ankrahmun.gargoyles` | Oasis Tomb gargoyles cannot fire. Wave size differs between sources. | `data-global/raids/ankrahmun/gargoyles.xml` |
| REAL | `raid:ankrahmun.nomads` | Ankrahmun nomad raid cannot fire. Global broadcast time units are unresolved. | `data-global/raids/ankrahmun/nomads.xml` |
| REAL | `raid:ankrahmun.terramites` | Terramite raid cannot fire. Sources differ on wave composition and broadcast timing. | `data-global/raids/ankrahmun/terramites.xml` |
| REAL | `raid:carlin.amazons` | North Carlin Amazon raid cannot fire. Global broadcast time units are unresolved. | `data-global/raids/carlin/amazons.xml` |
| REAL | `raid:carlin.lesserundeads` | Lesser Ghostlands raid cannot fire. The Global timeline cannot be aligned to the donor's waves. | `data-global/raids/carlin/lesser_undeads.xml` |
| REAL | `raid:carlin.trolls` | Northwest Carlin trolls cannot fire. Creature counts differ between sources. | `data-global/raids/carlin/trolls.xml` |
| REAL | `raid:carlin.undeads` | Greater Ghostlands raid cannot fire. Global broadcast time units are unresolved. | `data-global/raids/carlin/undeads.xml` |
| REAL | `raid:farmine.blightfather` | Muggy Plains Blightfather raid cannot fire. The broadcast sequences disagree. | `data-global/raids/farmine/the_blightfather.xml` |
| REAL | `raid:kazordoon.goblins` | Femor Hills goblins cannot fire. The broadcast sequences disagree. | `data-global/raids/kazordoon/goblins.xml` |
| REAL | `raid:libertybay.quaras` | The plantation Quara Scout raid cannot fire. The broadcast sequences disagree. | `data-global/raids/liberty_bay/quaras.xml` |
| REAL | `raid:oramond.ravenger` | The Dark Trails lever lacks its source-bound group entry and Ravager spawn. The XML row is held. | `data-global/scripts/quests/dark_trails/actions_lever_the_ravager.lua:24–62`, `data-global/raids/oramond/the_ravenger.xml` |
| REAL | `raid:porthope.serpentspawns` | Deeper Banuta serpent raid cannot fire. Global broadcast time units are unresolved. | `data-global/raids/port_hope/serpent_spawns.xml` |
| REAL | `raid:svargrond.barbarianssvargrond1` | This Svargrond barbarian variant cannot fire. The broadcast sequences disagree. | `data-global/raids/svargrond/barbarians_svargrond1.xml` |
| REAL | `raid:svargrond.ghazbaran` | Ghazbaran's Formorgar Mines raid cannot fire. The Global timeline cannot be aligned to the donor's waves. | `data-global/raids/svargrond/ghazbaran.xml` |
| REAL | `raid:thais.orcs` | The city orc raid cannot fire. Global broadcast time units are unresolved. | `data-global/raids/thais/orcs.xml` |
| REAL | `raid:venore.hunters` | Venore hunters cannot fire. The Global composition includes bears that the donor omits. | `data-global/raids/venore/hunters.xml` |
| REAL | `raid:venore.the_old_widow` | The Plains of Havoc firing has no admitted clock. Crystal's custom-map registry has a matching clock candidate. Canary independently registers timed waves and an eligibility policy. | `data-global/raids/venore/the_old_widow.xml`, `data-crystal/raids/raids.xml:5`; Canary `data-otservbr-global/scripts/raids/bosses/the_old_widow.lua:1–38` |
| CODE_BLOCKED | `raid:darashia.thepalecount` | The scheduler has no raid-controlled room access and timed ejection for this firing. | `data-global/raids/darashia/the_pale_count.xml`; Canary `data-otservbr-global/scripts/raids/bosses/the_pale_count.lua:1–23` |
| CODE_BLOCKED | `raid:farmine.zulazzathecorruptor` | The scheduler lacks the Zzaion siege progression trigger and siege-driven map gate transition. | `data-global/raids/farmine/zulazza_the_corruptor.xml`, catalogue hold `global_siege_trigger_and_gate_transition_unbound` |
| CODE_BLOCKED | `raid:roshamuul.gaz_haragoth` | The scheduler lacks a persisted first-defeat switch between server-save and rare prison firing. | `data-global/raids/roshamuul/gaz_haragoth.xml`, catalogue hold `global_schedule_state_unbound` |
| CODE_BLOCKED | `horse_station` | World lifecycle needs escaped-horse counts, stable step-in effects and a fenced zero-horse raid start, termination and respawn. The donor stable's event handle is never assigned. | `data-global/scripts/globalevents/others/horse_station.lua:1–76`, `data-global/scripts/globalevents/spawn/horse_station_world_change.lua:13–62` |
| CODE_BLOCKED | `the_mummy_s_curse` | World lifecycle needs shared jar progression, per-player retry, and owned timed boss/barrier effects. The donor's last-jar handler has duplicate summons and conflicting wall timers. | `data-global/scripts/actions/worldchanges/the_mummys_curse/horestis_jars.lua:18–122` |

## Random gameplay trace

The sample was drawn uniformly without replacement from the REAL keys in the triage output. All sampled raid definitions were checked against the embedded runtime catalogue, their donor path and the production firing route. The Ravager's actual donor entry path was traced through the native USE matcher as well.

| Sample ID | Evidence on the audited gameplay path |
|---|---|
| `raid:svargrond.ghazbaran` | Donor registry `raids.xml:156`; embedded row `catalogue.json:42487`. The active-only filter rejects it before any scheduler request can include it. |
| `raid:carlin.trolls` | Donor registry `raids.xml:28`; the Northwest Carlin firing is inactive in `catalogue.json:19465`. The same production filter rejects it. |
| `raid:ankrahmun.nomads` | Donor registry `raids.xml:18`; matching firing at `catalogue.json:16492` is inactive. The scheduler cannot propose it. |
| `raid:ankrahmun.gargoyles` | Donor registry `raids.xml:17`; the Oasis Tomb recipe at `catalogue.json:16223` is inactive. No candidate reaches the schedule owner. |
| `raid:oramond.ravenger` | `catalogue.json:33233` is inactive. The donor lever registers a UID and spawns Ravager after checking the group. World USE calls `composed_admission/objects.rs:502` and `quest_callbacks.rs:1723` matches registered callbacks against the resolved placement. The published callbacks contain no Ravager entry or matching UID; neither the timer path nor the lever path starts the encounter. |
| `raid:carlin.undeads` | Donor registry `raids.xml:29`; the greater Ghostlands firing at `catalogue.json:19974` is inactive. It never reaches the schedule owner. |
| `raid:ankrahmun.cobras` | Donor registry `raids.xml:16`; the Mountain Tomb invasion at `catalogue.json:15953` is inactive. The scheduler cannot propose it. |
| `raid:carlin.lesserundeads` | Donor registry `raids.xml:26`; the distinct lesser Ghostlands recipe at `catalogue.json:18796` is inactive. It never reaches the schedule owner. |
| `raid:abdendriel.dragons` | Donor registry `raids.xml:7`; the Draconia raid at `catalogue.json:12306` is inactive. Encounter firing is absent even if dragons have other spawns. |
| `raid:porthope.serpentspawns` | Donor registry `raids.xml:119`; the Deeper Banuta invasion at `catalogue.json:37293` is inactive. Ordinary creature presence cannot enter the raid scheduler. |

**Result: 10 of 10 held by static gameplay-path trace.** The sample confirms absence of the firing or entry. It does not establish the exact retail wave, timing or message values. No server boot was used.

## Other dispositions

- **OUT_OF_SCOPE raids.** Historic or deprecated rows and the Gorga donor row, which belongs to ordinary encounter placement: `raid:abdendriel.chayenne`, `raid:porthope.gorga`, `northern_darama_raids.demonic_creatures_on_darashia_deprecated`, `thais_raids.historic_community_manager_and_troll_raid`, `thais_raids.historic_primitive_raid`, and `venore_raids.passed_april_fools_raid_in_plains_of_havoc`. Omitted namespace on the latter keys is `oteryn:raid.`. The alias group is excluded from the counting unit because its canonical rows are counted.
- **OUT_OF_SCOPE NPCs.** Dawnport contacts are outside the target. Plunderpurse is explicitly excluded in `content/npcs/S10-AUDIT.md`. The promotion artifact also marks retired actor identities as removed. These are donor-screening dispositions outside the checked placement scope.
- **NO_SOURCE raid rows.** These are catalogue identities whose event recipe remains incomplete in scope. For example, the seasonal Hare and Mutated Pumpkin have retained observations and creature definitions, but the pinned donors do not supply their executable firing definitions. See `docs/reference/content-prep/season-20261107/W05d.md` and the row's `inactive_reasons`. Partial or approximate bounds, announcements, or a monster registration provide insufficient event data.
- `oteryn:raid.carlin_raids.nimmersat_s_lair_raid_north_of_carlin`
- `oteryn:raid.edron_raids.dwarf_soldier_raid_in_cormaya`
- `oteryn:raid.edron_raids.ghoul_raid_in_stonehome`
- `oteryn:raid.edron_raids.hunter_raid`
- `oteryn:raid.edron_raids.morshabaal_raid_near_edron`
- `oteryn:raid.edron_raids.rotrender_raid_in_azzilon`
- `oteryn:raid.edron_raids.sir_leopold_raid_in_book_world`
- `oteryn:raid.edron_raids.skunk_raid_in_edron`
- `oteryn:raid.edron_raids.skunk_raid_in_stonehome`
- `oteryn:raid.edron_raids.wyvern_raid`
- `oteryn:raid.hrodmir_raids.winter_wolf_raid_near_krimhorn`
- `oteryn:raid.kazordoon_raids.bat_raid_in_kazordoon`
- `oteryn:raid.kazordoon_raids.minotaur_raid_in_kazordoon_mines`
- `oteryn:raid.kazordoon_raids.spider_raid_in_kazordoon`
- `oteryn:raid.kazordoon_raids.the_halloween_hare`
- `oteryn:raid.kazordoon_raids.wyvern_raid_in_gnomebase_alpha`
- `oteryn:raid.krailos_raids.crystal_crusher_and_drillworm_raid_in_the_mines`
- `oteryn:raid.northern_darama_raids.djinn_raid`
- `oteryn:raid.northern_darama_raids.liches_in_drefia`
- `oteryn:raid.northern_darama_raids.necromancers_and_liches_in_deeper_catacombs`
- `oteryn:raid.northern_darama_raids.priestess_in_drefia`
- `oteryn:raid.northern_darama_raids.the_mutated_pumpkin`
- `oteryn:raid.northern_darama_raids.undead_raid_on_drefia`
- `oteryn:raid.northern_darama_raids.wasps_in_darashia`
- `oteryn:raid.northern_darama_raids.zombies_in_star_room`
- `oteryn:raid.raid.grynch_clan_goblin_invasion`
- `oteryn:raid.raid.undead_jester_invasion`
- `oteryn:raid.rookgaard_raids.rottie_in_poison_spider_cave`
- `oteryn:raid.roshamuul_raids.silencers`
- `oteryn:raid.roshamuul_raids.terrorsleep`
- `oteryn:raid.southern_darama_raids.ancient_scarab_raid`
- `oteryn:raid.southern_darama_raids.dragon_raid_in_dragon_lair`
- `oteryn:raid.southern_darama_raids.necromancer_raid_in_peninsula_tomb`
- `oteryn:raid.southern_darama_raids.skeleton_raid_near_ankrahmun`
- `oteryn:raid.southern_darama_raids.slime_raid_in_shadow_tomb`
- `oteryn:raid.southern_darama_raids.vampire_raid_in_shadow_tomb`
- `oteryn:raid.southern_darama_raids.vampire_raid_in_tarpit_tomb`
- `oteryn:raid.thais_raids.insectoid_scout_on_greenshore_farms`
- `oteryn:raid.thais_raids.orc_attack_on_thais_lighthouse`
- `oteryn:raid.thais_raids.orc_raid_north_of_thais`
- `oteryn:raid.thais_raids.wasp_raid_in_thais`
- `oteryn:raid.tiquanda_raids.ape_raid_on_port_hope`
- `oteryn:raid.tiquanda_raids.lizard_army_raid_on_port_hope`
- `oteryn:raid.vandura_raids.flamingo_raid_on_the_laguna_islands`
- `oteryn:raid.vandura_raids.pirate_raid_on_liberty_bay`
- `oteryn:raid.vandura_raids.pirate_raid_on_the_plantations_of_liberty_bay`
- `oteryn:raid.vandura_raids.quara_scout_raid_on_liberty_bay`
- `oteryn:raid.vandura_raids.thul_in_calassa`
- `oteryn:raid.vandura_raids.tortoise_raid`
- `oteryn:raid.venore_raids.elves_on_ancient_road_to_shadowthorn`
- `oteryn:raid.venore_raids.witches_raid_at_green_claw_swamp`
- `oteryn:raid.zao_raids.orcs_raid_on_zao_steppe`

- **NO_SOURCE world-change rows.** The `reason` and `missing_facts` in `content/encounters/world-changes/owner-catalogue.json` give the unresolved admission data for `awash`, `bored`, `chakoya_iceberg`, `chyllfroest`, `devovorga_s_essence`, `down_the_drain`, `hive_outpost`, `insectoid_invasion`, `jungle_camp`, `kingsday`, `lumberjack`, `nomads`, `noodles_is_gone`, `poacher_caves`, `rathleton`, `rise_of_devovorga`, `river_runs_deep`, `spider_nest`, `spirit_grounds`, `spring_into_life`, `steamship`, `swamp_fever`, `thornfire`, `twisted_waters`, and `warpath`. This is the owner inventory's unresolved source cohort. It does not prove donor absence beyond the bounded source evidence available for each row.
- **NO_SOURCE furniture rotations.** `26099 → 23397`, `34276 → 34277`, and `37782 → 37883`. Both exact donors have rotation references but lack the target appearance records. The supported native rotation mechanism has no usable target to apply. Evidence is the replay of `audit_house_decoration_sources.py` and the committed `docs/reference/content-prep/season-20261107/house-decoration-source-closure.json`.

## Tools run and reproduced outputs

The retained environment was sourced with `OTERYN_AUTO_START=0`. Reading `/workspace/oteryn-env/start.sh` showed that its startup path unconditionally launches and queries PostgreSQL. Running that script was omitted under the explicit PostgreSQL restriction. The audit used read-only checks and scratch files in `/tmp/oteryn-world-audit`.

### Repository validators

| Exact command from the Game root | Output summary |
|---|---|
| `git rev-parse HEAD` (before branching and writing) | `c942431e12ecf46eda1b2dbd79df1d809b09b321` |
| `python3 -B tools/content-schema/npc-authoring/validate_npc.py tools/content-schema/npc-authoring/samples/bundles/{canary,crystal}` | `16/16 bundles valid` |
| `python3 -B tools/content-schema/npc-authoring/convert_placements.py --check` | Exit success, silent. |
| `python3 -B tools/content-schema/npc-authoring/validate_source_audit.py docs/agents/evidence/OTV2-20261001-npc-source-audit-r4` | `PASS: 1112 NPC candidates, 902 source programs, 20872 roots, 71 service corrections; unactivated` |
| `python3 -B tools/content-migration/npc_source_dialogue_stage.py --packet docs/agents/evidence/OTV2-20261001-npc-source-audit-r4 --active-root . --out /tmp/oteryn-world-audit/npc-dialogue-stage.json` | `{"held_root_groups": 2505, "nonempty_source_programs": 902, "npcs": 1112, "source_roots": 20872, "static_admission_candidates": 0}` |
| `PYTHONPATH=tools/content-schema/npc-authoring python3 -B -c 'from lupa.luajit21 import LuaRuntime'` | `ModuleNotFoundError: No module named 'lupa'` |
| `python3 -B tools/content-schema/npc-authoring/convert.py --source crystal --checkout /tmp/oteryn-world-audit/crystal --out /tmp/oteryn-world-audit/crystal-npc` | `crystal checkout is at 201189f871d23597b82caf88fd611454a2ddefb8, expected ff7ede593c69d4c658b382c97443e8155926924a` |
| `python3 -B tools/content-migration/raid_catalogue.py --check` | `raid catalogue check: ok` |
| `python3 -B tools/content-migration/raid_catalogue.py content --check` | `raid catalogue check: ok` |
| `python3 -B tools/content-migration/group_encounter_callbacks.py --check` | `GROUP_ENCOUNTER_SHARED_OWNER_VERIFIED oteryn:quest-callback/annihilator-entry` |
| `python3 -B tools/content-schema/house-authoring/build_catalogue.py --check` | `ok (995 houses, 2 files)` |
| `python3 -B tools/content-schema/house-authoring/convert_houses.py convert --check` | `995 houses valid; conversion-report.json: ok` |
| `python3 -B tools/content-schema/house-authoring/convert_houses.py extract-crystal --xml /tmp/oteryn-world-audit/crystal-world-house.xml --check` | `crystal-world-house-00ce02a5.json: ok` |
| `python3 -B tools/content-schema/world-authoring/crystal_traversal.py --check` | Exit success, silent. |
| `python3 -B tools/content-schema/world-authoring/validate_world_metadata.py` | `PASS world metadata families` |
| `python3 -B tools/content-schema/world-authoring/convert_world_metadata.py --classic-quest-overlay --check` | Exit success, silent. |
| `python3 -B tools/content-schema/world-authoring/scoped_spawn_ground.py --check` | Exit success, silent. |
| `python3 -B tools/agents/validate_governance.py` | `Governance validation passed for Oteryn/Oteryn-Game.` |

Crystal traversal module count:

```sh
python3 -B tools/content-schema/world-authoring/crystal_traversal.py --check && python3 -B -c 'import sys; sys.path.insert(0,"tools/content-schema/world-authoring"); import crystal_traversal as t; print(f"Crystal traversal check: {len(t.donor_transitions())} corrections current")'
```

`Crystal traversal check: 4 corrections current`

### Tool-output summaries

```sh
jq -nc '[inputs | {family,record_count}]' content/{npcs/definitions,world/npc-placements,services/trade,dialogues/definitions,world/transitions}/index.json
jq -c '{in_scope:(.record_count+.held.count),implemented:.record_count,held:.held.count}' content/world/npc-placements/index.json
jq -c '{retained:.families["Transition.Teleport"],excluded_raw:.not_imported.teleports}' tools/content-schema/world-authoring/samples/source-capture-v1.json
jq -c '{record_count,active_count,totals}' content/encounters/raids/index.json
```

```text
[{"family":"NPC","record_count":1292},{"family":"Npc.Placement","record_count":1162},{"family":"Service.Trade","record_count":326},{"family":"Dialogue","record_count":855},{"family":"Transition.Teleport","record_count":880}]
{"in_scope":1163,"implemented":1162,"held":1}
{"retained":880,"excluded_raw":{"destination_outside_map":1,"destination_tile_absent":5,"unset_destination":1572}}
{"record_count":240,"active_count":138,"totals":{"area":{"active":35,"total":100},"boss":{"active":70,"total":88},"calendar":{"active":2,"total":6},"city":{"active":2,"total":16},"multi_variant":{"active":29,"total":30}}}
```

```sh
python3 -B tools/content-migration/audit_house_decoration_sources.py --crystal /tmp/oteryn-world-audit/crystal --canary /tmp/oteryn-world-audit/canary --output /tmp/oteryn-world-audit/house-decoration.json && jq -c '[.unavailable_transforms[]|[.source,.target]] | unique | {pair_count:length,pairs:.}' /tmp/oteryn-world-audit/house-decoration.json
```

`{"pair_count":3,"pairs":[[26099,23397],[34276,34277],[37782,37883]]}`

```sh
jq -c 'def live: .status=="QUALIFIED" or (.key|IN("bank_robbery","flower_month","fury_gates","nightmare_isles")); def blocked: .key|IN("horse_station","the_mummy_s_curse"); .entries | {total:length,implemented:([.[]|select(live)]|length),code_blocked:([.[]|select(blocked)]|length),no_source:([.[]|select((live or blocked)|not)]|length)}' content/encounters/world-changes/owner-catalogue.json
```

`{"total":43,"implemented":16,"code_blocked":2,"no_source":25}`

```sh
jq -c '{rows:length,server:(group_by(.server)|map({key:.[0].server,value:length})|from_entries),client:(group_by(.client)|map({key:.[0].client,value:length})|from_entries)}' docs/architecture/reviews/MECHANICS-STATUS-2026-11-25.json
jq -c 'def excluded: .server=="EXCLUDED" or .client=="EXCLUDED" or (.id|startswith("S17")); (map(select(excluded|not))) as $scope | {out_of_scope:(length-($scope|length)),server:{total:($scope|map(select(.server!="N/A"))|length),done:($scope|map(select(.server=="DONE"))|length),partial:($scope|map(select(.server=="PARTIAL"))|length)},client:{total:($scope|map(select(.client!="N/A"))|length),done:($scope|map(select(.client=="DONE"))|length),partial:($scope|map(select(.client=="PARTIAL"))|length)},scope_both:($scope|length),w14_s17:[.[]|select(.id|test("^(W14|S17)"))|.id]}' docs/architecture/reviews/MECHANICS-STATUS-2026-11-25.json
```

```text
{"rows":204,"server":{"DONE":176,"EXCLUDED":16,"N/A":3,"PARTIAL":9},"client":{"DONE":179,"EXCLUDED":16,"N/A":7,"PARTIAL":2}}
{"out_of_scope":19,"server":{"total":182,"done":173,"partial":9},"client":{"total":178,"done":176,"partial":2},"scope_both":185,"w14_s17":["S17a","S17b","S17c","W14a","W14b","W14c","W14d","W14e"]}
```

### Raid counting and sample replay

The following scratch wrapper counts the classifications on the output of the fresh raid catalogue check. It uses the repository's explicit alias mapping and the reviewed assignments above. It reads the checked catalogue and writes the audit tally inputs in scratch.

```python
import json
import re
from collections import Counter
from pathlib import Path

root = Path(".")
catalogue = root / "content/encounters/raids/catalogue.json"
rows = json.loads(catalogue.read_bytes())["records"]
active = {r["key"] for r in rows if r["active"]}
admission = root / "docs/reference/content-prep/raid-content-1/crystal-201189f-admission.md"
aliases = {
    "oteryn:raid." + keys[0]
    for line in admission.read_text().splitlines()
    if " | ALREADY_ON_MAIN " in line
    for keys in [re.findall(r"`([^`]+)`", line)]
    if set(keys[1:]) <= active
}
outside = {"raid:abdendriel.chayenne", "raid:porthope.gorga"}
engine = {
    "raid:darashia.thepalecount",
    "raid:farmine.zulazzathecorruptor",
    "raid:roshamuul.gaz_haragoth",
}
counts = Counter()
findings = []
for row in rows:
    key = row["key"]
    reasons = row["inactive_reasons"]
    if row["active"]:
        status = "implemented"
    elif key in aliases:
        status = "alias"
    elif key in outside or re.search(r"deprecated|historic_|passed_april_fools", key):
        status = "OUT_OF_SCOPE"
    elif key in engine:
        status = "CODE_BLOCKED"
    elif row["sources"] and row["variants"] and (
        row["schedule"]["kind"] == "legacy_xml" or key == "raid:venore.the_old_widow"
    ):
        status = "REAL"
    else:
        status = "NO_SOURCE"
    counts[status] += 1
    findings.append((status, key, "; ".join(reasons)))
print(f"Raid catalogue triage: in_scope={len(rows)-counts['OUT_OF_SCOPE']-counts['alias']}; {dict(sorted(counts.items()))}")
Path("/tmp/oteryn-world-audit/raid-triage.tsv").write_text(
    "".join("\t".join(row) + "\n" for row in findings)
)
```

```sh
python3 -B /tmp/oteryn-world-audit/raid-triage.py
sed -n '/^REAL\t/s/^REAL\t\([^[:space:]]*\).*/\1/p' /tmp/oteryn-world-audit/raid-triage.tsv | shuf -n 10 | tee /tmp/oteryn-world-audit/raid-sample.txt
wc -l /tmp/oteryn-world-audit/raid-sample.txt
jq -r --rawfile sample /tmp/oteryn-world-audit/raid-sample.txt '($sample|split("\n")|map(select(length>0))) as $s | [.records[] | select(.key as $k | $s|index($k)) | select(.active==false and (.sources|length)>0 and (.variants|length)>0)] | "Sample candidates rejected by active-only filter: \(length)/\($s|length)"' content/encounters/raids/catalogue.json
jq -nc '[inputs | .callbacks[]? | select((tostring|test("ravager|ravenger|30001";"i")))]|{matching_callbacks:length}' content/quests/{world-callbacks.json,authored-world-callbacks.json,questpc7-world-callbacks.json,world-callbacks/*.json}
```

```text
Raid catalogue triage: in_scope=213; {'CODE_BLOCKED': 3, 'NO_SOURCE': 52, 'OUT_OF_SCOPE': 6, 'REAL': 20, 'alias': 21, 'implemented': 138}
10 /tmp/oteryn-world-audit/raid-sample.txt
Sample candidates rejected by active-only filter: 10/10
{"matching_callbacks": 0}
```

The ordered sample drawn by `shuf` is the gameplay trace table above.

### NPC placement XML screening

Both inputs were obtained by reading the pinned Git blobs. The Crystal hash also matches the one required by `mainland_contacts.py`. The scratch screening used the repository's `Converter.placements()`, `convert_placements.admitted_keys()` and `regional_placements.normalize()`. It loaded the base placement shards in index order and compared each donor parser row to that contact's native or recorded pre-adjustment cell under the native key. Candidate names came from the promotion packet and placement keys. Cells that still need alias, role, variant, conditional or scope review were retained in scratch and did not enter the gap count.

```text
crystal 1116 {'coordinate corroborated': 1077} review candidates 39
canary 1008 {'coordinate corroborated': 978} review candidates 30
Native placements: 1162 identities: 1097 NPC definitions: 1292
```

These are XML row counts for the main donor spawn files only. The repository's population census uses other spawn files as well. The screening is not a count of distinct Global NPC identities.

For replay, put the pinned source files at the indicated locations below with their respective Git HEADs checked out in scratch. The placement parser was pointed only at these main spawn files.

```sh
git -C /tmp/oteryn-world-audit/crystal show FETCH_HEAD:data-global/world/world-npc.xml > /tmp/oteryn-world-audit/crystal-world-npc.xml
git -C /tmp/oteryn-world-audit/canary show FETCH_HEAD:data-otservbr-global/world/otservbr-npc.xml > /tmp/oteryn-world-audit/canary-world-npc.xml
cp /tmp/oteryn-world-audit/crystal-world-npc.xml /tmp/oteryn-world-audit/crystal/data-global/world/world-npc.xml
cp /tmp/oteryn-world-audit/canary-world-npc.xml /tmp/oteryn-world-audit/canary/data-otservbr-global/world/otservbr-npc.xml
PYTHONPATH=tools/content-schema/npc-authoring python3 -B /tmp/oteryn-world-audit/npc-placement-screen.py
```

Scratch wrapper `npc-placement-screen.py`:

```python
import json
from collections import Counter, defaultdict
from pathlib import Path

from convert import Converter, SOURCES
from convert_placements import CANDIDATES, OUT, admitted_keys
from regional_placements import normalize

scratch = Path("/tmp/oteryn-world-audit")
index = json.loads((OUT / "index.json").read_bytes())
native = [
    row["declaration"]
    for shard in index["shards"]
    for row in json.loads(Path(shard).read_bytes())["records"]
]
keys_by_name = defaultdict(set)
for row in json.loads(CANDIDATES.read_bytes())["candidates"]:
    keys_by_name[normalize(row["name"])].add(row["identity"]["key"])
positions = defaultdict(set)
for row in native:
    key = row["npc"]
    keys_by_name[normalize(key.split(".")[-1].replace("_", " "))].add(key)
    source_cells = [p["source_cell"] for p in row["provenance"] if "source_cell" in p]
    for cell in [row["cell"], *source_cells]:
        positions[key].add((cell["x"], cell["y"], cell.get("floor", cell.get("z"))))
SOURCES["crystal"] = dict(SOURCES["crystal"], revision="201189f871d23597b82caf88fd611454a2ddefb8")
for side in ("crystal", "canary"):
    rows = Converter(side, scratch / side).placements()
    review = []
    resolved = Counter()
    for row in rows:
        keys = keys_by_name[normalize(row["name"])]
        cell = tuple(row["position"][axis] for axis in ("x", "y", "z"))
        if any(cell in positions[key] for key in keys):
            resolved["coordinate corroborated"] += 1
        else:
            review.append(dict(row, keys=sorted(keys)))
    print(side, len(rows), dict(resolved), "review candidates", len(review))
    (scratch / f"{side}-placement-review.json").write_text(json.dumps(review))
print("Native placements:", len(native), "identities:", len(positions), "NPC definitions:", len(admitted_keys()))
```
