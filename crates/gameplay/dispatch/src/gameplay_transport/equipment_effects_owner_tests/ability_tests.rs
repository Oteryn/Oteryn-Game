use super::*;

#[path = "questpc2_source_profile_cohort.rs"]
mod questpc2_source_profile_cohort;

#[test]
fn dread_lord_lever_loads_its_ground_output_policy() -> TestResult {
    use oteryn_gameplay_content::content::native_gameplay::NativeItemDestination;
    use oteryn_gameplay_quests::quest::{loader, world_callbacks};

    let quests = loader::load_embedded_quest_state("dread-lord-lever")
        .map_err(|error| format!("{error:?}"))?;
    let callbacks = world_callbacks::load_for(quests.catalogue())?;
    let lever = callbacks
        .iter()
        .find(|callback| callback.key == "oteryn:quest-callback/dreamer-dread-lord-scroll")
        .ok_or("Dread Lord lever")?;
    let [offering] = lever.offerings.as_slice() else {
        return Err("Dread Lord lever offering".into());
    };
    let scene = lever
        .effects
        .scene
        .as_ref()
        .ok_or("Dread Lord lever scene")?;
    let [output] = scene.open.as_slice() else {
        return Err("one Dread Lord lever ground output".into());
    };
    assert_eq!(
        (output.position, output.create),
        (offering.position, Some(769))
    );
    let item = output.create.ok_or("Dread Lord ground item")?;
    let content = native(&input()?)?;
    let policy = content
        .item_policy_for_source_id(u32::from(item))
        .ok_or("Dread Lord lever item policy")?;
    let record = policy.record();
    assert!(record.admission.materializable);
    assert!(
        record
            .admission
            .legal_destinations
            .contains(&NativeItemDestination::Ground)
    );
    assert!(
        record
            .admission
            .legal_destinations
            .contains(&NativeItemDestination::CharacterInventory)
    );
    assert_eq!(record.attributes.blocks_movement, Some(false));
    Ok(())
}

#[test]
fn equipment_effects_owner_regeneration_reads_worn_item_in_own_slot_only() -> TestResult {
    use oteryn_gameplay_progression::regeneration::{EquipmentRegeneration, WornRegeneration};

    let modifier = |kind: &str, parameter: &str, value: u64| {
        serde_json::json!({"kind":kind,
          "parameter":{"state":"KNOWN","value":{"kind":parameter,"value":value}},
          "evaluation_phase":{"state":"UNKNOWN"},"priority":{"state":"UNKNOWN"},
          "target_domain":{"state":"UNKNOWN"}})
    };
    let content = native(&fixture_input(
        serde_json::json!([
            modifier("HEALTH_GAIN", "SIGNED_POINTS", 6),
            modifier("HEALTH_TICKS", "MILLISECONDS", 6_000),
            modifier("MANA_GAIN", "SIGNED_POINTS", 24),
            modifier("MANA_TICKS", "MILLISECONDS", 6_000),
        ]),
        Some(0),
    )?)?;
    let regeneration = EquipmentRegeneration {
        health_gain: 6,
        health_ticks_ms: 6_000,
        mana_gain: 24,
        mana_ticks_ms: 6_000,
    };
    for slot in 1..=10 {
        let equipment = snapshot(&content, "oteryn:item.tibia.i2854", slot);
        assert_eq!(
            equipped_regeneration(&equipment, &content),
            Some(if slot == 9 {
                vec![WornRegeneration {
                    slot: 9,
                    item: equipment.items[0].item_instance_id,
                    timed: false,
                    regeneration,
                }]
            } else {
                vec![]
            }),
            "slot {slot}"
        );
    }

    let gain_only = native(&fixture_input(
        serde_json::json!([modifier("HEALTH_GAIN", "SIGNED_POINTS", 6)]),
        Some(0),
    )?)?;
    assert_eq!(
        equipped_regeneration(
            &snapshot(&gain_only, "oteryn:item.tibia.i2854", 9),
            &gain_only,
        ),
        Some(vec![])
    );
    let ordinary = native(&input()?)?;
    assert_eq!(
        equipped_regeneration(
            &snapshot(&ordinary, "oteryn:item.tibia.i2854", 9),
            &ordinary,
        ),
        Some(vec![])
    );
    Ok(())
}

/// The item profiles before any mechanic added its own; all of them are unchanged.
const ORIGINAL_PROFILES: usize = 432;

