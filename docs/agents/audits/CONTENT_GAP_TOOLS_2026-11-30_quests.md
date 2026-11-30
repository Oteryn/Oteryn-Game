# Quest content-gap audit

| Domain item | In-scope total | Implemented | REAL gaps | OUT_OF_SCOPE | NO_SOURCE | CODE_BLOCKED |
|---|---:|---:|---:|---:|---:|---:|
| Quests, access and task quests (canonical definitions) | ≥207 | ≥73 | ≥2 | ≥7 | Undetermined | ≥3 |

Audited main at `c942431e12ecf46eda1b2dbd79df1d809b09b321` against Tibia 15.30 Global, using Canary `47dfd51f45280a59a1d3e50ba7edd573d7234446` and Crystal `201189f871d23597b82caf88fd611454a2ddefb8` as donor evidence. The table gives evidenced lower bounds. The catalogue join leaves **267 canonical definitions unresolved**, including **129 with a positively matched witness at the requested pins** and **138 needing a scope or source review**. The tools available here cannot complete the full quest-by-quest disposition from these inputs. In particular, a missing dispatch binding in the selected mission plan does not establish a gameplay gap where an alternate runtime owner may implement the source behavior.

The unit is a canonical Quest definition. The repository matrix maps title aliases and family members to their canonical owner, including Tibia Tales missions. The ledger keeps those published aliases together so reward selectors, mission rows and title aliases do not inflate the quest total. The in-scope lower bound requires a byte-matching donor log or callback, a source-matching chest or a reviewed exact-pin gameplay witness. A single matched declaration or component establishes source presence for that row. It does not establish coverage of the full quest. An exclusion requires positive scope evidence. The replayed historical donor inventory provides structural joins. Its negative evidence cannot establish NO_SOURCE at the requested pins.

Implemented requires a complete callback path and a qualified reward. For strict standalone reward-only contracts with no journal, source gates or callback obligations beyond the claim Use, the complete indexed claim set qualifies that path. For longer quests the count uses retained whole-source route proof for the Annihilator and Desert Dungeon. Selected programmes such as Grave Danger, Hero of Rathleton and Killing in the Name of… have journey tests with stated boundaries. Their wider source obligations are unresolved in this audit. Test presence is a static observation at the audited revision. Qualification uses retained repository evidence.

## REAL gaps confirmed

| Quest / ID | Missing gameplay | Evidence |
|---|---|---|
| Bigfoot's Burden / `oteryn:quest.bigfoot_s_burden_quest` | The Gnomebase portal at the sampled `gnomebase-18` source position has no active quest-owned StepIn. A character with sufficient quest progress does not get the donor's transfer and a character below the threshold does not get its refusal and return. This branch needs a single read-only QuestLine check and a transfer, which the runtime already supports. | Crystal `data-global/scripts/quests/bigfoot_burden/movements_gnomebase_teleport.lua:18,78,100,120`. Current `content/world/placements/region-z10-x128-y124.b3` has the source tile and no native teleport destination there. Held selector at `content/quests/world-callbacks-held/batch3-a-bigfoot_burden.json:92`. Movement calls the registry from `crates/gameplay/dispatch/src/gameplay_transport/paced_movement.rs:472`, which selects an active StepIn at `crates/gameplay/dispatch/src/gameplay_transport/quest_callbacks.rs:2330,2353`. The published read-only callback contract is at `crates/gameplay/quests/src/quest/world_callbacks.rs:201,1448`. |
| The Primal Ordeal / `oteryn:quest.primal_ordeal_quest` | The sampled return ore cart `primal-ordeal-cart-33661-32976-15` has a literal registered Use and source destination. The cart survives in the native position with no built-in travel, and the interaction is absent from the active Use routes. The omission was deliberate in the limited Batch 3 import to preserve its existing required-boss access contract. The chosen primary route remains separate evidence. | Crystal `data-global/scripts/quests/primal_ordeal_quest/ore_wagons_gnoproma.lua:11,15,25`. Held source at `tools/content-schema/quest-authoring/batch3_c/held-world/the_primal_ordeal.json:245`. Use entry `crates/gameplay/dispatch/src/gameplay_transport/composed_admission/objects.rs:495` and exact callback selection `crates/gameplay/dispatch/src/gameplay_transport/quest_callbacks.rs:1725`. The live matcher supports positional Use on an above-ground placement at `quest_callbacks.rs:814`. |

## CODE_BLOCKED gaps confirmed

| Quest / ID | Missing engine feature | Evidence |
|---|---|---|
| A Pirate's Tail / `oteryn:quest.a_pirates_tail` | A guarded quest StepIn needs to own the **attributed native teleport** at the familiar entrance and validate both recorded boss kills at its source tile. The existing data-driven guarded transition requires a bare World object. The branch for an attributed native portal is closed over the carried-item-step bindings. The normal step otherwise follows the portal's built-in destination before quest StepIn selects the landed tile. | Crystal `data-global/scripts/quests/a_pirates_tail_quest/actions_cheesy_key.lua:127,133,140,148,160` and `src/items/tile.cpp:1585,1605` preserve the origin tile for the donor movement event. Both indexed maps carry the built-in destination. Held callback at `content/quests/world-callbacks-held/batch3-b-a_pirates_tail_quest.json:7`. Oteryn `crates/gameplay/dispatch/src/gameplay_transport/quest_callbacks.rs:2330,2859,2907` and `crates/gameplay/world/src/map/facts/quest_callbacks.rs:1980,1989,2009`. |
| Within the Tides / `oteryn:quest.within_the_tides_quest` | The north-temple ramp needs an **unguarded positional StepIn override of an intrinsic floor transition**. The active World retains the floor-change item at the source tile. The native transition runs before quest StepIn, and the current override requires state or world predicates and exact native binding. The donor ramp is unconditional for players. | Crystal `data-global/scripts/quests/marapur/movements_ramp_to_north-temple.lua:3,9,16`. Held ramp and transition evidence at `content/quests/world-callbacks-held/batch3-b-marapur.json:63,269`. Oteryn `crates/gameplay/world/src/map/floor.rs:860`, `crates/gameplay/dispatch/src/gameplay_transport/paced_movement.rs:472` and `crates/gameplay/dispatch/src/gameplay_transport/quest_callbacks.rs:2330,2859`. |
| The Shattered Isles / `oteryn:quest.the_shattered_isles_quest` | The Counterspell barrier needs **forced failure relocation for guarded StepIn**, or atomic refusal before entering the barrier. The existing failure path first commits entry, then tries ordinary movement to the failure destination. If another player occupies that destination, the refusal does not move the entrant. The donor's relocation uses an occupancy-bypassing teleport. | Crystal `data-global/scripts/quests/the_shattered_isles_quest/movement_energy_barrier.lua:8,13,16` and `src/game/game.cpp:3185`. The barrier tile and its failure landing are present in `content/world/placements/region-z08-x125-y127.b3`. Held proof at `content/quests/world-callbacks-held/batch3-b-the_shattered_isles_quest.json:432`. Oteryn refusal at `crates/gameplay/dispatch/src/gameplay_transport/quest_callbacks.rs:2779,2784` uses the ordinary callback proof at `crates/gameplay/world/src/map/floor/quest_callback.rs:55,156`. The forced proof is reserved for encounter ejection at `quest_callback.rs:107`. |

### Other dispositions and the qualification hold

- OUT_OF_SCOPE rows appear in the ledger. Dawnport includes the renamed Newhaven Legion Helmet source chest, which Crystal explicitly labels Dawnport at `data-global/startup/tables/chest.lua:621`. The explicitly designated W14 exclusions are taken from `qlane-meta/questpc8/QUEST-STATUS.json`. The source metadata dates The Great Expedition after the requested cutoff. Other world-change rows remain subject to individual scope and runtime checks. The audit did not establish a quest-level S17 disposition.
- A missing source-map selector can make a Lua callback unreachable on the donor itself. The probes establish absences in Crystal's pinned base map and Oteryn's indexed map. The pinned Canary checkout supplies Lua and chest tables but no corresponding Global base map, so those results do not prove NO_SOURCE across both donors.
- Wrath of the Emperor has a partial claim hold for `oteryn:reward-claim.quest.u8_6.wrath_of_the_emperor.chest_items`. The remaining position uses Canary UID `14092` in the source table and has no Crystal placement UID. At that position the two inspected maps have a bare item. The test has explicit served and unbound branches at `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/quest_catalogue_chests.rs:247,281`. Gameplay goes through `crates/gameplay/dispatch/src/gameplay_transport/composed_admission/objects.rs:520` to `bundle_chest.rs:128`, where the binder rejects missing source identity in `crates/gameplay/content/src/content/world_reward_claims.rs:1233,1253`. The Canary table witness is `data-otservbr-global/startup/tables/chest.lua:2546`. This proves the checker hold and the binding boundary. Establishing an extra playable Global chest at this position still requires independent placement evidence. The crate-disguise blocker in historical notes is stale. The active rule is in `content/quests/shared-reward-callbacks.json:10527` and the carried-use call is in `crates/gameplay/dispatch/src/gameplay_transport/connection/authority/composed.rs:1448`.
- The regenerated checker marks reward deviations for Forgotten Knowledge's Ghostsilver Lantern and Koshei's platinum chest. Both are deliberate Global corrections with explicit source rewards, selectors and replacement payloads in `tools/content-schema/reward-claim-authoring/global_corrections.py:14,40`. The deviations did not become gaps.

## Random gameplay spot checks

Seeded sampling drew distinct candidate callback IDs from the repository's held callback documents before checking their runtime status. **2 of 10 held as REAL**. The sample is a check against false positives in the held-callback inventory. The confirmed quest-level REAL population was too small for a separate sample of the requested size. No runtime server was launched.

| Sampled callback suffix | Result | Gameplay trace |
|---|---|---|
| `heart-of-destruction-teleport-14324` | Unconfirmed | Crystal `data-global/scripts/quests/heart_of_destruction/movements_teleport_heart.lua:4` supplies an AID route. Both map probes lack its AID. Oteryn's StepIn matcher reads the original action attribute at `crates/gameplay/world/src/map/facts/quest_callbacks.rs:1961`. |
| `heart-of-destruction-teleport-14352` | Unconfirmed | Crystal `movements_teleport_heart.lua:13`. Same production AID lookup and missing attribute in both maps. |
| `shattered-isles-turtle-3210` | Unconfirmed | Crystal `data-global/scripts/movements/teleport/turtles.lua:1,28` supplies the UID-driven movement. The original UID lookup at `crates/gameplay/world/src/map/facts/quest_callbacks.rs:1960` cannot match it in either inspected map. This is separate from the Shattered Isles travel route test at `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/shattered_isles_journey.rs:69`. |
| `pirates-tail-cheesy-chess` | Unconfirmed | Crystal `data-global/scripts/quests/a_pirates_tail_quest/actions_cheesy_key.lua:78`. The physical tile exists in both maps with a bare item and no registered AID. Neither the exact Click-to-Use matcher at `crates/gameplay/dispatch/src/gameplay_transport/quest_callbacks.rs:816,831,1737` nor that Crystal AID action has a matching map selector. |
| `batch3/bigfoot_burden/gnomebase-18` | REAL | The portal on the source tile lacks the active StepIn that should check progress and transfer the character. See the Bigfoot's Burden trace above. |
| `order-of-the-stag-boat-to-ada` | Promoted | Active at `content/quests/world-callbacks.json:8812`. The real-use fixture at `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/quest_world_callbacks/literal_uses.rs:78` consumes the enabled route. |
| `primal-ordeal-cart-33661-32976-15` | REAL | The cart is present on the tile in the donor and Oteryn map, but Use has no active callback for that travel. See the Primal Ordeal trace above. |
| `heart-of-destruction-teleport-14345` | Unconfirmed | Crystal `movements_teleport_heart.lua:9`. Same production AID lookup and missing attribute in both maps. |
| `shattered-isles-turtle-3212` | Unconfirmed | Crystal `turtles.lua:1,28`. Same production UID lookup and missing attribute in both maps. |
| `batch3/the_way_of_the_monk/blue-valley-4` | Promoted | Active at `content/quests/world-callbacks.json:967`. Position Use now sees the resolved above-ground object at `crates/gameplay/dispatch/src/gameplay_transport/quest_callbacks.rs:814`. The fixture pins this selector at `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/quest_world_callbacks/literal_uses.rs:26`. |

## Tools run

I sourced `/workspace/oteryn-env/env.sh` with `OTERYN_AUTO_START=0`. Run the repository commands below from the repository root. The startup script invokes PostgreSQL in every supported mode, so the explicit prohibition on PostgreSQL took precedence. Audit drivers below only project existing tool output or call the repository's read-only decoders. All scratch output went into `/tmp/oteryn-quest-audit`.

