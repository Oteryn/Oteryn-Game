# Server gaps, batch 5

Codex Cloud claims from the content fix runs, not traced by a person. Already listed ones (batches 1-4) may repeat with better line numbers.


### a_pirates_tail
- 04 Pied Piper | SERVER · D:1 — [Fandom](https://tibia.fandom.com/wiki/Pied_Piper) requires 5,000 points. No active raid-point producer.
- 23 Outfit | DONE · K:1 — added 100 trust per damaging player per victory, F Ratmiral. SERVER for moving outfit to report, existing immediate grant required by `source_deaths_tests.rs:318` and the Rascoohan journey test.

### afflicted_outfits_quest
- **SERVER — Belongings of a Deceased.** `crates/gameplay/items/src/reward_bag.rs:224` requires nonempty rewards. Crystal `random_items.lua:18,209–218` consumes the bag even on an empty draw. Faithful implementation requires Rust.

### behemoth_quest
- **SERVER — Cyclops Smiths.** `content/world/spawns/spawns-46000-47999.json:1`, record 102, matches Crystal `world-monster.xml:166332–166343` with four Smiths. Fandom specifies two without identifying their positions. The map generator `tools/world-bundle-compiler/convert_spawns.py:861–886` requires an authorized spawn correction. No coordinates guessed.

### between_the_lines_quest
- 3. **SERVER — Academy pages and castle.** Pages 50979–50981 lack native item definitions. Item admission requires the shared generation pipeline, `tools/content-migration/quest_reward_item_semantics.py:293`. Exact academy door binding remains unresolved.
- 5. **SERVER — Remaining vocation objectives.** Missing native preparation items and vocation-specific progression gates. `world_callbacks/effects.rs:1864`, `native_kills.rs:101`. Candle damage cannot express Fandom’s 44.15% with `world_callbacks/harm.rs:49`.
- 9. **SERVER — Bookmark, painting tools and shortcuts.** Missing native bookmark, pen and torch items. Same-quest completion prerequisites are rejected by `world_callbacks/completed_quests.rs:14`. Quill currently requires the academy assignment and physical Chapter I contact, without the missing bookmark stage.
- 11. **SERVER — Final rewards.** Painting parts 51749–51750 lack native definitions. No earned rescue transition exists to authorize Wyrdin’s outfit, achievement and completion grant.

### bigfoot_s_burden_quest
- **SERVER — Pig expiry.** `items-05000-05499.json:1` already defines 3,600,000 ms. `reward_claim_mint/quest.rs:1077` restricts expiry scheduling to another item. NPC grants, purchases and feeding-progress reset need server support. [Fandom — Mushroom Digger](https://tibia.fandom.com/wiki/Bigfoot%27s_Burden_Quest/Spoiler#Mushroom_Digger).

### blood_brothers_quest
- SERVER — Random Armenius outcomes and basement monster spawn require NPC execution support. `npc_rules.rs:221–310`. Crystal `armenius.lua:87–104`.
- SERVER — Arthei's ten-minute encounter timeout remains unsupported for this deployment. `questpc7-world-callbacks.json:1740`, `world_callbacks/effects.rs:3213–3235`. Fandom Mission 10.

### bloody_tusks_quest
- **SERVER** — Remaining objectives require rotation and damage credit, Behemoth luring, ritual defence and phased boss mechanics. `quest/world_callbacks.rs:145–151` and `connection/authority/composed.rs:1819–1861`. Fandom spoiler.

### bored_mini_world_change
- **SERVER** — Event announcements. `crates/gameplay/world-change/src/announcements.rs:11–24,40–53` excludes `bored` from eligible announcement keys. Source: [Tibia Fandom](https://tibia.fandom.com/index.php?curid=76211&oldid=1135336).

### brotherhood_outfits_quest
- **SERVER** — Existing-output reuse and restart recovery remain exclusive to 3047. `quest_callbacks/scene.rs:334` and `quest_world_callback/paid_projection.rs:190`.

### chayenne_realm
- **SERVER — Dragon spawn.** `content/world/spawns/spawns-04000-05999.json:1` still contains seven dragons on floor 6. [Fandom](https://tibia.fandom.com/wiki/Realm_of_Dreams_Quest/Spoiler) specifies eight but provides no eighth spawn position. Requires map repair.

### child_of_destiny_quest
- Party Skeleton spawns | **SERVER** — map placement required. No verified spawn coordinates or respawn interval. | `content/world/spawns/index.json:1`; Crystal `201189f8` world-monster.xml; [Fandom](https://tibia.fandom.com/wiki/Festival_of_Initiates)

### children_of_the_revolution_quest
- **SERVER — Zalamon door UID 3170.** `crates/gameplay/dispatch-core/src/gameplay_transport/quest_callbacks.rs:796` requires a matching placement. All 1,212 world regions lack UID 3170. Crystal `201189f8`, `actions_zalamon_door.lua:6–17`, specifies the progression gates and transformation 9874→9875, but its map also lacks that UID. A reliable door binding requires map work.

### citizen_of_issavi_outfits_quest
- **SERVER — Mirror investigation.** `crates/gameplay/quests/src/quest/world_callbacks/effects.rs:2059–2099` cannot combine a carried mirror transformation with shrine position and equipped Ivory Mask requirements. Fandom requires these conditions. Phase 3→4 remains blocked, preventing completion.

### cradle_of_monsters
- Requirements | **DONE** Level 250 and Premium, N:164–167. **SERVER** Hungry New World progression absent from `quest-state.json:1`. Fandom Requirements.
- Cormaya and Ysbasra | **DONE** Dialogue and passage acceptance, O:83–181, N:137–168. **SERVER** Tent teleport and NPC placement missing, P. Fandom Access to Ingol.
- Hawkhurst | **SERVER** `crystal-helpers.json:112–123` remains unrestricted because Ysbasra is unplaced. Enforcing authorization now would block travel. Crystal `hawkhurst.lua:60–62`, Fandom Access.
- Vasko | **DONE** Mission and hand-in of one mushroom pie and ten Bug Meat, O:44–81, N:91–135. **SERVER** Placement and laboratory door remain unbound, P. Fandom M1.
- Rhindeers | **DONE** Prior kills, party credit, 100-kill cap and Avan report, `native-death-bindings/cradle-of-monsters.json:6–26`, N:51–89. **SERVER** Avan placement and preceding trial gate remain missing. Fandom M3.
- Research | **SERVER** Missing Aletta placement, research targets and admitted research items. `qready1_cradle.rs:63–74`, P. Fandom M5.
- Kaya | **SERVER** Missing Ivora placement, Letter (Ingol) 40518 and Krailos progression. `spell-native-profiles.json:1`, P. Fandom M7.
- Ingredients | **KEPT** Existing atomic brewing recipe, `qready1-crafts.json:66–134`, documented in `build_qready1_cradle_items.py:3–5`. **SERVER** Gathering targets, tools and flask cooldown remain unsupported, `qready1_cradle.rs:63–74`. Fandom M9.
- Five jars | **NO SOURCE** Fandom M9 identifies three landmarks without five exact target identifiers. **SERVER** Geoffray placement and final report remain unavailable, P.

### cults_of_tibia_quest
- SERVER | Five-minute amulet expiry — `durability/worn_item_exchange.rs:69–84` cannot establish the instance deadline. Fandom *Glowing Rubbish Amulet*.
- SERVER | Sandking corpse healing — `world_callbacks/boss_room.rs:229,639`. Missing corpse-specific identification and consumption on the triggering tile. Fandom specifies 7,500 HP. Crystal `movements_sandking.lua:3–16`.

### dark_trails_quest
- SERVER | Corpse-room ground 20658 remains unadmitted in `dark_trails_world_bindings.rs:143–144`. Requires map admission. Crystal `actions_corpse.lua:3–6`.
- SERVER | Hideout access remains unguarded in `dark-trails.json:601`. `dark_trails.rs:230–235` lacks the external alternative-task condition. Fandom Shargon mission and Crystal `terrence.lua:65–69`.

### deeplings_worldchange
- **SERVER — Mining, chest and ramp.** `actions_crystal.lua:4–21`, `actions_coral.lua:4–21`, `actions_questfirst.lua:4–13` and `actions_boxramp.lua:4–13` require map bindings absent from the retained placements. Crystal 13 remains unreachable.

### desert_dungeon_quest
- Three keyed doors | **SERVER** — `crates/gameplay/world/src/map/door.rs:542` — map placements lack required action bindings for 4009, 4022 and 4023. Fandom key pages confirm their uses.
- Adrenius payment failure | **SERVER** — `crates/gameplay/quests/src/quest/reward_callbacks.rs:2818` — missing failure-side Soulfire damage mechanic. [Fandom](https://tibia.fandom.com/wiki/Adrenius)

### draccoon_herald_outfits_quest
- Separate quest completion | **SERVER** — `durability/quest_state/storage.rs:687–701,1043–1046`. Cosmetic entitlement projection remains specific to Crystal Warlord. Herald needs equivalent progression and completion support. [Fandom source](https://tibia.fandom.com/wiki/Draccoon_Herald_Outfits_Quest/Spoiler).
- Published world digest | **SERVER** — `support/qc_pinned_world.rs:53–54`. World placements changed after the last published pin. Coordinator refresh remains necessary. Pins untouched.

### dragon_corpse_quest
- **SERVER — coverage registration:** `support/quest_journey_coverage/allowlist.tsv:90` still marks the quest uncovered. The continuous test exists at `classic_quest_native.rs:25`, with its journey at `support/classic_quest_native_fixtures.rs:2233–2353`. Correcting registration requires the excluded coverage files, as shown in `support/quest_journey_coverage_fixtures.rs:8–9,49–50`. No gameplay JSON is missing.

### dragon_slayer_outfits_quest
- **SERVER — Both addons.** `crates/gameplay/quests/src/quest/reward_callbacks.rs:518–525` supports Drome points, titles and achievements but lacks the required lifetime Bestiary kill-count predicate.

### elemental_spheres_quest
- **SERVER — Fifth altar and encounter.** `entities/src/carrier/elemental_boss_spawns.rs:6`, `2605_elemental_altar_arrival.sql:7–11`. Four-altar limit and missing Spirit registration prevent summoning.

### emperor_s_cookies_quest
- **SERVER** — `crates/gameplay/world/src/map/facts/source_bindings.rs:66` still loads the generated door bindings from `tools/content-schema/world-authoring/samples/quest-key-door-bindings.json:226,310`. Moving them under `content/**` requires changing the Rust reader. Source: Crystal `201189f8`, `door_key.lua:120–129`.

### factions
- **SERVER** — Level-30 entrance requires map action `1030`, absent from `content/world/placements/region-z06-x129-y127.b3`. Server support exists at `crates/gameplay/world/src/map/facts/assembly.rs:358–360`. Source: Fandom Marid and Efreet faction spoilers.

### feaster_of_souls_quest
- **SERVER** Ghostly Water requires map correction. Fandom’s `(31977,32305,-8)` lacks item 32613 in `region-z08-x124-y126.b3`.
- **SERVER** The Thaian lacks placement in `npc-placements/placements-01000-01201.json:1`. Fandom locates his tavern north of the mountain.
- **SERVER** Prospectre requires a bound encounter under `source_deaths.rs:444–460`. Source Fandom, Defeat the Thaian.
- **SERVER** Beyonder remains early in `native-death-bindings/q115-feaster.json:124` and `prepare-death-rewards.json:53`. The achievement is mandatory in `prepare_death_reward.rs:20`. Crystal `creaturescripts_pale_worm_death.lua:19` differs from Fandom’s final report.

### fiend_slayer_outfits_quest
- **SERVER** — Both addon rules remain outside `content/**`. `crates/gameplay/items/src/item_cosmetics.rs:105,129` embeds and hashes the shared generated catalogue. Relocation requires changing the Rust reader and generator at `tools/content-schema/quest-authoring/qengine_rewards.py:5571`. Source: Crystal `201189f8`, `data/scripts/actions/items/usable_outfit_items.lua:43–44`.

### fire_axe_quest
- Pick and gate selectors outside content | **SERVER** — `crates/gameplay/world/src/map/facts/source_bindings.rs:65–67` embeds the external JSON. Moving it requires Rust. Crystal `tile_pick.lua:12`, `door_level.lua:136`.

### fire_fighter_outfits_quest
- **SERVER** — Addon catalogue relocation requires changing the embedded paths in `crates/gameplay/items/src/item_cosmetics.rs:105,129` and generator output at `tools/content-schema/quest-authoring/qengine_rewards.py:5571`. Both addon rules already exist at `item-cosmetic-actions-native.json:5115–5170`, sourced from Crystal `201189f8` `usable_outfit_items.lua:38–39`. No JSON-only relocation is executable.

### flower_month
- HELD catalogue status | SERVER | `owner-catalogue.json:495` — corrected obsolete reason. `world-change/src/owner.rs:331–332` still returns false despite authorized raids documented in `WPKG-CONTRACT-NOTES.md:990–997`.
- June-only exchange | SERVER | `dispatch-core/.../reward_callbacks.rs:180` lacks a calendar guard. Rosemarie also appears in April through `owner-catalogue.json:1595`. Fandom specifies June.

### hand_of_the_inquisition_outfits_quest
- **SERVER** — `crates/gameplay/items/src/item_cosmetics.rs:105,129` still embeds the shared catalogue outside `content/**`. Relocation requires changing both Rust paths. Existing addon rules at `tools/content-schema/native-gameplay/item-cosmetic-actions-native.json:4094–4144` match Crystal `201189f8`, `usable_outfit_items.lua:18–19`.

### insectoid_outfits_quest
- **SERVER** — `shared_world_progress.rs:982–995` contains a conflicting test expecting empty Kollos achievements. Left unchanged under your Rust restriction.

### kazordoon_ore_wagons
- **SERVER** — The active-ticket guard prevents renewal, but the offer matcher cannot emit Crystal’s specific already-valid response on an elapsed-time failure. `dispatch-core/.../offer_match.rs:141–147`, `dispatch-npc/.../reward_callbacks.rs:984–1003`. Source: `gewen.lua:68–70`.

### kilmaresh_quest
- Mind mirrors | SERVER — W:11250,11285. Missing map bindings for UIDs 57505/57506. Crystal `6-mind-travel.lua:42–75`.
- Masks and doors | KEPT — `quest_door_bindings.py:197`, D25 per-mask gates. SERVER — `items-18500-18999.json:1`, Ivory Mask unavailable and Ankh binding absent. Fandom One Last Favor.
- Ingredients | DONE — Q:880, R:52,96, four lists, deliveries, scissors and honey. SERVER — `per_use_reward.rs:20–46`, reusable harvesting and pick recharge. NO SOURCE for exact peeler crate. Fandom The Ingredients.
- Pilgrimage | DONE — W:11122,11165,11320 and Q:1802, omens and Cordon. SERVER — optional empty-ring basin reward. Crystal `actions_basin.lua:3–14`, Fandom.
- Tortoise and lyre | ALREADY DONE — `loot-01000-01360.json:1`, tortoise loot. DONE — Q:2131,2275,2358, permission and submissions. SERVER — missing lyre UID 57529. Crystal `actions_lyre.lua:3–14`.
- Ninev | DONE — N:116–231, request, waterproof mixture and figurine. SERVER — `reward_callbacks.rs:1044–1073`, reusable live sheep shearing. NO SOURCE for exact balm container. Fandom A Shark in Need.
- Oracle | DONE — N:29–115 and R:5, Taya, Narsai and frame. SERVER — `items-21500-21999.json:1`, gem and Eye cannot materialize. Fandom Aspiring Oracle.
- Sacrifices and Enusat | SERVER — `items-21500-21999.json:1`, equipped Eye unavailable, blocking sacrifices and Mosaic progression. Fandom Offer Sacrifices.
- Wanted | KEPT — `shared-reward-callbacks.json:247–253`, approved read-only s21. SERVER — ritual and solo victory credit remain unresolved. Fandom Wanted.
- Shortcuts | SERVER — `quests-00100-00199.json:1`, all-missions completion gate unavailable. Fandom Shortcuts.
- Regalia | DONE — Q:2460, four-piece exchange for 31576. Crystal `yonan.lua:198–207`. SERVER — completion remains unavailable. Fandom Sun and Sea requires the first five missions.

### kingsday_mini_world_change
- **SERVER** — `crates/gameplay/durability/src/durability/quest_state/writer.rs:1643–1659` still rejects the Kingsday reward write. Loyal Subject remains unavailable until server support is added.

### kissing_a_pig_quest
- **SERVER — Grothmok access.** `content/quests/authored-bindings/kissing_a_pig_journey.json:1269` consumes five picks. The sealed door at `(32441,31912,12)` lacks a map action, as recorded in `tools/content-schema/world-authoring/samples/quest-door-coverage.json:233`. `crates/gameplay/world/src/map/facts/assembly.rs:387` excludes it from usable doors. A map change is required. Source — [Fandom Grothmok Tunnel](https://tibia.fandom.com/wiki/Grothmok_Tunnel).

### krailos_quest
- Grubokk | **SERVER / NO SOURCE** — `W:93,265`, `N:655`. Key, conveyors, wells, mills, reward and replay authored. Flood escape event missing. Hammer, pliers and salt extraction probabilities unspecified. F, Survival of the Strongest.
- Nibble | **SERVER / NO SOURCE** — `N:712,1261,1809`. Frog hand-in, ten repairs, breaking pliers and rewards authored. Frog spawn odds unspecified. Password assignment, exile doors and weapon delivery remain blocked. F, Revolt of the Goblins.
- Vuzrog’s meal | **SERVER** — `N:906`, `W:47`. Start and beer authored. `reward_callbacks.rs:80,2758–2765` restricts fluid hand-ins, blocking five juices, repeat rewards and Ogre Chef. F, The Chieftain’s Menu.
- Ghorza | **SERVER** — `N:609,786,1517`. Gourd, paint, blessings, trap, runes and pendant authored. Sleeping hyaena 22664 missing from map placements, `content/world/placements/index.json:1`. F, The Great Hunger.
- Thunder Tusk | **SERVER** — `N:1760`, `kill-counters/r4_krailos.json:5,15`. First-meal gate and combined 200 kills authored. Vocation-dependent grant unavailable in `reward_callbacks.rs:610–777`. F, The Thunder Tusk Clan.

### liquid_black_quest
- **SERVER** — Five-heart reward room. `crates/gameplay/quests/src/quest/shared_world_progress.rs:442,541` resets personal progress and lacks eligibility tracking. Ten platinum and three random hoards remain unbound. Draw probabilities also lack a certain source. Sources: Crystal `actions_questfirst.lua:4–7` and [Fandom, Heart rewards](https://tibia.fandom.com/wiki/Liquid_Black_Quest/Spoiler#Heart_of_the_Sea_(rewards)).

### longsword_quest
- **SERVER — Map owner:** `region-z08-x127-y124.b3` at `(32657,31965,8)` retains locked door 6251 without a key action. `content/movement/doors.json:237`, `world/src/map/door.rs:481,542`. [Fandom](https://tibia.fandom.com/wiki/Longsword_Quest/Spoiler) requires southward passage. Crystal `doors.lua:34` confirms the lock, while `door_key.lua:242–250` supplies no key for this location. Map correction required.

### newhaven_legion_helmet_quest
- Both completed missions | SERVER | `actor_admission.rs:23–44` accepts quest prerequisites. `tutorial_viola.rs:131–154` stores Viola separately. A combined mission gate is needed. [Fandom](https://tibia.fandom.com/wiki/Newhaven_Legion_Helmet_Quest/Spoiler)
- Eastern Poison Gas passage | SERVER | `content/world/placements/region-z05-x127-y126.b3` lacks the upper cave route. Map work required. Fandom, Method.
- Dead Human reward | SERVER | `content/quests/missions/completion-binding-plan.json:1` identifies helmet 3374 ×1 but has no delivery binding. Requires a mapped corpse. Fandom, Method.
- Rope spot | SERVER | `terrain-06000-06499.json:1` and `floor/rope.rs:227`. Verified blocking 26998 at `(32580,32445,6)` and blocked upper destination. Fandom coordinates `127.68/126.189/6`.

### newhaven_quest
- **SERVER** — Unified completion and automatic Welcome and Lost Wisdom entries still require projection of tutorial and Viola state into quest tracks. `quest/log.rs:557–602`, `tutorial_viola.rs:134–154`. [Fandom](https://tibia.fandom.com/wiki/Newhaven_Quest/Spoiler).
- **SERVER** — `support/qc_pinned_world.rs:54` still requires matching published world bytes. World inputs and pin remain unchanged since the audited mismatch following `3ddfe001b`. Pin refresh is outside scope.

### nightmare_isles_mini_world_change
- **SERVER — Teddy access.** `completion_sets.rs:35–38` permits the reward before completing the hunt. Fandom’s [Nightmare Teddy Quest](https://tibia.fandom.com/wiki/Nightmare_Teddy_Quest/Spoiler) additionally requires participation in six distinct Terrorsleep kills. The existing claim mechanism cannot enforce that prerequisite.

### nightmare_outfits_quest
- Tower portals 3048–3053 | **SERVER** | `world_callbacks.rs:109,3168` and `quest/mod.rs:1004` restrict alternative-order access to three rank-4 portals. Crystal `movement_tower.lua:2–7,26` requires either order at ranks 1–2.

### no_rest_for_the_wicked_quest
- SERVER | Ortelio rescue and vision route require missing map placements and ward completion. `no-rest-for-the-wicked.json:151–186` currently ends at the tower assignment. Fandom *The key person* and *Vision of the Past*.
- SERVER | Lai’s subsequent reports require a verified rescue and vision completion. `crates/gameplay/quests/src/quest/npc_rules.rs:587–604`.

### nomads_land_quest
- World digest mismatch | **SERVER** — `qc_pinned_world.rs:54` rejects the changed world against `content/world/pins/oteryn.json:3`. Commit `3ddfe001b` explicitly records pending pin regeneration. Pins untouched.

### outlaw_camp_power
- **SERVER** — Full Fandom cave traversal requires map routing changes beyond the existing entrance teleport at `outlaw_camp_journey.json:97–101`.

### poltergeist_outfits_quest
- **SERVER** — `quests-00100-00199.json:1` retains `WAITING_IMPLEMENTATION`. The native outfit grant lacks executable campaign prerequisites. Fandom, Poltergeist Outfits Quest.
- **SERVER** — `world-callbacks/q115-feaster.json:1268` lacks the Burial Shroud requirement because its crafting route needs missing map content. Fandom, Making a Burial Shroud.
- **SERVER** — `questpc7-programmes.json:1482` cannot continue through The Thaian’s remaining missions without his NPC placement and encounter support. Fandom, The Thaian.
- **SERVER** — `prepare-death-rewards.json:53` still awards Beyonder independently on death. `prepare_death_reward.rs:20` requires an achievement and `source_deaths.rs:146` grants it unconditionally. Crystal `creaturescripts_pale_worm_death.lua:19`.

### power_bolts_quest
- **SERVER — Two Handed Sword.** The map lacks the quest bones (4024). `crates/gameplay/content/src/content/world_reward_claims.rs:1308–1328` requires an existing matching placement. Source: [Fandom spoiler](https://tibia.fandom.com/wiki/Power_Bolts_Quest/Spoiler).
- **SERVER — Six Throwing Stars and one Talon.** Both ground placements are absent. `crates/gameplay/world/src/map/daily.rs:118–135` restricts daily items to Ice Flowers. Fandom confirms quantities and directions, but provides no exact tiles. Source: [Fandom spoiler](https://tibia.fandom.com/wiki/Power_Bolts_Quest/Spoiler).

### present_quest
- **SERVER** — Seymour’s “Only nonsense on your mind, eh?” remains missing. `crates/gameplay/npc/src/npc_talk/ordinary.rs:85-93` lacks a greeting-specific fallback. The alternative NPC rule engine requires a progress track at `crates/gameplay/quests/src/quest/npc_rules.rs:972-975`. Present Quest has no suitable active track. Source: Crystal `seymour.lua:64-67` and Fandom Present Quest/Spoiler.

### primal_ordeal_quest
- Candy Lure | **SERVER** `crates/gameplay/content/src/content/reference_playable.rs:1787` and `durability/src/durability/npc_trade.rs:139` — item 39536 cannot enter inventory or start its purchase timer. [Fandom specifies 50 gold and two hours](https://tibia.fandom.com/wiki/Candy_Lure).
- Naga prerequisite | **SERVER** `crates/gameplay/quests/src/quest/reward_callbacks.rs:709` supports completed-quest checks, but the preceding Heat completion event is absent. Fandom Snakes on a Plain requires Within the Tides.
- Later assignments and reports | **SERVER** `content/quests/missions/quest-state.json:1` — missing flame-charge, fire-course, Lesser Magma Crystal and shared crystal-charge completion events. Fandom Raiders through Resonating the Stone.

### rascoohan_outfits_quest
- SERVER | Raid scheduling, land invasion credit and ship firing sequence remain unavailable — `source_deaths.rs:135–168`. Fandom, Land Invasion and Ship Attack.
- SERVER | Island minigames and timed teleporter disguise remain incomplete — `world_callbacks.rs:394–417`. Fandom, Isle Events and Tentugly.

### ravenous_madness_quest
- SERVER | Trollwut credit — `crates/gameplay/dispatch-quests/src/gameplay_transport/grizzly_kills.rs:435–438`. Ordinary counters cannot exclude doorway kills as Fandom requires.
- SERVER | Mushroom and final handoffs — `tools/content-migration/authored_static_item_constructors.py:86–88`, `tools/content-migration/test_world_project_v2_to_tree.py:389–437`. [Fandom](https://tibia.fandom.com/wiki/Maddening_Mushroom) confirms ID 44180 and weight 0.10 oz. Canonical inventory admission requires changes outside scope.

### rootwalker_outfits_quest
- SERVER | Bloom entrance remains blocked. `content/quests/authored-bindings/podzilla.json:619`, `tools/world-bundle-compiler/src/compile.rs:1077`. Provisional item 45479 shifts the compiled ordinal. Repair requires map handling or another quest’s generated binding. Source: [Fandom Podzilla spoiler](https://tibia.fandom.com/wiki/Podzilla_Quest/Spoiler).

### roshamuul_quest
- **SERVER** Sandomo — `npc-callbacks/r4_roshamuul.json:250–441` adds dialogue, gold accounting and single-Cluster exchange. Dynamic books and quantity selection remain unsupported (`state_ops.rs:18`). Crystal `sandomo.lua:53–165`.
- **SERVER** Horn — `roshamuul.json:871` and `npc-callbacks/r4_roshamuul.json:29` add daily acquisition and assembly. Wall contribution requires `world_callbacks.rs:1251–1252`. Fandom, Blowing Horns.
- **SERVER** Sight of Surrender — `native-death-bindings/r4_roshamuul.json:89` adds 10 gold per kill. Never Surrender blocked by `counter.rs:745–746`. Fandom, Killing Sights of Surrender.
- **SERVER** Soothing Bad Dreams — `character_requirements.rs:12–30` lacks shield-slot equipment gating. Fandom, Soothing Bad Dreams.
- **SERVER** First Mate — `roshamuul.json:998` remains the final passage. Missing bottle placements, server-save rotation and verified dig destination. Fandom, The First Mate.

### rottin_wood_and_the_married_men_quest
- **SERVER** `quests/src/quest/reward_callbacks.rs:253`, `dispatch-npc/.../reward_callbacks.rs:804` — Weighted rewards lack individual replies. The [Fandom Hunting Horn dialogue](https://tibia.fandom.com/wiki/Rottin_Wood_and_the_Married_Men_Quest/Spoiler) requires server support.

### royal_bounacean_advisor_outfits_quest
- Prior Galthen access | **SERVER** — `quest_full_adventures_of_galthen_quest.rs:1–2,33–49`. The prerequisite dialogue has no progress binding. Fandom Adventures of Galthen, Lost Queen.
- Kettle access | **SERVER** — `activity_template.rs:746`. Soup now gates victory credit at `native-death-bindings/royal-bounacean-advisor.json:43,81`, but physical boss admission lacks the storage guard. Fandom Forest of Life.
- King's Council | **SERVER** — `npc_program/achievements.rs:9–38`. Stag’s generated grant remains unconditional at `batch3_c/npc/the_order_of_the_stag.json:238–290`. Other quests’ generated files are excluded. Fandom requires both addons.

### sanctuary_of_the_lizard_god
- **SERVER** — `support/qc_pinned_world.rs:53–54` still checks against the unchanged `content/world/pins/oteryn.json:3`. World placements changed in `3ddfe001b` after pin publication in `377fbe61a`. Requires the excluded world-pin refresh. No quest JSON can resolve it.

### schrodingers_island_visit
- **SERVER** `dispatch-quests/.../quest_callbacks/execute.rs:3836–3841,3943–3948` — durable teleport publication consumes the relocation before the departure effect runs. Both JSON rows request effect 11, but complete departure visual parity requires Rust.

### shadows_of_yalahar_quest
- **SERVER** — M05 needs six-way random StepIn charge selection. `world_callbacks/random_outcome.rs:18–45`. Crystal `movements_mission05.lua:4–24`.
- **SERVER** — M09 needs randomized reading failures, headache cooldown and ritual completion. `world_callbacks/random_outcome.rs:18–45`. Crystal `actions_mission09.lua:16–71`, Fandom M09.
- **SERVER** — M10 needs three distinct randomized assignments. `npc_rules/item_exchange.rs:16–19`. Crystal `telas.lua:87–108,385–405`.
- **SERVER** — M11 elevator, M12 randomized servant repairs and laboratory lift need additional movement and selection mechanics. `world_callbacks.rs:2153–2165`, `npc_rules.rs:221–310`. Crystal `actions_mission11.lua:47–66`, `golem_servant.lua:84–108`, `action_telas_teleport.lua:7–37`.
- **SERVER** — Missing map objects and claim bindings still prevent the complete chest route. `content/interactions/reward_claims/reward-claims-00200-00230.json:1`. Fandom M06–13.

### shaman_treasure_quest
- **SERVER — Entrance.** `content/world/terrain/terrain-00000-00499.json:1`. Terrain 605 remains an open descent. [Fandom](https://tibia.fandom.com/wiki/Shaman_Treasure_Quest/Spoiler) lists shovel and rope but specifies no replacement tile. Map changes excluded.

### skull_of_ratha
- Completion key | **SERVER** — `claim-sets.json:354`, `completion_sets.rs:281–287`. Canonical-key reconciliation needs migration or alias support to preserve existing progress. The legacy key is asserted in `aggregate_completion_tests.rs:92,104`.

### soil_guardian_outfits_quest
- **SERVER** — `item_cosmetics.rs:105,129`, `reward_bag.rs:64` still load catalogues outside `content/**`. Moving them requires Rust loader changes. Crystal `usable_outfit_items.lua:3–5`, `random_items.lua:49–75`.
- **SERVER** — `quests-00200-00299.json:1` remains waiting. `entry_journals.rs:234` and `storage.rs:697,1045` support projected outfit grants only for Crystal Warlord. Soil Guardian needs equivalent server support. Crystal `usable_outfit_items.lua:71–98`.

### soul_war_quest
- **SERVER — World pin mismatch.** `qc_pinned_world.rs:54`, `content/world/pins/oteryn.json:3`. World placements changed in `3ddfe001b` after publication in `377fbe61a`. Requires World pin regeneration, outside permitted scope.
- **SERVER — Ebb portal 33005.** `content/world/objects/objects-10500-10999.json:1` already declares it nonblocking. `boss_movement_bindings.rs:14,111` enforces a hashed capture and exactly 15 profiles. `palette.rs:253–262` blocks the missing profile. Requires server admission changes. Source: Crystal `201189f8`, `moveevent-soul_war_entrances.lua:5,18–39`.

### swamp_fever_world_change
- **SERVER — Existing test compatibility.** `r4_d07_swamp_fever_world_change.rs:96` and `quest_collect_owed.rs:928` still require exactly one stage. Both need updating for the additional stage and remain untouched under your restrictions.

### targuna_quest
- Lizzie acceptance and marker | ALREADY DONE acceptance N:6, O:752. SERVER red-south marker unsupported `map_marks.rs:9`. `lizzie.lua:106–131`
- Crimson Court | DONE lever-room return S:5. ALREADY DONE portals W:2762–2846. SERVER conditional boss exit `source_boss_exit.rs:155–178`. NO SOURCE exact door/fire-wall bindings. `movements_crimson_court.lua:17–108`, Fandom
- Banking and Castle Crasher | DONE S:53, ten distinct castles among 13. SERVER bank transaction hooks absent `committed_actions.rs:4–8`. `movements_sandcastles.lua:1–77`, `adrian.lua:64–89`

### the_ancient_tombs_quest
- Premium and level 75 | **SERVER** — Added both checks at Mahrdis, `content/quests/world-callbacks.json:475–477`. Comprehensive enforcement still needs basin admission support in `world_callbacks/ground_add.rs:104` and level-door map actions. Source: Fandom requirements.
- Seven sand entrances | **SERVER** — Missing map action 100. `world/src/terrain_tools.rs:152–159` requires it. Source: Fandom entrance coordinates and Crystal `register_actions.lua:425–436`.
- Omruc maze | **SERVER** — Player-step scripts cannot use `send_back`. `quest_scripts.rs:1442–1462` and `quest_callbacks/scripts.rs:985`. Source: Crystal `movements_peninsula_tomb_maze.lua:3–15`, `tile.lua:486–659`.
- Treasure geography | **SERVER** — Existing destinations remain coupled to native map exits and shared Rust fixtures at `l6_tomb_native_fixtures.rs:171–190,360–397`. A coordinated correction is required. Source: Fandom Vashresamun spoiler and Crystal `movements_tomb_teleport.lua:21–43`.

### the_beginning_quest
- **SERVER — Outfit shortcut.** `content/dialogues/quest-rules-supplemental/beginning.json:2450` remains unchanged. Fandom’s [transcript](https://tibia.fandom.com/wiki/The_Beginning_Quest/Spoiler) requires the outfit lesson, but `crates/gameplay/quests/src/quest/npc_rules/tests.rs:2752–2762` explicitly requires immediate completion. Correcting it requires changing that prohibited Rust test.

### the_dream_courts_quest_dream_scar
- **SERVER — Champion of Summer and Winter.** `encounter_phases.rs:567–578`, `source_deaths.rs:444–462`. Rotating boss rooms lack the qualifying encounter source for allegiance-specific twentieth-win awards. Fandom Champion of Summer/Winter.

### the_first_dragon_quest
- SERVER | New Frontier mission 1 prerequisite for Kalyassa | `the-first-dragon.json:261`, `quest/mod.rs:630`. Foreign quest-stage guards are rejected. Fandom requires Zao access.

### the_gravedigger_of_drefia_quest
- SERVER | Lost heart — W:5. `world_callbacks/effects.rs:3441` restricts chance rewards to one-time grants. Fandom Vol.1 Ch.3 requires replacement.
- SERVER | Ground ashes — W:719. `world_callbacks/effects.rs:1902` rejects floor rewards with carried tools. Crystal `actions_chalk.lua:7–12` requires ground creation.

### the_hunt_for_the_sea_serpent
- **SERVER (map)** `content/world/spawns/spawns-14000-15999.json:1` — Blood Crab remains. [Fandom](https://tibia.fandom.com/wiki/Sea_Serpent_Area) confirms Deepsea Blood Crab, while Crystal `world-monster.xml:53547` names Blood Crab. Correction requires the out-of-scope generator `tools/world-bundle-compiler/convert_spawns.py:859,1116–1119`. Hand edits would fail its drift check.

### the_lightbearer
- **SERVER** Lucius entry — `dispatch-npc/.../npc_command.rs:858–870` provides hints without an event-gated teleport. [Fandom](https://tibia.fandom.com/wiki/The_Lightbearer/Spoiler)
- **SERVER** Lucius torch dialogue — same handler cannot issue the annual torch through confirmation. W:493 remains operational. [Fandom](https://tibia.fandom.com/wiki/The_Lightbearer/Spoiler)
- **SERVER** Kazordoon reward-room access — W:545 requires the missing wagon destination and ticket-gated route. [Fandom](https://tibia.fandom.com/wiki/The_Lightbearer/Spoiler)
- **SERVER** Packing the ten shards inside that second backpack requires nested additional rewards. `quest/reward_callbacks.rs:238–248` supports only one filled container. W:717 retains the shards separately.
- **SERVER** Santa redemption and Luminous Kitty — `quest/reward_callbacks.rs:2234–2246` rejects this mount grant without an item hand-in. W:792 retains the existing grant pending server support. [Fandom](https://tibia.fandom.com/wiki/Blazebringer)

### the_mutated_pumpkin
- **SERVER** — `crates/gameplay/items/src/loot_plan/boss.rs:142-153` scales even 100% drops by contribution. Guaranteed delivery to every participant still requires a server mechanic. Same Fandom source.

### the_pits_of_inferno_quest
- **DONE / SERVER** Stone restoration at M:637,723. Trap release blocked by `world/src/map/facts/quest_callbacks.rs:2556`, which protects timed obstructions. Crystal `movements_stone.lua`, `actions_trap_lever.lua:3–12`.
- **SERVER / NO SOURCE** Stages s3–s5 remain disabled in `missions/completion-binding-plan.json:1`. The chosen shortcut mechanism and reward targets remain unresolved in `quests-00000-00099.json:1`, record 89.
- **DONE / SERVER** Sage exit at N:1074–1150, Crystal `a_ghostly_sage.lua:53–55`. Demonguard needs timed fire damage absent from `npc_rules.rs:277`, Crystal `demonguard.lua:53–69`.

### the_postman_missions_quest
- Individual bones | SERVER | `postman.json:416`, `npc_rules/tests.rs:1151` — individual contributions require persistent counting beyond the 18 pinned tracks. Fandom Mission 4.
- Headquarters chests | SERVER | `world-callbacks/postman.json:65,154` — mailbox targets remain. Sealed doors and chests require map changes. Fandom Missions 5 and 9.
- Archpostman hat alternative | SERVER | `quest-contacts.json:250`, `reward_callbacks/inventory.rs:7–17` — reward conditions lack equipped-slot verification. Crystal `chantalle.lua:83–88`, `bertram.lua:61–67`, Fandom Thieves Guild Mission 6.

### the_queen_of_the_banshees_quest
- SERVER | Staircase automatic reset remains uncertain. Crystal `movement-1-first_seal_close_mw.lua:64` specifies `27260`, absent from the item catalogue. `quest_callbacks.rs:3127–3158` requires a resolvable replacement. Retained the sourced value.

### the_roost_of_the_graveborn_quest
- Charred Skull | DONE — kill-gated relic at `world-callbacks/r4_graveborn.json:6`. SERVER — teleport and head report remain unavailable. Fandom 109746.
- Molten Throne | DONE — kill-gated relic at `world-callbacks/r4_graveborn.json:156`. SERVER — teleport and head report remain unavailable. Fandom 109746.
- Draconic Rattle | DONE — kill-gated relic at `world-callbacks/r4_graveborn.json:56`. SERVER — teleport and head report remain unavailable. Fandom 109746.
- Gilded Wig | DONE — kill-gated relic at `world-callbacks/r4_graveborn.json:106`. SERVER — teleport and head report remain unavailable. Fandom 109746.
- Rune loot | SERVER — `creature_reward.rs:292` lacks a quest-completion condition. Existing loot unchanged. Fandom Fatal Bug.
- SERVER — `reward_callbacks.rs:1894` rejects repeated carried-head selectors. Victory teleport bindings and encounter admission remain absent from `boss-entry-rooms.json:1`.

### the_tainted_soul
- **SERVER** — Reusable talisman capture with a temporary Redeemed Soul remains unsupported. `crates/gameplay/quests/src/quest/reward_callbacks.rs:994–997,2459–2468`. Fandom requires creature redemption and 30-second expiry.
- **SERVER** — Access reward remains unreachable until release credit and flame admission work. `content/quests/missions/completion-binding-plan.json:1`. Fandom awards encounter access.

### the_ultimate_challenges
- **SERVER** — `content/quests/native-facts/arena-victory.json:2` retains 600 seconds from Crystal `data-global/lib/quests/svargrond_arena.lua:9`. Changing it would break `srvenc_arena_deaths.rs:61`. The live timer already uses 360 seconds (`crates/protocol-oteryn/src/arena.rs:43–45`), matching [Fandom](https://tibia.fandom.com/wiki/Svargrond_Arena). Unifying these requires Rust changes.

### thornfire_world_change
- **SERVER** — `qc_pinned_world.rs:54` still rejects the compiled world against `content/world/pins/oteryn.json:3`. The map placements changed in `3ddfe001b` after publication in `377fbe61a`. The new base leaves both unchanged. Shared world republication is required and outside the authorized scope.

### tibia_tales
- **SERVER — Loose Ends.** `content/quests/definitions/quests-00200-00299.json:1` lacks executable progression. `world_callbacks.rs:145` lacks the required departure and quest-start events for five independent 100-XP awards. [Fandom](https://tibia.fandom.com/wiki/Loose_Ends_Quest/Spoiler)
- **SERVER — Joe’s prerequisite.** `reward_callbacks.rs:2426–2429` prevents combining carried-target use with the required position check and pillar reset. Crystal `actions_Ointment.lua:3–20`. The reward remains unreachable through ordinary play.
- **SERVER — Stale test.** `world_callbacks/nomads_land_tests.rs:49` still asserts 100 platinum. Left unchanged under the Rust restriction.

### too_hot_to_handle_quest
- SERVER | Gnomystery’s news report — `npc-callbacks/too-hot-to-handle.json:10,85`. The discovery prerequisite is unavailable. Fandom Transcripts.
- SERVER | Heat immunity — `npc-callbacks/too-hot-finale.json:31`. No active shield heat/depletion mechanic. Fandom Shield Level 7.

### travora_ticket
- **SERVER** — Petros’s `sail` reply already exists in `content/dialogues/definitions/dialogues-00500-00858.json:1`, matching Crystal `petros.lua:112`. Removing `source_dialogue.json:1794` requires preserving source precedence and matching semantics in `npc_talk.rs:452–465,1210–1218`.

### treasure_hunt_quest
- **SERVER** Carved-tree dig — `world_callbacks.rs:1063`. The mapped underground location lacks the required cave. Fandom Mission 1.
- **SERVER** Physical logbook chest — `placements-00500-00999.json:1`. No corresponding chest north of Klaus. Fandom *Logbook of Klaus*.

### triangle_tower_quest
- **SERVER — Wall reopening:** `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/effects.rs:111–158` cannot remove the recreated wall. `content/quests/shared-access-callbacks.json:6132–6139` matches Crystal `201189f8`, `actions_triangle_tower_lever.lua:3–13`. Fandom describes reopening the closed entrance. Requires server support.

### troll_sabotage_quest
- **SERVER — Exact journal grouping.** `quest/log/entry_journals.rs:146–151` rejects duplicate journal keys. The new entry appears separately as “Tibia Tales: Troll Sabotage”. Its sources are recorded in the commit because the journal schema rejects source fields.

### tutorial
- **SERVER — s2–s5.** `content/quests/missions/completion-binding-plan.json:1` still lacks executable acquisition, traversal and completion bindings. The tutorial cave, rope hole and teleporter require map placements. Source: [Fandom walkthrough](https://tibia.fandom.com/wiki/Tutorial/Spoiler).

### unnatural_selection_quest
- **SERVER** | Magic Mushrooms — `world_callbacks/reward_draw.rs:74–76` requires a consumed carried item. Direct harvesting with variable mushroom rewards is unsupported. Fandom Daily Tasks confirms 50 XP each, maximum ten, but provides no harvest probabilities.

### vampire_hunter_quest
- **SERVER** — `crates/gameplay/durability/src/durability/quest_state.rs:502` still reads door action 41731 from `tools/content-schema/world-authoring/samples/quest-door-bindings.json:2865`. Moving the binding requires a Rust reader change. Source: Crystal `201189f8` `data-global/lib/core/storages.lua:1171`, `data/scripts/actions/doors/quest_door.lua:16`.

### waterfall_quest
- **SERVER** — `content/world/placements/index.json:1` still marks item 7288 provisional. Five entrance tiles are affected. The shared map requires a native binding under `convert_world_base.py:320–328`. Crystal `201189f8` `data/items/items.xml:19004–19008` omits 7288. No safe quest-only JSON correction exists.

### windward_survey
- **SERVER** — Separate full-backpack and empty-chest messages require differentiated refusal handling. `crates/gameplay/dispatch-quests/src/gameplay_transport/quest_callbacks/execute.rs:3431`. Crystal `bounac_cathedral.lua:135–143`.

### winterlight_solstice
- Disguise teleport, lever, five players, 20-hour retry | SERVER | `authored-world-callbacks.json:7637–7640,7678–7683` implements the disguise without the entrance. The [Fandom teleport](https://tibia.fandom.com/wiki/Winterlight_Solstice/Spoiler) has no corresponding teleport at the specified map tile. `world_callbacks/boss_room.rs:102–114` supports cooldowns, but the required map entrance and lever bindings are missing.

### within_the_tides_quest
- World pin mismatch | **SERVER** `support/qc_pinned_world.rs:54`. Map change `3ddfe001b` still postdates published pin `377fbe61a`. Requires separate world-pin publication.

### world_passages
- Cobra rope, Feyrist shrine, three west ladders | **SERVER** — Map collision prevents approach. `r4_travel_passages.json:5,474`, `r4_travel_oramond.json:1151,1178,1205`. Extended USE range is unavailable for these callbacks under `world_callbacks.rs:2308`. Crystal `rope_down.lua:7–10`, `tile.lua:761`, `teleport_west.lua:3–10`.
- Oramond north ladder | **SERVER** — Blocked destination at `r4_travel_oramond.json:1016`. The unrestricted teleport policy remains limited to Yalahar mechanisms in `dispatch-quests/.../execute.rs:1903`. Crystal `teleport_north.lua:3–6` confirms the existing destination.
- Oskayaat provisional item | **SERVER** — `content/world/placements/index.json:1` still marks 43397 provisional. Production compilation rejects it at `compile.rs:1082`. Requires map/catalogue repair. Crystal `rope_down.lua:13–22` confirms the rope location.

### wrath_of_the_emperor_quest
- M02 earth, clay and wood gathering | **SERVER** `quest_recipes.rs:97`, `world_callbacks/per_use_reward.rs:44`. Renewable harvesting with retained tools is unsupported. Crystal `register_actions.lua:438–440,823–826`, `rake.lua:5–7,45`.

### yalaharian_outfits_quest
- Arena entrance and exit | **SERVER** — `world_callbacks/boss_room.rs:744–756`. Open fights cannot enforce the shared idle-state gate required by Crystal `movements_last_fight_teleport.lua:9–28`.
- Full two-minute portal lifetime | **SERVER** — `encounter_phases/boss_room.rs:473–479` caps the portal at the remaining room lifetime. Crystal `creaturescritps_azerus_kill.lua:18–20`.

## From the late audits

### river_runs_deep_mini_world_change
- GAP server** — `river_runs_deep` literals in `world-change/src/{announcements.rs:17,owner.rs:314}`, `durability/.../world_event/{changes.rs:120,346,changes/variants.rs:272}`, `dispatch-items/.../conversion.rs:621` belong in `river-fishing.json`.
- GAP server** — `world-change/src/daily.rs:193` hard-codes draw purpose `river-runs-deep`. It belongs in `daily-selection.json`.
- GAP server** — `durability/.../item_craft/variant_fishing.rs:17` and `quest_state.rs:1028–1031,1046` hard-code the 0→1 completion threshold. It belongs in `river-fishing.json`.

### nimmersatt_s_lair
- GAP server** `breach.rs:43–45` exposes the opening bulletin but lacks Fandom’s repeated reminders and closing announcement.

### decaying_defender_outfits_quest
- GAP — server — `quest_state/rotten_blood.rs:833` and `character_appearance/quest_grants.rs:220,236,247` hard-code the Defender reward selection and `owner-pr2784-decaying-defender-base-v1` provenance. Move the association into `content/cosmetics/quest-grants.json` and the campaign facts. Source PR2784.
- GAP — server — `npc_command/endgame.rs:111–164` hard-codes campaign keywords and topic sequences. These belong in `content/dialogues/quest-sources/rotten_blood_quest.json`. Source Crystal campaign NPC scripts.
- GAP — server — `quests/src/quest/rotten_blood.rs:284` hard-codes the four-child membership. This belongs in `content/quests/native-facts/rotten-blood.json`. Source Fandom Rotten Blood spoiler.

### thawing_mini_world_change
- GAP — server** — `item_craft/harvest.rs:264–287` validates daily eligibility without a Premium check. Fandom specifies Premium.

### unnatural_selection_quest
- GAP — server:** Viewpoints advance on entry with the skull (`world-callbacks/unnatural-selection-journey.json:52`), matching Crystal but differing from Fandom’s explicit skull use.
- GAP — server:** Missing next-leaf plant effects (`world_callbacks/native.rs:166`), required by Crystal dance script and Fandom M3.
- GAP — server:** Missing daily orc kill credit, Lazaran report and 10 XP per kill, Fandom Two Orcs with one Stone.

### triangle_tower_quest
- GAP — server:** `dispatch-quests/src/gameplay_transport/quest_callbacks/effects.rs:137–147` reproduces Crystal’s asymmetric wall cycle. Closing creates 1025, but reopening only removes 1270. Fandom describes reopening a closed entrance. Shared mechanics remain untouched.

### draccoon_herald_outfits_quest
- GAP **server** — `quest_state/storage.rs:684,1042` lacks Herald entitlement-to-quest progression. The six-stage recipe has no executable completion binding.

### flower_month
- GAP [server]** `npc_talk.rs:1127` discards authored topics. Restore offer and care replies per Crystal `rosemarie.lua:55–87` and Fandom transcript.
- GAP [server]** `event_planting.rs:196` only preserves 14029. Fandom Flower Pot permits any fully grown plant.

### cults_of_tibia_quest
- GAP server · MISSING — Tigo:1649 returns empty replies instead of granting trial access (`tigo.lua:58–99`).
- GAP server · MISSING — Noozer:1729 lacks the pass confirmation and Misguided door grant (`noozer.lua:69–71`).
- GAP server · MISSING — Gareth:696 patron payment/access, Iwar:837 codeword/payment, Angelo:1293 artifact refusal and Gareth follow-up, Denominator:1462 five-question quiz/reset.
- GAP server · MISSING — Angelo:1293 lacks the Life assignment, analyzer and counteragent grants, and post-Sandking report.
- GAP server · MISSING — Jamesfrancis:606 lacks task acceptance, door unlocks and post-False God reporting (`jamesfrancis.lua:59–110`).
- GAP server · MISSING — Gerimor:7 lacks seven XP settlements, final access and final claim (`gerimor.lua:355–447`). Expected 325,000 total XP, Mystery Box, vocation crown and Corruption Contained.
- GAP server · WRONG — B:15793 reflects 100% versus Fandom’s 300%. `boss_room.rs:1246` caps reflection at 100%.

### newhaven_legion_helmet_quest
- GAP — server** `completion-binding-plan.json:1` lacks the two-mission gate and executable Newhaven stages required by Fandom.

### thornfire_world_change
- GAP server** `npcs-00500-00999.json:1`, `dialogues-00000-00499.json:1` lack dynamic status replies required by Fandom.
- GAP server** `owner-catalogue.json:2044` deliberately abstracts the prison release. Fandom describes physical bars and moss.
- GAP server** `special_movement.rs:85` lacks Fandom’s player bog-water instruction.
- GAP server** `durability/.../thornfire.rs:105` follows Crystal’s conditional grant instead of Fandom’s unconditional 500th-fire award.
- GAP server** `quest_full_thornfire_world_change.rs:303` stops after duplicate taming, without proving Firefighter or restoration.

### rootwalker_outfits_quest
- GAP **server** — D:1 — no executable Rootwalker stage/completion binding. Fandom Rootwalker spoiler and authored recipe require base and both addons.
- GAP **server** — `dispatch-items/src/gameplay_transport/cosmetic_item_use.rs:356` — missing fruit intoxication and speech integration. Fandom Strange Inedible Fruit.
- GAP **server** — `dispatch-quests/src/gameplay_transport/encounter_phases.rs:510,532` — protected count 2 and charge requirement belong in `content/quests/podzilla-actions.json`. No Rootwalker-specific production Rust literals found.

### the_rookie_guard_quest
- GAP server MISSING N5,41 — level-eight continuation/deletion warning and level-nine finish restriction, Crystal `vascalir.lua:68–76,909`.
- GAP server MISSING W457,494 — stage changes omit 120s invisibility, capture, slow escape and reset, Crystal M5:94–158.
- GAP server MISSING W576,623 — den progression skips 25s haste, failure and retry, Crystal M6:153–162.
- GAP server MISSING W660 — field rune and 25s fire removal, cough and retreat absent, Crystal M7:54–134.
- GAP server WRONG N738 — saying “saving” advances without depositing or receiving 50 gold, Fandom M8 and `paulie.lua:161–166`.
- GAP server MISSING W712,804 — collapsed tunnel re-entry refusal absent, Crystal M9:72–80.
- GAP server MISSING W930–1174 — no 100 XP on whichever support falls last, Crystal M9:162.
- GAP server WRONG W1235 — one-shot supplies omit daily replacement through stage 13, Crystal M12:166–182.
- GAP server MISSING W1297,1348 — first knockout 50 XP and five-minute reusable disguise absent, Crystal M12:208–240.
- GAP server WRONG W1473 N1290 — missing dog chase and running guard, trap consumed without 20s paralysis, Crystal M12:249–344.

### within_the_tides_quest
- GAP WRONG · server** J3966 and timira-bonus.json:36 grant 20 minutes instead of Fandom’s 10.
- GAP WRONG · server** J4384–4574 uses five solo pours and automatic opening instead of four per player and a separate click.
- GAP WRONG · server** J4881/4973 uses eight seconds instead of Fandom’s 30 and omits health/mana loss.
- GAP MISSING · server** J5653 lacks the shared one-minute pearl respawn and optional Shimmering Pearl route.

### present_quest
- GAP (server) — `npc_trade.rs:1367`, `npc_trade/present_exchange.rs:30-32`, `npc_item_exchanges.rs:347-349` hard-code the 1-for-1, zero-price exchange. Its counts belong in `content/services/trade/exchanges.json` per Crystal `seymour.lua:102-105`.
- GAP (content/server) — `content/npcs/talk/r4_ordinary.json:270` lacks “Only nonsense on your mind, eh?” after unrelated greeting input. Crystal `seymour.lua:67` and Fandom agree. Shared dialogue left untouched.

### demon_helmet_quest
- GAP [server]** `native_claim_reward.rs:139` — Helmet claim leaves addon track at zero. Crystal `avar_tar.lua:111` requires one.

### elemental_spheres_quest
- GAP [server]** W:4453 lacks Fandom’s overcharge-only “Turn on the machine now!!” response.
- GAP [server]** `elemental-soils.json:8` uses independent 120-second decay. Fandom requires a shared 100-second kill window starting at first charge.
- GAP [server]** W:6760/6860/7116 lacks mandatory boss-item consumption and shared machine charges required by Fandom and Crystal `actions_soils2.lua:15–38`.
- GAP [server]** W:5844–6492 allows sequential individual activation instead of Fandom’s synchronized four-player switches.
- GAP [server]** `items/src/fishing.rs:451` lacks Obsidian Knife 3483 on ashes 8181/8182 granting Neutral Matter 954 per player, required by Crystal `skinning.lua:259–268` and Fandom. This blocks the four armor rewards and achievement.

### nomads_land_quest
- GAP — server** W:99–201 combines the offering and pour, omitting Crystal’s independent two-minute scimitar transformation.
- GAP — server** D s3 lacks detection, five-minute lockout, tiger teleport, light and tapestry mechanics described by Fandom.
- GAP — server** D s5–s6 lacks Fandom’s timed three-thief escape failure.

### sanctuary_of_the_lizard_god
- GAP [server]** `dispatch-items/.../item_craft/terrain.rs:646–654` lacks pick-on-6298 teleport to `(32099,31930,8)`. Crystal `register_actions.lua:599–609` and Fandom require it.
- GAP [server]** *Level range 2–20 is retained as source metadata, but the recipe reader only extracts the minimum (`authored_bindings/embedded.rs:228–234`). Island-level enforcement remains unverified.

### soul_war_quest
- GAP server** All nine MISSING rows above need production consumers. Ebb map JSON has no runtime phase reader. Fandom also requires conditional Soul Mender credit.
- GAP server** `soul_war.rs:129–150,187–190` automatically expires taints and permits immediate cleansing. Fandom requires two weeks after the latest change.

### podzilla_quest
- GAP server** B152 — implement Fandom sailing lever, hazards, fear counter, failure, ten-minute retry and successful shortcut.
- GAP server** B208,247,287,507 — root intoxication, sickle wear and two-hour expiry absent. NPC handouts replace source loot acquisition.
- GAP server** B382,507 — implement Bucklers, weapon shield break and timed shared cocoon spawning instead of Nutshells alone.
- GAP server** B676,703 — implement seed towers, Invader Bugs, Bloom failure and Potent Dew targeting. Fire regrowth and world buffs are documented adaptations.
- GAP server** B808,836 — implement Writhing Mass energy, Pest Bugs, sprout protection and cocoon hatching with pupated kill credit.
- GAP server** B918,947,1135,1164 — implement Overload maze, moving generator, corrupted energy, automatic barrier attacks and evolving summons. Personal rooms and simplified coin counts are documented adaptations.

### newhaven_quest
- GAP — server** `tutorial_movement.rs:116` grants no six map marks specified by Crystal `movement_select_vocation.lua:36–41`.
- GAP — content/server** `definitions/quests-00200-00299.json:1` hides the quest and lacks unified completion despite Fandom’s visible quest log.
- GAP — server** `objects-12500-12781.json:1` doors 51777/51778 both returned `NothingToUse` at level 8. Crystal `on_use_newhaven.lua:5–18` requires passage inside.

### spirithunters_quest
- GAP — server:** W:25, O:166, N:82 permit three repeated readings instead of four distinct graves. Crystal counter normalization is documented in `spirithunters.py:60–61`.