/// The item profiles each mechanic adds, one row per mechanic in name order, so a new mechanic
/// adds its own row instead of rewriting a shared total.
const PROFILE_ADDITIONS: &[(&str, usize)] = &[
    ("ELEPHANT-CORPSES", 4),
    ("ENGNPC2-SLUG-CORPSES", 4),
    // M41 source operands: sculpture 31574, beak 52632 and corpse stages 52677..=52680.
    // Regenerated from m41_quest_item_profiles.IDS, independently of the profile union.
    ("M41", 6),
    // Nine fixed elevator/evacuation scenery profiles; qm50_elevator_profiles.py.
    ("QM50-ELEVATOR", 9),
    // Independent Rafzane scenery cohort; rafzane_elevator_profiles.py.
    // equipment_source_overlaps.py removes its exact shared elevator identities.
    ("QMECH-M50", 0),
    // C08: Crystal items.xml:75219-75231 admits agony field 43297, with speed_bonus=0.
    ("C08", 1),
    // 22 cooking profiles from Canary items.xml/appearances.dat at
    // 99902524e052f37574194466c2949c576e4ab269 (content/craft/runtime-item-profiles.json):
    // millstones 1943..=1946; ovens 2535/2537/2539/2541; reed 30975/31686;
    // trays 3464/8198; flour/dough/wheat 3603..=3605; cake 6276/6277;
    // chocolate 8018/8019; garlic 8194/8196/8199. All have speed_bonus=0.
    ("CRAFT-1", 22),
    // PAR-I11 baking (content/craft/runtime-item-profiles.json): the cookie tray 8020 and the
    // cookie 3598, from Crystal ff7ede59 items.xml. Both have speed_bonus=0.
    ("CRAFT-2", 2),
    // ENERGY-RING-1 admits the inactive 3051 and active 3088 through the timed pipeline.
    ("ENERGY-RING-1", 2),
    // M34 admits Demon Legs3389 and Wiki quest Items50335..=50338.
    // Brass Armor3359 and Hatchet3276 already belong to the existing union.
    // Exact physical facts: tools/content-migration/engclaim_item_profiles.py.
    ("ENGCLAIM-M34", 5),
    // M04: Crystal 201189f marlin901, trophy902 and blessed Ankh3214.
    // The marlin retains its independently sealed NonStackable native core.
    // Diary3212 already exists: its physical admission adds no profile count.
    ("ENGNPC-M04", 3),
    ("ENGNPC-M05", 0),
    // The sliver 37109 (tools/content-migration/forge_creature_profiles.py), speed_bonus=0.
    ("FORGECREATURE", 1),
    // The coin converters 23722/25719/28525/28526 (tools/content-migration/coin_converter_profiles.py).
    // All have speed_bonus=0.
    ("GOLDCONV", 4),
    // 53 exact Grizzly shop keys admitted from Crystal 201189f through
    // tools/content-migration/grizzly_shop_profiles.py. All have speed_bonus=0.
    // Twelve are already admitted by main's Task Board cohort; count each key once.
    ("GRIZZLY-SHOP", 41),
    // E12 captures 1425 bound Hireling items from Crystal 201189f.
    // Counted by production_definition.production_key against main d78ed6d6's
    // 2372 profiles: 564 already exist and 861 are new (hireling-item-profiles.json).
    // The old 909 count predates main's newer overlapping owner cohorts.
    // The native importer preserves shared attributes/richer ability facts;
    // every raw speed and the exact unknown-speed set remain checked below.
    ("HIRELING-E12", 861),
    // M26-ENDGAME: generated by m26_endgame_item_profiles.py --refresh-cohort.
    // Crystal ff7ede59 Items 33864,33865,33866,33867,33876,34111; source speed_bonus=0.
    ("M26-ENDGAME", 1),
    // Count event-item-profiles.json's 328 production_definition.production_key values
    // minus the union of main d78ed6d6 and Hireling keys: 44 overlap, 284 are new.
    // The old 288 count from 3ae3372a5 predates the merged chest/shop overlap.
    // The exact source-key union is 2372 + 861 + 284 = 3517; no main key is missing.
    // Every raw speed and the exact unknown-speed set remain checked below.
    ("PKG2-CONTENT-UNION", 284),
    // I05 admits the inactive and active dwarven-ring forms 3097/3099 (speed_bonus=0).
    ("I05", 2),
    // I05 skill rings: the inactive and active power 3050/3087, sword 3091/3094, axe 3092/3095
    // and club 3093/3096 forms (tools/content-migration/timed_item_profiles.py), speed_bonus=0.
    ("I05-SKILL-RINGS", 8),
    // I10a: the podiums 35973/35974, 38707 and 42367/42368
    // (tools/content-migration/podium_item_profiles.py). All have speed_bonus=0.
    ("I10A-PODIUM", 5),
    // I14: seven restore potions, two foods and the two larger flasks admitted from
    // digest-pinned consumption facts. They carry no equipment/speed qualification.
    ("I14", 11),
    // I14G: 3250, 7642, 23374, 23375 and 23535 are non-equipment consumables.
    // Crystal 201189f8 items.xml:8201,20873,46095,46100,46862 and Canary
    // 99902524 items.xml:8170,20782,45877,45882,46644 carry no speed attribute.
    ("I14G", 5),
    // 4 timed-item profiles.
    ("ITEM-TIMED-1", 4),
    // The wooden chairs 2358..=2361 (tools/content-migration/item_transform_profiles.py).
    // All have speed_bonus=0.
    ("ITEM-TRANSFORM-1", 4),
    // 23 training/exercise weapon profiles (tools/content-migration/loop_training_profiles.py):
    // 28552..=28557, 35279..=35290, 44065..=44067, 50294/50295. All have speed_bonus=0.
    ("LOOP-TRAIN-1", 23),
    ("M01C-KEY-DOORS", 8),
    ("CLASSIC-QUEST-DOORS", 4),
    // M06: the five door profiles 1628, 1646, 1647, 2967 and 2968
    // (tools/content-schema/native-gameplay/build_key_door_profiles.py). All have speed_bonus=0.
    ("M06-KEYS", 5),
    // M07: carried carrot 3595 is a plain bounded source offering stack.
    ("M07-CARROT", 1),
    // M07: retained Fire Bug 5467 uses the exact pinned source physical owner.
    ("M07-FIRE-BUG", 1),
    // M07: source-qualified flower 21389 (one-hour retirement) and water 21466.
    // lion_trial_item_profiles.py retains their exact Crystal 201189f records.
    ("M07-LION-TRIALS", 2),
    // M09: 28 gathering profiles from Crystal 201189f
    // (tools/content-schema/native-gameplay/build_gathering_item_profiles.py). All have speed_bonus=0.
    ("M09-GATHER", 28),
    // M30a: mean paladin spear 17110, source-qualified by engenc_training_profiles.py.
    // Its pinned XML has no speed attribute; the native source default is zero.
    ("M30A-HIT-SOURCE", 1),
    // M22 adds only antler talisman 22008; herb/antlers retain their existing owners.
    ("M22-TAINTED-TALISMAN", 0),
    // M44: Crystal 201189f movements_lions_rock.lua:54-108 grants scroll 21467.
    // quest_callback_profiles.py qualifies its exact portable definition; speed_bonus=0.
    ("M44-LIONS-AMPHORA", 1),
    // E09 mail (tools/content-migration/mail_item_profiles.py): the parcel 3503, stamped
    // parcel 3504 and stamped letter 3506 are new; the letter 3505 and label 3507 replace
    // their content-only profiles. None of them is equipment.
    ("MAIL-E09", 3),
    // The pick 3456, shiny stone 10310 and small diamond 3028.
    ("MINING-1", 3),
    // Monk shrine rewards 50267..=50269 and 50271..=50274 from
    // tools/content-migration/monk_reward_profiles.py. All have speed_bonus=0.
    ("MONKQUEST", 7),
    // C19b: Newhaven's 34017, 21348, 21400, 21350 and 50166 are source-qualified
    // by build_newhaven_starter_profiles.py (Canary 04b83b51 items.xml + official 15.30).
    // Each has known speed_bonus=0; preserve the exact unknown-speed set below.
    ("NEWHAVEN-C19B", 5),
    // P11: condition potions 7439/7440/7443/49271 from Crystal 201189f potions.lua:1-31
    // (tools/content-migration/condition_potion_profiles.py). All have speed_bonus=0.
    ("P11-CONDITION-POTIONS", 4),
    // P11: mechanical rod 9306 from Crystal 201189f items.xml:25156-25159
    // (tools/content-migration/gathering_item_profiles.py). It has speed_bonus=0.
    ("P11-MECHANICAL-FISHING", 1),
    // M49: ten Elemental Spheres corpse stages and ten stationary altar/charged
    // objects from Crystal 201189f items.xml (floor-assembly-item-profiles.json).
    // The existing energy-field owner retains 2126; all twenty new keys have speed 0.
    ("QM49-ELEMENTAL-SPHERES", 20),
    // QNPCFX: generated from qnpcfx_item_profiles.py KEYS and pinned source proofs.
    // Koshei pieces/amulet, Hallowed Axe and tender venison; existing equipment owner.
    ("QNPCFX", 8),
    // M49 soils, four altars, inactive/charged states and corpses from pinned
    // Crystal 201189f XML/client, qualified by elemental_spheres_profiles.py.
    ("QMECH-M49", 5),
    // QUESTPC4: source-neutral sword52824; questpc4-stag-item-profiles.json.
    ("QUESTPC4-STAG-ITEMS", 1),
    ("QUESTPC4-TREASURE-REWARDS", 5),
    // The Gold Pouch 23721 and eight quivers (tools/content-migration/quick_loot_item_profiles.py).
    // All have speed_bonus=0.
    ("QUESTPC8-MERGED", 151),
    ("QUICKLOOT-1", 9),
    // Skull 3114 (tools/content-migration/quest_callback_profiles.py), from Canary
    // 47dfd51f items.xml and exact Crystal ff7ede59 bindings. speed_bonus=0.
    ("QUESTCB2", 1),
    // The quest-advancing reward chest items 6120 and 9019, carried from ready
    // reward_claims quest_transition placements (tools/content-migration/quest_callback_profiles.py).
    // Both have speed_bonus=0.
    ("QUESTCHEST-1", 2),
    // W15: Holy Icon 9388 and 96 additional chest-reward profiles from Crystal 201189f
    // (tools/content-migration/quest_callback_profiles.py). Shop profile 7400 is counted
    // by GRIZZLY-SHOP above. Existing text carriers 2815/5956 are already counted.
    // All 97 additions have speed_bonus=0.
    // Ten also belong to cohorts added on main; W15 contributes 87 distinct new keys.
    ("QUESTCHEST-W15", 87),
    // ITEMHOLD-Q: captured wolf, dog collar, Monolith Kit, Bottled Dragon Breath
    // and Guardian Ring from itemhold_q{,_remaining}.py; the newly qualified
    // Ornamented Shield recipe also closes over lyre 2949 in quest_callback_profiles.py.
    // All six retain the source-qualified speed_bonus=0 (ITEMHOLD-Q review evidence).
    ("ITEMHOLD-Q", 6),
    // Item 7934 used by a world callback's item-on-target step
    // (tools/content-migration/quest_callback_profiles.py). speed_bonus=0.
    ("QUESTCB3", 1),
    // Batch 3 admits only the canonical demon helmet 3387 through quest_callback_profiles.py.
    // Crystal 201189f871d23597b82caf88fd611454a2ddefb8:data/items/items.xml:9970-9986
    // and data-global/startup/tables/chest.lua:806-811 confirm the single reward and
    // no speed attribute (speed_bonus=0); boots 3554 and shield 3420 already exist.
    (
        "QUESTPC2-SOURCE-CLOSURE",
        questpc2_source_profile_cohort::IDS.len()
            - questpc2_source_profile_cohort::SHARED_WITH_MAIN.len(),
    ),
    ("QUESTS3-DEMON-HELMET", 1),
    // 19 read-only readable profiles (tools/content-migration/readable_item_profiles.py):
    // 2012..=2017, 2021..=2024, 2597, 2598, 2602, 2605, 6121, 6122, 10322, 12782, 12783.
    // None of them is equipment.
    ("READ-WRITE-1", 19),
    // 27 reward-bag profiles (tools/content-migration/reward_bag_profiles.py):
    // Bag You Covet 43895 and rewards 43864..=43887, 50146/50157 from Canary 47dfd51f
    // reward_bags.lua/items.xml/appearances.dat, with reward ids checked against Crystal ff7ede59.
    // 43884/43887 have speed_bonus=10; the other 25 profiles have speed_bonus=0.
    ("REWARD-BAG-1", 27),
    // 36 more reward-bag profiles once Bag You Desire and Primal Bag are playable (same
    // script and sources): 34082..=34099, 34109, 39147..=39149, 39151..=39154, 39177,
    // 39180, 39183, 39186, 39546, 50149, 50159, 50188, 50240, 50254.
    // 34097 has speed_bonus=15 and 34098 has speed_bonus=20; the other 34 have speed_bonus=0.
    ("REWARD-BAG-2", 36),
    // Task Board: 436 delivery definitions plus talisman 51978; five were already native.
    // Crystal 201189f XML/appearance and accepted canonical facts are qualified by
    // tools/content-migration/task_board_item_profiles.py; no existing cohort is removed.
    // The package adds 432 keys, but six are already counted by cohorts merged after the
    // draft base ae4188a9c: 3318, 3333, 3342, 7383 and 7402 by GEMX-I19 and 37110 by
    // W07-SOULPIT. The merged file holds each once, so this cohort counts 426 new keys.
    ("TASKBOARD-P04", 426),
    // TIMEDITEMS2-1 admits the inactive and active time-ring forms.
    ("TIMEDITEMS2-1", 2),
    // W06/W07: exact Crystal 201189f items.xml/appearances.dat capture in
    // soulpit-echo-item-profiles.json. All 845 profiles have qualified speed_bonus=0.
    // W06 contributes the 24 basic scrolls 53751..=53774. W07 contributes the 835
    // source catalogue minus 15 unbound IDs, plus Exalted Core 37110 (821 profiles).
    // P18 Forge shares that existing core profile and adds no duplicate.
    ("W06-ECHO", 24),
    ("W07-SOULPIT", 821),
    // W10-PRIMAL: generated by primal_item_profiles.py --refresh-cohort.
    // Crystal ff7ede59 data/items/items.xml:71977,73314-73335; Items 39176, 39527..=39530, speed_bonus=0.
    ("W10-PRIMAL", 5),
    // W15c debris 6475..=6483 and 6485/6486, captured by
    // tools/content-schema/native-gameplay/build_grizzly_debris_profiles.py from Crystal
    // 201189f items.xml:17891-17893 (no speed override). src/items/items.hpp:38 defaults
    // speed to zero; all eleven profiles preserve that qualified speed_bonus=0.
    ("W15C-GRIZZLY-DEBRIS", 11),
    // W18: the 20 fluid containers 2873..=2877, 2879..=2885, 2893, 2901..=2903 and
    // 3477..=3480 (tools/content-migration/fluid_container_profiles.py). All have speed_bonus=0.
    ("W18-FLUID", 20),
    // M08/M09: the eleven qualified shovel, machete, rod/bait/water and target policies
    // in tool-item-profiles.json. The source importer records speed_bonus=0.
    ("TOOLS-PKG4", 11),
    // M08B: the pick and its stone, loose stone and loose ice piles 593/594, 606/615 and
    // 608/609 in tool-item-profiles.json (Canary 99902524). None of them is equipment.
    ("TOOLS-M08B", 6),
    // W19F: the 24 rust-removal and lottery-ticket profiles 3357..=3360, 3362, 3364,
    // 3370..=3372, 3377, 3381, 3382, 3557, 3558, 5957, 5958, 8063, 8894..=8899 and 9016
    // (tools/content-migration/rust_lottery_profiles.py). All have speed_bonus=0.
    ("W19F-RUST-LOTTERY", 24),
    // P06/P07: fifteen unrevealed vocation gems and two fragment inputs, from Crystal
    // 201189f (tools/content-migration/wheel_gem_item_profiles.py). All have speed_bonus=0.
    ("WHEEL-GEM", 17),
    // Decision 25 text profiles: 15 one-way sources, their fixed targets and
    // readable carriers. These add no equipment or speed qualification.
    ("WRITE-CONTENT-1", 92),
    // PKG1 Amber: the amber kusarigama 50239 (tools/content-migration/monk_reward_profiles.py,
    // Crystal ff7ede59 items.xml), a monk weapon with speed_bonus=0.
    ("PKG1-AMBER", 1),
    // GEMX I19 enchanting (tools/content-migration/enchanting_item_profiles.py): 108 shrine,
    // gem and enchantable/enchanted item profiles 146..=161, 660..=693, 761..=763, 774,
    // 779..=798, 801..=810, 3029, 3030, 3032, 3033, 3271, 3279, 3311, 3317, 3318, 3333,
    // 3342, 7380, 7383, 7384, 7389, 7392, 7402, 7406, 7415 and 8077..=8081.
    // 8080 (sparking rainbow shield) has speed_bonus=10; the other 107 have speed_bonus=0.
    ("GEMX-I19", 108),
    // W22c Drome: the Crystal Cube and its twenty rewards 36723..=36742 and 36827 from
    // Crystal 201189f (tools/content-migration/drome_item_profiles.py). All have
    // speed_bonus=0. P15 Forge reuses the existing Exalted Core 37110 and adds none.
    ("W22C-DROME", 21),
    // W2V harvest/craft: 3134, 3651..=3653, 4848, 5462..=5466, 5470,
    // 9594/9596/9598, 10426..=10429 and 17151/17153. Each is source-qualified
    // by harvest-item-profiles.json from Crystal 201189f871d23597b82caf88fd611454a2ddefb8
    // data/items/items.xml and appearances.dat; all twenty have speed_bonus=0.
    ("W2V-HARVEST-CRAFT", 20),
    // Batch 2 callback Items: 2859, 3217, 18931, 19084, 19089 and 19129.
    // zimbadev/crystalserver@201189f871d23597b82caf88fd611454a2ddefb8:
    // data/items/items.xml:5996,8015,38639,39126,39147,39279 has no speed override;
    // src/items/items.hpp:38 defaults ability speed to zero. The accepted
    // quest_callback_profiles.py and quests_2_emperor_item_profiles.py producers
    // retain that qualified zero for these six newly materializable profiles.
    ("QUESTS-2", 6),
    // M08-M10 sewer/fishing harvest: 953 (nail), 4609 (worked mechanical rod),
    // 9307, 21341 and 21342, added to tools/content-migration/harvest_item_profiles.py
    // IDS from Crystal 201189f871d23597b82caf88fd611454a2ddefb8 data/items/items.xml.
    // None has a speed override, so all five keep speed_bonus=0.
    ("M08-M10-SEWER-HARVEST", 5),
    // I14 special potions: antidote potion 7644 and magic shield potion 35563, added to
    // tools/content-migration/condition_potion_profiles.py IDS from Crystal potions.lua.
    // Neither has a speed override, so both keep speed_bonus=0.
    ("I14-POTIONS", 2),
    // SRVENC W02: thirteen new keys among the 22 captured Sugar Daddy corpse/loot
    // profiles (boss-reward-item-profiles.json; boss_reward_item_profiles.py).
    // Canary47df data-otservbr-global/monster/bosses/sugar_daddy.lua:21-25,76-132:
    // 45639..=45643, 48114, 48249..=48251, 48253, 48254, 48256 and corpse 48416.
    // Each retains captured speed_bonus=0; the raw-attribute loop and the exact
    // independently pinned unknown-speed set below remain unchanged.
    ("SRVENC-W02", 13),
    // SRVGAP-C1: eight pinned Canary starter profiles have no speed override.
    ("SRVGAP-C1", 8),
    // The pinned dispenser-item-profiles.json adds 22 source-qualified dispenser
    // definitions (25879..=25914, its exact source subset), all with speed_bonus=0.
    ("SRVGAP-DISPENSERS", 22),
    // Source crate disguise adds one qualified retained portable Item (11328).
    // Derived from the corpus-backed shared quest disguise descriptor, speed 0.
    ("SRVGAP-QUEST-DISGUISE", 1),
    // Crystal201189f XML: retained Shapechanger12251 and the exact eight dummy
    // IDs12047..=12053,12056. All nine are new zero-speed source profiles.
    ("M23-LAST-CREEP", 9),
    // srx1-potion-profiles.json adds 53162..=53164, each with speed_bonus=0.
    // These remain the same original SRX-1 cohorts. SEASON coalesces identical
    // dispenser facts into the base, so the supplement now carries only the
    // remaining overrides/new keys; the merged key inventory counts each once.
    ("SRX1-POTIONS", 3),
    // SV16 Echo catalysts 51588, 51589 and 54266, added to the W06/W07 overlay
    // (tools/content-migration/soulpit_echo_item_profiles.py EXTRA_IDS) from Crystal
    // 201189f871d23597b82caf88fd611454a2ddefb8 items.xml. All three keep speed_bonus=0.
    ("SV16-ECHO-CATALYSTS", 3),
    // WORLDCHG: 44 source-captured definitions; 12369 is already in ITEMHOLD-Q.
    ("WORLDCHG", 43),
    // SRV9: wedding ring 9585 and wedding outfit box 9586, Crystal 201189f8.
    ("SRV9-MARRIAGE", 2),
    ("QUESTPC7-HOT-CORPSES", 8),
    ("QUESTPC7-HOT-FISHBURGER", 1),
    ("QUESTPC7-SMITH-CORPSES", 4),
    ("QUESTPC7-SMITH", 1),
    ("QUESTPC7-SLUG-CORPSES", 4),
    ("QUESTPC7-MARSH-CORPSES", 4),
    // M19: four exact Items in qready1-quest-item-profiles.json.
    ("QREADY1-CLOCKS", 4),
    // M20: two exact Items in qready1-craft-item-profiles.json.
    ("QREADY1-CRAFT", 3),
    // M20: four Wiki/official Items in qready1-cradle-item-profiles.json.
    ("QREADY1-CRADLE", 4),
    // BEGIN GENERATED NPCFIX2 M22 PROFILE ADDITIONS
    // Source-qualified antler talisman 22008; qmech_npcfix2_item_profiles.py
    ("NPCFIX2-M22", 0),
    // END GENERATED NPCFIX2 M22 PROFILE ADDITIONS
    // BEGIN GENERATED QREADY PROFILE ADDITIONS
    // Regenerate: python3 tools/contracts/update_equipment_profile_additions.py
    // tools/content-schema/native-gameplay/qready1-reward-item-profiles.json
    // Source-qualified zero speed: 3068, 3323, 3383, 3579, 3734, 4871.
    ("QREADY1", 6),
    // tools/content-migration/qready2_native_profiles.py
    // Source-qualified zero speed: 2822, 2823, 2848, 3310, 21982.
    ("QREADY2", 5),
    // tools/content-schema/native-gameplay/srv7-targuna-item-profiles.json
    // Source-qualified zero speed: 53073.
    ("SRV7-M14", 1),
    // END GENERATED QREADY PROFILE ADDITIONS
    // Merged source/custody cohorts, refreshed by questpc7_merge_audit_inventories.py.
    ("QUESTPC7-REGISTERED-UNION", 97),
    // SEASON W18:2126 exact initialized House source profiles. Relative to the
    // frozen9668e0a04 base (including loadout/SRX updates),1959 keys are new.
    // Source: house-decoration-profiles.json, Crystal201189f items.xml and
    // both pinned appearance banks; no original key is removed or relabeled.
    ("SEASON-W18-HOUSE", 1959),
    // Merged main1ae39c7fb adds53 distinct QENGINE reward identities from
    // QENGINE2 captures 398 source-qualified Items (qengine_reward_item_profiles.IDS).
    // Exact nonzero and unknown source speeds are checked below.
    ("QENGINE-REWARDS", 53),
    // W05d:48 canonical seasonal profiles;35 further keys are new after the
    // House cohort above. Source: seasonal-item-profiles.json (Santa, Ruprecht,
    // Cake and Halloween donor locators/hashes); all have qualified speed0.
    ("SEASON-W05D", 35),
    // Finite cookbook operands and exact corpse stages, refreshed by m42_hot_profile_inventory.py.
    ("M42-HOT-CUISINE", 45),
    ("M18-FIRST-DRAGON", 4),
    // M35 quest callback closure: blue legs 645, star amulet 3014,
    // hat of the mad 3210, Dreamer bread 3602 and certificate 6498. Canonical
    // definitions and quest_callback_profiles.py qualify every identity.
    ("M35-CLAIM-SETS", 5),
    // Crystal UID5018 Fanfare access key; exact numbered-key claim qualification.
    ("M35-FANFARE-KEY", 1),
    // Crystal UID6119 complete Goblin Temple bag: canonical pan3466.
    ("M35-GOBLIN-TEMPLE", 1),
];