- `git rev-parse HEAD` → `c942431e12ecf46eda1b2dbd79df1d809b09b321` before the audit commit. `git ls-remote origin refs/heads/main refs/heads/claude/happy-davinci-ijz3wy-raud-quests` confirmed that same `main` SHA and the early audit push.
- `PYTHONDONTWRITEBYTECODE=1 python3 tools/content-census/stage_staticdata_creatures_bosses_quests.py --check` → `staticdata creatures/bosses/quests staging check: ok (12 files)`. This checks the official staticdata observation, which covers quest lines rather than all playable quest components.
- `PYTHONDONTWRITEBYTECODE=1 python3 tools/content-schema/quest-authoring/donor_sources/donor_inventory.py --root . --output /tmp/oteryn-quest-audit/donor` → `{"native_admission": false, "primary_declarations_missing": 0, "primary_quest_declarations": 109, "raw_only_source_components": 248, "schema": "OTERYN_DONOR_INVENTORY_REPLAY/v1", "valid": true}`. This exact-identity catalogue replay uses the repository's historical archive.
- `PYTHONDONTWRITEBYTECODE=1 python3 tools/content-schema/quest-authoring/quest_catalogue_authoring.py --check` → `{"authored_records": 284, "coverage_states": {"conflict": 97, "directly_authored": 192, "represented_by_family": 23, "unrepresented": 61}, "duplicate_title_checks": 0, "quest_log_conflicts": 31, "source_titles": 373}`. These are source-authoring states.
- `PYTHONDONTWRITEBYTECODE=1 python3 tools/content-schema/quest-authoring/quest_completion_matrix.py --check` passed. Its JSON summary includes `"canonical_definitions": 352`, `"wiki_titles": 373`, and `"playable_assessment": "NOT_PERFORMED_BY_THIS_MATRIX"`.
- `PYTHONDONTWRITEBYTECODE=1 python3 tools/content-schema/quest-authoring/quest_native_binding_preflight.py --check` passed. Its summary includes `"canonical_quests": 352`, `"plan_stages": 1887`, `"unbound_dispatch_stages": 1860`, and `"playability_claim": "NOT_ASSESSED_BY_THIS_REPORT"`. These are selected-plan stages. Runtime paths outside that plan are separate evidence. The scratch replay below uses the same tool.
- `PYTHONDONTWRITEBYTECODE=1 python3 tools/content-schema/quest-authoring/batch3_world.py --check` → `batch-3 callback registry verified`.
- `PYTHONDONTWRITEBYTECODE=1 python3 tools/content-schema/quest-authoring/batch3_report.py --check` → `ValueError: status content input drift: fathers_burden; reimport after source freeze`. This historical report depends on frozen per-worker status inputs, so I used active callback and runtime evidence for the affected checks.
- `PYTHONDONTWRITEBYTECODE=1 python3 tools/content-schema/quest-authoring/ots_gap_triage.py --reference-engine /tmp/oteryn-quest-audit/canary --crystal /tmp/oteryn-quest-audit/crystal --out /tmp/oteryn-quest-audit/triage-1530.json > /tmp/oteryn-quest-audit/triage-1530.stdout` → `FileNotFoundError` for `data-global/scripts/quests/no_rest_for_the_wicked/arbaziloth_fire.lua`. The triage manifest and tool hard-code historical line and blob identities.
- `PYTHONDONTWRITEBYTECODE=1 python3 tools/content-schema/quest-authoring/ots_gap_triage.py --reference-engine /tmp/oteryn-quest-audit/old-canary --crystal /tmp/oteryn-quest-audit/old-crystal --out /tmp/oteryn-quest-audit/triage.json > /tmp/oteryn-quest-audit/triage.stdout` and `jq -c '.counts, .source_revisions' /tmp/oteryn-quest-audit/triage.json` → `{"unresolved_lines":1924,"unresolved_conditions":1721,"blocked_children":466,"reference_gaps":0,"total_unresolved_items":4111,"by_bucket":{"owner_pending":467,"shared_mechanism":145,"bespoke":3499},"quests_triaged":284,"quests_with_bespoke_work":110,"quests_fully_covered_by_owners_and_mechanisms":1,"interactions_unlinked_to_a_quest":11}`. These are historical parser work items. For example, `owner_pending` reflects the owner's state when the parser input was captured.
- `PYTHONDONTWRITEBYTECODE=1 python3 tools/content-schema/quest-authoring/quest_callback_coverage.py --canary /tmp/oteryn-quest-audit/canary --crystal /tmp/oteryn-quest-audit/crystal --check` → `quest callback coverage is stale`. I regenerated into scratch below. `jq -c '.source_revisions,.counts' /tmp/oteryn-quest-audit/coverage.json` → `{"dispatch_pg_qualified":333,"not_playable":2,"supported_unqualified":1}`. The stale bits are the intentional reward differences described above.
- `PYTHONDONTWRITEBYTECODE=1 python3 tools/content-schema/quest-authoring/check_quest_claim_qualification.py --check` and the scratch-coverage replay below both reported `validated 1 supported_unqualified claim keys`, with `blocked:WORLD_BINDING_AND_E2E_EVIDENCE_MISSING: 1`.
- `PYTHONDONTWRITEBYTECODE=1 PYTHONPATH=tools/content-schema/world-authoring python3 /tmp/oteryn-quest-audit/trace_selectors.py > /tmp/oteryn-quest-audit/selectors.stdout` → `verified indexed World regions: 1209`.
- `PYTHONDONTWRITEBYTECODE=1 PYTHONPATH=tools/content-schema/world-authoring python3 /tmp/oteryn-quest-audit/trace_donor_selectors.py > /tmp/oteryn-quest-audit/donor-selectors.stdout` → `Crystal World SHA256 and decoded tiles: c0549a4c94e1706861252a6cd7db7a3545cdd2f96259f405c5481e45d02a3f85 19492788`.
- `python3 /tmp/oteryn-quest-audit/sample.py` → `held callback candidates: 106 sample: 10`.
- `awk -F '\t' '$2=="REAL"{real++} $2=="PROMOTED"{promoted++} $2=="UNCONFIRMED"{unconfirmed++} END{printf "sample=%d real=%d promoted=%d unconfirmed=%d\n",NR,real,promoted,unconfirmed}' /tmp/oteryn-quest-audit/spot.tsv` → `sample=10 real=2 promoted=2 unconfirmed=6`. The TSV is the callback suffix and uppercase result in sample order from the spot-check table.
- `PYTHONDONTWRITEBYTECODE=1 PYTHONPATH=tools/content-schema/quest-authoring python3 /tmp/oteryn-quest-audit/ledger.py` → `{"canonical_definitions": 352, "catalogue_titles": 373, "confirmed_status_counts": {"CODE_BLOCKED": 3, "Implemented": 73, "OUT_OF_SCOPE": 7, "REAL": 2, "Unresolved": 267}, "current_pin_positive_in_scope": 207}`.
- `jq -c '[.[]|select(.status=="Unresolved")]|{with_pinned_witness:(map(select(.donor!=""))|length),needs_pin_scope_review:(map(select(.donor==""))|length)}' /tmp/oteryn-quest-audit/ledger.json` → `{"with_pinned_witness":129,"needs_pin_scope_review":138}`.
- `jq -c '[.[]|select(.status!="OUT_OF_SCOPE" and (.journey|contains(".rs")))]|length' /tmp/oteryn-quest-audit/ledger.json` → `19`. These are the longer journey test locators retained in the ledger.
- `PYTHONDONTWRITEBYTECODE=1 python3 tools/agents/validate_governance.py` → `Governance validation passed for Oteryn/Oteryn-Game.`
- `PYTHONDONTWRITEBYTECODE=1 python3 -m unittest discover -s tools/agents/tests` → `Ran 135 tests in 0.308s`, `OK`.

## Canonical quest ledger

Every row has authored data in the indexed definition shards. **Complete** refers to the scoped contract used for the implemented count. **Unverified** means the audit did not establish completion or absence. Fractions in the claim column measure indexed chest qualification and leave native NPC, Item, outfit and other reward paths open where applicable. A full-journey entry names a test under `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`. **Claim Use** is the full standalone contract for the strict chest-only rows. Donor witnesses are the first retained exact-pin match and are included for reproducibility. Rows without one need source/scope review. **Unresolved** is an evidence status and contributes to none of the gap categories.