// q115 quest Items that ITEMCAP admitted with unknown speed and the q115 item-profile
// providers now qualify. Crystal 201189f8 items.xml declares no speed for any of them.
// 397, 9201, 9234, 9308, 9390 and 12057 are the Isle of Evil quest Items.
// 4838, 4846 and 6124 are the Explorer Society powder, parchment and logbook.
const Q115_ZERO_SPEED_IDS: [u32; 26] = [
    397, 4049, 4050, 4838, 4846, 6018, 6124, 9114, 9115, 9201, 9234, 9308, 9390, 9696, 9697, 9698,
    9699, 12057, 12252, 12557, 20053, 20054, 20169, 20170, 21192, 21208,
];

fn expected_qengine_reward_speed(key: &str) -> Option<i32> {
    match key {
        "oteryn:item.tibia.i3456"
        | "oteryn:item.tibia.i31266"
        | "oteryn:item.tibia.i31268"
        // Oramond survey rewards are not equipment and carry no speed.
        | "oteryn:item.tibia.i9233"
        | "oteryn:item.tibia.i9235"
        | "oteryn:item.tibia.i9251"
        // Demon's Lullaby reward dolls are not equipment and carry no speed.
        | "oteryn:item.tibia.i12178"
        | "oteryn:item.tibia.i12575"
        | "oteryn:item.tibia.i12576"
        | "oteryn:item.tibia.i12577"
        | "oteryn:item.tibia.i12578"
        | "oteryn:item.tibia.i30362"
        | "oteryn:item.tibia.i30363"
        | "oteryn:item.tibia.i30364"
        // The Hunt for the Sea Serpent bait is a tool, not equipment, and carries no speed.
        | "oteryn:item.tibia.i939"
        // Dream Warden quest items (ancient dream, tea cup, tea spoon, bowl of tea leaves)
        // are not equipment and carry no speed.
        | "oteryn:item.tibia.i20047"
        | "oteryn:item.tibia.i20094"
        | "oteryn:item.tibia.i20138"
        | "oteryn:item.tibia.i20139"
        | "oteryn:item.tibia.i20189"
        | "oteryn:item.tibia.i20190"
        | "oteryn:item.tibia.i20210"
        // Crystal 201189f8 items.xml key fragments 27263-27269 are not equipment and
        // carry no speed.
        | "oteryn:item.tibia.i27263"
        | "oteryn:item.tibia.i27264"
        | "oteryn:item.tibia.i27265"
        | "oteryn:item.tibia.i27266"
        | "oteryn:item.tibia.i27267"
        | "oteryn:item.tibia.i27268"
        | "oteryn:item.tibia.i27269" => None,
        "oteryn:item.tibia.i16110" | "oteryn:item.tibia.i16112" => Some(15),
        "oteryn:item.tibia.i19357" => Some(10),
        _ => Some(0),
    }
}

#[test]
fn equipment_effects_owner_pinned_production_speed_matches_all_raw_attributes() -> TestResult {
    let input = input()?;
    let profiles: ItemProfilesDocument =
        serde_json::from_slice(&input.item_profiles.as_ref().ok_or("profiles")?.bytes)?;
    // Check each independently captured physical quest Item.
    // Rottin Wood adds the hammer (3460), handcrafted ribbon (12171), and rabbit's foot
    // lucky charm (12173). Crystal 201189f items.xml gives none of them a speed attribute.
    let proof: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../tools/content-schema/native-gameplay/qengine-reward-item-profiles.json"
    )))?;
    let additions = proof["records"]
        .as_array()
        .ok_or("QENGINE2 source profiles")?;
    let mut added_keys = std::collections::BTreeSet::new();
    for source in additions {
        let key = source["production_definition"]["production_key"]
            .as_str()
            .ok_or("QENGINE2 source key")?;
        assert!(
            added_keys.insert(key),
            "duplicate QENGINE2 source key {key}"
        );
        let profile = profiles
            .records
            .iter()
            .find(|row| row.production_definition.production_key == key)
            .ok_or_else(|| format!("missing QENGINE2 source profile {key}"))?;
        assert!(profile.admission.materializable, "{key}");
        assert_eq!(
            profile.attributes.speed_bonus,
            expected_qengine_reward_speed(key),
            "{key}"
        );
    }
    for id in [3029, 3035, 3205, 3212, 3234, 3607] {
        assert!(added_keys.contains(format!("oteryn:item.tibia.i{id}").as_str()));
    }
    // QENGINE2 identities: generated begin
    assert_eq!(added_keys.len(), 398);
    assert_eq!(
        added_keys,
        std::collections::BTreeSet::from([
            "oteryn:item.tibia.i10198",
            "oteryn:item.tibia.i10199",
            "oteryn:item.tibia.i10218",
            "oteryn:item.tibia.i10247",
            "oteryn:item.tibia.i11372",
            "oteryn:item.tibia.i11426",
            "oteryn:item.tibia.i11541",
            "oteryn:item.tibia.i11544",
            "oteryn:item.tibia.i11545",
            "oteryn:item.tibia.i11546",
            "oteryn:item.tibia.i11547",
            "oteryn:item.tibia.i11548",
            "oteryn:item.tibia.i11549",
            "oteryn:item.tibia.i11550",
            "oteryn:item.tibia.i11551",
            "oteryn:item.tibia.i11552",
            "oteryn:item.tibia.i11700",
            "oteryn:item.tibia.i11701",
            "oteryn:item.tibia.i12171",
            "oteryn:item.tibia.i12173",
            "oteryn:item.tibia.i12178",
            "oteryn:item.tibia.i12186",
            "oteryn:item.tibia.i12187",
            "oteryn:item.tibia.i12189",
            "oteryn:item.tibia.i12260",
            "oteryn:item.tibia.i12413",
            "oteryn:item.tibia.i12517",
            "oteryn:item.tibia.i12526",
            "oteryn:item.tibia.i12533",
            "oteryn:item.tibia.i12534",
            "oteryn:item.tibia.i12535",
            "oteryn:item.tibia.i12575",
            "oteryn:item.tibia.i12576",
            "oteryn:item.tibia.i12577",
            "oteryn:item.tibia.i12578",
            "oteryn:item.tibia.i12599",
            "oteryn:item.tibia.i12601",
            "oteryn:item.tibia.i12785",
            "oteryn:item.tibia.i12803",
            "oteryn:item.tibia.i131",
            "oteryn:item.tibia.i133",
            "oteryn:item.tibia.i135",
            "oteryn:item.tibia.i136",
            "oteryn:item.tibia.i138",
            "oteryn:item.tibia.i139",
            "oteryn:item.tibia.i140",
            "oteryn:item.tibia.i14021",
            "oteryn:item.tibia.i14022",
            "oteryn:item.tibia.i14023",
            "oteryn:item.tibia.i14682",
            "oteryn:item.tibia.i15698",
            "oteryn:item.tibia.i15703",
            "oteryn:item.tibia.i15801",
            "oteryn:item.tibia.i15802",
            "oteryn:item.tibia.i16094",
            "oteryn:item.tibia.i16099",
            "oteryn:item.tibia.i16101",
            "oteryn:item.tibia.i16103",
            "oteryn:item.tibia.i16104",
            "oteryn:item.tibia.i16105",
            "oteryn:item.tibia.i16106",
            "oteryn:item.tibia.i16107",
            "oteryn:item.tibia.i16109",
            "oteryn:item.tibia.i16110",
            "oteryn:item.tibia.i16111",
            "oteryn:item.tibia.i16112",
            "oteryn:item.tibia.i16116",
            "oteryn:item.tibia.i16128",
            "oteryn:item.tibia.i16129",
            "oteryn:item.tibia.i16153",
            "oteryn:item.tibia.i16154",
            "oteryn:item.tibia.i16165",
            "oteryn:item.tibia.i16167",
            "oteryn:item.tibia.i16242",
            "oteryn:item.tibia.i17668",
            "oteryn:item.tibia.i17669",
            "oteryn:item.tibia.i17670",
            "oteryn:item.tibia.i17671",
            "oteryn:item.tibia.i17672",
            "oteryn:item.tibia.i17673",
            "oteryn:item.tibia.i17674",
            "oteryn:item.tibia.i17675",
            "oteryn:item.tibia.i17676",
            "oteryn:item.tibia.i17677",
            "oteryn:item.tibia.i17678",
            "oteryn:item.tibia.i17679",
            "oteryn:item.tibia.i17680",
            "oteryn:item.tibia.i17681",
            "oteryn:item.tibia.i18118",
            "oteryn:item.tibia.i18119",
            "oteryn:item.tibia.i18120",
            "oteryn:item.tibia.i18121",
            "oteryn:item.tibia.i18262",
            "oteryn:item.tibia.i18263",
            "oteryn:item.tibia.i18264",
            "oteryn:item.tibia.i18265",
            "oteryn:item.tibia.i18935",
            "oteryn:item.tibia.i18936",
            "oteryn:item.tibia.i18970",
            "oteryn:item.tibia.i18971",
            "oteryn:item.tibia.i18972",
            "oteryn:item.tibia.i18973",
            "oteryn:item.tibia.i18974",
            "oteryn:item.tibia.i18975",
            "oteryn:item.tibia.i18976",
            "oteryn:item.tibia.i18977",
            "oteryn:item.tibia.i18978",
            "oteryn:item.tibia.i18979",
            "oteryn:item.tibia.i18980",
            "oteryn:item.tibia.i18981",
            "oteryn:item.tibia.i18982",
            "oteryn:item.tibia.i18983",
            "oteryn:item.tibia.i18984",
            "oteryn:item.tibia.i18985",
            "oteryn:item.tibia.i19083",
            "oteryn:item.tibia.i19150",
            "oteryn:item.tibia.i19151",
            "oteryn:item.tibia.i19152",
            "oteryn:item.tibia.i19153",
            "oteryn:item.tibia.i19154",
            "oteryn:item.tibia.i19155",
            "oteryn:item.tibia.i19156",
            "oteryn:item.tibia.i19203",
            "oteryn:item.tibia.i19204",
            "oteryn:item.tibia.i19205",
            "oteryn:item.tibia.i19206",
            "oteryn:item.tibia.i19207",
            "oteryn:item.tibia.i19214",
            "oteryn:item.tibia.i19216",
            "oteryn:item.tibia.i19218",
            "oteryn:item.tibia.i19219",
            "oteryn:item.tibia.i19356",
            "oteryn:item.tibia.i19357",
            "oteryn:item.tibia.i19361",
            "oteryn:item.tibia.i19362",
            "oteryn:item.tibia.i19363",
            "oteryn:item.tibia.i19365",
            "oteryn:item.tibia.i19366",
            "oteryn:item.tibia.i19369",
            "oteryn:item.tibia.i19371",
            "oteryn:item.tibia.i19373",
            "oteryn:item.tibia.i19374",
            "oteryn:item.tibia.i19391",
            "oteryn:item.tibia.i20029",
            "oteryn:item.tibia.i20047",
            "oteryn:item.tibia.i20062",
            "oteryn:item.tibia.i20094",
            "oteryn:item.tibia.i20138",
            "oteryn:item.tibia.i20139",
            "oteryn:item.tibia.i20189",
            "oteryn:item.tibia.i20190",
            "oteryn:item.tibia.i20210",
            "oteryn:item.tibia.i20275",
            "oteryn:item.tibia.i20276",
            "oteryn:item.tibia.i21124",
            "oteryn:item.tibia.i21291",
            "oteryn:item.tibia.i21389",
            "oteryn:item.tibia.i21466",
            "oteryn:item.tibia.i21504",
            "oteryn:item.tibia.i21505",
            "oteryn:item.tibia.i21506",
            "oteryn:item.tibia.i21507",
            "oteryn:item.tibia.i21573",
            "oteryn:item.tibia.i21897",
            "oteryn:item.tibia.i21898",
            "oteryn:item.tibia.i21899",
            "oteryn:item.tibia.i21901",
            "oteryn:item.tibia.i21902",
            "oteryn:item.tibia.i21905",
            "oteryn:item.tibia.i21906",
            "oteryn:item.tibia.i22008",
            "oteryn:item.tibia.i22026",
            "oteryn:item.tibia.i22027",
            "oteryn:item.tibia.i22028",
            "oteryn:item.tibia.i22074",
            "oteryn:item.tibia.i22082",
            "oteryn:item.tibia.i22107",
            "oteryn:item.tibia.i22170",
            "oteryn:item.tibia.i22516",
            "oteryn:item.tibia.i22721",
            "oteryn:item.tibia.i22731",
            "oteryn:item.tibia.i22775",
            "oteryn:item.tibia.i23163",
            "oteryn:item.tibia.i23676",
            "oteryn:item.tibia.i23677",
            "oteryn:item.tibia.i23678",
            "oteryn:item.tibia.i23679",
            "oteryn:item.tibia.i23680",
            "oteryn:item.tibia.i23681",
            "oteryn:item.tibia.i23682",
            "oteryn:item.tibia.i23683",
            "oteryn:item.tibia.i23733",
            "oteryn:item.tibia.i23986",
            "oteryn:item.tibia.i24966",
            "oteryn:item.tibia.i25979",
            "oteryn:item.tibia.i25980",
            "oteryn:item.tibia.i25981",
            "oteryn:item.tibia.i25982",
            "oteryn:item.tibia.i27263",
            "oteryn:item.tibia.i27264",
            "oteryn:item.tibia.i27265",
            "oteryn:item.tibia.i27266",
            "oteryn:item.tibia.i27267",
            "oteryn:item.tibia.i27268",
            "oteryn:item.tibia.i27269",
            "oteryn:item.tibia.i27307",
            "oteryn:item.tibia.i27308",
            "oteryn:item.tibia.i27565",
            "oteryn:item.tibia.i27654",
            "oteryn:item.tibia.i28792",
            "oteryn:item.tibia.i28793",
            "oteryn:item.tibia.i28894",
            "oteryn:item.tibia.i28895",
            "oteryn:item.tibia.i28896",
            "oteryn:item.tibia.i28897",
            "oteryn:item.tibia.i29428",
            "oteryn:item.tibia.i29429",
            "oteryn:item.tibia.i2973",
            "oteryn:item.tibia.i30168",
            "oteryn:item.tibia.i30169",
            "oteryn:item.tibia.i3029",
            "oteryn:item.tibia.i30342",
            "oteryn:item.tibia.i30343",
            "oteryn:item.tibia.i30344",
            "oteryn:item.tibia.i30345",
            "oteryn:item.tibia.i3035",
            "oteryn:item.tibia.i30362",
            "oteryn:item.tibia.i30363",
            "oteryn:item.tibia.i30364",
            "oteryn:item.tibia.i30401",
            "oteryn:item.tibia.i30402",
            "oteryn:item.tibia.i30403",
            "oteryn:item.tibia.i3114",
            "oteryn:item.tibia.i3120",
            "oteryn:item.tibia.i31265",
            "oteryn:item.tibia.i31266",
            "oteryn:item.tibia.i31267",
            "oteryn:item.tibia.i31268",
            "oteryn:item.tibia.i31557",
            "oteryn:item.tibia.i31616",
            "oteryn:item.tibia.i31621",
            "oteryn:item.tibia.i3205",
            "oteryn:item.tibia.i3212",
            "oteryn:item.tibia.i3214",
            "oteryn:item.tibia.i32173",
            "oteryn:item.tibia.i32197",
            "oteryn:item.tibia.i32225",
            "oteryn:item.tibia.i32226",
            "oteryn:item.tibia.i32227",
            "oteryn:item.tibia.i32228",
            "oteryn:item.tibia.i3231",
            "oteryn:item.tibia.i3232",
            "oteryn:item.tibia.i3233",
            "oteryn:item.tibia.i3234",
            "oteryn:item.tibia.i3243",
            "oteryn:item.tibia.i3244",
            "oteryn:item.tibia.i32537",
            "oteryn:item.tibia.i32582",
            "oteryn:item.tibia.i32583",
            "oteryn:item.tibia.i32584",
            "oteryn:item.tibia.i32585",
            "oteryn:item.tibia.i32602",
            "oteryn:item.tibia.i32621",
            "oteryn:item.tibia.i32635",
            "oteryn:item.tibia.i32636",
            "oteryn:item.tibia.i32757",
            "oteryn:item.tibia.i3348",
            "oteryn:item.tibia.i3403",
            "oteryn:item.tibia.i34210",
            "oteryn:item.tibia.i3443",
            "oteryn:item.tibia.i3456",
            "oteryn:item.tibia.i3460",
            "oteryn:item.tibia.i349",
            "oteryn:item.tibia.i3537",
            "oteryn:item.tibia.i3543",
            "oteryn:item.tibia.i3560",
            "oteryn:item.tibia.i3587",
            "oteryn:item.tibia.i3589",
            "oteryn:item.tibia.i3590",
            "oteryn:item.tibia.i3593",
            "oteryn:item.tibia.i3607",
            "oteryn:item.tibia.i36543",
            "oteryn:item.tibia.i36544",
            "oteryn:item.tibia.i36545",
            "oteryn:item.tibia.i3661",
            "oteryn:item.tibia.i36810",
            "oteryn:item.tibia.i36813",
            "oteryn:item.tibia.i37002",
            "oteryn:item.tibia.i37003",
            "oteryn:item.tibia.i37058",
            "oteryn:item.tibia.i37059",
            "oteryn:item.tibia.i37060",
            "oteryn:item.tibia.i3723",
            "oteryn:item.tibia.i37397",
            "oteryn:item.tibia.i3874",
            "oteryn:item.tibia.i39177",
            "oteryn:item.tibia.i39178",
            "oteryn:item.tibia.i39179",
            "oteryn:item.tibia.i39180",
            "oteryn:item.tibia.i39181",
            "oteryn:item.tibia.i39182",
            "oteryn:item.tibia.i39183",
            "oteryn:item.tibia.i39184",
            "oteryn:item.tibia.i39185",
            "oteryn:item.tibia.i39187",
            "oteryn:item.tibia.i39188",
            "oteryn:item.tibia.i39233",
            "oteryn:item.tibia.i39234",
            "oteryn:item.tibia.i39235",
            "oteryn:item.tibia.i4055",
            "oteryn:item.tibia.i4080",
            "oteryn:item.tibia.i4081",
            "oteryn:item.tibia.i4082",
            "oteryn:item.tibia.i43510",
            "oteryn:item.tibia.i43511",
            "oteryn:item.tibia.i43517",
            "oteryn:item.tibia.i4834",
            "oteryn:item.tibia.i4844",
            "oteryn:item.tibia.i4845",
            "oteryn:item.tibia.i4847",
            "oteryn:item.tibia.i4852",
            "oteryn:item.tibia.i4863",
            "oteryn:item.tibia.i4867",
            "oteryn:item.tibia.i4872",
            "oteryn:item.tibia.i4994",
            "oteryn:item.tibia.i50147",
            "oteryn:item.tibia.i50148",
            "oteryn:item.tibia.i50149",
            "oteryn:item.tibia.i50154",
            "oteryn:item.tibia.i50155",
            "oteryn:item.tibia.i50156",
            "oteryn:item.tibia.i5467",
            "oteryn:item.tibia.i5858",
            "oteryn:item.tibia.i5886",
            "oteryn:item.tibia.i5903",
            "oteryn:item.tibia.i5921",
            "oteryn:item.tibia.i5924",
            "oteryn:item.tibia.i5937",
            "oteryn:item.tibia.i5938",
            "oteryn:item.tibia.i5939",
            "oteryn:item.tibia.i5940",
            "oteryn:item.tibia.i5941",
            "oteryn:item.tibia.i5945",
            "oteryn:item.tibia.i5947",
            "oteryn:item.tibia.i5989",
            "oteryn:item.tibia.i6087",
            "oteryn:item.tibia.i6088",
            "oteryn:item.tibia.i6089",
            "oteryn:item.tibia.i6090",
            "oteryn:item.tibia.i6099",
            "oteryn:item.tibia.i6100",
            "oteryn:item.tibia.i6101",
            "oteryn:item.tibia.i6102",
            "oteryn:item.tibia.i6107",
            "oteryn:item.tibia.i6126",
            "oteryn:item.tibia.i6300",
            "oteryn:item.tibia.i6390",
            "oteryn:item.tibia.i6432",
            "oteryn:item.tibia.i646",
            "oteryn:item.tibia.i7181",
            "oteryn:item.tibia.i7253",
            "oteryn:item.tibia.i7282",
            "oteryn:item.tibia.i7283",
            "oteryn:item.tibia.i7284",
            "oteryn:item.tibia.i7285",
            "oteryn:item.tibia.i7289",
            "oteryn:item.tibia.i7320",
            "oteryn:item.tibia.i7321",
            "oteryn:item.tibia.i7322",
            "oteryn:item.tibia.i7323",
            "oteryn:item.tibia.i7459",
            "oteryn:item.tibia.i768",
            "oteryn:item.tibia.i769",
            "oteryn:item.tibia.i770",
            "oteryn:item.tibia.i7754",
            "oteryn:item.tibia.i7785",
            "oteryn:item.tibia.i7845",
            "oteryn:item.tibia.i8044",
            "oteryn:item.tibia.i8191",
            "oteryn:item.tibia.i8192",
            "oteryn:item.tibia.i8720",
            "oteryn:item.tibia.i875",
            "oteryn:item.tibia.i8887",
            "oteryn:item.tibia.i8888",
            "oteryn:item.tibia.i8889",
            "oteryn:item.tibia.i8890",
            "oteryn:item.tibia.i8995",
            "oteryn:item.tibia.i8996",
            "oteryn:item.tibia.i9041",
            "oteryn:item.tibia.i9093",
            "oteryn:item.tibia.i9106",
            "oteryn:item.tibia.i9233",
            "oteryn:item.tibia.i9235",
            "oteryn:item.tibia.i9249",
            "oteryn:item.tibia.i9251",
            "oteryn:item.tibia.i939",
            "oteryn:item.tibia.i9527",
            "oteryn:item.tibia.i9605",
        ])
    );
    // QENGINE2 identities: generated end
    let npc_proof: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../tools/content-schema/native-gameplay/qnpcfx-item-profiles.json"
    )))?;
    let npc_additions = npc_proof["records"]
        .as_array()
        .ok_or("NPC source profiles")?;
    // QNPCFX identities: generated begin
    assert_eq!(npc_additions.len(), 8);
    let npc_keys = npc_additions
        .iter()
        .map(|row| {
            row["production_definition"]["production_key"]
                .as_str()
                .ok_or("NPC profile identity")
        })
        .collect::<Result<std::collections::BTreeSet<_>, _>>()?;
    assert_eq!(
        npc_keys,
        std::collections::BTreeSet::from([
            "oteryn:item.tibia.i27654",
            "oteryn:item.tibia.i52636",
            "oteryn:item.tibia.i7528",
            "oteryn:item.tibia.i7529",
            "oteryn:item.tibia.i7530",
            "oteryn:item.tibia.i7531",
            "oteryn:item.tibia.i7532",
            "oteryn:item.tibia.i919",
        ])
    );
    for key in npc_keys {
        let profile = profiles
            .records
            .iter()
            .find(|row| row.production_definition.production_key == key)
            .ok_or_else(|| format!("missing NPC source profile {key}"))?;
        assert!(profile.admission.materializable, "{key}");
        assert_eq!(profile.attributes.speed_bonus, Some(0), "{key}");
    }
    // QNPCFX identities: generated end
    assert_eq!(
        npc_additions[7]["production_definition"]["production_key"],
        "oteryn:item.tibia.i52636"
    );
    assert_eq!(
        npc_additions[0]["production_definition"]["production_key"],
        "oteryn:item.tibia.i919"
    );
    let jar = profiles
        .records
        .iter()
        .find(|row| row.production_definition.production_key == "oteryn:item.tibia.i27654")
        .ok_or("missing M05 surprise jar profile")?;
    assert!(jar.admission.materializable);
    assert_eq!(jar.attributes.speed_bonus, Some(0));
    let venison = profiles
        .records
        .iter()
        .find(|row| row.production_definition.production_key == "oteryn:item.tibia.i52636")
        .ok_or("missing NPC venison profile")?;
    assert!(venison.admission.materializable);
    assert_eq!(venison.attributes.speed_bonus, Some(0));
    let world_change_proof: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../tools/content-schema/native-gameplay/world-change-item-profiles.json"
    )))?;
    let world_change_records = world_change_proof["records"]
        .as_array()
        .ok_or("world-change profiles")?;
    assert_eq!(world_change_records.len(), 44);
    for source in world_change_records {
        let key = source["production_definition"]["production_key"]
            .as_str()
            .ok_or("world-change key")?;
        let profile = profiles
            .records
            .iter()
            .find(|row| row.production_definition.production_key == key)
            .ok_or_else(|| format!("missing world-change source profile {key}"))?;
        assert!(profile.admission.materializable, "{key}");
        assert_eq!(profile.attributes.speed_bonus, Some(0), "{key}");
    }
    for id in [9585, 9586] {
        let key = format!("oteryn:item.tibia.i{id}");
        let profile = profiles
            .records
            .iter()
            .find(|row| row.production_definition.production_key == key)
            .ok_or_else(|| format!("missing marriage source profile {key}"))?;
        assert!(profile.admission.materializable, "{key}");
        assert_eq!(profile.attributes.speed_bonus, Some(0), "{key}");
    }

    // Independently enumerated source admissions already carried by this lane.
    let source_ids = questpc2_source_profile_cohort::IDS;
    assert_eq!(
        source_ids
            .iter()
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        source_ids.len()
    );
    for id in source_ids {
        let key = format!("oteryn:item.tibia.i{id}");
        let profile = profiles
            .records
            .iter()
            .find(|row| row.production_definition.production_key == key)
            .ok_or_else(|| format!("missing questpc2 source profile {key}"))?;
        assert_eq!(profile.attributes.speed_bonus, Some(0), "{key}");
    }
    let later_main_profiles = PROFILE_ADDITIONS
        .iter()
        .filter(|(name, _)| {
            matches!(
                *name,
                "CLASSIC-QUEST-DOORS"
                    | "ELEPHANT-CORPSES"
                    | "ENGCLAIM-M34"
                    | "ENGNPC-M04"
                    | "ENGNPC-M05"
                    | "ENGNPC2-SLUG-CORPSES"
                    | "M01C-KEY-DOORS"
                    | "M07-CARROT"
                    | "M07-FIRE-BUG"
                    | "M07-LION-TRIALS"
                    | "M18-FIRST-DRAGON"
                    | "M22-TAINTED-TALISMAN"
                    | "M23-LAST-CREEP"
                    | "M26-ENDGAME"
                    | "M30A-HIT-SOURCE"
                    | "M35-CLAIM-SETS"
                    | "M35-FANFARE-KEY"
                    | "M35-GOBLIN-TEMPLE"
                    | "M41"
                    | "M42-HOT-CUISINE"
                    | "M44-LIONS-AMPHORA"
                    | "NPCFIX2-M22"
                    | "QENGINE-REWARDS"
                    | "QM49-ELEMENTAL-SPHERES"
                    | "QM50-ELEVATOR"
                    | "QMECH-M49"
                    | "QMECH-M50"
                    | "QREADY1"
                    | "QREADY1-CLOCKS"
                    | "QREADY1-CRADLE"
                    | "QREADY1-CRAFT"
                    | "QREADY2"
                    | "QUESTPC2-SOURCE-CLOSURE"
                    | "QUESTPC4-STAG-ITEMS"
                    | "QUESTPC4-TREASURE-REWARDS"
                    | "QUESTPC7-HOT-CORPSES"
                    | "QUESTPC7-HOT-FISHBURGER"
                    | "QUESTPC7-MARSH-CORPSES"
                    | "QUESTPC7-REGISTERED-UNION"
                    | "QUESTPC7-SLUG-CORPSES"
                    | "QUESTPC7-SMITH"
                    | "QUESTPC7-SMITH-CORPSES"
                    | "QUESTPC8-MERGED"
                    | "SEASON-W05D"
                    | "SEASON-W18-HOUSE"
                    | "SRV7-M14"
                    | "SRV9-MARRIAGE"
                    | "SRVENC-W02"
                    | "SRVGAP-QUEST-DISGUISE"
                    | "W10-PRIMAL"
                    | "WORLDCHG"
            )
        })
        .map(|(_, count)| count)
        .sum::<usize>();
    assert_eq!(later_main_profiles, 2603);
    const QENGINE2_BASE_PROFILES: usize = 53;
    assert_eq!(additions.len(), QENGINE2_BASE_PROFILES + 345);
    let baseline = ORIGINAL_PROFILES
        + PROFILE_ADDITIONS.iter().map(|(_, n)| n).sum::<usize>()
        + QENGINE2_BASE_PROFILES
        - npc_additions.len()
        - later_main_profiles; // Post-baseline main cohorts are already in the generated delta.
    assert_eq!(baseline, 3663);
    let custody: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../tools/content-schema/native-gameplay/questpc8-equipment-custody-census.json"
    )))?;
    assert_eq!(custody["schema"], 1);
    assert_eq!(custody["base"], "1ae39c7fb9bef09c3cd50d16410374f4134b1676");
    // Source-qualified SRX3 rows join the same complete custody census below.
    assert_eq!(
        custody["base_count"].as_u64(),
        Some(u64::try_from(baseline)?)
    );
    let manifest: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/spells.manifest.json"
    )))?;
    // The regenerated W18 rotation census binds the expanded provider and its SRX-1 base pin.
    for (field, pin) in [
        "item_profiles",
        "item_profile_updates",
        "starting_loadout_item_profiles",
    ]
    .into_iter()
    .zip(custody["inputs"].as_array().ok_or("custody input pins")?)
    {
        assert_eq!(
            pin["path"],
            format!(
                "content/{}",
                manifest[field]["path"].as_str().ok_or("path")?
            )
        );
        assert_eq!(pin["sha256"], manifest[field]["sha256"]);
    }
    let extra = custody["added_keys"]
        .as_array()
        .ok_or("custody additions")?;
    let mut custody_keys = std::collections::BTreeSet::new();
    for key in extra {
        let key = key.as_str().ok_or("custody key")?;
        assert!(custody_keys.insert(key), "duplicate custody identity");
        assert!(
            profiles
                .records
                .iter()
                .any(|p| p.production_definition.production_key == key),
            "missing custody identity {key}"
        );
    }
    assert!(custody_keys.contains("oteryn:item.tibia.i23738"));
    // Main's QUESTPC4 floor/callback cohorts add 26 + 23 keys.
    // They join the same exact regenerated post-base census and are counted once.
    assert_eq!(profiles.records.len(), baseline + custody_keys.len());
    // Independently replay the closed source packets' zero-speed facts;
    // the unchanged per-row raw-ability and unknown-speed checks below still
    // reject loss, invention or accidental overwrite of any prior owner rule.
    for (path, expected_count) in [
        // W18 rotation adds 27 source rows with a qualified zero speed bonus.
        ("house-decoration-profiles.json", 2153),
        ("seasonal-item-profiles.json", 55),
        ("qengine-reward-item-profiles.json", 398),
    ] {
        let source: serde_json::Value = serde_json::from_slice(&std::fs::read(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../../tools/content-schema/native-gameplay")
                .join(path),
        )?)?;
        let records = source["records"]
            .as_array()
            .ok_or("missing source Item profiles")?;
        assert_eq!(records.len(), expected_count, "{path}");
        for source in records {
            let key = source["production_definition"]["production_key"]
                .as_str()
                .ok_or("source Item key")?;
            let actual = profiles
                .records
                .iter()
                .find(|row| row.production_definition.production_key == key)
                .ok_or_else(|| format!("missing source-qualified SEASON profile {key}"))?;
            let expected = if path == "qengine-reward-item-profiles.json" {
                expected_qengine_reward_speed(key)
            } else {
                Some(0)
            };
            assert_eq!(
                source["attributes"]["speed_bonus"],
                serde_json::json!(expected),
                "source speed {path}:{key}"
            );
            assert_eq!(actual.attributes.speed_bonus, expected, "{path}:{key}");
            assert!(actual.admission.materializable, "{path}:{key}");
        }
    }
    for id in [2949, 12369, 14156, 33330, 44179, 52732] {
        let key = format!("oteryn:item.tibia.i{id}");
        let record = profiles
            .records
            .iter()
            .find(|record| record.production_definition.production_key == key)
            .ok_or_else(|| format!("missing source-qualified ITEMHOLD-Q profile {key}"))?;
        assert!(record.admission.materializable, "{key}");
        assert_eq!(record.attributes.speed_bonus, Some(0), "{key}");
    }
    // SRX-1 qualifies zero speed for these 34 newly admitted writing items.
    // The producer preserves 2815/2821/3505/3507 under their existing owners;
    // those four therefore retain their unknown-speed assertions below.
    for id in [
        637, 638, 639, 640, 641, 642, 2598, 2605, 2813, 2814, 2817, 2818, 2819, 2824, 2825, 2826,
        2828, 2829, 2830, 2831, 2832, 2834, 2838, 2839, 2840, 2841, 2843, 2844, 2845, 2846, 2847,
        4842, 4843, 7879,
    ] {
        let key = format!("oteryn:item.tibia.i{id}");
        let record = profiles
            .records
            .iter()
            .find(|record| record.production_definition.production_key == key)
            .ok_or_else(|| format!("missing source-qualified writing profile {key}"))?;
        assert_eq!(record.attributes.speed_bonus, Some(0), "{key}");
        assert!(
            !matches!(record.semantics.equipment, ReferenceItemField::Known(_)),
            "writing profile {key} remains non-equipment",
        );
    }
    for id in [34017, 21348, 21400, 21350, 50166] {
        let key = format!("oteryn:item.tibia.i{id}");
        let record = profiles
            .records
            .iter()
            .find(|record| record.production_definition.production_key == key)
            .ok_or_else(|| format!("missing source-qualified Newhaven profile {key}"))?;
        assert_eq!(record.attributes.speed_bonus, Some(0), "{key}");
    }
    for id in [2859, 3217, 6533, 18931, 19084, 19089, 19129] {
        let key = format!("oteryn:item.tibia.i{id}");
        let record = profiles
            .records
            .iter()
            .find(|record| record.production_definition.production_key == key)
            .ok_or_else(|| format!("missing source-qualified batch 2 profile {key}"))?;
        assert_eq!(record.attributes.speed_bonus, Some(0), "{key}");
    }
    // This expected set comes from the independently pinned source catalogue and the
    // explicit Item admission gaps, never from the native profiles being tested.
    // These are known zero-speed Items, so the pre-existing unknown-speed set below
    // remains unchanged and continues to reject any accidental loss of qualification.
    let soulpit_echo_items: std::collections::BTreeSet<_> =
        crate::domain::soulpit::SOUL_CORE_SOURCE_IDS
            .iter()
            .copied()
            .filter(|id| *id != 47899 && !(53142..=53155).contains(id))
            .chain(std::iter::once(37110))
            .chain(53751..=53774)
            .map(|id| format!("oteryn:item.tibia.i{id}"))
            .collect();
    assert_eq!(soulpit_echo_items.len(), 845);
    for key in soulpit_echo_items {
        let record = profiles
            .records
            .iter()
            .find(|record| record.production_definition.production_key == key)
            .ok_or_else(|| format!("missing source-qualified W06/W07 profile {key}"))?;
        assert_eq!(record.attributes.speed_bonus, Some(0), "{key}");
    }
    // BEGIN GENERATED SOURCE-QUALIFIED ZERO SPEED
    // Pinned source qualifies zero speed for these overlapping custody profiles.
    for key in [
        "oteryn:item.tibia.i173",
        "oteryn:item.tibia.i2833",
        "oteryn:item.tibia.i5805",
        "oteryn:item.tibia.i5806",
        "oteryn:item.tibia.i646",
    ] {
        let record = profiles
            .records
            .iter()
            .find(|record| record.production_definition.production_key == key)
            .ok_or("missing source-qualified zero-speed Item")?;
        assert_eq!(record.attributes.speed_bonus, Some(0), "{key}");
    }
    // END GENERATED SOURCE-QUALIFIED ZERO SPEED
    // These six raid corpse roots also have source profiles with explicit zero speed.
    for id in [18265, 18953, 18970, 18974, 18978, 18982] {
        let key = format!("oteryn:item.tibia.i{id}");
        let record = profiles
            .records
            .iter()
            .find(|record| record.production_definition.production_key == key)
            .ok_or("missing raid corpse profile")?;
        assert_eq!(record.attributes.speed_bonus, Some(0), "{key}");
    }
    // q115 quest Items: Crystal 201189f8 items.xml declares no speed.
    for id in Q115_ZERO_SPEED_IDS {
        let key = format!("oteryn:item.tibia.i{id}");
        let record = profiles
            .records
            .iter()
            .find(|record| record.production_definition.production_key == key)
            .ok_or("missing q115 zero-speed profile")?;
        assert_eq!(record.attributes.speed_bonus, Some(0), "{key}");
    }
    let itemcap: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../docs/agents/evidence/ITEMCAP-2026-12-03-outcomes.json"
    )))?;
    let itemcap_outcomes = itemcap["outcomes"]
        .as_object()
        .ok_or("ITEMCAP per-Item outcomes")?;
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let item_index: serde_json::Value =
        serde_json::from_slice(&std::fs::read(root.join("content/items/index.json"))?)?;
    let mut itemcap_equipment = std::collections::BTreeMap::new();
    // ITEMCAP retains the canonical Item's equipment facts. The Item shards
    // supply the expected equipment field independently of the native provider.
    for shard in item_index["shards"].as_array().ok_or("Item shards")? {
        let path = shard.as_str().ok_or("Item shard path")?;
        let shard: serde_json::Value = serde_json::from_slice(&std::fs::read(root.join(path))?)?;
        for row in shard["records"].as_array().ok_or("Item shard records")? {
            let definition = &row["definition"];
            let key = definition["identity"]["key"].as_str().ok_or("Item key")?;
            if itemcap_outcomes
                .get(key)
                .and_then(serde_json::Value::as_str)
                != Some("admitted")
            {
                continue;
            }
            assert_eq!(definition["materializable"].as_bool(), Some(true), "{key}");
            let equipment = definition["semantics"]["equipment"]["state"].as_str() == Some("KNOWN");
            assert!(
                itemcap_equipment
                    .insert(key.to_owned(), equipment)
                    .is_none(),
                "{key}"
            );
        }
    }
    assert_eq!(
        itemcap_equipment
            .keys()
            .map(String::as_str)
            .collect::<std::collections::BTreeSet<_>>(),
        itemcap_outcomes
            .iter()
            .filter(|(_, outcome)| outcome.as_str() == Some("admitted"))
            .map(|(key, _)| key.as_str())
            .collect::<std::collections::BTreeSet<_>>(),
    );

    // xdecay's equipment stages retain their Crystal slots. The other stages
    // carry no equipment, and the provider leaves their raw speed unqualified.
    let decay_equipment = [
        2918, 2919, 2921, 2923, 2925, 2926, 5812, 9039, 9098, 9099, 9392, 9394, 9395, 9398, 9446,
        9447, 9802, 9803, 11585, 12731, 12732, 12733, 12741, 22114, 22889, 22890, 28915, 28916,
        28917, 28918, 37111, 37112, 37113, 37114, 39697, 39698, 39700, 39702, 39703, 50192,
    ]
    .map(|id| format!("oteryn:item.tibia.i{id}"));
    let decay_non_equipment = [
        181, 182, 183, 188, 189, 197, 198, 211, 316, 321, 325, 326, 327, 328, 329, 331, 332, 333,
        334, 335, 336, 337, 338, 339, 340, 341, 342, 343, 344, 345, 346, 1066, 1067, 1080, 2074,
        2131, 2888, 2889, 2890, 2891, 5468, 5469, 5512, 5513, 6494, 6497, 7174, 7175, 7176, 7177,
        7359, 7360, 7925, 7926, 7927, 7928, 7929, 7930, 7931, 8157, 8325, 8326, 8982, 9069, 9070,
        9071, 9072, 9073, 9074, 9075, 9076, 9077, 9078, 10799, 11361, 11754, 14030, 15701, 15704,
        15705, 15706, 15707, 15708, 15709, 15796, 15797, 15798, 15799, 15800, 15816, 15826, 15829,
        15830, 15831, 16169, 16170, 16171, 19075, 19076, 19208, 19209, 19210, 19211, 19212, 19213,
        19217, 19379, 21104, 21105, 21106, 21107, 21125, 21126, 21127, 21128, 21129, 21130, 21131,
        21132, 21161, 21163, 21387, 21396, 21743, 21744, 21851, 21852, 21854, 21855, 21971, 21972,
        22683, 22684, 22689, 22690, 22696, 22697, 33782, 33783, 33790, 33791, 37558, 37560, 39232,
        39696, 42075, 43792, 43793, 43794, 43795, 43796, 43797, 43798, 43799, 43800, 43801, 43810,
        43811, 50242, 50244, 54636,
    ]
    .map(|id| format!("oteryn:item.tibia.i{id}"));

    let content = native(&input)?;
    let mut unknown_speed = std::collections::BTreeSet::new();
    let diary = profiles
        .records
        .iter()
        .find(|r| r.production_definition.production_key == "oteryn:item.tibia.i3212")
        .ok_or("source-qualified White Raven diary")?;
    assert_eq!(diary.attributes.speed_bonus, Some(0));
    assert!(added_keys.contains("oteryn:item.tibia.i3212"));
    for record in profiles.records {
        let abilities = item_ability_profile(&record.semantics)?;
        let sum = abilities.abilities.iter().try_fold(0_i32, |sum, ability| {
            sum.checked_add(match ability {
                ItemAbility::Speed(value) => *value,
                _ => 0,
            })
        });
        if record.attributes.speed_bonus.is_some() {
            assert_eq!(
                sum, record.attributes.speed_bonus,
                "{}",
                record.production_definition.production_key
            );
        } else {
            if record.production_definition.production_key == "oteryn:item.tibia.i31268" {
                // Jorge's Jade Amulet keeps its equipment facts and unknown speed.
                assert!(matches!(
                    record.semantics.equipment,
                    ReferenceItemField::Known(_)
                ));
                assert!(record.admission.materializable);
            } else if matches!(
                record.production_definition.production_key.as_str(),
                "oteryn:item.tibia.i9215"
                    | "oteryn:item.tibia.i9216"
                    | "oteryn:item.tibia.i9217"
                    | "oteryn:item.tibia.i9221"
            ) {
                // The writing admission and Jorge's Jade Amulet retain their equipment
                // facts and portable custody while speed remains unqualified.
                assert!(matches!(
                    record.semantics.equipment,
                    ReferenceItemField::Known(_)
                ));
                assert!(record.admission.materializable);
            } else {
                let key = &record.production_definition.production_key;
                let expected_equipment = itemcap_equipment.get(key).copied();
                let decay_has_equipment = decay_equipment.contains(key);
                assert_eq!(
                    matches!(record.semantics.equipment, ReferenceItemField::Known(_)),
                    expected_equipment.unwrap_or(false) || decay_has_equipment,
                    "{key}"
                );
                if decay_has_equipment || decay_non_equipment.contains(key) {
                    assert!(record.admission.materializable, "{key}");
                }
                if let Some(has_equipment) = expected_equipment {
                    assert!(record.admission.materializable, "{key}");
                    if has_equipment {
                        assert_eq!(sum, Some(0), "{key}");
                    }
                }
            }
            unknown_speed.insert(record.production_definition.production_key.clone());
        }
        let equipment = snapshot(&content, &record.production_definition.production_key, 10);
        assert_eq!(
            speed_term(&equipment, &content),
            Some(0),
            "{}",
            record.production_definition.production_key
        );
    }

    assert_eq!(
        unknown_speed,
        [
            "oteryn:item.tibia.i266".into(),
            "oteryn:item.tibia.i285".into(),
            "oteryn:item.tibia.i3028".into(),
            "oteryn:item.tibia.i3456".into(),
            "oteryn:item.tibia.i10310".into(),
        ]
        .into_iter()
        // I14 preserves unknown speed for the newly admitted non-equipment consumables.
        .chain(
            [236, 237, 239, 268, 283, 284, 3578, 3606, 7643, 7876, 23373]
                .map(|id| format!("oteryn:item.tibia.i{id}")),
        )
        // I14G preserves absent speed for the five additional non-equipment consumables.
        .chain([3250, 7642, 23374, 23375, 23535].map(|id| format!("oteryn:item.tibia.i{id}")))
        // READ-WRITE-1: retain unknown speed for the original readable cohort,
        // except 2598/2605 now explicitly qualified by SRX-1 writing above.
        .chain(
            [
                2012, 2013, 2014, 2015, 2016, 2017, 2021, 2022, 2023, 2024, 2597, 2602, 6121, 6122,
                10322, 12782, 12783,
            ]
            .map(|id| format!("oteryn:item.tibia.i{id}")),
        )
        .chain(
            [
                347, 401, 635, 636, 2815, 2821, 2827, 2833, 2835, 2842, 3505, 3507, 4100, 5785,
                5799, 5805, 5806, 5807, 5956, 6386, 6538, 8150, 8151, 8155, 8156, 8737, 9206, 9207,
                9208, 9209, 9210, 9211, 9212, 9213, 9214, 9215, 9216, 9217, 9218, 9219, 9220, 9221,
                9222, 9223, 9224, 9538, 9614, 15276, 15633, 19072, 19073, 19074, 21445, 27932,
                27933, 27934, 28572, 31266, 31268,
            ]
            .map(|id| format!("oteryn:item.tibia.i{id}")),
        )
        // The fourth-quarter Crystal corpse capture admits these Items with no
        // equipment speed fact.
        .chain(
            [
                2127, 4388, 5997, 6009, 6018, 6038, 6051, 6057, 6061, 6062, 6073, 6076, 6301, 6347,
                8113, 8744, 8961, 8965, 9092, 10393, 10430, 12325, 12658, 12717, 12823, 12834,
                13801, 13860, 13979, 13983, 15865, 15907, 16186, 16193, 17421, 17622, 18225, 18226,
                18242, 18246, 18250, 18261, 18273, 18306, 18937, 18961, 19049, 19059, 20058, 20144,
                21099, 21446, 21977, 22023, 22776, 23553, 23561, 24256, 25071, 25827, 25831, 25866,
                27521, 27536, 27555, 27633, 27637, 27641, 27722, 28617, 28639, 28664, 28667, 28786,
                28794, 28802, 30069, 30099, 30159, 31386, 31409, 31413, 31551, 32702, 32733, 32737,
                32741, 32744, 33977, 33981, 34184, 34185, 34245, 35600, 35686, 36434, 36612, 36684,
                36688, 36692, 36843, 36963, 39212, 39275, 39279, 39295, 39307, 39331, 39712, 42247,
                43754, 43762, 43771, 44656, 48349, 48353, 48362, 48378, 49120, 49124, 49990, 50002,
                51546, 51556, 51572, 51595, 52841, 53119, 54647, 54667, 54670,
            ]
            .map(|id| format!("oteryn:item.tibia.i{id}")),
        )
        // The added Crystal distance-reading profiles and new document carriers
        // retain unknown speed.
        .chain(
            (1979..=1982)
                .chain(5331..=5388)
                .chain(17725..=17800)
                .chain(17862..=17867)
                .chain([54133, 173, 175, 176, 177, 178, 179, 8747, 8748])
                .map(|id| format!("oteryn:item.tibia.i{id}")),
        )
        // MAIL-E09: the parcels and the stamped letter carry no speed attribute.
        .chain([3503, 3504, 3506].map(|id| format!("oteryn:item.tibia.i{id}")))
        // Pink fluid of the Cults of Tibia is a quest object without a speed attribute.
        .chain([25304].map(|id| format!("oteryn:item.tibia.i{id}")))
        // The ordinary Crystal Item packet admits these 133 new non-equipment
        // identities with physical and use policies and no qualified speed.
        .chain(
            [
                229, 646, 836, 904, 3584, 3591, 3726, 3727, 3729, 3730, 3731, 5678, 6125, 6278,
                6392, 7373, 7374, 7376, 8012, 8177, 8255, 8256, 8257, 8258, 8357, 8358, 8359, 8360,
                10219, 11459, 11460, 11461, 11462, 11681, 11683, 11705, 11708, 11714, 11716, 12310,
                13992, 14084, 14085, 17152, 17457, 17820, 17821, 18025, 18026, 21145, 22185, 22187,
                22502, 22503, 22504, 22505, 24382, 24383, 24396, 24903, 24948, 25692, 28520, 30035,
                30036, 30039, 30040, 30049, 30050, 30051, 30052, 30198, 30202, 30833, 30834, 30835,
                30836, 30837, 30838, 30849, 30850, 30851, 30852, 30853, 30854, 30855, 30856, 31494,
                31495, 31496, 31497, 32069, 33632, 33633, 33634, 33635, 33636, 33637, 39660, 39661,
                39666, 39667, 39934, 39935, 39936, 39937, 39938, 39939, 48116, 48495, 48498, 48499,
                48502, 48520, 48522, 48524, 48526, 48528, 48531, 49678, 49679, 49680, 49683, 49684,
                49685, 49686, 49689, 49731, 49732, 49733, 49734, 49735, 49736,
            ]
            .map(|id| format!("oteryn:item.tibia.i{id}")),
        )
        // The three jammed Secret Agent forms have a timer but no equipment speed.
        .chain([9595, 9597, 9599].map(|id| format!("oteryn:item.tibia.i{id}")))
        // The Radiant creature products and imbuement utilities have no qualified speed.
        .chain(
            [
                51442, 51443, 54355, 54356, 54357, 54358, 54359, 54360, 54362
            ]
            .map(|id| format!("oteryn:item.tibia.i{id}")),
        )
        // ITEMCAP portable admissions carry no qualified speed.
        .chain(itemcap_equipment.into_keys())
        .chain(decay_equipment)
        .chain(decay_non_equipment)
        // The q115 quest Items now have the exact donor speed 0, asserted above.
        .filter(|key| {
            !Q115_ZERO_SPEED_IDS
                .iter()
                .any(|id| *key == format!("oteryn:item.tibia.i{id}"))
        })
        // The second Cults of Tibia fluid has a source profile with a known speed.
        .filter(|key| *key != "oteryn:item.tibia.i25305")
        // BEGIN GENERATED KNOWN SPEED EXCLUSIONS
        .filter(|key| ![
            "oteryn:item.tibia.i173",
            "oteryn:item.tibia.i2833",
            "oteryn:item.tibia.i5805",
            "oteryn:item.tibia.i5806",
            "oteryn:item.tibia.i646"
        ]
        .contains(&key.as_str()))
        // END GENERATED KNOWN SPEED EXCLUSIONS
        .collect()
    );
    Ok(())
}