| Quest | Canonical ID after `oteryn:quest.` | Data kind | Callbacks | Claim | Journey test | Verdict | Pinned donor witness |
|---|---|---|---|---|---|---|---|
| 25 Years of Tibia Quest | `25_years_of_tibia_quest` | script_only | Unverified | Unverified | Unverified | Unresolved | `crystalserver:data-global/scripts/quests/25_years_of _tibia_quest/actions_lion_statue.lua:17` |
| A Father's Burden Quest | `a_father_s_burden_quest` | storyline | Unverified | Unverified | Unverified | Unresolved | `canary:data-otservbr-global/lib/core/quests/catalog/004_a_father_s_burden.lua:1` |
| A Piece of Cake | `a_piece_of_cake` | script_only | Unverified | Unverified | Unverified | Unresolved | `crystalserver:data-global/scripts/quests/a_piece_of_cake/actions_cake_bite.lua:5` |
| A Pirate's Tail Quest | `a_pirates_tail` | script_only | Incomplete | Unverified | Unverified | CODE_BLOCKED | `canary:data-otservbr-global/scripts/quests/a_pirates_tail/actions_cheesy_key.lua:26` |
| Adorned UH Rune Quest | `adorned_uh_rune_quest` | reward_only | Complete | Qualified | Claim Use | Implemented | `canary:data-otservbr-global/startup/tables/chest.lua:468` |
| The Great Dragon Hunt Quest / The Lost Brother Quest | `adventurers_guild` | storyline | Unverified | Unverified | Unverified | Unresolved | `canary:data-otservbr-global/lib/core/quests/catalog/040_adventurers_guild.lua:1` |
| Adventures of Galthen Quest | `adventures_of_galthen_quest` | script_only | Unverified | Unverified | Unverified | Unresolved | `canary:data-otservbr-global/scripts/quests/adventures_of_galthen/actions_galthens_tree.lua:2` |
| Afflicted Outfits Quest | `afflicted_outfits_quest` | script_only | Unverified | Unverified | Unverified | Unresolved | — |
| Alawar's Vault Quest | `alawar_s_vault_quest` | reward_only | Unverified | 3/3 indexed keys | alawars_vault_journey.rs:8 | Unresolved | `canary:data-otservbr-global/startup/tables/chest.lua:619` |
| An Interest In Botany Quest | `an_interest_in_botany_quest` | reward_only | Unverified | 1/1 indexed keys | an_interest_in_botany_journey.rs:83 | Unresolved | `canary:data-otservbr-global/startup/tables/chest.lua:2523` |
| An Uneasy Alliance Quest | `an_uneasy_alliance_quest` | script_only | Unverified | Unverified | Unverified | Unresolved | `canary:data-otservbr-global/scripts/quests/an_uneasy_alliance/actions_crystal_ball.lua:11` |
| Ancient Aucar Outfits Quest | `ancient_aucar_outfits_quest` | script_only | Unverified | Unverified | Unverified | Unresolved | — |
| Assassin Outfits Quest | `assassin_outfit` | script_only | Unverified | Unverified | Unverified | Unresolved | `canary:data-otservbr-global/scripts/quests/assassin_outfit/movements_erayo_house.lua:3` |
| 20 Years a Cook Quest | `authored.20_years_a_cook_quest` | storyline | Unverified | Unverified | Unverified | Unresolved | — |
| A Pirate's Death to Me | `authored.a_pirate_s_death_to_me` | storyline | Unverified | Unverified | Unverified | Unresolved | — |
| Annual Autumn Vintage | `authored.annual_autumn_vintage` | storyline | Unverified | Unverified | Unverified | Unresolved | — |
| Asura Palace Quest | `authored.asura_palace_quest` | storyline | Unverified | Unverified | Unverified | Unresolved | — |
| Bank Robbery Mini World Change | `authored.bank_robbery_mini_world_change` | storyline | Unverified | Unverified | Unverified | Unresolved | — |
| Bewitched | `authored.bewitched` | storyline | Unverified | Unverified | Unverified | Unresolved | — |
| Braindeath Quest | `authored.braindeath_quest` | storyline | Unverified | Unverified | Unverified | Unresolved | — |
| Cartography 101 Quest | `authored.cartography_101_quest` | storyline | Unverified | Unverified | Unverified | Unresolved | — |
| Chakoya Iceberg Mini World Change | `authored.chakoya_iceberg_mini_world_change` | storyline | Unverified | Unverified | Unverified | Unresolved | — |
| Child of Destiny Quest | `authored.child_of_destiny_quest` | storyline | Unverified | Unverified | Unverified | Unresolved | — |
| Citizen of Issavi Outfits Quest | `authored.citizen_of_issavi_outfits_quest` | storyline | Unverified | Unverified | Unverified | Unresolved | — |
| Demon's Lullaby | `authored.demon_s_lullaby` | storyline | Unverified | Unverified | Unverified | Unresolved | — |
| Demon Wars World Change | `authored.demon_wars_world_change` | storyline | Unverified | Unverified | Unverified | Unresolved | — |
| Devovorga's Essence Mini World Change | `authored.devovorga_s_essence_mini_world_change` | storyline | Unverified | Unverified | Unverified | Unresolved | — |
| Down the Drain Mini World Change | `authored.down_the_drain_mini_world_change` | storyline | Unverified | Unverified | Unverified | Unresolved | — |
| Draccoon Herald Outfits Quest | `authored.draccoon_herald_outfits_quest` | storyline | Unverified | Unverified | Unverified | Unresolved | — |
| Dragon Slayer Outfits Quest | `authored.dragon_slayer_outfits_quest` | storyline | Unverified | Unverified | Unverified | Unresolved | — |
| Elvenbane Quest | `authored.elvenbane_quest` | storyline | Unverified | Unverified | Unverified | Unresolved | — |
| Fire from the Earth Mini World Change | `authored.fire_from_the_earth_mini_world_change` | storyline | Unverified | Unverified | Unverified | Unresolved | — |
| Hive Born World Change | `authored.hive_born_world_change` | storyline | Unverified | Unverified | Unverified | Unresolved | — |
| Hive Outpost Mini World Change | `authored.hive_outpost_mini_world_change` | storyline | Unverified | Unverified | Unverified | Unresolved | — |
| Illuminated Warrior Outfits Quest | `authored.illuminated_warrior_outfits_quest` | storyline | Unverified | Unverified | Unverified | Unresolved | — |
| Insectoid Invasion World Change | `authored.insectoid_invasion_world_change` | storyline | Unverified | Unverified | Unverified | OUT_OF_SCOPE (W14) | — |
| Insectoid Outfits Quest | `authored.insectoid_outfits_quest` | storyline | Unverified | Unverified | Unverified | Unresolved | — |
| Jungle Camp Mini World Change | `authored.jungle_camp_mini_world_change` | storyline | Unverified | Unverified | Unverified | OUT_OF_SCOPE (W14) | — |
| Kingdom of Kormarak Quest | `authored.kingdom_of_kormarak_quest` | storyline | Unverified | Unverified | Unverified | Unresolved | — |
| Kingsday Mini World Change | `authored.kingsday_mini_world_change` | storyline | Unverified | Unverified | Unverified | OUT_OF_SCOPE (W14) | — |
| Kissing a Pig Quest | `authored.kissing_a_pig_quest` | storyline | Unverified | Unverified | Unverified | Unresolved | — |
| Last Creep Standing | `authored.last_creep_standing` | storyline | Unverified | Unverified | Unverified | Unresolved | — |
| Lumberjack Mini World Change | `authored.lumberjack_mini_world_change` | storyline | Unverified | Unverified | Unverified | OUT_OF_SCOPE (W14) | — |
| Magic Sword Quest | `authored.magic_sword_quest` | storyline | Unverified | Unverified | Unverified | Unresolved | — |
| Make Believe Quest | `authored.make_believe_quest` | storyline | Unverified | Unverified | Unverified | Unresolved | — |
| Mastermind Potion Quest | `authored.mastermind_potion_quest` | storyline | Unverified | Unverified | Unverified | Unresolved | — |
| Measuring Tibia Quest | `authored.measuring_tibia_quest` | storyline | Unverified | Unverified | Unverified | Unresolved | — |
| Mystery of the Valley Quest | `authored.mystery_of_the_valley_quest` | storyline | Unverified | Unverified | Unverified | Unresolved | — |
| Nimmersatt's Lair | `authored.nimmersatt_s_lair` | storyline | Unverified | Unverified | Unverified | Unresolved | — |
| Nomads Land Quest | `authored.nomads_land_quest` | storyline | Unverified | Unverified | Unverified | Unresolved | — |
| Nomads Mini World Change | `authored.nomads_mini_world_change` | storyline | Unverified | Unverified | Unverified | Unresolved | — |
| Noodles is Gone Mini World Change | `authored.noodles_is_gone_mini_world_change` | storyline | Unverified | Unverified | Unverified | Unresolved | — |
| Orcsoberfest | `authored.orcsoberfest` | storyline | Unverified | Unverified | Unverified | Unresolved | — |
| Poacher Caves Mini World Change | `authored.poacher_caves_mini_world_change` | storyline | Unverified | Unverified | Unverified | Unresolved | — |
| Podzilla Quest | `authored.podzilla_quest` | storyline | Unverified | Unverified | Unverified | Unresolved | — |
| Rathleton Quest | `authored.rathleton_quest` | storyline | Unverified | Unverified | Unverified | Unresolved | — |
| Ravenous Madness Quest | `authored.ravenous_madness_quest` | storyline | Unverified | Unverified | Unverified | Unresolved | — |
| Rise of Devovorga | `authored.rise_of_devovorga` | storyline | Unverified | Unverified | Unverified | Unresolved | — |
| River Runs Deep Mini World Change | `authored.river_runs_deep_mini_world_change` | storyline | Unverified | Unverified | Unverified | Unresolved | — |
| Rootwalker Outfits Quest | `authored.rootwalker_outfits_quest` | storyline | Unverified | Unverified | Unverified | Unresolved | — |
| Royal Bounacean Advisor Outfits Quest | `authored.royal_bounacean_advisor_outfits_quest` | storyline | Unverified | Unverified | Unverified | Unresolved | — |
| Shards of a Broken Moon Quest | `authored.shards_of_a_broken_moon_quest` | storyline | Unverified | Unverified | Unverified | Unresolved | — |
| Small Ruby Quest | `authored.small_ruby_quest` | storyline | Unverified | Unverified | Unverified | Unresolved | — |
| Small Sapphire Quest | `authored.small_sapphire_quest` | storyline | Unverified | Unverified | Unverified | Unresolved | — |
| Spider Nest Mini World Change | `authored.spider_nest_mini_world_change` | storyline | Unverified | Unverified | Unverified | Unresolved | — |
| Spirit Grounds Mini World Change | `authored.spirit_grounds_mini_world_change` | storyline | Unverified | Unverified | Unverified | Unresolved | — |
| Spring into Life | `authored.spring_into_life` | storyline | Unverified | Unverified | Unverified | Unresolved | — |
| The Colours of Magic | `authored.the_colours_of_magic` | storyline | Unverified | Unverified | Unverified | Unresolved | — |
| The Fire-Feathered Serpent World Change | `authored.the_fire_feathered_serpent_world_change` | storyline | Unverified | Unverified | Unverified | Unresolved | — |
| The Great Expedition | `authored.the_great_expedition` | storyline | Unverified | Unverified | Unverified | OUT_OF_SCOPE (15.32 in completion matrix) | — |
| The Lightbearer | `authored.the_lightbearer` | storyline | Unverified | Unverified | Unverified | Unresolved | — |
| The Repenters Quest | `authored.the_repenters_quest` | storyline | Unverified | Unverified | Unverified | Unresolved | — |
| Tibia Anniversary | `authored.tibia_anniversary` | storyline | Unverified | Unverified | Unverified | Unresolved | — |
| Top of the City Quest | `authored.top_of_the_city_quest` | storyline | Unverified | Unverified | Unverified | Unresolved | — |
| Torch Quest | `authored.torch_quest` | storyline | Unverified | Unverified | Unverified | Unresolved | — |
| Twisted Waters World Change | `authored.twisted_waters_world_change` | storyline | Unverified | Unverified | Unverified | Unresolved | — |
| Venore Daily Tasks Quest | `authored.venore_daily_tasks_quest` | storyline | Unverified | Unverified | Unverified | Unresolved | — |
| Voodoo Doll Quest | `authored.voodoo_doll_quest` | storyline | Unverified | Unverified | Unverified | Unresolved | — |
| War Against the Hive Quest | `authored.war_against_the_hive_quest` | storyline | Unverified | Unverified | Unverified | Unresolved | — |
| Warpath Mini World Change | `authored.warpath_mini_world_change` | storyline | Unverified | Unverified | Unverified | Unresolved | — |
| Waterskin of Mead Quest | `authored.waterskin_of_mead_quest` | storyline | Unverified | Unverified | Unverified | Unresolved | — |
| Awash World Change | `awash_world_change` | script_only | Unverified | Unverified | Unverified | Unresolved | — |
| Barbarian Arena Quest | `barbarian_arena_quest` | script_only | Unverified | 9/9 indexed keys | Unverified | Unresolved | `canary:data-otservbr-global/scripts/quests/svargrond_arena/creaturescripts_arena_kill.lua:2` |
| Barbarian Axe Quest | `barbarian_axe_quest` | reward_only | Complete | Qualified | Claim Use | Implemented | `canary:data-otservbr-global/startup/tables/chest.lua:476` |
| Barbarian Test Quest | `barbarian_test` | script_only | Unverified | Unverified | Unverified | Unresolved | `canary:data-otservbr-global/scripts/quests/barbarian_test/action_horn.lua:7` |
| Battle Axe Quest | `battle_axe_quest` | reward_only | Complete | Qualified | Claim Use | Implemented | `canary:data-otservbr-global/startup/tables/chest.lua:1708` |
| Battle Mage Outfits Quest | `battle_mage_outfits_quest` | script_only | Unverified | Unverified | Unverified | Unresolved | — |
| Bear Room Quest | `bear_room_quest` | reward_only | Complete | Qualified | Claim Use | Implemented | `canary:data-otservbr-global/startup/tables/chest.lua:1158` |
| Beggar Outfits Quest | `beggar_outfits_quest` | reward_only | Unverified | 1/1 indexed keys | Unverified | Unresolved | `canary:data-otservbr-global/startup/tables/chest.lua:1782` |
| Behemoth Quest | `behemoth_quest` | reward_only | Unverified | 4/4 indexed keys | Unverified | Unresolved | `canary:data-otservbr-global/startup/tables/chest.lua:671` |
| Berserk Potion Quest | `berserk_potion_quest` | reward_only | Complete | Qualified | Claim Use | Implemented | `crystal:data-global/startup/tables/chest.lua:2291` |
| Berserker Treasure Quest | `berserker_treasure_quest` | reward_only | Complete | Qualified | Claim Use | Implemented | `canary:data-otservbr-global/startup/tables/chest.lua:771` |
| Between the Lines Quest | `between_the_lines_quest` | script_only | Unverified | Unverified | Unverified | Unresolved | `crystalserver:data-global/scripts/quests/between_the_lines/actions_teleport_book_world.lua:3` |
| Bigfoot's Burden Quest | `bigfoot_s_burden_quest` | storyline | Incomplete | Unverified | Unverified | REAL | `canary:data-otservbr-global/lib/core/quests/catalog/005_bigfoot_s_burden.lua:1` |
| Black Knight Quest | `black_knight_quest` | reward_only | Complete | Qualified | Claim Use | Implemented | `canary:data-otservbr-global/startup/tables/chest.lua:139` |
| Blood Brothers Quest | `blood_brothers_quest` | storyline | Unverified | Unverified | Unverified | Unresolved | `canary:data-otservbr-global/lib/core/quests/catalog/046_blood_brothers.lua:1` |
| Blood Herb Quest | `blood_herb_quest` | reward_only | Complete | Qualified | Claim Use | Implemented | `canary:data-otservbr-global/startup/tables/chest.lua:1132` |
| Bloody Tusks Quest | `bloody_tusks_quest` | storyline | Unverified | Unverified | Unverified | Unresolved | — |
| Bored Mini World Change | `bored_mini_world_change` | script_only | Unverified | Unverified | Unverified | Unresolved | — |
| Brotherhood Outfits Quest | `brotherhood_outfits_quest` | script_only | Unverified | Unverified | Unverified | Unresolved | `canary:data-otservbr-global/scripts/quests/dreamers_challenge_quest/actions_documents.lua:19` |
| Captain Iglues Treasure Quest | `captain_iglues_treasure_quest` | reward_only | Unverified | 1/1 indexed keys | Unverified | Unresolved | — |
| Cave Explorer Outfits Quest | `cave_explorer_outfits_quest` | script_only | Unverified | Unverified | Unverified | Unresolved | — |
| Realm of Dreams Quest | `chayenne_realm` | script_only | Unverified | Unverified | Unverified | Unresolved | `canary:data-otservbr-global/scripts/quests/chayenne_realm/actions_lever.lua:3` |
| Children of the Revolution Quest | `children_of_the_revolution_quest` | storyline | Unverified | 3/3 indexed keys | Unverified | Unresolved | `canary:data-otservbr-global/lib/core/quests/catalog/006_children_of_the_revolution.lua:1` |
| Chyllfroest Mini World Change | `chyllfroest_mini_world_change` | script_only | Unverified | Unverified | Unverified | Unresolved | — |
| Circle Room Quest | `circle_room_quest` | reward_only | Complete | Qualified | Claim Use | Implemented | `canary:data-otservbr-global/startup/tables/chest.lua:1241` |
| Citizen Outfits Quest on Rook | `citizen_outfits_quest_on_rook` | script_only | Unverified | Unverified | Unverified | Unresolved | — |
| Combat Knife Quest | `combat_knife_quest` | reward_only | Complete | Qualified | Claim Use | Implemented | `canary:data-otservbr-global/startup/tables/chest.lua:1190` |
| The Cradle of Monsters Quest | `cradle_of_monsters` | script_only | Unverified | Unverified | Unverified | Unresolved | `canary:data-otservbr-global/scripts/quests/cradle_of_monsters/the_monster_fight.lua:117` |
| Crusader Helmet Quest | `crusader_helmet_quest` | reward_only | Complete | Qualified | Claim Use | Implemented | `canary:data-otservbr-global/startup/tables/chest.lua:1581` |
| Crystal Wand Quest | `crystal_wand_quest` | reward_only | Complete | Qualified | Claim Use | Implemented | `canary:data-otservbr-global/startup/tables/chest.lua:1256` |
| Crystal Warlord Outfits Quest | `crystal_warlord_outfits_quest` | script_only | Unverified | Unverified | Unverified | Unresolved | — |
| Cults of Tibia Quest | `cults_of_tibia_quest` | storyline | Unverified | 1/1 indexed keys | Unverified | Unresolved | `canary:data-otservbr-global/lib/core/quests/catalog/038_cults_of_tibia.lua:1` |
| Dangerous Depths Quest | `dangerous_depths_quest` | storyline | Unverified | Unverified | Unverified | Unresolved | `canary:data-otservbr-global/lib/core/quests/catalog/039_dangerous_depths.lua:1` |
| Darashia Dragon Quest | `darashia_dragon_quest` | reward_only | Complete | Qualified | Claim Use | Implemented | `canary:data-otservbr-global/startup/tables/chest.lua:2441` |
| Dark Armor Quest | `dark_armor_quest` | reward_only | Complete | Qualified | Claim Use | Implemented | `canary:data-otservbr-global/startup/tables/chest.lua:491` |
| Dark Trails Quest | `dark_trails_quest` | reward_only | Unverified | 3/3 indexed keys | Unverified | Unresolved | `canary:data-otservbr-global/startup/tables/chest.lua:2584` |
| Dawnport Quest | `dawnport_quest` | storyline | Unverified | 0/2 indexed keys | Unverified | OUT_OF_SCOPE (Dawnport) | `canary:data-otservbr-global/lib/core/quests/catalog/041_dawnport.lua:1` |
| Dead Archer Quest | `dead_archer_quest` | reward_only | Complete | Qualified | Claim Use | Implemented | `canary:data-otservbr-global/startup/tables/chest.lua:1620` |
| Decaying Defender Outfits Quest | `decaying_defender_outfits_quest` | script_only | Unverified | Unverified | Unverified | Unresolved | — |
| Deeper Fibula Quest | `deeper_fibula_quest` | reward_only | Unverified | 6/6 indexed keys | Unverified | Unresolved | `canary:data-otservbr-global/startup/tables/chest.lua:340` |
| Deeplings World Change | `deeplings_worldchange` | script_only | Unverified | Unverified | Unverified | Unresolved | `canary:data-otservbr-global/scripts/quests/deeplings_worldchange/actions_boxramp.lua:3` |
| Demon Helmet Quest | `demon_helmet_quest` | reward_only | Unverified | 3/3 indexed keys | Unverified | Unresolved | `canary:data-otservbr-global/startup/tables/chest.lua:500` |
| The Demon Oak Quest | `demon_oak` | script_only | Unverified | Unverified | Unverified | Unresolved | `canary:data-otservbr-global/scripts/quests/demon_oak/actions_demon_oak.lua:62` |
| Demon Outfits Quest | `demon_outfits_quest` | script_only | Unverified | Unverified | Unverified | Unresolved | — |
| Demona Ring Quest | `demona_ring_quest` | reward_only | Complete | Qualified | Claim Use | Implemented | `canary:data-otservbr-global/startup/tables/chest.lua:1271` |
| The Desert Dungeon Quest | `desert_dungeon_quest` | script_only | Complete | Qualified | desert_earned_route.rs:5 | Implemented | `canary:data-otservbr-global/scripts/quests/desert_dungeon_quest/actions_desert_dungeon_lever.lua:33` |
| Devil Helmet Quest | `devil_helmet_quest` | reward_only | Unverified | 5/5 indexed keys | Unverified | Unresolved | `canary:data-otservbr-global/startup/tables/chest.lua:1374` |
| Double Hero Quest | `double_hero_quest` | reward_only | Complete | Qualified | Claim Use | Implemented | `canary:data-otservbr-global/startup/tables/chest.lua:521` |
| Doublet Quest | `doublet_quest` | reward_only | Complete | Qualified | Claim Use | Implemented | `canary:data-otservbr-global/startup/tables/chest.lua:1716` |
| Draconia Quest | `draconia_quest` | reward_only | Unverified | 4/4 indexed keys | Unverified | Unresolved | `canary:data-otservbr-global/startup/tables/chest.lua:273` |
| Dragon Corpse Quest | `dragon_corpse_quest` | reward_only | Complete | Qualified | Claim Use | Implemented | `canary:data-otservbr-global/startup/tables/chest.lua:1556` |
| Dragon Tower Quest | `dragon_tower_quest` | reward_only | Complete | Qualified | Claim Use | Implemented | `canary:data-otservbr-global/startup/tables/chest.lua:832` |
| Dream Warden Outfits Quest | `dream_warden_outfits_quest` | script_only | Unverified | Unverified | Unverified | Unresolved | — |
| Dream Warrior Outfits Quest | `dream_warrior_outfits_quest` | script_only | Unverified | Unverified | Unverified | Unresolved | — |
| Dreamer's Challenge Quest | `dreamer_s_challenge_quest` | script_only | Unverified | 4/4 indexed keys | Unverified | Unresolved | `canary:data-otservbr-global/scripts/quests/dreamers_challenge_quest/actions_lever_brotherhood.lua:15` |
| Druid Outfits Quest | `druid_outfits_quest` | reward_only | Unverified | 1/1 indexed keys | Unverified | Unresolved | `canary:data-otservbr-global/startup/tables/chest.lua:1791` |
| Druid Outfits Quest on Rook | `druid_outfits_quest_on_rook` | script_only | Unverified | Unverified | Unverified | Unresolved | — |
| Edron Goblin Quest | `edron_goblin_quest` | reward_only | Unverified | 2/2 indexed keys | Unverified | Unresolved | `canary:data-otservbr-global/startup/tables/chest.lua:543` |
| Elemental Spheres Quest | `elemental_spheres_quest` | script_only | Unverified | Unverified | Unverified | Unresolved | `canary:data-otservbr-global/scripts/quests/elemental_spheres/actions_lever.lua:29` |
| Elementalist Outfits Quest | `elementalist_outfits_quest` | script_only | Unverified | Unverified | Unverified | Unresolved | — |
| Elephant Tusk Quest | `elephant_tusk_quest` | reward_only | Complete | Qualified | Claim Use | Implemented | `canary:data-otservbr-global/startup/tables/chest.lua:1749` |
| Emperor's Cookies Quest | `emperor_s_cookies_quest` | reward_only | Complete | Qualified | Claim Use | Implemented | `canary:data-otservbr-global/startup/tables/chest.lua:112` |
| Explorer Brooch Quest | `explorer_brooch_quest` | reward_only | Complete | Qualified | Claim Use | Implemented | `canary:data-otservbr-global/startup/tables/chest.lua:419` |
| Factions | `factions` | storyline | Unverified | Unverified | Unverified | Unresolved | `canary:data-otservbr-global/lib/core/quests/catalog/007_factions.lua:1` |
| Falconer Outfits Quest | `falconer_outfits_quest` | script_only | Unverified | Unverified | Unverified | Unresolved | — |
| Fanfare Quest | `fanfare_quest` | reward_only | Complete | Qualified | Claim Use | Implemented | `canary:data-otservbr-global/startup/tables/chest.lua:1396` |
| Feaster of Souls Quest | `feaster_of_souls_quest` | script_only | Unverified | Unverified | Unverified | Unresolved | `canary:data-otservbr-global/scripts/quests/feaster_of_souls/actions_bosses_killed.lua:9` |
| Feral Trappers Quest | `feral_trappers_quest` | script_only | Unverified | Unverified | Unverified | Unresolved | — |
| Ferumbras' Ascension Quest | `ferumbras_ascension_quest` | reward_only | Unverified | 3/3 indexed keys | Unverified | Unresolved | `canary:data-otservbr-global/startup/tables/chest.lua:2617` |
| Festive Outfits Quest | `festive_outfits_quest` | script_only | Unverified | Unverified | Unverified | Unresolved | — |
| Fiend Slayer Outfits Quest | `fiend_slayer_outfits_quest` | script_only | Unverified | Unverified | Unverified | Unresolved | — |
| Fire Axe Quest | `fire_axe_quest` | reward_only | Unverified | 2/2 indexed keys | Unverified | Unresolved | `canary:data-otservbr-global/startup/tables/chest.lua:551` |
| Fire-Fighter Outfits Quest | `fire_fighter_outfits_quest` | script_only | Unverified | Unverified | Unverified | Unresolved | — |
| Fishing Box Quest | `fishing_box_quest` | reward_only | Complete | Qualified | Claim Use | Implemented | `canary:data-otservbr-global/startup/tables/chest.lua:2137` |
| Forgotten Knowledge Quest | `forgotten_knowledge_quest` | storyline | Unverified | 8/8 indexed keys | Unverified | Unresolved | `canary:data-otservbr-global/lib/core/quests/catalog/036_forgotten_knowledge.lua:1` |
| Formal Dress Outfits Quest | `formal_dress_outfits_quest` | script_only | Unverified | Unverified | Unverified | Unresolved | — |
| Formorgar Mines Hoist Quest | `formogar_mine_hoist` | script_only | Unverified | Unverified | Unverified | Unresolved | `canary:data-otservbr-global/scripts/quests/formogar_mine_hoist/movements_hoist.lua:3` |
| Exchange Quests / The Blessed Stake Quest / The Mermaid Marina Quest / The Sweaty Cyclops Quest | `friends_and_traders` | storyline | Unverified | Unverified | Unverified | Unresolved | `canary:data-otservbr-global/lib/core/quests/catalog/008_friends_and_traders.lua:1` |
| Frost Dragon Quest | `frost_dragon_quest` | reward_only | Complete | Qualified | Claim Use | Implemented | `canary:data-otservbr-global/startup/tables/chest.lua:1998` |
| Fury Gates Mini World Change | `fury_gates_mini_world_change` | script_only | Unverified | Unverified | Unverified | Unresolved | — |
| Geomancer Quest | `geomancer_quest` | reward_only | Complete | Qualified | Claim Use | Implemented | `canary:data-otservbr-global/startup/tables/chest.lua:1333` |
| Ghoul Room Quest | `ghoul_room_quest` | reward_only | Unverified | 3/3 indexed keys | Unverified | Unresolved | `canary:data-otservbr-global/startup/tables/chest.lua:1359` |
| Giant Smithhammer Quest | `giant_smithhammer_quest` | script_only | Unverified | Unverified | Unverified | Unresolved | `canary:data-otservbr-global/scripts/quests/giant_smithhammer/lever.lua:3` |
| Glooth Engineer Outfits Quest | `glooth_engineer_outfits_quest` | script_only | Unverified | Unverified | Unverified | Unresolved | — |
| Goblin Merchant Quest | `goblin_merchant_quest` | script_only | Unverified | Unverified | Unverified | Unresolved | — |
| Goblin Temple Quest | `goblin_temple_quest` | reward_only | Complete | Qualified | Claim Use | Implemented | `canary:data-otservbr-global/startup/tables/chest.lua:1198` |
| Golden Outfits Quest | `golden_outfits_quest` | script_only | Unverified | Unverified | Unverified | Unresolved | — |
| Grave Danger Quest | `grave_danger_quest` | storyline | Unverified | Unverified | questpc7_grave.rs:6 | Unresolved | `canary:data-otservbr-global/lib/core/quests/catalog/047_grave_danger.lua:1` |
| Griffin Shield Quest | `griffin_shield_quest` | reward_only | Complete | Qualified | Claim Use | Implemented | `canary:data-otservbr-global/startup/tables/chest.lua:1588` |
| Grimvale Mini World Change | `grimvale_mini_world_change` | script_only | Unverified | Unverified | Unverified | Unresolved | `canary:data-otservbr-global/scripts/quests/grimvale/movements_strangely_glowing_mark.lua:7` |
| Grimvale Quest | `grimvale_quest` | script_only | Unverified | Unverified | Unverified | Unresolved | `canary:data-otservbr-global/scripts/quests/grimvale/actions_ancient_feud_entrances.lua:9` |
| Hand of the Inquisition Outfits Quest | `hand_of_the_inquisition_outfits_quest` | script_only | Unverified | Unverified | Unverified | Unresolved | — |
| Heart of Destruction Quest | `heart_of_destruction_quest` | script_only | Unverified | Unverified | Unverified | Unresolved | `canary:data-otservbr-global/scripts/quests/heart_of_destruction/actions_charges_lever.lua:193` |
| Heaven Blossom Quest | `heaven_blossom_quest` | reward_only | Complete | Qualified | Claim Use | Implemented | `canary:data-otservbr-global/startup/tables/chest.lua:1404` |
| Hero of Rathleton Quest | `hero_of_rathleton_quest` | script_only | Unverified | Unverified | questpc7_hero.rs:6 | Unresolved | `canary:data-otservbr-global/scripts/quests/ferumbras_ascension/actions_mysterious_scroll.lua:2` |
| Hidden Threats Quest | `hidden_threats_quest` | reward_only | Unverified | 3/3 indexed keys | Unverified | Unresolved | `canary:data-otservbr-global/startup/tables/chest.lua:1002` |
| Horse Station World Change | `horse_station_world_change` | script_only | Unverified | Unverified | Unverified | Unresolved | — |
| Hot Cuisine Quest | `hot_cuisine_quest` | storyline | Unverified | Unverified | Unverified | Unresolved | `canary:data-otservbr-global/lib/core/quests/catalog/009_hot_cuisine.lua:1` |
| Hunter Outfits Quest | `hunter_outfits_quest` | reward_only | Unverified | 1/1 indexed keys | Unverified | Unresolved | `canary:data-otservbr-global/startup/tables/chest.lua:1799` |
| Hunting for Tokens Quest | `hunting_for_tokens` | script_only | Unverified | Unverified | Unverified | Unresolved | — |
| Hydra Egg Quest | `hydra_egg_quest` | script_only | Unverified | Unverified | questpc7_hydra.rs:8 | Unresolved | — |
| Illuminator Outfit Quest | `illuminator_outfit_quest` | script_only | Unverified | Unverified | Unverified | Unresolved | — |
| Illuminator Outfits Quest | `illuminator_outfits_quest` | script_only | Unverified | Unverified | Unverified | Unresolved | — |
| In Service of Yalahar Quest | `in_service_of_yalahar_quest` | storyline | Unverified | Unverified | Unverified | Unresolved | `canary:data-otservbr-global/lib/core/quests/catalog/010_in_service_of_yalahar.lua:1` |
| Inukaya Quest | `inukaya_quest` | reward_only | Complete | Qualified | Claim Use | Implemented | `canary:data-otservbr-global/startup/tables/chest.lua:1982` |
| Iron Hammer Quest | `iron_hammer_quest` | reward_only | Complete | Qualified | Claim Use | Implemented | `canary:data-otservbr-global/startup/tables/chest.lua:1648` |
| Iron Helmet Quest | `iron_helmet_quest` | reward_only | Complete | Qualified | Claim Use | Implemented | `canary:data-otservbr-global/startup/tables/chest.lua:1610` |
| Iron Ore Quest | `iron_ore_quest` | reward_only | Complete | Qualified | Claim Use | Implemented | `canary:data-otservbr-global/startup/tables/chest.lua:1412` |
| Isle of the Mists Quest | `isle_of_the_mists_quest` | reward_only | Complete | Qualified | Claim Use | Implemented | `canary:data-otservbr-global/startup/tables/chest.lua:1420` |
| Katana Quest | `katana_quest` | reward_only | Complete | Qualified | Claim Use | Implemented | `canary:data-otservbr-global/startup/tables/chest.lua:1566` |
| Killing in the Name of... Quest | `killing_in_the_name_of_quest` | storyline | Unverified | Unverified | grizzly_npc/questpc8_campaign.rs:11 | Unresolved | `canary:data-otservbr-global/lib/core/quests/catalog/011_killing_in_the_name_of.lua:1` |
| Kilmaresh Quest | `kilmaresh_quest` | script_only | Unverified | Unverified | Unverified | Unresolved | `canary:data-otservbr-global/scripts/quests/kilmaresh_quest/1-fafnars-wrath/2-ambassadors-treason.lua:22` |
| Knight Outfits Quest | `knight_outfits_quest` | reward_only | Unverified | 1/1 indexed keys | Unverified | Unresolved | `canary:data-otservbr-global/startup/tables/chest.lua:1807` |
| Koshei the Deathless Quest | `koshei_the_deathless_quest` | reward_only | Unverified | 7/7 indexed keys | koshei_the_deathless_journey.rs:8 | Unresolved | `canary:data-otservbr-global/startup/tables/chest.lua:2146` |
| Krailos Quest | `krailos_quest` | script_only | Unverified | Unverified | Unverified | Unresolved | `canary:data-otservbr-global/scripts/quests/krailos/movements_access_depot.lua:7` |
| Life Ring Quest | `life_ring_quest` | script_only | Unverified | 1/1 indexed keys | Unverified | Unresolved | `canary:data-otservbr-global/scripts/quests/thais_quest/actions_life_ring_lever.lua:16` |
| Lion Trophy Quest | `lion_trophy_quest` | reward_only | Complete | Qualified | Claim Use | Implemented | `canary:data-otservbr-global/startup/tables/chest.lua:2014` |
| Lion's Rock Quest | `lions_rock` | script_only | Unverified | Unverified | Unverified | Unresolved | `canary:data-otservbr-global/scripts/quests/lions_rock/actions_lions_rock.lua:101` |
| Liquid Black Quest | `liquid_black_quest` | script_only | Unverified | Unverified | Unverified | Unresolved | `canary:data-otservbr-global/scripts/quests/liquid_black/actions_chairteleport.lua:5` |
| Lone Medusa Quest | `lone_medusa_quest` | reward_only | Complete | Qualified | Claim Use | Implemented | `canary:data-otservbr-global/startup/tables/chest.lua:2449` |
| Longsword Quest | `longsword_quest` | reward_only | Complete | Qualified | Claim Use | Implemented | `canary:data-otservbr-global/startup/tables/chest.lua:1428` |
| Machinery of War Quest | `machinery_of_war_quest` | script_only | Unverified | Unverified | Unverified | Unresolved | — |
| Mad Mage Room Quest | `mad_mage_room_quest` | reward_only | Unverified | 3/3 indexed keys | Unverified | Unresolved | `canary:data-otservbr-global/startup/tables/chest.lua:894` |
| Makeshift Warrior Outfits Quest | `makeshift_warrior_outfits_quest` | script_only | Unverified | Unverified | Unverified | Unresolved | — |
| Marlin Trophy Quest | `marlin_trophy_quest` | script_only | Unverified | Unverified | Unverified | Unresolved | — |
| Medusa Shield Quest | `medusa_shield_quest` | reward_only | Complete | Qualified | Claim Use | Implemented | `canary:data-otservbr-global/startup/tables/chest.lua:1732` |
| Minotaur Hell Quest | `minotaur_hell_quest` | reward_only | Complete | Qualified | Claim Use | Implemented | `canary:data-otservbr-global/startup/tables/chest.lua:1217` |
| Minotaur Leather Quest | `minotaur_leather_quest` | reward_only | Complete | Qualified | Claim Use | Implemented | `canary:data-otservbr-global/startup/tables/chest.lua:1452` |
| Mintwallin Cyclops Quest | `mintwallin_cyclops_quest` | reward_only | Unverified | 1/1 indexed keys | Unverified | Unresolved | `canary:data-otservbr-global/startup/tables/chest.lua:1366` |
| Naginata Quest | `naginata_quest` | reward_only | Complete | Qualified | Claim Use | Implemented | `canary:data-otservbr-global/startup/tables/chest.lua:1343` |
| Newhaven Legion Helmet Quest | `newhaven_legion_helmet_quest` | reward_only | Unverified | 1/1 indexed keys | Claim Use | OUT_OF_SCOPE (Dawnport source UID, renamed Newhaven) | `canary:data-otservbr-global/startup/tables/chest.lua:324` |
| Newhaven Quest | `newhaven_quest` | script_only | Unverified | Unverified | Unverified | Unresolved | `crystalserver:data-global/scripts/quests/newhaven/movement_init_newhaven.lua:3` |
| Nightmare Isles Mini World Change | `nightmare_isles_mini_world_change` | script_only | Unverified | Unverified | Unverified | Unresolved | — |
| Nightmare Outfits Quest | `nightmare_outfits_quest` | script_only | Unverified | Unverified | Unverified | Unresolved | `canary:data-otservbr-global/scripts/quests/dreamers_challenge_quest/actions_documents.lua:19` |
| Nightmare Teddy Quest | `nightmare_teddy_quest` | reward_only | Complete | Qualified | Claim Use | Implemented | `canary:data-otservbr-global/startup/tables/chest.lua:2608` |
| No Rest for the Wicked Quest | `no_rest_for_the_wicked_quest` | storyline | Unverified | Unverified | Unverified | Unresolved | `crystalserver:data-global/scripts/quests/no_rest_for_the_wicked/miniboss.lua:13` |
| Noble Armor Quest | `noble_armor_quest` | reward_only | Complete | Qualified | Claim Use | Implemented | `canary:data-otservbr-global/startup/tables/chest.lua:1318` |
| Nobleman Outfits Quest | `nobleman_outfits_quest` | script_only | Unverified | Unverified | Unverified | Unresolved | — |
| Obsidian Knife Quest | `obsidian_knife_quest` | script_only | Unverified | Unverified | Unverified | Unresolved | — |
| Opticording Sphere Quest | `opticording_sphere_quest` | script_only | Unverified | Unverified | Unverified | Unresolved | `canary:data-otservbr-global/scripts/quests/mysterious_ornate/actions_mysterious_metal_egg.lua:3` |
| Oramond Quest | `oramond_quest` | storyline | Unverified | Unverified | Unverified | Unresolved | `canary:data-otservbr-global/lib/core/quests/catalog/035_oramond.lua:1` |
| Orc Fortress Quest | `orc_fortress_quest` | reward_only | Complete | Qualified | Claim Use | Implemented | `canary:data-otservbr-global/startup/tables/chest.lua:427` |
| Orc Shaman Quest | `orc_shaman_quest` | reward_only | Complete | Qualified | Claim Use | Implemented | `canary:data-otservbr-global/startup/tables/chest.lua:1460` |
| Oriental Outfits Quest | `oriental_outfits_quest` | script_only | Unverified | 1/1 indexed keys | Unverified | Unresolved | `canary:data-otservbr-global/scripts/quests/others/actions_calassa_comb_door.lua:2` |
| Oriental Trader Mini World Change | `oriental_trader_mini_world_change` | script_only | Unverified | Unverified | Unverified | Unresolved | — |
| Ornamented Shield Quest | `ornamented_shield_quest` | reward_only | Complete | Qualified | Claim Use | Implemented | `canary:data-otservbr-global/startup/tables/chest.lua:743` |
| Barbarian Outfits Quest / Citizen Outfits Quest / Mage Outfits Quest / Norseman Outfits Quest / Pirate Outfits Quest / Shaman Outfits Quest / Summoner Outfits Quest / Warrior Outfits Quest / Wizard Outfits Quest | `outfit_and_addon_quests` | storyline | Unverified | Unverified | Unverified | Unresolved | `canary:data-otservbr-global/lib/core/quests/catalog/012_outfit_and_addon_quests.lua:1` |
| Overhunting World Change | `overhunting_world_change` | script_only | Unverified | Unverified | Unverified | Unresolved | — |
| Panpipe Quest | `panpipe_quest` | reward_only | Complete | Qualified | Claim Use | Implemented | `canary:data-otservbr-global/startup/tables/chest.lua:762` |
| Parchment Room Quest | `parchment_room_quest` | reward_only | Complete | Qualified | Claim Use | Implemented | `canary:data-otservbr-global/startup/tables/chest.lua:862` |
| Pick Quest | `pick_quest` | script_only | Unverified | Unverified | Unverified | Unresolved | — |
| Pilgrimage of Ashes Quest | `pilgrimage_of_ashes` | script_only | Unverified | Unverified | Unverified | Unresolved | — |
| Plate Armor Quest | `plate_armor_quest` | reward_only | Complete | Qualified | Claim Use | Implemented | `canary:data-otservbr-global/startup/tables/chest.lua:1656` |
| Poison Daggers Quest | `poison_daggers_quest` | reward_only | Complete | Qualified | Claim Use | Implemented | `canary:data-otservbr-global/startup/tables/chest.lua:790` |
| Poltergeist Outfits Quest | `poltergeist_outfits_quest` | script_only | Unverified | Unverified | Unverified | Unresolved | — |
| Power Bolts Quest | `power_bolts_quest` | reward_only | Complete | Qualified | Claim Use | Implemented | `canary:data-otservbr-global/startup/tables/chest.lua:1140` |
| Power Ring Quest | `power_ring_quest` | reward_only | Unverified | 2/2 indexed keys | Unverified | Unresolved | `canary:data-otservbr-global/startup/tables/chest.lua:1470` |
| Present Quest | `present_quest` | reward_only | Complete | Qualified | Claim Use | Implemented | `canary:data-otservbr-global/startup/tables/chest.lua:1148` |
| Primal Ordeal Quest | `primal_ordeal_quest` | script_only | Incomplete | Unverified | Unverified | REAL | `canary:data-otservbr-global/scripts/quests/primal_ordeal_quest/bosses_killed.lua:7` |
| Purple Tome Quest | `purple_tome_quest` | reward_only | Complete | Qualified | Claim Use | Implemented | `canary:data-otservbr-global/startup/tables/chest.lua:1286` |
| Rapier Quest | `rapier_quest` | script_only | Unverified | Unverified | Unverified | Unresolved | — |
| Rascoohan Outfits Quest | `rascoohan_outfits_quest` | script_only | Unverified | Unverified | Unverified | Unresolved | — |
| Revenant Outfits Quest | `revenant_outfits_quest` | script_only | Unverified | Unverified | Unverified | Unresolved | — |
| Rift Warrior Outfits Quest | `rift_warrior_outfits_quest` | script_only | Unverified | Unverified | Unverified | Unresolved | — |
| Ring Quest | `ring_quest` | reward_only | Complete | Qualified | Claim Use | Implemented | `canary:data-otservbr-global/startup/tables/chest.lua:559` |
| Roshamuul Quest | `roshamuul_quest` | script_only | Unverified | Unverified | Unverified | Unresolved | `canary:data-otservbr-global/scripts/quests/roshamuul_quest/actions_bone.lua:9` |
| Rotten Blood Quest | `rotten_blood_quest` | script_only | Unverified | Unverified | Unverified | Unresolved | `canary:data-otservbr-global/scripts/quests/rotten_blood_quest/actions_entrances.lua:23` |
| Rottin Wood and the Married Men Quest | `rottin_wood_and_the_married_men_quest` | storyline | Unverified | Unverified | Unverified | Unresolved | `canary:data-otservbr-global/scripts/quests/rottin_wood_and_married_men/actions_broken_wall.lua:2` |
| Royal Costume Outfits Quest | `royal_costume_outfits_quest` | script_only | Unverified | Unverified | Unverified | Unresolved | — |
| Sam's Old Backpack Quest | `sam_s_old_backpack_quest` | storyline | Unverified | Unverified | Unverified | Unresolved | `canary:data-otservbr-global/lib/core/quests/catalog/013_sam_s_old_backpack.lua:1` |
| Sanctuary of the Lizard God Quest | `sanctuary_of_the_lizard_god` | script_only | Unverified | Unverified | Unverified | Unresolved | — |
| Scale Armor Quest | `scale_armor_quest` | reward_only | Complete | Qualified | Claim Use | Implemented | `canary:data-otservbr-global/startup/tables/chest.lua:1485` |
| Sea of Light Quest | `sea_of_light_quest` | storyline | Unverified | Unverified | Unverified | Unresolved | `canary:data-otservbr-global/lib/core/quests/catalog/014_sea_of_light.lua:1` |
| Secret Service Quest | `secret_service_quest` | storyline | Unverified | 10/10 indexed keys | Unverified | Unresolved | `canary:data-otservbr-global/lib/core/quests/catalog/015_secret_service.lua:1` |
| Serpentine Tower Quest | `serpentine_tower_quest` | script_only | Unverified | 1/1 indexed keys | serpentine_tower_journey.rs:4 | Unresolved | `canary:data-otservbr-global/scripts/quests/others/actions_serpentine_tower_lever.lua:9` |
| Shadows of Yalahar Quest | `shadows_of_yalahar_quest` | storyline | Unverified | 10/10 indexed keys | Unverified | Unresolved | `crystal:data-global/startup/tables/chest.lua:3070` |
| Shaman Treasure Quest | `shaman_treasure_quest` | reward_only | Complete | Qualified | Claim Use | Implemented | `canary:data-otservbr-global/startup/tables/chest.lua:800` |
| Short Sword Quest | `short_sword_quest` | reward_only | Complete | Qualified | Claim Use | Implemented | `canary:data-otservbr-global/startup/tables/chest.lua:377` |
| Silver Amulet Quest | `silver_amulet_quest` | reward_only | Unverified | 1/1 indexed keys | Unverified | Unresolved | — |
| Silver Brooch Quest | `silver_brooch_quest` | reward_only | Complete | Qualified | Claim Use | Implemented | `canary:data-otservbr-global/startup/tables/chest.lua:1503` |
| Sinatuki Quest | `sinatuki_quest` | script_only | Unverified | Unverified | Unverified | Unresolved | — |
| Six Rubies Quest | `six_rubies_quest` | reward_only | Complete | Qualified | Claim Use | Implemented | `canary:data-otservbr-global/startup/tables/chest.lua:1513` |
| Skeleton Decoration Quest | `skeleton_decoration_quest` | reward_only | Complete | Qualified | Claim Use | Implemented | `canary:data-otservbr-global/startup/tables/chest.lua:1990` |
| Skull of Ratha Quest | `skull_of_ratha` | script_only | Unverified | Unverified | Unverified | Unresolved | — |
| Small Health Potion Quest | `small_health_potion` | script_only | Unverified | Unverified | Unverified | Unresolved | — |
| Soil Guardian Outfits Quest | `soil_guardian_outfits_quest` | script_only | Unverified | Unverified | Unverified | Unresolved | — |
| Soul War Quest | `soul_war_quest` | script_only | Unverified | Unverified | Unverified | Unresolved | `canary:data-otservbr-global/scripts/quests/soul_war/action-reward_soul_war.lua:3` |
| Spike Sword Quest | `spike_sword_quest` | reward_only | Complete | Qualified | Claim Use | Implemented | `canary:data-otservbr-global/startup/tables/chest.lua:1640` |
| Spike Tasks Quest | `spike_task` | storyline | Unverified | Unverified | Unverified | Unresolved | `canary:data-otservbr-global/lib/core/quests/catalog/003_spike_task.lua:1` |
| Research and Development Quest / Spirithunters Quest | `spirithunters_quest` | storyline | Unverified | Unverified | Unverified | Unresolved | `canary:data-otservbr-global/lib/core/quests/catalog/044_spirithunters_quest.lua:1` |
| Stampede Mini World Change | `stampede_mini_world_change` | script_only | Unverified | Unverified | Unverified | Unresolved | — |
| Steal From Thieves Quest | `steal_from_thieves_quest` | script_only | Unverified | Unverified | Unverified | Unresolved | `canary:data-otservbr-global/scripts/quests/others/actions_steal_from_thieves.lua:6` |
| Stealth Ring Quest | `stealth_ring_quest` | reward_only | Unverified | 2/2 indexed keys | Unverified | Unresolved | `canary:data-otservbr-global/startup/tables/chest.lua:1671` |
| Steamship World Change | `steamship_world_change` | script_only | Unverified | Unverified | Unverified | Unresolved | — |
| Steel Helmet Quest | `steel_helmet_quest` | reward_only | Complete | Qualified | Claim Use | Implemented | `canary:data-otservbr-global/startup/tables/chest.lua:1679` |
| Strong Potions Quest | `strong_potions_quest` | reward_only | Complete | Qualified | Claim Use | Implemented | `canary:data-otservbr-global/startup/tables/chest.lua:811` |
| Studded Legs Quest | `studded_legs_quest` | reward_only | Complete | Qualified | Claim Use | Implemented | `canary:data-otservbr-global/startup/tables/chest.lua:1724` |
| Studded Shield Quest | `studded_shield_quest` | reward_only | Complete | Qualified | Claim Use | Implemented | `canary:data-otservbr-global/startup/tables/chest.lua:403` |
| Swamp Fever World Change | `swamp_fever_world_change` | script_only | Unverified | Unverified | Unverified | Unresolved | — |
| Targuna Quest | `targuna_quest` | storyline | Unverified | 2/2 indexed keys | Unverified | Unresolved | `crystal:data-global/startup/tables/chest.lua:3497` |
| Thais Lighthouse Quest | `thais_lighthouse_quest` | script_only | Unverified | 2/2 indexed keys | thais_lighthouse_journey.rs:63 | Unresolved | `canary:data-otservbr-global/scripts/quests/thais_lighthouse/action-lever.lua:3` |
| Thawing Mini World Change | `thawing_mini_world_change` | script_only | Unverified | Unverified | Unverified | Unresolved | — |
| The Ancient Tombs Quest | `the_ancient_tombs_quest` | storyline | Unverified | Unverified | Unverified | Unresolved | `canary:data-otservbr-global/lib/core/quests/catalog/016_the_ancient_tombs.lua:1` |
| The Annihilator Quest | `the_annihilator_quest` | reward_only | Complete | Qualified | annihilator_route.rs:17 | Implemented | `canary:data-otservbr-global/startup/tables/chest.lua:936` |
| The Ape City Quest | `the_ape_city_quest` | storyline | Unverified | 2/2 indexed keys | ape_city_journey.rs:85 | Unresolved | `canary:data-otservbr-global/lib/core/quests/catalog/017_the_ape_city.lua:1` |
| The Beginning Quest | `the_beginning_quest` | storyline | Unverified | Unverified | Unverified | Unresolved | `canary:data-otservbr-global/lib/core/quests/catalog/018_the_beginning.lua:1` |
| The Cursed Crystal Quest | `the_cursed_crystal` | script_only | Unverified | Unverified | Unverified | Unresolved | `canary:data-otservbr-global/scripts/quests/the_cursed_crystal/actions_MedusaOil.lua:11` |
| The Djinn War - Efreet Faction | `the_djinn_war_efreet_faction` | storyline | Unverified | Unverified | questl2_djinn.rs:36 | Unresolved | `canary:data-otservbr-global/lib/core/quests/catalog/019_the_djinn_war_efreet_faction.lua:1` |
| The Djinn War - Marid Faction | `the_djinn_war_marid_faction` | storyline | Unverified | Unverified | questl2_djinn.rs:48 | Unresolved | `canary:data-otservbr-global/lib/core/quests/catalog/020_the_djinn_war_marid_faction.lua:1` |
| The Dream Courts Quest | `the_dream_courts_quest` | storyline | Unverified | Unverified | Unverified | Unresolved | `canary:data-otservbr-global/lib/core/quests/catalog/050_the_dream_courts.lua:1` |
| The Explorer Society Quest | `the_explorer_society_quest` | storyline | Unverified | 7/7 indexed keys | Unverified | Unresolved | `canary:data-otservbr-global/lib/core/quests/catalog/028_the_explorer_society.lua:1` |
| The First Dragon Quest | `the_first_dragon_quest` | storyline | Unverified | Unverified | Unverified | Unresolved | `canary:data-otservbr-global/lib/core/quests/catalog/037_the_first_dragon.lua:1` |
| The Gravedigger of Drefia Quest | `the_gravedigger_of_drefia_quest` | script_only | Unverified | Unverified | Unverified | Unresolved | `canary:data-otservbr-global/scripts/quests/the_gravedigger_of_drefia/actions_amforas.lua:2` |
| The Hidden City of Beregar Quest | `the_hidden_city_of_beregar_quest` | storyline | Unverified | 6/6 indexed keys | Unverified | Unresolved | `canary:data-otservbr-global/lib/core/quests/catalog/021_the_hidden_city_of_beregar.lua:1` |
| The Hunt for the Sea Serpent Quest | `the_hunt_for_the_sea_serpent` | script_only | Unverified | Unverified | Unverified | Unresolved | `canary:data-otservbr-global/scripts/quests/the_hunt_for_the_sea_serpent/actions_bait.lua:37` |
| Formorgar Mines Quest / The Ice Islands Quest | `the_ice_islands_quest` | storyline | Unverified | 2/2 indexed keys | Unverified | Unresolved | `canary:data-otservbr-global/lib/core/quests/catalog/022_the_ice_islands_quest.lua:1` |
| The Inquisition Quest | `the_inquisition_quest` | storyline | Unverified | 2/2 indexed keys | Unverified | Unresolved | `canary:data-otservbr-global/lib/core/quests/catalog/023_the_inquisition.lua:1` |
| The Isle of Evil Quest | `the_isle_of_evil_quest` | storyline | Unverified | Unverified | Unverified | Unresolved | `crystalserver:data-global/scripts/quests/the_isle_of_evil_quest/actions_corpse_bosses.lua:47` |
| The Mage's Tower World Change | `the_mages_tower_world_change` | script_only | Unverified | Unverified | Unverified | Unresolved | `canary:data-otservbr-global/scripts/quests/raging_mage_tower/creaturescripts_energized_raging_mage_kill.lua:2` |
| The Mummy's Curse World Change | `the_mummys_curse_world_change` | script_only | Unverified | Unverified | Unverified | Unresolved | — |
| The New Frontier Quest | `the_new_frontier_quest` | storyline | Unverified | 5/5 indexed keys | new_frontier_journey.rs:21 | Unresolved | `canary:data-otservbr-global/lib/core/quests/catalog/043_the_new_frontier.lua:1` |
| The Order of the Lion Quest | `the_order_of_the_lion_quest` | storyline | Unverified | Unverified | Unverified | Unresolved | `canary:data-otservbr-global/scripts/quests/the_order_of_lion/action-bounac_entrance.lua:2` |
| The Order of the Stag Quest | `the_order_of_the_stag_quest` | script_only | Unverified | Unverified | Unverified | Unresolved | — |
| The Outlaw Camp Quest | `the_outlaw_camp_quest` | storyline | Unverified | 4/4 indexed keys | Unverified | Unresolved | `canary:data-otservbr-global/lib/core/quests/catalog/048_the_outlaw_camp.lua:1` |
| The Paradox Tower Quest | `the_paradox_tower_quest` | storyline | Unverified | 5/5 indexed keys | paradox_tower_journey.rs:7 | Unresolved | `canary:data-otservbr-global/lib/core/quests/catalog/002_the_paradox_tower.lua:1` |
| The Pits of Inferno Quest | `the_pits_of_inferno_quest` | reward_only | Unverified | 10/10 indexed keys | Unverified | Unresolved | `canary:data-otservbr-global/startup/tables/chest.lua:1886` |
| The Postman Missions Quest | `the_postman_missions_quest` | storyline | Unverified | Unverified | Unverified | Unresolved | `canary:data-otservbr-global/lib/core/quests/catalog/024_the_postman_missions.lua:1` |
| The Queen of the Banshees Quest | `the_queen_of_the_banshees_quest` | storyline | Unverified | 6/6 indexed keys | Unverified | Unresolved | `canary:data-otservbr-global/lib/core/quests/catalog/001_the_queen_of_the_banshees.lua:1` |
| The Rookie Guard Quest | `the_rookie_guard_quest` | storyline | Unverified | Unverified | Unverified | Unresolved | `canary:data-otservbr-global/lib/core/quests/catalog/042_the_rookie_guard.lua:1` |
| The Roost of the Graveborn Quest | `the_roost_of_the_graveborn_quest` | script_only | Unverified | Unverified | Unverified | Unresolved | — |
| The Scatterbrained Sorcerer Quest | `the_scatterbrained_sorcerer_quest` | script_only | Unverified | Unverified | Unverified | Unresolved | — |
| The Secret Library Quest | `the_secret_library_quest` | storyline | Unverified | 24/24 indexed keys | Unverified | Unresolved | `canary:data-otservbr-global/lib/core/quests/catalog/049_the_secret_library.lua:1` |
| The Shattered Isles Quest | `the_shattered_isles_quest` | storyline | Incomplete | 1/1 indexed keys | shattered_isles_journey.rs:69 (passage route) | CODE_BLOCKED | `canary:data-otservbr-global/lib/core/quests/catalog/025_the_shattered_isles.lua:1` |
| The Spirit Will Get You Quest | `the_spirit_will_get_you_quest` | script_only | Unverified | Unverified | Unverified | Unresolved | — |
| The Tainted Souls Quest | `the_tainted_soul` | script_only | Unverified | Unverified | Unverified | Unresolved | `canary:data-otservbr-global/scripts/quests/the_tainted_soul/actions_star_herb.lua:8` |
| The Thieves Guild Quest | `the_thieves_guild_quest` | storyline | Unverified | 5/5 indexed keys | Unverified | Unresolved | `canary:data-otservbr-global/lib/core/quests/catalog/026_the_thieves_guild.lua:1` |
| The Travelling Trader Quest | `the_travelling_trader_quest` | storyline | Unverified | Unverified | questpc8_remaining_routes.rs:18 | Unresolved | `canary:data-otservbr-global/lib/core/quests/catalog/027_the_travelling_trader_quest.lua:1` |
| The Ultimate Challenges | `the_ultimate_challenges` | storyline | Unverified | Unverified | Unverified | Unresolved | `canary:data-otservbr-global/lib/core/quests/catalog/029_the_ultimate_challenges.lua:1` |
| The Way of the Monk Quest | `the_way_of_the_monk_quest` | storyline | Unverified | Unverified | Unverified | Unresolved | `canary:data-otservbr-global/lib/core/quests/catalog/051_the_way_of_the_monk.lua:3` |
| The White Raven Monastery Quest | `the_white_raven_monastery_quest` | storyline | Unverified | 1/1 indexed keys | Unverified | Unresolved | `canary:data-otservbr-global/lib/core/quests/catalog/030_the_white_raven_monastery.lua:1` |
| Their Master's Voice World Change | `their_masters_voice` | script_only | Unverified | Unverified | Unverified | Unresolved | `canary:data-otservbr-global/scripts/quests/their_masters_voice/actions_slime_gobbler.lua:2` |
| Thornfire World Change | `thornfire_world_change` | script_only | Unverified | Unverified | Unverified | Unresolved | — |
| Threatened Dreams Quest | `threatened_dreams_quest` | storyline | Unverified | 2/2 indexed keys | Unverified | Unresolved | `canary:data-otservbr-global/lib/core/quests/catalog/045_threatened_dreams.lua:1` |
| Throwing Star Quest | `throwing_star_quest` | reward_only | Complete | Qualified | Claim Use | Implemented | `canary:data-otservbr-global/startup/tables/chest.lua:1538` |
| Against the Spider Cult Quest / Arito's Task Quest / Into The Bone Pit Quest / Jack to the Future Quest / Loose Ends Quest / Rest in Hallowed Ground Quest / The Exterminator Quest / The Ultimate Booze Quest / Tibia Tales / To Appease the Mighty Quest | `tibia_tales` | storyline | Unverified | Unverified | Unverified | Unresolved | `canary:data-otservbr-global/lib/core/quests/catalog/031_tibia_tales.lua:1` |
| Time Ring Quest | `time_ring_quest` | reward_only | Unverified | 3/3 indexed keys | Unverified | Unresolved | `canary:data-otservbr-global/startup/tables/chest.lua:649` |
| Tinder Box Quest | `tinder_box_quest_chyllfroest` | script_only | Unverified | Unverified | Unverified | Unresolved | `canary:data-otservbr-global/scripts/quests/tinder_box_quest_chyllfroest/actions_reward.lua:3` |
| To Blind the Enemy Quest | `to_blind_the_enemy_quest` | reward_only | Unverified | 4/4 indexed keys | to_blind_the_enemy_journey.rs:48 | Unresolved | `canary:data-otservbr-global/startup/tables/chest.lua:2267` |
| To Outfox a Fox Quest | `to_outfox_a_fox_quest` | reward_only | Unverified | 1/1 indexed keys | Unverified | Unresolved | `canary:data-otservbr-global/startup/tables/chest.lua:2298` |
| Tomes of Knowledge Quest | `tomes_of_knowledge_quest` | reward_only | Complete | Qualified | Claim Use | Implemented | `canary:data-otservbr-global/startup/tables/chest.lua:1075` |
| Too Hot to Handle Quest | `too_hot_to_handle_quest` | script_only | Unverified | Unverified | Unverified | Unresolved | — |
| Tower Defence Quest | `tower_defence_quest` | script_only | Unverified | Unverified | Unverified | Unresolved | `canary:data-otservbr-global/scripts/quests/tower_defence_quest/creaturescripts_goblin_leader_kill.lua:3` |
| Treasure Hunt Quest | `treasure_hunt_quest` | script_only | Unverified | Unverified | Unverified | Unresolved | — |
| Treasure Island Quest | `treasure_island_quest` | script_only | Unverified | Unverified | Unverified | Unresolved | — |
| Triangle Tower Quest | `triangle_tower_quest` | reward_only | Unverified | 1/1 indexed keys | Unverified | Unresolved | — |
| Troll Cave Quest | `troll_cave_quest` | reward_only | Complete | Qualified | Claim Use | Implemented | `canary:data-otservbr-global/startup/tables/chest.lua:581` |
| Troll Sabotage Quest | `troll_sabotage_quest` | script_only | Unverified | Unverified | Unverified | Unresolved | `canary:data-otservbr-global/scripts/quests/troll_sabotage/movements_teleport.lua:60` |
| Tutorial | `tutorial` | script_only | Unverified | Unverified | Unverified | Unresolved | — |
| Twenty Miles Beneath the Sea Quest | `twenty_miles_beneath_the_sea_quest` | script_only | Unverified | Unverified | Unverified | Unresolved | — |
| Unnatural Selection Quest | `unnatural_selection_quest` | storyline | Unverified | Unverified | Unverified | Unresolved | `canary:data-otservbr-global/lib/core/quests/catalog/032_unnatural_selection.lua:1` |
| Vampire Hunter Quest | `vampire_hunter_quest` | reward_only | Unverified | 1/1 indexed keys | Unverified | Unresolved | `canary:data-otservbr-global/startup/tables/chest.lua:2389` |
| Vampire Shield Quest | `vampire_shield_quest` | reward_only | Complete | Qualified | Claim Use | Implemented | `canary:data-otservbr-global/startup/tables/chest.lua:589` |
| Warmaster Outfits Quest | `warmaster_outfits_quest` | script_only | Unverified | Unverified | Unverified | Unresolved | — |
| Waterfall Quest | `waterfall_quest` | reward_only | Unverified | 1/1 indexed keys | Unverified | Unresolved | `canary:data-otservbr-global/startup/tables/chest.lua:2306` |
| Wayfarer Outfits Quest | `wayfarer_outfits_quest` | script_only | Unverified | Unverified | Unverified | Unresolved | — |
| Wedding Ring Quest | `wedding_ring_quest` | reward_only | Unverified | 2/2 indexed keys | Unverified | Unresolved | `canary:data-otservbr-global/startup/tables/chest.lua:611` |
| What a Foolish Quest | `what_a_foolish_quest` | storyline | Unverified | 2/2 indexed keys | Unverified | Unresolved | `canary:data-otservbr-global/lib/core/quests/catalog/033_what_a_foolish_quest.lua:1` |
| Winterlight Solstice | `winterlight_solstice` | script_only | Unverified | Unverified | Unverified | Unresolved | — |
| Within the Tides Quest | `within_the_tides_quest` | script_only | Incomplete | Unverified | Unverified | CODE_BLOCKED | `canary:data-otservbr-global/scripts/quests/marapur/actions_boss_timira_fight.lua:299` |
| Wrath of the Emperor Quest | `wrath_of_the_emperor_quest` | storyline | Unverified | 2/3 indexed keys | Unverified | Unresolved | `canary:data-otservbr-global/lib/core/quests/catalog/034_wrath_of_the_emperor.lua:1` |
| Yalaharian Outfits Quest | `yalaharian_outfits_quest` | script_only | Unverified | Unverified | Unverified | Unresolved | — |