#[test]
fn equipment_effects_owner_time_ring_grants_speed_only_in_ring_slot() -> TestResult {
    let content = native(&input()?)?;
    for slot in 1..=10 {
        let equipment = snapshot(&content, "oteryn:item.tibia.i3090", slot);
        assert_eq!(
            speed_term(&equipment, &content),
            Some(if slot == 8 { 30 } else { 0 }),
            "slot {slot}"
        );
    }
    Ok(())
}

/// I05: custody keeps the inactive time ring 3053; worn, it takes the active 3090's +30 speed
/// (Crystal `items.xml`, `transformEquipTo` 3090, `speed` 30) in the ring slot only.
#[test]
fn equipment_effects_owner_inactive_time_ring_takes_worn_speed_only_in_ring_slot() -> TestResult {
    let content = native(&input()?)?;
    for slot in 1..=10 {
        let equipment = snapshot(&content, "oteryn:item.tibia.i3053", slot);
        assert_eq!(
            speed_term(&equipment, &content),
            Some(if slot == 8 { 30 } else { 0 }),
            "slot {slot}"
        );
    }
    Ok(())
}

/// I05: the active dwarven ring 3099 (Crystal `items.xml:7477-7489`, `suppressdrunk`) suppresses
/// drunkenness in the ring slot only.
#[test]
fn equipment_effects_owner_dwarven_ring_suppresses_drunk_only_in_ring_slot() -> TestResult {
    let content = native(&input()?)?;
    for slot in 1..=10 {
        let equipment = snapshot(&content, "oteryn:item.tibia.i3099", slot);
        let effects = equipment_effects(&equipment, &content).ok_or("effects")?;
        let expected: std::collections::BTreeSet<_> = if slot == 8 {
            [AbilitySuppression::Drunk].into_iter().collect()
        } else {
            Default::default()
        };
        assert_eq!(effects.suppressions, expected, "slot {slot}");
    }
    Ok(())
}