## Replaying scratch output

The donor snapshots are the exact GitHub codeload commit archives. The `old-canary` and `old-crystal` directories use the historical SHAs printed by triage. The scratch coverage command selects a different output path for the existing generator. The qualifier still uses the committed ledger.

```bash
export PYTHONDONTWRITEBYTECODE=1
PYTHONPATH=tools/content-schema/quest-authoring python3 -c 'from pathlib import Path; import sys, quest_callback_coverage as c; c.OUTPUT=Path("/tmp/oteryn-quest-audit/coverage.json"); sys.argv[1:]=["--canary","/tmp/oteryn-quest-audit/canary","--crystal","/tmp/oteryn-quest-audit/crystal"]; c.main()'
PYTHONPATH=tools/content-schema/quest-authoring python3 -c 'import sys; from pathlib import Path; import check_quest_claim_qualification as c; c.validate.__defaults__=(c.LEDGER,Path("/tmp/oteryn-quest-audit/coverage.json"),c.ROOT); sys.exit(c.main(["--check"]))'
PYTHONDONTWRITEBYTECODE=1 PYTHONPATH=tools/content-schema/quest-authoring python3 -c 'import json; from pathlib import Path; import quest_native_binding_preflight as p; r=p.collect(Path.cwd()); Path("/tmp/oteryn-quest-audit/preflight.json").write_bytes(p.serialize(r)); print(json.dumps(r["summary"], sort_keys=True))'
```

The following scratch files reproduce the report joins and sampling. The region probes use the repository B3 and OTBM readers directly.

<details>
<summary>decisions.json</summary>

```json
{
  "excluded": {
    "oteryn:quest.authored.the_great_expedition": "15.32 in completion matrix",
    "oteryn:quest.newhaven_legion_helmet_quest": "Dawnport source UID, renamed Newhaven"
  },
  "pinned_witnesses": {
    "oteryn:quest.a_pirates_tail": [
      "crystal:data-global/scripts/quests/a_pirates_tail_quest/actions_cheesy_key.lua:127"
    ],
    "oteryn:quest.bigfoot_s_burden_quest": [
      "crystal:data-global/scripts/quests/bigfoot_burden/movements_gnomebase_teleport.lua:18"
    ],
    "oteryn:quest.primal_ordeal_quest": [
      "crystal:data-global/scripts/quests/primal_ordeal_quest/ore_wagons_gnoproma.lua:11"
    ],
    "oteryn:quest.within_the_tides_quest": [
      "crystal:data-global/scripts/quests/marapur/movements_ramp_to_north-temple.lua:16"
    ],
    "oteryn:quest.the_shattered_isles_quest": [
      "crystal:data-global/scripts/quests/the_shattered_isles_quest/movement_energy_barrier.lua:8"
    ]
  },
  "verdicts": {
    "oteryn:quest.a_pirates_tail": "CODE_BLOCKED",
    "oteryn:quest.bigfoot_s_burden_quest": "REAL",
    "oteryn:quest.primal_ordeal_quest": "REAL",
    "oteryn:quest.within_the_tides_quest": "CODE_BLOCKED",
    "oteryn:quest.the_shattered_isles_quest": "CODE_BLOCKED"
  },
  "journeys": {
    "oteryn:quest.desert_dungeon_quest": "desert_earned_route.rs:5",
    "oteryn:quest.the_annihilator_quest": "annihilator_route.rs:17"
  },
  "journey_present": {
    "oteryn:quest.alawar_s_vault_quest": "alawars_vault_journey.rs:8",
    "oteryn:quest.an_interest_in_botany_quest": "an_interest_in_botany_journey.rs:83",
    "oteryn:quest.koshei_the_deathless_quest": "koshei_the_deathless_journey.rs:8",
    "oteryn:quest.serpentine_tower_quest": "serpentine_tower_journey.rs:4",
    "oteryn:quest.the_ape_city_quest": "ape_city_journey.rs:85",
    "oteryn:quest.the_djinn_war_efreet_faction": "questl2_djinn.rs:36",
    "oteryn:quest.the_djinn_war_marid_faction": "questl2_djinn.rs:48",
    "oteryn:quest.the_new_frontier_quest": "new_frontier_journey.rs:21",
    "oteryn:quest.the_paradox_tower_quest": "paradox_tower_journey.rs:7",
    "oteryn:quest.the_travelling_trader_quest": "questpc8_remaining_routes.rs:18",
    "oteryn:quest.thais_lighthouse_quest": "thais_lighthouse_journey.rs:63",
    "oteryn:quest.to_blind_the_enemy_quest": "to_blind_the_enemy_journey.rs:48",
    "oteryn:quest.grave_danger_quest": "questpc7_grave.rs:6",
    "oteryn:quest.hero_of_rathleton_quest": "questpc7_hero.rs:6",
    "oteryn:quest.hydra_egg_quest": "questpc7_hydra.rs:8",
    "oteryn:quest.killing_in_the_name_of_quest": "grizzly_npc/questpc8_campaign.rs:11",
    "oteryn:quest.the_shattered_isles_quest": "shattered_isles_journey.rs:69 (passage route)"
  }
}
```