/// I05: custody keeps a skill ring's inactive form; worn, it takes the active form's skill in the
/// ring slot only. Monk Vocation Update 2025-04-08, TibiaWiki Power Ring history: +6 -> +4.
/// Crystal 201189f8 supplies the ring pairs (`items.xml:7339-7350`;
/// `:7422-7457`, sword/axe/club rings 3094/3095/3096 skill 4).
#[test]
fn equipment_effects_owner_inactive_skill_rings_take_worn_skill_only_in_ring_slot() -> TestResult {
    use oteryn_gameplay_content::content::item_abilities::AbilitySkill;
    let content = native(&input()?)?;
    for (base, skill, points) in [
        (3050, AbilitySkill::Fist, 4),
        (3091, AbilitySkill::Sword, 4),
        (3092, AbilitySkill::Axe, 4),
        (3093, AbilitySkill::Club, 4),
    ] {
        for slot in 1..=10 {
            let equipment = snapshot(&content, &format!("oteryn:item.tibia.i{base}"), slot);
            let effects = equipment_effects(&equipment, &content).ok_or("effects")?;
            let expected: std::collections::BTreeMap<_, _> = if slot == 8 {
                [(skill, points)].into_iter().collect()
            } else {
                Default::default()
            };
            assert_eq!(effects.skills, expected, "{base} slot {slot}");
        }
    }
    Ok(())
}