</details>

<details>
<summary>ledger.py</summary>

```python
from collections import Counter, defaultdict
from functools import cache
from pathlib import Path
import hashlib
import json

from quest_completion_matrix import load_definitions

root = Path.cwd()
scratch = Path('/tmp/oteryn-quest-audit')
samples = Path('tools/content-schema/quest-authoring/samples')
def read(path):
    return json.loads(path.read_text())

definitions = load_definitions(root)[1]
preflight = {r['quest']: r for r in read(scratch / 'preflight.json')['records']}
matrix = read(samples / 'completion-matrix/all373.json')['records']
coverage = read(scratch / 'coverage.json')['quests']
claims = {r['claim']: r for group in coverage for r in group['chests']}
declarations = read(scratch / 'donor/inventory.json')['quest_log_declarations']
crosswalk = read(samples / 'binding_packets/source/crosswalk.json')['quests']
notes = read(scratch / 'decisions.json')
donor = defaultdict(set)
names = defaultdict(list)
for row in matrix:
    for entry in row['canonical']:
        names[entry['key']].append(row['wiki_title'])

@cache
def blob(server, relative):
    if server not in ('canary', 'crystalserver'):
        return None
    path = scratch / ('crystal' if server == 'crystalserver' else server) / relative
    if not path.is_file():
        return None
    raw = path.read_bytes()
    return hashlib.sha1(f'blob {len(raw)}\0'.encode() + raw).hexdigest()

def exact(key, witness, line):
    server, path = witness['source'], witness['path']
    if key and blob(server, path) == witness['blob_sha1']:
        donor[key].add(f"{server}:{path}:{line}")

for row in declarations:
    p = row['provenance']
    exact(row['canonical_quest_key'], p, p['line'])
for row in crosswalk:
    for trigger in row['trigger_bindings']:
        for p in trigger['sources']:
            exact(row['quest_key'], p, p['callback_line'])

def cited(row):
    return sorted({s['citation'] for p in row['placements'] for s in p['sources']
                   if s.get('reward_matches_current_source') or s.get('accepted_override')})

excluded = {'oteryn:quest.dawnport_quest': 'Dawnport'}
for path in sorted(Path('qlane-meta').glob('*/QUEST-STATUS.json')):
    doc = read(path)
    items = doc if isinstance(doc, list) else doc.get('quests', [])
    for row in items:
        if isinstance(row, dict) and isinstance(row.get('blocker'), dict) and row['blocker'].get('owner') == 'W14 owner exclusion':
            excluded[row['canonical']] = 'W14'
excluded.update(notes['excluded'])
results = []
for d in sorted(definitions, key=lambda d: d['identity']['key']):
    key = d['identity']['key']
    p = preflight[key]
    ids = {claim['key'] for claim in d.get('claims', []) if claim['family'] == 'RewardClaim'}
    chest_rows = [claims[k] for k in sorted(ids & claims.keys())]
    for row in chest_rows:
        donor[key].update(cited(row))
    donor[key].update(notes['pinned_witnesses'].get(key, []))
    qualified = sum(row['status'] == 'dispatch_pg_qualified' for row in chest_rows)
    is_chest_only = (d.get('kind') == 'reward_only' and d.get('shown_in_quest_log') is False
                     and not (d.get('source_refs') or {}).get('gates')
                     and set(d.get('reported_source_readiness', {}).get('features', []))
                     == {'reward_claim', 'trigger_use'})
    strict = bool(ids) and is_chest_only and qualified == len(ids) and all(cited(r) for r in chest_rows)
    journey = notes['journeys'].get(key)
    status = ('OUT_OF_SCOPE' if key in excluded else notes['verdicts'].get(key) or
              ('Implemented' if strict or (journey and donor[key]) else 'Unresolved'))
    result = dict(key=key, name=' / '.join(names[key]) or d['display_name'],
                  data=d['kind'], status=status, donor=min(donor[key],default=''),
                  callbacks='Complete' if status == 'Implemented' else (
                      'Incomplete' if status in ('REAL','CODE_BLOCKED') else 'Unverified'),
                  reward=('Qualified' if status == 'Implemented' else
                          (f'{qualified}/{len(ids)} indexed keys' if ids else 'Unverified')),
                  journey=journey or notes['journey_present'].get(key) or ('Claim Use' if strict else 'Unverified'),
                  binding=f"{p['native_dispatch_binding_count']}/{p['plan_stage_count']}",
                  exclusion=excluded.get(key,''))
    results.append(result)
counts = Counter(r['status'] for r in results)
print(json.dumps({'canonical_definitions': len(results), 'catalogue_titles':len(matrix),
                  'current_pin_positive_in_scope':sum(bool(r['donor']) and r['status']!='OUT_OF_SCOPE' for r in results),
                  'confirmed_status_counts':dict(sorted(counts.items()))}, sort_keys=True))
(scratch / 'ledger.json').write_text(json.dumps(results, ensure_ascii=False, indent=2))
```