/// The stored and the worn form state the same bonuses; each counts once, also for the leech.
#[test]
fn equipment_effects_owner_worn_form_replaces_the_stored_form() -> TestResult {
    use oteryn_gameplay_content::content::item_abilities::AbilitySkill;
    let content = native(&input()?)?;
    for (base, slot, skills, life_leech) in [
        (
            50147,
            8,
            vec![(AbilitySkill::Fist, 3), (AbilitySkill::MagicLevel, 2)],
            200,
        ),
        (
            50154,
            7,
            vec![(AbilitySkill::Fist, 3), (AbilitySkill::MagicLevel, 1)],
            0,
        ),
    ] {
        let equipment = snapshot(&content, &format!("oteryn:item.tibia.i{base}"), slot);
        let effects = equipment_effects(&equipment, &content).ok_or("effects")?;
        assert_eq!(effects.skills, skills.into_iter().collect(), "{base}");
        let offence = equipped_offence(&equipment, &content).ok_or("offence")?;
        assert_eq!(offence.life_leech, life_leech, "{base}");
    }
    Ok(())
}

#[test]
fn equipment_effects_owner_staff_preserves_monk_equipping_and_reads_crystal_stats() -> TestResult {
    let content = native(&input()?)?;
    let policy = content
        .item_policy("oteryn:item.tibia.i3289", "definition-r1")
        .ok_or("staff native profile")?;
    let semantics = serde_json::to_value(&policy.record().semantics)?;
    let weapon = &semantics["weapon"]["value"];
    for (field, value) in [
        ("weapon_type", serde_json::json!("FIST")),
        ("attack", serde_json::json!(22)),
        ("defense", serde_json::json!(14)),
    ] {
        assert_eq!(
            weapon[field],
            serde_json::json!({"state": "KNOWN", "value": value})
        );
    }
    let patterns = &semantics["equipment"]["value"]["patterns"]["value"];
    assert_eq!(patterns.as_array().ok_or("staff patterns")?.len(), 1);
    for (field, value) in [
        ("vocations", serde_json::json!(["MONK"])),
        ("level", serde_json::json!(15)),
        ("primary_slot", serde_json::json!("WEAPON")),
        ("additional_reserved_slots", serde_json::json!(["SHIELD"])),
    ] {
        assert_eq!(
            patterns[0][field],
            serde_json::json!({"state": "KNOWN", "value": value})
        );
    }
    Ok(())
}