</details>

<details>
<summary>sample.py</summary>

```python
from pathlib import Path
import json
import random
import re

paths = sorted(Path('content/quests/world-callbacks-held').glob('*.json')) + sorted(Path('tools/content-schema/quest-authoring/batch3_c/held-world').glob('*.json'))
rows = {row['key']: (str(path), row) for path in paths for row in json.loads(path.read_text())['callbacks']}
rng = random.Random('c942431e12ecf46eda1b2dbd79df1d809b09b321')
selected = rng.sample(sorted(rows), 10)
out = {key: rows[key] for key in selected}
Path('/tmp/oteryn-quest-audit/sample.json').write_text(json.dumps(out))
for key, (path, row) in out.items():
    print(key, row['selector'], row['sources'][0], path)
print('held callback candidates:',len(rows),'sample:',len(selected))
```

</details>

<details>
<summary>trace_selectors.py</summary>

```python
from pathlib import Path
import collections
import hashlib
import json
import world_region_codec as codec

root = Path('content/world/placements')
index = json.loads((root / 'index.json').read_text())
ids = {'unique': {*range(3091, 3103), 1018, 1019, 14092}, 'action': {24872, 40029, 50091, 50092, 50093, 50111, 47501, 47502}}
coordinates = {(33734, 31273, 7), (33613, 32759, 9), (33074, 31170, 8)}
sample = json.loads(Path('/tmp/oteryn-quest-audit/sample.json').read_text())
for _, row in sample.values():
    selector = row['selector']
    if selector.get('position'):
        pos = selector['position']
        coordinates.add((pos['x'], pos['y'], -pos['floor']))
    for n, field in ((4, 'action'), (5, 'unique')):
        if selector.get(field):
            ids[n if 'otbm_reader' in globals() else field].add(selector[field])
hits = collections.defaultdict(list)
for entry in index['regions']:
    data = Path(entry['path']).read_bytes()
    assert hashlib.sha256(data).hexdigest() == entry['sha256']
    z, _, _, sectors = codec.decode_region(data)
    for _, tiles in sectors:
        for x, y, _, _, _, items in tiles:
            pos = (x, y, z)
            for palette, depth, attrs in items:
                attrs = attrs or {}
                for field, selectors in ids.items():
                    if attrs.get(field) in selectors:
                        hits[(field, attrs[field])].append((depth, pos, index['palette'][palette]['source_item_id']))
                if pos in coordinates and depth == 0:
                    hits[pos].append((index['palette'][palette]['source_item_id'], attrs))
for field, selectors in ids.items():
    for selector in sorted(selectors):
        print(field, selector, hits[(field, selector)])
for pos in sorted(coordinates):
    print(pos, hits[pos])
print('verified indexed World regions:',len(index['regions']))
```