#[test]
fn equipment_effects_owner_reward_boots_grant_speed_only_in_feet() -> TestResult {
    let content = native(&input()?)?;
    for key in ["oteryn:item.tibia.i43884", "oteryn:item.tibia.i43887"] {
        for slot in 1..=10 {
            let equipment = snapshot(&content, key, slot);
            assert_eq!(
                speed_term(&equipment, &content),
                Some(if slot == 4 { 10 } else { 0 }),
                "{key} in durable slot {slot}"
            );
        }
    }
    Ok(())
}

#[test]
fn equipment_effects_owner_potions_in_ammo_and_hands_preserve_contributing_speed() -> TestResult {
    let boosted = fixture_input(
        serde_json::json!([
            {"kind":"SPEED","parameter":{"state":"KNOWN","value":{"kind":"SIGNED_POINTS","value":30}},"evaluation_phase":{"state":"UNKNOWN"},"priority":{"state":"UNKNOWN"},"target_domain":{"state":"UNKNOWN"}}
        ]),
        Some(30),
    )?;
    for (input, expected_speed) in [(input()?, 0), (boosted, 30)] {
        let content = native(&input)?;
        for potion in ["oteryn:item.tibia.i266", "oteryn:item.tibia.i285"] {
            for slot in [10, 5, 6] {
                let mut equipment = snapshot(&content, "oteryn:item.tibia.i2854", 9);
                let mut carried = snapshot(&content, potion, slot);
                carried.items[0].item_instance_id = [3; 16];
                equipment.items.extend(carried.items);
                assert_eq!(
                    speed_term(&equipment, &content),
                    Some(expected_speed),
                    "{potion} in slot {slot} beside speed {expected_speed}"
                );
            }
        }
    }
    Ok(())
}

#[test]
fn equipment_effects_owner_rejects_mismatch_unknown_policy_and_invalid_slots() -> TestResult {
    let content = native(&input()?)?;
    let mut equipment = snapshot(&content, "oteryn:item.tibia.i2854", 9);
    assert!(equipment_effects(&equipment, &content).is_some());
    equipment.content_digest = [0; 32];
    assert!(equipment_effects(&equipment, &content).is_none());
    equipment.content_digest = content.source_digest();
    equipment.items[0].slot = 11;
    assert!(equipment_effects(&equipment, &content).is_none());
    equipment.items[0].slot = 9;
    equipment.items[0].definition.revision_ref = "unknown".into();
    assert!(speed_term(&equipment, &content).is_none());
    equipment.items.clear();
    assert_eq!(speed_term(&equipment, &content), Some(0));
    Ok(())
}

#[test]
fn equipment_effects_owner_uses_primary_slot_and_extra_never_suppresses() -> TestResult {
    let input = fixture_input(
        serde_json::json!([
            {"kind":"SPEED","parameter":{"state":"KNOWN","value":{"kind":"SIGNED_POINTS","value":30}},"evaluation_phase":{"state":"UNKNOWN"},"priority":{"state":"UNKNOWN"},"target_domain":{"state":"UNKNOWN"}},
            {"kind":"SUPPRESS_DROWN","parameter":{"state":"KNOWN","value":{"kind":"BOOLEAN","value":true}},"evaluation_phase":{"state":"UNKNOWN"},"priority":{"state":"UNKNOWN"},"target_domain":{"state":"UNKNOWN"}}
        ]),
        Some(30),
    )?;
    let content = native(&input)?;
    let mut equipment = snapshot(&content, "oteryn:item.tibia.i2854", 9);
    assert_eq!(speed_term(&equipment, &content), Some(30));
    assert_eq!(
        equipment_effects(&equipment, &content)
            .ok_or("effects")?
            .suppressions,
        [AbilitySuppression::Drown].into_iter().collect()
    );
    for slot in [1, 2, 3, 4, 5, 6, 7, 8, 10] {
        equipment.items[0].slot = slot;
        let effects = equipment_effects(&equipment, &content).ok_or("effects")?;
        assert_eq!(effects.speed, 0);
        assert!(effects.suppressions.is_empty());
    }
    Ok(())
}

#[test]
fn equipment_effects_owner_invisibility_reads_worn_item_in_own_slot_only() -> TestResult {
    let invisible = |value| {
        serde_json::json!({"kind":"INVISIBILITY",
          "parameter":{"state":"KNOWN","value":{"kind":"BOOLEAN","value":value}},
          "evaluation_phase":{"state":"UNKNOWN"},"priority":{"state":"UNKNOWN"},"target_domain":{"state":"UNKNOWN"}})
    };
    let content = native(&fixture_input(
        serde_json::json!([invisible(true)]),
        Some(0),
    )?)?;
    for slot in 1..=10 {
        let equipment = snapshot(&content, "oteryn:item.tibia.i2854", slot);
        assert_eq!(
            equipped_invisibility(&equipment, &content),
            Some(if slot == 9 {
                vec![equipment.items[0].item_instance_id]
            } else {
                vec![]
            }),
            "slot {slot}"
        );
    }

    let content = native(&fixture_input(
        serde_json::json!([invisible(false)]),
        Some(0),
    )?)?;
    assert_eq!(
        equipped_invisibility(&snapshot(&content, "oteryn:item.tibia.i2854", 9), &content),
        Some(vec![])
    );

    let content = native(&input()?)?;
    assert_eq!(
        equipped_invisibility(&snapshot(&content, "oteryn:item.tibia.i2854", 9), &content),
        Some(vec![])
    );
    Ok(())
}

#[test]
fn equipment_effects_owner_preserves_unknown_speed_and_rejects_ability_errors() -> TestResult {
    let content = native(&fixture_input(serde_json::json!([]), None)?)?;
    let equipment = snapshot(&content, "oteryn:item.tibia.i2854", 9);
    assert!(speed_term(&equipment, &content).is_none());
    let content = native(&fixture_input(
        serde_json::json!([
            {"kind":"SPEED","parameter":{"state":"UNKNOWN"},"evaluation_phase":{"state":"UNKNOWN"},"priority":{"state":"UNKNOWN"},"target_domain":{"state":"UNKNOWN"}}
        ]),
        Some(0),
    )?)?;
    let equipment = snapshot(&content, "oteryn:item.tibia.i2854", 9);
    assert!(equipment_effects(&equipment, &content).is_none());
    Ok(())
}

#[test]
fn m49_native_corpse_admission_preserves_capacity_and_original_decay() -> TestResult {
    use crate::durability::spell_items_abi::{QualifiedItemDefinition, SpellFieldClass};

    let content = native(&input()?)?;
    for (id, capacity, duration, target) in [
        (8139, 14, 500_000, None),
        (8140, 14, 500_000, None),
        (8141, 11, 500_000, None),
        (8106, 15, 300_000, Some("oteryn:item.tibia.i8107")),
    ] {
        let key = format!("oteryn:item.tibia.i{id}");
        let policy = content
            .item_policy(&key, "definition-r1")
            .ok_or("source corpse policy")?;
        let qualified = QualifiedItemDefinition::from_native_policy(policy)?;
        assert!(qualified.materializable && qualified.movable && qualified.ground_destination);
        assert!(!qualified.inventory_destination);
        assert_eq!(qualified.container_capacity, Some(capacity));
        let decay = qualified.decay.ok_or("source corpse deadline")?;
        assert_eq!(decay.duration_millis, duration);
        assert_eq!(
            decay.target.as_ref().map(|d| d.production_key.as_str()),
            target
        );
        assert_eq!(qualified.field_class, SpellFieldClass::NotField);
    }
    // Energy charge 2126 keeps its original field-condition owner and damage.
    let field = content
        .item_policy("oteryn:item.tibia.i2126", "definition-r1")
        .ok_or("energy field")?;
    assert!(field.record().attributes.field_condition.is_some());
    Ok(())
}