</details>

<details>
<summary>trace_donor_selectors.py</summary>

```python
from pathlib import Path
import collections
import hashlib
import json
import otbm_reader

path = Path('/tmp/oteryn-quest-audit/crystal/data-global/world/world.otbm')
ids = {5: {*range(3091, 3103), 1018, 1019, 14092}, 4: {24872, 40029, 50091, 50092, 50093, 50111, 47501, 47502}}
coordinates = {(33734, 31273, 7), (33613, 32759, 9), (33074, 31170, 8)}
sample = json.loads(Path('/tmp/oteryn-quest-audit/sample.json').read_text())
for _, row in sample.values():
    selector = row['selector']
    if selector.get('position'):
        pos = selector['position']
        coordinates.add((pos['x'], pos['y'], -pos['floor']))
    for n, field in ((4, 'action'), (5, 'unique')):
        if selector.get(field):
            ids[n if 'otbm_reader' in globals() else field].add(selector[field])
hits = collections.defaultdict(list)
def tile(x, y, z, flags, house, zones, items):
    for item, depth, attrs in items:
        for field, selectors in ids.items():
            if attrs.get(field) in selectors:
                hits[(field, attrs[field])].append((depth, (x, y, z), item))
    if (x, y, z) in coordinates:
        hits[(x, y, z)].extend(items)
data = path.read_bytes()
facts = otbm_reader.read_tiles(data, tile)
for field, selectors in ids.items():
    for selector in sorted(selectors):
        print(field, selector, hits[(field, selector)])
for pos in sorted(coordinates):
    print(pos, hits[pos])
print('Crystal World SHA256 and decoded tiles:',hashlib.sha256(data).hexdigest(),facts.tiles)
```

</details>
