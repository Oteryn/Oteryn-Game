// Keep delegated lane futures off the shared scenario stack as the integration grows.
use super::*;

// Box large delegated futures without constructing their values in this poll frame.
#[inline(never)]
pub(crate) fn pin_scenario_future<F: std::future::Future>(
    make: impl FnOnce() -> F,
) -> std::pin::Pin<Box<F>> {
    Box::pin(make())
}

macro_rules! pin_scenario_future {
    ($future:expr $(,)?) => {
        pin_scenario_future(|| $future)
    };
}
#[path = "demon_oak.rs"]
mod demon_oak;
#[path = "seasonal_hatch.rs"]
mod seasonal_hatch;

async fn latch_premium(
    root: &crate::durability::DurabilityRoot,
    activation_id: &str,
    switch_over_us: i64,
    latched_at_us: i64,
) -> TestResult {
    use crate::durability::{DurabilityError, premium_activation_latch::PremiumActivationRead};

    let latch = async || {
        root.latch_premium_activation(activation_id, switch_over_us, latched_at_us)
            .await
    };
    let stored = match latch().await {
        Err(DurabilityError::CommitOutcomeUnknown) => {
            root.await_ready().await?;
            match root.read_premium_activation::<()>().await? {
                PremiumActivationRead::Latched(stored) => stored,
                PremiumActivationRead::Empty => latch().await?,
                PremiumActivationRead::PreDelivery(()) => {
                    return Err("read-only premium reconciliation ran a bypass".into());
                }
            }
        }
        result => result?,
    };
    assert_eq!(stored.activation_id, activation_id);
    assert_eq!(stored.switch_over_us, switch_over_us);
    assert_eq!(stored.latched_at_us, latched_at_us);
    Ok(())
}

pub(crate) fn scenario(name: &str, trigger: Position, lever_fixture: bool) -> TestResult {
    scenario_case(name, trigger, lever_fixture, None, None)
}

pub(crate) fn install_rooms<'a>(
    owner: &mut super::super::ComposedFreshAdmission<'a, '_, '_>,
    room: &'a crate::content::QualifiedNativeEntryRoom,
    native_crop: bool,
) {
    owner.rooms =
        crate::gameplay_transport::SeamRooms::new(native_crop.then_some(room), Some(room));
}

#[allow(
    dead_code,
    reason = "per-quest stateless PG cases are independently picked after the common harness"
)]
pub(crate) fn stateless_scenario(
    name: &str,
    trigger: Position,
    expected_destination: Position,
) -> TestResult {
    scenario_case(name, trigger, false, Some(expected_destination), None)
}

type CustomCase =
    for<'a> fn(
        &'a mut crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
        &'a mut AdmittedSession,
        &'a Harness,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = TestResult> + 'a>>;

#[derive(Clone, Copy)]
struct NpcCase {
    play: CustomCase,
    level: Option<u32>,
    premium: bool,
    capacity: usize,
}

#[allow(
    dead_code,
    reason = "the caller tests are mounted in only their PostgreSQL shard"
)]
pub(crate) fn npc_scenario(trigger: Position, case: CustomCase) -> TestResult {
    quest_npc_scenario(trigger, None, false, 16, case)
}

#[allow(
    dead_code,
    reason = "the caller tests are mounted in only their PostgreSQL shard"
)]
pub(crate) fn quest_npc_scenario(
    trigger: Position,
    level: Option<u32>,
    premium: bool,
    capacity: usize,
    play: CustomCase,
) -> TestResult {
    let case = NpcCase {
        play,
        level,
        premium,
        capacity,
    };
    scenario_case(
        "conditional-quest-greetings",
        trigger,
        false,
        None,
        Some(case),
    )
}

#[allow(
    dead_code,
    reason = "used only on the shard mounting the museum recovery case"
)]
pub(crate) fn museum_lever_scenario(trigger: Position, play: CustomCase) -> TestResult {
    let case = NpcCase {
        play,
        level: Some(100),
        premium: true,
        capacity: 16,
    };
    scenario_case("museum_lever_33299", trigger, false, None, Some(case))
}

#[allow(
    dead_code,
    reason = "used only on the shard mounting acquisition_routes"
)]
pub(crate) fn after_brainstealer(play: CustomCase) -> TestResult {
    use super::super::too_hot_finale_fixtures::{NAME, START};
    let case = NpcCase {
        play,
        level: None,
        premium: false,
        capacity: 16,
    };
    scenario_case(NAME, START, false, None, Some(case))
}

fn scenario_case(
    name: &str,
    trigger: Position,
    lever_fixture: bool,
    stateless_destination: Option<Position>,
    custom: Option<NpcCase>,
) -> TestResult {
    use super::super::demon_helmet_access_fixtures as demon_helmet;
    let demon_access = demon_helmet::matches(name);
    let yakchal = name == super::super::ice_islands_ritual_fixtures::NAME;
    use super::super::calassa_comb_door_fixtures as calassa_comb_door;
    let calassa = name.starts_with(calassa_comb_door::PREFIX);
    use super::super::beregar_railway_fixtures as beregar_railway;
    let beregar_journey = name == beregar_railway::NAME;
    let beregar = name.starts_with("the_hidden_city_of_beregar/");
    let beregar_foundation = beregar && name.ends_with("/bridge-foundation");
    let spirithunters = name == super::super::spirithunters_fixtures::NAME;
    use super::super::crystal_warlord_outfits_journey_fixtures as crystal_warlord;
    let crystal_journey = name == crystal_warlord::NAME;
    let explorer = name == super::super::explorer_society_journey_fixtures::NAME;
    let classic_native = name.strip_prefix("classic-native-");
    let document = classic_native
        .and_then(|route| route.strip_prefix("document-"))
        .map(super::super::quest_journey_document_fixtures::load)
        .transpose()?;
    let trigger = document.as_ref().map_or(trigger, |document| document.start);
    let premium_document = document.as_ref().is_some_and(|document| document.premium);
    let premium_classic_reward = premium_document
        || matches!(
            classic_native,
            Some(
                "q6-stealth-ring"
                    | "double-hero-journey"
                    | "q3-lone-medusa"
                    | "elephant-tusk-journey"
                    | "q6-studded-legs"
                    | "q6-studded-shield"
                    | "q7-troll-cave"
                    | "q7-wedding-ring"
            )
        );
    let barbarian = classic_native == Some("barbarian-test");
    let (name, variant) = name.split_once('#').unwrap_or((name, ""));
    let venore_journey = name == "authored-venore" && variant == "full-journey";
    let tinder_ice = name == "tinder-box/ice-3-20358-crack";
    let rookie_pile = name == super::super::q115_rookie_mission02_fixtures::NAME;
    let (name, grave_report_case) = match name.strip_prefix("questpc7-grave/") {
        Some(case) => ("questpc7-grave", Some(case)),
        None => (name, None),
    };
    let past_oberon_objective = name == "authored-secret-library-completed-oberon";
    let past_scarlett_objective = name == "questpc7-grave-completed-scarlett";
    let name = match name {
        "authored-secret-library-completed-oberon" => "authored-secret-library",
        "questpc7-grave-completed-scarlett" => "questpc7-grave",
        other => other,
    };
    let blood_brothers = name.starts_with("blood-brothers-");
    let sidec_npc = name.starts_with("sidec-");
    let name = name.strip_prefix("sidec-").unwrap_or(name);
    let (name, offseason) = match name {
        "authored-tinder-box-offseason" => ("authored-tinder-box", true),
        "qengine-rewards-m23-last-creep-offseason" => ("qengine-rewards-m23-last-creep", true),
        _ => (name, false),
    };
    use super::super::koshei_the_deathless_journey_fixtures as koshei_cases;
    let koshei = matches!(
        name,
        koshei_cases::NAME | koshei_cases::SPATIAL | koshei_cases::KICK | koshei_cases::LOSS
    );
    let cyclops_amulet = matches!(
        name,
        "questpc7-friends-draconian-amulet-replaces-steel"
            | "questpc7-friends-draconian-locked-soul-orb"
    );
    use super::super::new_frontier_journey_fixtures;
    let recover_bait = name == new_frontier_journey_fixtures::BAIT_RECOVERY;
    let frontier = matches!(
        name,
        new_frontier_journey_fixtures::NAME
            | new_frontier_journey_fixtures::BAIT_RECOVERY
            | new_frontier_journey_fixtures::HORIZONS
            | new_frontier_journey_fixtures::POLISHER_RETRY
    );
    let thieves = name == super::super::q115_thieves_guild_fixtures::NAME;
    let sarina_vine = name.starts_with("thieves-guild-sarina-vine-");
    let inquisition_ward = name == "inquisition-portal-2168";
    let inquisition_reward = name == "inquisition-reward-1300";
    let vampire_coffin = super::super::inquisition_coffin_recovery_fixtures::matches(name);
    let dread_lord_retirement = name == "dreamer-dread-lord-scroll/retirement";
    let dread_lord_rebuild = name == "dreamer-dread-lord-scroll/rebuild";
    let name = if dread_lord_retirement || dread_lord_rebuild {
        "dreamer-dread-lord-scroll"
    } else {
        name
    };
    let foolish_basket = name == super::super::what_a_foolish_quest_fixtures::BASKET;
    let classic_access = super::super::classic_quest_parity_fixtures::access(name);
    let classic_ice = classic_access.is_some_and(|access| {
        super::super::classic_quest_parity_fixtures::ICE_DELIVERY.contains(&access.name)
    });
    let engenc_asura = name.starts_with("engenc-asura-native-");
    let full_asura = name == super::super::engenc_asura_dispatch_fixtures::FULL_JOURNEY;
    let full_bewitched = name == super::super::qready1_world_clocks_fixtures::COMPLETE_BEWITCHED;
    let annual_vintage = name == super::super::annual_vintage_journey_fixtures::NAME;
    let pirate_torch = name == super::super::pirate_torch_journey_fixtures::NAME;
    let cook_journey = name == super::super::cook_journey_fixtures::NAME;
    let recifar = name == super::super::recifar_fixtures::NAME;
    let maior = name == super::super::maior_native_fixtures::NAME;
    let light = name == super::super::thalassara_light_fixtures::NAME;
    let phosphorus_difficulty = name == super::super::phosphorus_fight_fixtures::DIFFICULTY_NAME;
    let phosphorus_fight =
        phosphorus_difficulty || name == super::super::phosphorus_fight_fixtures::NAME;
    let phosphorus_field = name == super::super::phosphorus_field_fixtures::NAME;
    let mimar = name == super::super::mimar_encounter_fixtures::NAME;
    let recifar_gong = recifar && variant == super::super::recifar_fixtures::GONG_VARIANT;
    let doctor_marrow = recifar && variant == super::super::recifar_fixtures::MARROW_VARIANT;
    let within_tides = name == super::super::shards_research_fixtures::WITHIN_TIDES;
    let within_aster =
        within_tides && variant == super::super::shards_research_fixtures::ASTER_VARIANT;
    let within_marapur =
        within_tides && variant == super::super::shards_research_fixtures::MARAPUR_VARIANT;
    let coastal_timira =
        within_tides && variant == super::super::shards_research_fixtures::COASTAL_TIMIRA_VARIANT;
    let within_coastal = coastal_timira
        || (within_tides && variant == super::super::shards_research_fixtures::COASTAL_VARIANT);
    let within_secret =
        within_tides && variant == super::super::shards_research_fixtures::SECRET_VARIANT;
    let within_winter =
        within_tides && variant == super::super::shards_research_fixtures::WINTER_VARIANT;
    let timira_ending = within_tides && variant == super::super::timira_fixtures::ENDING_VARIANT;
    let timira_shore = within_tides && variant == super::super::timira_fixtures::SHORE_VARIANT;
    let timira_waves = within_tides && variant == super::super::timira_fixtures::WAVES_VARIANT;
    let timira_bonus = within_tides && variant == super::super::timira_fixtures::BONUS_VARIANT;
    let timira_party = within_tides && variant == super::super::timira_fixtures::PARTY_VARIANT;
    let within_timira = timira_ending
        || timira_shore
        || timira_waves
        || timira_bonus
        || timira_party
        || (within_tides && variant == super::super::timira_fixtures::VARIANT);
    let within_observatory = within_tides && variant == super::super::observatory_fixtures::VARIANT;
    let within_lovers = within_tides && variant == super::super::lovers_fixtures::VARIANT;
    let within_nihaka = within_tides && variant == super::super::nihaka_fixtures::VARIANT;
    let within_mountains = within_tides && variant == super::super::mountainous_fixtures::VARIANT;
    let magnolia = name == super::super::shards_research_fixtures::NAME
        && variant == super::super::magnolia_fixtures::VARIANT;
    let full_shards = name == super::super::shards_research_fixtures::NAME
        && variant == super::super::shards_research_fixtures::FULL_VARIANT;
    let seal_chapter = name == super::super::shards_research_fixtures::SEALING;
    let shards_research =
        within_tides || seal_chapter || name == super::super::shards_research_fixtures::NAME;
    let carrot = name.starts_with("m07-carrot-");
    let ring_offering = name == "m07-ring-offering"
        || name == super::super::m07_dreamer_ring_lost_ack_fixtures::NAME;
    let tower_defence = name == super::super::tower_defence_journey_fixtures::NAME;
    use super::super::too_hot_finale_fixtures as too_hot_finale;
    let too_hot_finale = name == too_hot_finale::NAME;
    let too_hot_research = name == super::super::too_hot_research_fixtures::NAME;
    let m07_too_hot = name.starts_with("m07/too-hot-column-") || too_hot_research;
    let m07_repair = name.starts_with("m07/machinery-repair-");
    let m07_machinery = name.starts_with("m07/machinery-");
    let m07_machinery_level49 = m07_machinery && name.ends_with("-level49");
    let demon_oak = matches!(name, demon_oak::NAME | demon_oak::REWARD);
    let m07_realm = name == super::super::m07_realm_trials_fixtures::NAME;
    let source_reward = matches!(
        name,
        "m07/realm-draconia-book" | "m07/realm-reward" | "crystal-wand-twinkiller"
    );
    let lion_trial = matches!(
        name,
        "lions-rock-strength-first" | "lions-rock-beauty" | "lions-rock-tears"
    );
    let m07_lion = name.starts_with("m07/lion-");
    let dread_lord = name == "dreamer-dread-lord-scroll";
    let nightmare_document =
        name == super::super::nightmare_document_levers_fixtures::NIGHTMARE_DOCUMENT;
    use super::super::m07_dreamer_riddle_fixtures;
    let dreamer_riddle = m07_dreamer_riddle_fixtures::matches(name);
    let m07_dreamer = name.starts_with("m07/dreamer-lever-");
    let m49 = name.starts_with("m49-");
    let qm03 = name.starts_with("qm03/");
    use super::super::gravedigger_amphora_fixtures as drefia;
    let gravedigger = name == drefia::NAME;
    let qm47 = name == "barbarian-test-mead-native";
    use super::super::q115_druid_griffinclaw_fixtures as q115_druid_griffinclaw;
    let griffinclaw = name == q115_druid_griffinclaw::NAME;
    use super::super::retained_dive_fixtures;
    let retained_dive = retained_dive_fixtures::dive(name);
    let sea_serpent_telescope = name == "sea-serpent-telescope";
    let m44_flower = name.starts_with("m44-lions-flower-0/");
    let lions_fountain = name == super::super::q115_lions_rock_fixtures::NAME;
    let m44_amphora = name == "m44-lions-amphora-1";
    let m44_lions = name.starts_with("m44-lions-strength/");
    let m44_children = name == "qn1-children-lever-1/ordinary";
    let curos = name == "uneasy-alliance-crystal/curos";
    let m44 = name == "uneasy-alliance-crystal"
        || curos
        || m44_children
        || m44_lions
        || m44_amphora
        || m44_flower;
    let mammoth_recovery = name == "qm48/mammoth-recovery";
    let qm48 = name == "qm48/mammoth" || mammoth_recovery;
    let barbarian_horn = matches!(
        name,
        "barbarian-test/fill-horn" | "barbarian-test/stun-bear"
    );
    let bear_switch = name == "bear-room-stone-switch";
    let m03_use = name == super::super::qengine_m03_use_fixtures::NAME;
    let qd_world = name.starts_with(super::super::qd_world_fixtures::PREFIX);
    let elemental_pin = name.starts_with("qn1-elemental-");
    let qm50 = matches!(
        name,
        "goblin-merchant-elevator-upper" | "goblin-merchant-elevator-upper-busy"
    );
    let q115_pits = name == super::super::qengine_m03_pits_fixtures::TRAP;
    let m03_pits = name == super::super::qengine_m03_pits_fixtures::NAME;
    let nomads_window = name.starts_with(super::super::qengine_m02_use_fixtures::NAME);
    let iceberg_journey = name == super::super::m01b_explore_fixtures::iceberg_raid::JOURNEY;
    let m01b_explore = name.starts_with("m01b/") || iceberg_journey;
    let alawars_vault = name == super::super::alawars_vault_journey_fixtures::NAME;
    let iglues = name == "captain-iglues-left-chest";
    let qready_craft = name == super::super::qready1_crafting_fixtures::NAME;
    let qready_workbench = super::super::qready1_workbenches_fixtures::matches(name);
    let small_ruby = name.starts_with("l6-small-ruby");
    let shared_gate = name.starts_with("l6-tomb-gate-");
    let shared_switch = name.starts_with("l6-tomb-switch-");
    let tomb_native = name.starts_with("l6-tomb-native-");
    let (name, carried_control_loss) = name
        .strip_suffix("/control-loss")
        .map_or((name, false), |name| (name, true));
    let carried_step = name.starts_with("l6-tomb-carried-") || tomb_native;
    let mead = name == "l6/waterskin-of-mead";
    let outlaw_treasure = name == "outlaw-camp-treasure";
    let spirit = name == "qengine-rewards-questpc4-spirit";
    let native_tower = name.starts_with("qengine-rewards-questpc4-native-tower-");
    let paradox_source_probe = native_tower
        || name == "paradox-skulls"
        || name.starts_with("qengine-rewards-questpc4-admission-");
    let native_switch = name.starts_with("l6-tomb-switch-native-");
    let paradox_forfeit = name == super::super::paradox_tower_journey_fixtures::FORFEIT;
    let paradox_journey =
        paradox_forfeit || name == super::super::paradox_tower_journey_fixtures::NAME;
    let native_upper = name.starts_with("qengine-rewards-questpc4-paradox-upper-");
    let native_story = name.starts_with("qengine-rewards-questpc4-paradox-story-");
    let diprath_room = name.starts_with("l6-diprath-room-");
    let native_signs = name.starts_with("l6-native-signs-");
    let native_flames = name.starts_with("l6-native-flames-");
    let native_room = name.starts_with("l6-native-room-");
    let native_altar = name.starts_with("l6-floor-assembly-native");
    let native_gate = name.starts_with("l6-tomb-gate-native-");
    let last_creep = name.starts_with("qengine-rewards-m23-last-creep");
    let twenty_miles = super::super::qc_twenty_miles_fixtures::matches(name);
    let pinned_qc_world = twenty_miles
        || classic_access.is_some()
        || name.starts_with("m09-treasure-")
        || super::super::qc_lizard_sanctuary_fixtures::matches_world(name);
    let city_story = matches!(
        name,
        super::super::qh_authored_cases_fixtures::TOP_OF_THE_CITY
            | super::super::qh_authored_cases_fixtures::AMBUSH
    );
    if city_story {
        let callback = super::super::qh_authored_cases_fixtures::callback(name)?;
        assert_eq!(
            callback.selector.position,
            Some(trigger),
            "cellar crate scenario trigger"
        );
    }
    let tibia_tales_hallowed = name == "qengine-rewards-tibia-tales-hallowed";
    let tibia_tales_physical = matches!(
        name,
        "qengine-rewards-tibia-tales-spider-cult" | "qengine-rewards-tibia-tales-jack"
    );
    let ghost_cliff = name == "waterfall-cliff" && variant == "ghost";
    let cursed_crystal_vortex = name == "cursed-crystal-vortex";
    let cursed_crystal_stairs = name.starts_with("crystal-stairs-");
    let eroth_mirror = matches!(
        name,
        "qengine-rewards-eroth-start" | "qengine-rewards-eroth-legacy"
    );
    use super::super::liquid_black_seashell_fixtures as seashell;
    let liquid_black = name == seashell::NAME;
    let hot_cuisine_books = name == "m42-hot-cookbooks";
    let orcsoberfest = name.starts_with("authored-orcsoberfest-ferry");
    let katana_lever = name == "katana-hidden-lever";
    use super::super::courtyard_sightline_fixtures as courtyard;
    let courtyard_sightline = name == courtyard::NAME;
    let hunter_hymn = name == "hunter-hymn-piano";
    use super::super::questpc7_eligibility_fixtures::{
        MAKE_BELIEVE_CASE, POCARO, STOREHOUSE, WAYLAND,
    };
    let make_believe = name == MAKE_BELIEVE_CASE;
    use super::super::lantern_standard_fixtures as lantern;
    let lantern_standard = name == lantern::NAME;
    let spike_pad = name.starts_with("spike/transform-");
    use super::super::cartography_101_fixtures as cartography_case;
    let cartography = name == cartography_case::NAME;
    let native_crop = crystal_journey
        || venore_journey
        || beregar_journey
        || cartography
        || lantern_standard
        || make_believe
        || spike_pad
        || courtyard_sightline
        || classic_native.is_some()
        || hot_cuisine_books
        || liquid_black
        || pinned_qc_world
        || orcsoberfest
        || sea_serpent_telescope
        || retained_dive.is_some()
        || inquisition_reward
        || katana_lever
        || hunter_hymn
        || eroth_mirror
        || sarina_vine
        || cursed_crystal_stairs
        || cursed_crystal_vortex
        || tibia_tales_hallowed
        || tibia_tales_physical
        || explorer
        || spirithunters
        || koshei
        || frontier
        || city_story
        || m03_use
        || qd_world
        || engenc_asura
        || cook_journey
        || shards_research
        || recifar
        || mimar
        || maior
        || light
        || phosphorus_field
        || phosphorus_fight
        || full_bewitched
        || annual_vintage
        || pirate_torch
        || m49
        || qm03
        || qm47
        || gravedigger
        || qm50
        || m44
        || lions_fountain
        || too_hot_finale
        || m07_too_hot
        || last_creep
        || elemental_pin
        || m07_machinery
        || m07_realm
        || demon_oak
        || m07_lion
        || lion_trial
        || m07_dreamer
        || dreamer_riddle
        || dread_lord
        || nightmare_document
        || qready_workbench
        || qready_craft
        || iglues
        || source_reward
        || m03_pits
        || q115_pits
        || nomads_window
        || qm48
        || barbarian_horn
        || bear_switch
        || m01b_explore
        || alawars_vault
        || small_ruby
        || mead
        || outlaw_treasure
        || spirit
        || tomb_native
        || native_tower
        || native_switch
        || native_gate
        || native_altar
        || native_room
        || native_flames
        || native_signs
        || diprath_room
        || native_story
        || native_upper
        || paradox_journey
        || demon_access;
    let erayo = name == super::super::assassin_erayo_fixtures::NAME;
    let start = if let Some(dive) = retained_dive {
        dive.start
    } else if crystal_journey {
        crystal_warlord::START
    } else if beregar_journey {
        beregar_railway::START
    } else if beregar_foundation {
        Position {
            x: trigger.x + 1,
            ..trigger
        }
    } else if demon_access {
        demon_helmet::start(name)?
    } else if orcsoberfest || yakchal {
        Position {
            y: trigger.y - 1,
            ..trigger
        }
    } else if cartography || cursed_crystal_vortex {
        trigger
    } else if erayo {
        Position {
            x: trigger.x + 1,
            ..trigger
        }
    } else if calassa || inquisition_ward {
        Position {
            y: trigger.y - 1,
            ..trigger
        }
    } else if tinder_ice {
        Position {
            x: trigger.x + 1,
            ..trigger
        }
    } else if spike_pad {
        Position {
            y: trigger.y - 1,
            ..trigger
        }
    } else if classic_native.is_some() {
        trigger
    } else if name == "crystal-wand-twinkiller" {
        Position {
            y: trigger.y + 1,
            ..trigger
        }
    } else if vampire_coffin {
        super::super::inquisition_coffin_recovery_fixtures::staging(name)?
    } else if twenty_miles {
        super::super::qc_twenty_miles_fixtures::START
    } else if sarina_vine {
        let reverse = if name.ends_with("-climb") {
            "thieves-guild-sarina-vine-descend"
        } else {
            "thieves-guild-sarina-vine-climb"
        };
        callback(reverse)?
            .teleport
            .ok_or("Sarina vine starting tile")?
    } else if tibia_tales_hallowed {
        super::super::tibia_tales_fixtures::HALLOWED_START
    } else if liquid_black {
        seashell::START
    } else if tibia_tales_physical {
        super::super::tibia_tales_fixtures::physical_start(trigger)
    } else if hot_cuisine_books {
        Position {
            x: 33066,
            y: 32529,
            floor: -5,
        }
    } else if hunter_hymn {
        Position {
            x: trigger.x + 1,
            ..trigger
        }
    } else if katana_lever {
        super::super::classic_katana_lever_fixtures::START
    } else if let Some(access) = classic_access {
        access.start
    } else if outlaw_treasure {
        super::super::outlaw_camp_treasure_fixtures::START
    } else if alawars_vault {
        super::super::alawars_vault_journey_fixtures::START
    } else if explorer {
        super::super::explorer_society_journey_fixtures::START
    } else if frontier {
        super::super::new_frontier_journey_fixtures::start()
    } else if matches!(name, "qengine-rewards-smith-story" | "authored-smith-cache") {
        let entry = callback("authored-smith-cache")?
            .selector
            .position
            .ok_or("smith cache approach")?;
        Position {
            x: entry.x - 1,
            ..entry
        }
    } else if courtyard_sightline {
        courtyard::START
    } else if m03_use {
        Position {
            x: 32429,
            y: 32167,
            floor: -8,
        }
    } else if super::super::qc_lizard_sanctuary_fixtures::matches_world(name) {
        super::super::qc_lizard_sanctuary_fixtures::START
    } else if lantern_standard {
        lantern::START
    } else if name == super::super::qh_authored_cases_fixtures::small_ruby::NAME {
        super::super::qh_authored_cases_fixtures::small_ruby::START
    } else if city_story {
        super::super::qh_authored_cases_fixtures::city_start()
    } else if super::super::qh_authored_cases_fixtures::is_dig(name) {
        super::super::qh_authored_cases_fixtures::dig_start()
    } else if qd_world {
        super::super::qd_world_fixtures::start(name)?
    } else if koshei {
        super::super::koshei_the_deathless_journey_fixtures::STAGING
    } else if magnolia {
        super::super::magnolia_fixtures::START
    } else if doctor_marrow {
        super::super::recifar_fixtures::MARROW_APPROACH
    } else if recifar_gong {
        super::super::recifar_fixtures::GONG_APPROACH
    } else if recifar {
        super::super::recifar_fixtures::START
    } else if phosphorus_fight {
        super::super::phosphorus_fight_fixtures::START
    } else if phosphorus_field {
        super::super::phosphorus_field_fixtures::START
    } else if light {
        super::super::thalassara_light_fixtures::START
    } else if maior {
        super::super::maior_native_fixtures::START
    } else if mimar {
        super::super::mimar_encounter_fixtures::START
    } else if seal_chapter {
        super::super::shards_research_fixtures::SEAL_APPROACH
    } else if within_marapur {
        super::super::shards_research_fixtures::MARAPUR_APPROACH
    } else if within_coastal {
        super::super::shards_research_fixtures::COASTAL_APPROACH
    } else if within_secret {
        super::super::shards_research_fixtures::SECRET_APPROACH
    } else if timira_shore {
        super::super::timira_fixtures::SHORE_APPROACH
    } else if timira_ending {
        super::super::timira_fixtures::CRYSTAL_APPROACH
    } else if within_timira {
        super::super::timira_fixtures::ENTRY_APPROACH
    } else if within_mountains {
        super::super::mountainous_fixtures::START
    } else if within_nihaka {
        super::super::nihaka_fixtures::START
    } else if within_lovers {
        super::super::lovers_fixtures::START
    } else if within_observatory {
        super::super::observatory_fixtures::START
    } else if within_winter {
        super::super::shards_research_fixtures::WINTER_APPROACH
    } else if within_aster {
        super::super::shards_research_fixtures::ASTER_APPROACH
    } else if within_tides {
        super::super::shards_research_fixtures::TARUN_APPROACH
    } else if shards_research {
        super::super::shards_research_fixtures::START
    } else if cook_journey {
        super::super::cook_journey_fixtures::START
    } else if annual_vintage {
        super::super::annual_vintage_journey_fixtures::START
    } else if pirate_torch {
        super::super::pirate_torch_journey_fixtures::START
    } else if full_bewitched {
        super::super::qready1_world_clocks_fixtures::bewitched_start()
    } else if engenc_asura {
        super::super::engenc_asura_dispatch_fixtures::start(name)?
    } else if too_hot_finale || too_hot_research || tower_defence {
        trigger
    } else if m07_too_hot {
        super::super::m07_too_hot_columns_fixtures::start()
    } else if m07_repair {
        super::super::m07_machinery_repairs_fixtures::start()
    } else if m07_machinery {
        super::super::m07_machinery_burn_fixtures::start(name)
    } else if demon_oak {
        demon_oak::start(trigger)
    } else if m07_realm {
        super::super::m07_realm_trials_fixtures::start()
    } else if lion_trial {
        super::super::m07_lion_offerings_fixtures::start(match name {
            "lions-rock-beauty" => "m07/lion-beauty",
            "lions-rock-tears" => "m07/lion-tears",
            _ => "m07/lion-strength",
        })
    } else if m07_lion {
        super::super::m07_lion_offerings_fixtures::start(name)
    } else if nightmare_document {
        super::super::nightmare_document_levers_fixtures::NIGHTMARE_START
    } else if dread_lord {
        super::super::m07_dreamer_levers_fixtures::DREAD_LORD_START
    } else if dreamer_riddle {
        m07_dreamer_riddle_fixtures::start(name, trigger)
    } else if m07_dreamer {
        Position {
            x: 32762,
            y: 32289,
            floor: -14,
        }
    } else if griffinclaw {
        q115_druid_griffinclaw::START
    } else if m44_flower {
        Position {
            x: trigger.x + 1,
            ..trigger
        }
    } else if m44_amphora || q115_pits {
        Position {
            y: trigger.y - 1,
            ..trigger
        }
    } else if m03_pits {
        Position {
            x: 32791,
            y: 32332,
            floor: -10,
        }
    } else if nomads_window {
        Position {
            x: 33217,
            y: 32854,
            floor: -9,
        }
    } else if qready_workbench {
        super::super::qready1_workbenches_fixtures::start(name)?
    } else if qready_craft {
        Position {
            x: 32011,
            y: 32907,
            floor: -7,
        }
    } else if qm50 {
        Position {
            x: 33051,
            y: 32098,
            floor: -6,
        }
    } else if name.starts_with("qengine-rewards-m39-tomes") {
        super::super::m39_tomes_journey_fixtures::world::start()?
    } else if last_creep {
        super::super::m23_last_creep_fixtures::start()
    } else if name == "unnatural-selection-dance-2" {
        let (x, y, floor) = oteryn_gameplay_quests::quest::unnatural_selection::TILES[7];
        Position { x, y, floor }
    } else if m49 {
        super::super::m49_elemental_arrival_fixtures::start(name)?
    } else if gravedigger || inquisition_reward {
        // USE from the south: the tile east of the amphora is solid (Crystal Item
        // collision), and the tiles west and east of the Inquisition chest are walls.
        Position {
            y: trigger.y + 1,
            ..trigger
        }
    } else if qm03 || qm47 || m44_children || sea_serpent_telescope {
        Position {
            x: trigger.x + 1,
            ..trigger
        }
    } else if m44_lions {
        Position {
            x: trigger.x - 1,
            ..trigger
        }
    } else if bear_switch {
        Position {
            x: 32148,
            y: 32106,
            floor: -11,
        }
    } else if barbarian_horn {
        super::super::qm48_mammoth_fixtures::horn_start(trigger)
    } else if lions_fountain {
        Position {
            y: trigger.y - 1,
            ..trigger
        }
    } else if qm48 || m44 {
        Position {
            x: trigger.x,
            y: if m44 { trigger.y + 1 } else { trigger.y - 1 },
            ..trigger
        }
    } else if name == "engitem-native-seal-paint"
        || name == super::super::engitem_seal_paint_lost_ack_fixtures::NAME
    {
        super::super::engitem_seal_paint_fixtures::START
    } else if m01b_explore {
        super::super::m01b_explore_fixtures::start(name, trigger)
    } else if native_upper {
        super::super::l6_paradox_upper_fixtures::start(name)
    } else if native_story || paradox_journey {
        super::super::l6_paradox_story_fixtures::start()
    } else if diprath_room {
        super::super::l6_diprath_room_fixtures::start()?
    } else if native_signs {
        super::super::l6_native_signs_fixtures::start()?
    } else if native_flames {
        super::super::l6_native_flames_fixtures::start()?
    } else if native_room {
        super::super::l6_native_rooms_fixtures::start(name)?
    } else if native_altar {
        super::super::l6_floor_native_fixtures::start()
    } else if native_gate {
        super::super::l6_shared_gate_native_fixtures::start(name)?
    } else if native_tower {
        super::super::l6_paradox_native_fixtures::start(name)
    } else if native_switch {
        super::super::l6_shared_switch_native_fixtures::start(name)?
    } else if tomb_native {
        Position {
            x: trigger.x,
            y: trigger.y - 1,
            ..trigger
        }
    } else if spirit {
        Position {
            x: 33081,
            y: 31159,
            floor: -8,
        }
    } else if mead {
        Position {
            x: trigger.x,
            y: trigger.y + 1,
            ..trigger
        }
    } else {
        Position {
            x: trigger.x - 1,
            ..trigger
        }
    };
    let firewater = name == super::super::q115_firewater_fixtures::SCENARIO;
    let cook = name == super::super::q115_cook_fixtures::SCENARIO;
    let reward_fluids = name == "l6-reward-fluids";
    let ancient_instruments = name == "l6-ancient-instruments";
    let floor_profiles = name.starts_with("l6-treasure-reward-")
        || matches!(
            name,
            "l6-floor-profiles" | "l6-ruby-profile" | "l6-stag-item-profile"
        );
    let room_raise = name.starts_with("l6-room-raise-");
    let floor_assembly = name.starts_with("l6-floor-assembly");
    let reusable_tool = name.starts_with("l6-reusable-tool");
    let elvenbane = name == "elvenbane-native-goals";
    let monk = name.starts_with("monk-guidance");
    let feaster = matches!(
        name,
        "qengine-rewards-feaster-prefix" | "qengine-rewards-feaster-thaian"
    );
    let qengine_reward = name.starts_with("qengine-rewards-");
    let outfit_world = name.starts_with("l1-") && name.ends_with("-wardrobe");
    let regional_hunt_dialogue = name.starts_with("regional-hunt-dialogue-");
    let shared_rewards = regional_hunt_dialogue
        || name == "questpc7-grave"
        || name == "questpc7-ferumbras"
        || matches!(name, "questpc7-hero" | "questpc7-hero-shared")
        || name == "questpc7-hydra"
        || name == "questpc7-hoist-story"
        || name == "questpc7-tokens"
        || name == "regional-hunt-save"
        || name == "token-exchanges"
        || name.starts_with("questpc7-hidden-")
        || name.starts_with("questpc7-outfits-")
        || name == "l1-warmaster-wardrobe"
        || name.starts_with("questpc7-eligibility-")
        || name.starts_with("qengine-rewards-")
        || name == "questpc7-golden"
        || name.starts_with("questpc7-friends");
    let bigfoot_daily = name.starts_with("bigfoot-daily-");
    let classic_npc = bigfoot_daily
        || shared_rewards
        || name.starts_with("engoutfit-")
        || qengine_reward
        || name.starts_with("npcfix-m38-mistrock")
        || name == "npcfix-m38-minzy"
        || name == "npcfix-m38-rascalio"
        || matches!(
            name,
            "engnpc-m04"
                | "m05-gnomus"
                | "m16-marker"
                | "catalogue-npc"
                | "catalogue-npc-inventory"
                | "catalogue-npc-end"
                | "catalogue-npc-calendar"
                | "catalogue-npc-xp"
                | "sea-of-light"
                | "nx6-wayfarer"
                | "npc-item-exchanges"
                | "m42-hot-typed"
                | "m42-hot-final"
                | "authored-mystery-intro"
                | "authored-mystery-assembly"
                | "authored-mystery-geometry"
                | "authored-static-constructors"
                | "authored-venore"
                | "authored-venore-supplies"
                | "authored-winterlight"
                | "authored-wrath-opening"
                | "authored-wrath-hunt"
                | "authored-wrath-crystals"
                | "authored-colours-intake-claim"
                | "authored-colours-opening"
                | "catalogue-npc-father"
                | "fathers-burden-handins"
                | "catalogue-npc-hero"
                | "catalogue-npc-legacy"
                | "catalogue-npc-scoped"
                | "questpc2-rotten-source-items"
                | "classic-quests-npc"
                | "explorer-society-enrollment"
                | "questpc2-hero-pipes"
                | "questpc2-oldrak-npc"
                | "questpc2-henricus-start"
                | "questpc2-gerimor-assignments"
                | "questpc2-gnomus-ordnance"
                | "questpc2-albinius-four-tomes"
                | "questpc2-albinius-five-tomes"
                | "questpc2-albinius-combined"
                | "questpc2-albinius-portals-exact"
                | "questpc2-albinius-portals-combined"
                | "classic-rottin-disrepair"
                | "threatened-dreams-npc"
                | "threatened-dreams-npc-reconnect"
                | "conditional-quest-greetings"
        );
    let rotten_purchase = name == "rotten-blood-access-purchase";
    let target_swap = name == "fish-napping-key-target-swap";
    let sewer = name.starts_with("devil-helmet-sewer");
    let failure_landing = name.starts_with("conditional-failure-");
    let draconia_escape = name.starts_with("draconia-escape-");
    let mut callback = if beregar_journey {
        beregar_railway::lift_callback()?
    } else if orcsoberfest {
        callback("orcsoberfest/ferry")?
    } else if calassa {
        callback("calassa-comb-door")?
    } else if classic_native.is_some() {
        callback("draconia-lever-30006")?
    } else if name == "authored-voodoo-south-first" {
        callback("authored-voodoo")?
    } else if cursed_crystal_vortex {
        callback("crystal-stairs-29")?
    } else if alawars_vault {
        callback("alawars-vault-entrance")?
    } else if explorer {
        callback("fish-napping-key")?
    } else if m03_use {
        super::super::qengine_m03_use_fixtures::callback()?
    } else if qd_world {
        super::super::qd_world_fixtures::callback(name)?
    } else if koshei {
        super::super::koshei_the_deathless_journey_fixtures::callback()?
    } else if annual_vintage
        || full_bewitched
        || pirate_torch
        || cook_journey
        || shards_research
        || recifar
        || mimar
        || maior
        || light
        || phosphorus_field
        || phosphorus_fight
    {
        // These journeys replace the starter crop with their packed World cells.
        callback("qready1-bewitched-contribution")?
    } else if engenc_asura {
        super::super::engenc_asura_dispatch_fixtures::callback(name)?
    } else if m03_pits {
        callback("qm03/pits")?
    } else if nomads_window {
        callback(super::super::qengine_m02_use_fixtures::NAME)?
    } else if name == "unnatural-selection-dance-native" {
        callback("unnatural-selection-dance-2")?
    } else if tibia_tales_hallowed {
        callback("tibia-tales/sanctify-grave-4208")?
    } else if tibia_tales_physical {
        super::super::tibia_tales_fixtures::physical_callbacks(if name.ends_with("-jack") {
            "jack-statue"
        } else {
            "spider-egg-"
        })?
        .into_iter()
        .next()
        .ok_or("native quest source")?
    } else if name == "qengine-rewards-tibia-tales-booze" {
        callback("tibia-tales/fill-ale-bottle")?
    } else if name == "qengine-rewards-tibia-tales-exterminator" {
        callback("tibia-tales/poison-slime-pool-31821")?
    } else if name == "qengine-rewards-tibia-tales-outfox" {
        callback("tibia-tales/outfox-helmet")?
    } else if name.starts_with("qengine-rewards-m39-bone") {
        callback("bone-pit-collect")?
    } else if last_creep {
        callback("last-creep-native-start")?
    } else if qm03 {
        super::super::qm03_world_admission_fixtures::callback(name)?
    } else if draconia_escape {
        super::super::draconia_escape_fixtures::authored_callback()?
    } else if super::super::qh_authored_cases_fixtures::is_case(name) {
        super::super::qh_authored_cases_fixtures::callback(name)?
    } else if elvenbane {
        callback("elvenbane-basement-entry")?
    } else if native_signs || diprath_room {
        callback("ancient-tombs-diprath-sign-1")?
    } else if native_flames {
        callback("ancient-tombs-morguthis-seven-flame-gate")?
    } else if native_room {
        super::super::l6_native_rooms_fixtures::callback(name)?
    } else if feaster {
        callback("questpc7-feaster-entry")?
    } else if name == "qengine-rewards-forgotten-story" {
        callback("questpc7-forgotten-energy-entry")?
    } else if name == "qengine-rewards-heart-story" {
        callback("questpc7-heart-entry")?
    } else if name == "qengine-rewards-grimvale-story" {
        if variant == "ancient-feud" {
            super::super::questpc7_grimvale_story_fixtures::ancient_feud_entry()?
        } else {
            callback("questpc7-grimvale-entry")?
        }
    } else if hot_cuisine_books {
        callback("hot-cuisine-cookbook-1")?
    } else if name == "questpc7-grave" {
        callback("questpc7-grave-entry")?
    } else if name == "questpc7-ferumbras" {
        callback("questpc7-ferumbras-entry")?
    } else if matches!(name, "questpc7-hero" | "questpc7-hero-shared") {
        callback("questpc7-hero-entry")?
    } else if name == "questpc7-hydra" {
        callback("questpc7-hydra-entry")?
    } else if name == "questpc7-hoist-story" {
        callback("questpc7-hoist-entry")?
    } else if name.starts_with("questpc7-hidden-") {
        callback("questpc7-hidden-entry")?
    } else if name == "questpc7-outfits-formal" {
        callback("questpc7-formal-display")?
    } else if outfit_world {
        callback(name)?
    } else if twenty_miles {
        callback("qc-twenty-miles-pile-1")?
    } else if name == super::super::qengine_rewards_fixtures::cq29_quest_contacts::THIEVES {
        callback("thieves-guild-sarina-vase")?
    } else if name.starts_with("banshees-fourth-seal") {
        callback("banshees-fourth-seal")?
    } else if classic_npc || classic_access.is_some() {
        callback("behemoth")?
    } else if rotten_purchase {
        callback("rotten-blood/sacrifice")?
    } else if monk {
        callback("monk-guidance")?
    } else if target_swap {
        callback("fish-napping-key")?
    } else if name == super::super::m01c_stampede_entry_fixtures::NAME {
        callback(super::super::m01c_stampede_entry_fixtures::CALLBACK)?
    } else {
        callback(if name == "qready1-cradle-brew-staging" {
            "qready1-cradle-brew"
        } else if ring_offering {
            "dreamers-challenge-death-ring-reset"
        } else if carrot {
            "dreamers-challenge-carrot-entry"
        } else if curos {
            "uneasy-alliance-crystal"
        } else if griffinclaw {
            q115_druid_griffinclaw::NAME
        } else if m44_flower {
            "m44-lions-flower-0"
        } else if frontier {
            "new-frontier-mountain-passage-31532"
        } else if m44_lions || name == "lions-rock-strength-first" {
            "m07/lion-strength"
        } else if name == "lions-rock-beauty" {
            "m07/lion-beauty"
        } else if name == "lions-rock-tears" {
            "m07/lion-tears"
        } else if name == "triangle-tower-wall" {
            "triangle-tower-lever"
        } else if ancient_instruments {
            "ancient-tombs-diprath-sign-1"
        } else if classic_npc || small_ruby || cook || firewater || reward_fluids || sewer {
            "behemoth"
        } else if failure_landing {
            "liquid-black-shortcut"
        } else if rotten_purchase {
            "rotten-blood/sacrifice"
        } else if monk {
            "monk-guidance"
        } else if m07_too_hot {
            name.strip_suffix("-level79").unwrap_or(name)
        } else if m07_machinery {
            name.strip_suffix("-level49").unwrap_or(name)
        } else if name == "giant-smithhammer-asymmetric" {
            "giant-smithhammer"
        } else if thieves {
            "thieves-guild-fish-room-key"
        } else if name.starts_with("authored-trader") {
            "authored-trader-package"
        } else if elemental_pin
            || target_swap
            || reusable_tool
            || floor_profiles
            || floor_assembly
            || m49
            || room_raise
            || carried_step
            || shared_switch
            || shared_gate
        {
            "fish-napping-key"
        } else if qm48 {
            "qm48/mammoth"
        } else if qm47 {
            "barbarian-test-mead"
        } else if qm50 {
            "goblin-merchant-elevator-upper"
        } else {
            name.strip_suffix("-expiry").unwrap_or(name)
        })?
    };
    if failure_landing {
        callback.selector.position = Some(trigger);
        callback.failure_teleport = Some(Position {
            x: 32818,
            y: 31599,
            floor: if name.ends_with("blocked") { -10 } else { -9 },
        });
    }
    if sewer {
        callback.key = format!("fixture:{name}");
        callback.selector.position = Some(trigger);
        callback.selector.unique = Some(if name.ends_with("unrelated") {
            25031
        } else {
            25030
        });
        callback.selector.action = None;
        callback.selector.appearance = Some(100);
        callback.lever = None;
        callback.storage.clear();
        callback.teleport = None;
        callback.offerings.clear();
        callback.passages = vec![oteryn_gameplay_quests::quest::world_callbacks::Passage {
            if_present: false,
            replacement_passable: None,
            position: Position {
                x: 32482,
                y: 32170,
                floor: -14,
            },
            appearance: 435,
            replacement: None,
            create_on_close: None,
            require_state: false,
        }];
    }
    if shared_gate {
        let unique = name.rsplit('-').next().ok_or("gate UID")?.parse()?;
        callback.key = "oteryn:quest-callback/l6-shared-gate-fixture".into();
        callback.trigger = oteryn_gameplay_quests::quest::world_callbacks::Trigger::StepIn;
        callback.selector.position = Some(trigger);
        callback.selector.unique = Some(unique);
        callback.selector.action = None;
        callback.selector.appearance = Some(100);
        callback.lever = None;
        callback.storage.clear();
        callback.offerings.clear();
        callback.passages.clear();
        callback.item_on_target = None;
        callback.effects = Default::default();
        callback.teleport = Some(super::super::l6_shared_gates_fixtures::spec(unique)?.2);
        callback.return_on_failure = true;
    }
    if shared_switch {
        callback.key = "oteryn:quest-callback/l6-shared-switch-fixture".into();
        callback.trigger = oteryn_gameplay_quests::quest::world_callbacks::Trigger::Use;
        callback.selector.position = Some(trigger);
        callback.selector.unique = None;
        callback.selector.action = Some(name.rsplit('-').next().ok_or("switch action")?.parse()?);
        callback.selector.appearance = Some(2772);
        callback.lever = Some([2772, 2773]);
        callback.reversible = false;
        callback.storage.clear();
        callback.offerings.clear();
        callback.passages.clear();
        callback.item_on_target = None;
        callback.teleport = None;
        callback.effects = Default::default();
    }
    if carried_step {
        // Geometry supplies the exact source UID and both floor endpoints only.
        // Production callback selection and physical branch ownership are unchanged.
        let unique = name.rsplit('-').next().ok_or("tomb UID")?.parse::<u16>()?;
        callback.key = "oteryn:quest-callback/l6-carried-step-fixture".into();
        callback.trigger = oteryn_gameplay_quests::quest::world_callbacks::Trigger::StepIn;
        callback.selector.position = Some(trigger);
        callback.selector.unique = Some(unique);
        callback.selector.action = None;
        callback.selector.appearance = Some(100);
        callback.item_on_target = None;
        callback.storage.clear();
        callback.passages.clear();
        callback.offerings.clear();
        callback.lever = None;
        callback.effects = Default::default();
        callback.teleport = stateless_destination;
        if tomb_native {
            callback.key = "oteryn:quest-callback/l6-native-step-fixture".into();
        }
    }
    if name.starts_with("qengine-rewards-world-clock")
        || matches!(
            name,
            "qengine-rewards-authored-world-rewards"
                | "qengine-rewards-authored-world-rewards-full"
                | "qengine-rewards-authored-native-admission"
        )
    {
        callback = super::super::authored_world_rewards_fixtures::placeholder(trigger)?;
    }
    if name == "thais-lighthouse-portals-expiry" {
        callback
            .effects
            .portals
            .as_mut()
            .ok_or("portal pair")?
            .lifetime_us = Some(60_000_000);
    }
    if reusable_tool {
        callback = super::super::l6_reusable_tools_fixtures::fixture(callback);
    }
    if floor_profiles || floor_assembly {
        callback.key = "oteryn:quest-callback/l6-floor-profile-fixture".into();
        callback.selector.unique = None;
        callback.selector.action = if name.ends_with("-unbound") {
            Some(40041)
        } else if floor_assembly {
            Some(40040)
        } else {
            None
        };
        callback.selector.appearance = Some(100);
        callback.selector.position = None;
        callback.item_on_target = None;
        callback.storage.clear();
        callback.teleport = None;
    }
    if ancient_instruments {
        // The fixture supplies source-verified native positions and appearances;
        // all matching and durable effects still come from the production registry.
        callback.key = "oteryn:quest-callback/l6-instrument-fixture".into();
        callback.selector.unique = None;
        callback.selector.position = Some(trigger);
        callback.selector.action = None;
        callback.selector.appearance = Some(3255);
    }
    if target_swap {
        callback
            .item_on_target
            .as_mut()
            .ok_or("item")?
            .target_replacement = Some(7777);
    }
    if lever_fixture {
        callback.trigger = oteryn_gameplay_quests::quest::world_callbacks::Trigger::Use;
        callback.selector.unique = Some(25012);
        callback.selector.appearance = Some(2772);
        callback.lever = Some([2772, 2773]);
    }
    if stateless_destination.is_some() {
        assert_eq!(callback.selector.position, Some(trigger));
    }
    if name.starts_with("qengine-rewards-questpc4-admission-") {
        callback = super::super::l6_world_admission_fixtures::callback(name)?;
    }
    if name.starts_with("qengine-rewards-questpc4-puzzle-predicate") {
        callback = super::super::l6_world_puzzles_fixtures::predicate_fixture(
            callback,
            trigger,
            name.ends_with("-refuse"),
        );
    }
    if name.ends_with("-srv7-m02") {
        callback = super::super::srv7_m02_ground_stack_fixtures::fixture(callback)?;
    }
    if name == "qengine-rewards-questpc4-puzzle-presence" {
        callback = super::super::l6_world_puzzles_fixtures::presence_fixture(callback, trigger);
    }
    if name == "qengine-rewards-questpc4-puzzle-ladder" {
        callback = super::super::l6_world_puzzles_fixtures::ladder_fixture(callback, trigger);
    }
    if name.starts_with("qengine-rewards-qworld-phase-") {
        callback = super::super::qworld_phase_steps_fixtures::geometry(callback, name)?;
    }
    if name == "authored-wrath-hunt" {
        super::super::questpc8_wrath_hunt_fixtures::require_bindings()?;
    }
    if name == "nx6-wayfarer" {
        super::super::questpc8_wrath_source_dragon::require_bindings()?;
    }
    if name == "authored-wrath-crystals" {
        super::super::questpc8_wrath_crystals_fixtures::require_bindings()?;
    }
    let world = if thieves {
        super::super::q115_thieves_guild_fixtures::world(None)?
    } else if rookie_pile {
        let selector = callback
            .selector
            .native
            .as_ref()
            .ok_or("Rookie pile selector")?;
        world_ordinal(&callback, trigger, selector.appearance, selector.ordinal)?
    } else if orcsoberfest {
        world(&callback, trigger)?
    } else if yakchal {
        let source = callback.selector.native.as_ref().ok_or("sarcophagus")?;
        let ritual = callback.effects.shared_ritual.as_ref().ok_or("ritual")?;
        let area: Vec<_> = (ritual.area_min.x..=ritual.area_max.x)
            .flat_map(|x| {
                (ritual.area_min.y..=ritual.area_max.y).map(move |y| Position {
                    x,
                    y,
                    floor: trigger.floor,
                })
            })
            .collect();
        world_cells(
            &callback,
            trigger,
            source.appearance,
            source.ordinal,
            &[],
            &[],
            None,
            &area,
        )?
    } else if blood_brothers {
        super::super::blood_brothers_fixtures::world(&callback, trigger)?
    } else if ghost_cliff {
        let landing = stateless_destination.ok_or("Waterfall Cliff landing")?;
        world_with_objects(&callback, trigger, &[(landing, 629)], &[])?
    } else if hunter_hymn {
        super::super::quest_hunter_hymn_fixtures::world()?
    } else if name == "authored-wrath-crystals" {
        super::super::questpc8_wrath_crystals_fixtures::world()?
    } else if name == "nx6-wayfarer" {
        super::super::questpc8_wrath_source_dragon::world()?
    } else if name == "authored-wrath-hunt" {
        super::super::questpc8_wrath_hunt_fixtures::world()?
    } else if matches!(
        name,
        "authored-wrath-opening" | "authored-colours-opening" | "authored-colours-intake-claim"
    ) {
        super::super::questpc8_wrath_opening_fixtures::world()?
    } else if name == "authored-winterlight" {
        super::super::questpc8_winterlight_fixtures::world()?
    } else if name == "authored-venore" {
        super::super::questpc8_venore_fixtures::world()?
    } else if matches!(
        name,
        "authored-mystery-geometry" | "authored-mystery-assembly"
    ) {
        super::super::questpc8_mystery_geometry_fixtures::world()?
    } else if name == "authored-secret-library" {
        super::super::questpc8_secret_library_fixtures::world()?
    } else if name == "authored-treasure-island" {
        super::super::questpc8_treasure_island_fixtures::world()?
    } else if name.starts_with("authored-trader") {
        super::super::questpc8_trader::world()?
    } else if name == "authored-anniversary" {
        super::super::questpc8_anniversary_fixtures::world()?
    } else if name == "authored-magic-sword" {
        super::super::questpc8_magic_sword_fixtures::world()?
    } else if name == "authored-torch" {
        super::super::questpc8_bridge_routes_fixtures::torch_world()?
    } else if name == "authored-life-ring-entry" {
        super::super::questpc8_life_ring_fixtures::world()?
    } else if name == "authored-life-ring-bridge" {
        super::super::questpc8_life_ring_bridge_fixtures::world()?
    } else if let Some(route) = super::super::questpc8_retrieval_routes_fixtures::route(name) {
        super::super::questpc8_retrieval_routes_fixtures::world(route)?
    } else if name == "qready1-threatened-raven-herb" {
        // The published bush tile contains only the ground appearance (25269).
        // Provide the bush appearance in the palette without placing it.
        let mut terrain = callback.clone();
        terrain.selector.appearance = Some(25269);
        super::world_with_objects(&terrain, trigger, &[], &[25783])?
    } else if name == "authored-braindeath" {
        super::super::quest_callbacks_fixtures::source_world((32546, 31522, -11), 6283, 1983, 0)?
    } else if name == "authored-kormarak" {
        super::super::quest_callbacks_fixtures::source_world_rectangle_with_prefix(
            (32342, 32125, -10),
            &[(32342, 0)],
            4240,
            2,
            4,
            &[1854],
        )?
    } else if name == "authored-smith-cache" {
        super::super::quest_callbacks_fixtures::source_world_rectangle(
            (32777, 32254, -8),
            &[(32777, 0)],
            2472,
            2,
        )?
    } else if name == "authored-tinder-box" {
        super::super::quest_callbacks_fixtures::source_world((32085, 31025, -1), 0, 4285, 0)?
    } else if name == super::super::serpentine_tower_fixtures::NAME {
        super::super::serpentine_tower_fixtures::world(&callback)?
    } else if name == "mintwallin-cyclops-scene" {
        super::super::questpc8_native_scenes_fixtures::world()?
    } else if name.starts_with("qengine-rewards-fibula-completion") {
        super::super::questpc6_fibula_completion_fixtures::world()?
    } else if name == "qengine-rewards-fibula-native-goals" {
        let mut cells: Vec<_> = oteryn_gameplay_quests::quest::native_kill_goals::load()?
            .iter()
            .flat_map(|g| g.origins.iter())
            .map(|p| {
                i8::try_from(p.floor).map(|floor| Position {
                    x: p.x,
                    y: p.y,
                    floor: -floor,
                })
            })
            .collect::<Result<Vec<_>, _>>()?;
        cells.push(Position {
            x: 32200,
            y: 32474,
            floor: -10,
        });
        super::world_with_cells(&callback, trigger, &cells)?
    } else if name == super::super::isle_of_evil_corpse_claims_fixtures::NAME {
        super::world_with_cells(
            &callback,
            trigger,
            &super::super::isle_of_evil_corpse_claims_fixtures::cells(trigger),
        )?
    } else if matches!(
        name,
        "qengine-rewards-goblin-stalkers" | "qengine-rewards-goblin-slug"
    ) {
        world_with_objects(
            &callback,
            trigger,
            &super::super::questpc7_goblin_fixtures::stalker_objects(),
            &[],
        )?
    } else if name == "qengine-rewards-goblin-trunks" {
        world_with_objects(
            &callback,
            trigger,
            &super::super::questpc7_goblin_fixtures::trunk_objects(),
            &[],
        )?
    } else if name == "qengine-rewards-goblin-pond" {
        world_with_objects(
            &callback,
            trigger,
            &super::super::questpc7_goblin_fixtures::pond_objects(),
            &[],
        )?
    } else if name == "qengine-rewards-goblin-signs" {
        world_with_objects(
            &callback,
            trigger,
            &super::super::questpc7_goblin_fixtures::sign_objects(),
            &[],
        )?
    } else if feaster {
        world_with_objects(
            &callback,
            trigger,
            &super::super::questpc7_feaster_fixtures::objects()?,
            &[],
        )?
    } else if name == "qengine-rewards-forgotten-story" {
        world_with_objects(
            &callback,
            trigger,
            &super::super::questpc7_forgotten_story_fixtures::objects()?,
            &[],
        )?
    } else if name == "qengine-rewards-heart-story" {
        world_with_objects(
            &callback,
            trigger,
            &super::super::questpc7_heart_story_fixtures::objects()?,
            &[],
        )?
    } else if name == "qengine-rewards-grimvale-story" {
        world_with_objects(
            &callback,
            trigger,
            &super::super::questpc7_grimvale_story_fixtures::objects()?,
            &[],
        )?
    } else if name == "questpc7-grave" {
        world_with_objects(
            &callback,
            trigger,
            &super::super::questpc7_grave_fixtures::objects()?,
            &[],
        )?
    } else if name == "questpc7-ferumbras" {
        world_with_objects(
            &callback,
            trigger,
            &super::super::questpc7_ferumbras_fixtures::objects(),
            &[],
        )?
    } else if name == "questpc7-hero-shared" {
        super::super::questpc7_hero_fixtures::shared_world(&callback, trigger)?
    } else if name == "questpc7-hero" {
        world_with_objects(
            &callback,
            trigger,
            &[
                (
                    Position {
                        x: 33567,
                        y: 31950,
                        floor: -14,
                    },
                    20476,
                ),
                (
                    Position {
                        x: 33568,
                        y: 31951,
                        floor: -14,
                    },
                    20545,
                ),
                (
                    Position {
                        x: 33571,
                        y: 31952,
                        floor: -14,
                    },
                    1855,
                ),
            ],
            &[],
        )?
    } else if name == "questpc7-hydra" {
        world_with_objects(
            &callback,
            trigger,
            &[(
                Position {
                    x: 33004,
                    y: 32664,
                    floor: -3,
                },
                1063,
            )],
            &[],
        )?
    } else if name == "questpc7-hoist-story" {
        let mut objects = Vec::new();
        for x in 32153..=32157 {
            for y in 31116..=31125 {
                objects.push((Position { x, y, floor: -9 }, 7066));
            }
        }
        objects.extend([
            (
                Position {
                    x: 32154,
                    y: 31116,
                    floor: -9,
                },
                2472,
            ),
            (
                Position {
                    x: 32156,
                    y: 31125,
                    floor: -9,
                },
                5772,
            ),
            (
                Position {
                    x: 32157,
                    y: 31125,
                    floor: -9,
                },
                5770,
            ),
            (
                Position {
                    x: 32157,
                    y: 31125,
                    floor: -10,
                },
                5770,
            ),
            (
                Position {
                    x: 32156,
                    y: 31125,
                    floor: -10,
                },
                2773,
            ),
        ]);
        world_with_objects(&callback, trigger, &objects, &[2772])?
    } else if name == "questpc7-hidden-story" {
        world_with_objects(
            &callback,
            trigger,
            &[(
                Position {
                    x: 33080,
                    y: 32014,
                    floor: -13,
                },
                2469,
            )],
            &[],
        )?
    } else if foolish_basket {
        let source = callback
            .selector
            .native
            .as_ref()
            .ok_or("basket placement")?;
        world_ordinal(&callback, trigger, source.appearance, source.ordinal)?
    } else if name == super::super::qengine_rewards_fixtures::cq29_quest_contacts::THIEVES {
        world_ordinal(&callback, trigger, 7892, 1)?
    } else if name == "questpc7-outfits-formal" {
        // The fixture includes the same admitted entry appearance as the real palace.
        let mut physical = callback.clone();
        physical
            .passages
            .push(oteryn_gameplay_quests::quest::world_callbacks::Passage {
                if_present: false,
                replacement_passable: None,
                create_on_close: None,
                position: Position {
                    x: 32314,
                    y: 32170,
                    floor: -6,
                },
                appearance: 464,
                replacement: None,
                require_state: false,
            });
        world(&physical, trigger)?
    } else if name == "museum_lever_33299" {
        let native = callback
            .selector
            .native
            .as_ref()
            .ok_or("museum lever selector")?;
        world_ordinal(&callback, trigger, native.appearance, native.ordinal)?
    } else {
        world(&callback, trigger)?
    };
    run(async |admin| {
        let h = if lions_fountain
            || custom.is_some()
            || blood_brothers
            || (foolish_basket && variant == "bozo")
            || twenty_miles
            || lantern_standard
            || shared_rewards
            || name.starts_with("spring_into_life/")
            || qengine_reward
            || inquisition_reward
            || demon_oak
            || outfit_world
            || liquid_black
            || matches!(
                name,
                // Henricus grants an outfit, so his talk reads the durable appearance.
                "catalogue-npc"
                    | "catalogue-npc-inventory"
                    | "catalogue-npc-scoped"
                    | "questpc2-henricus-start"
            )
            || name.starts_with("bewitched/offer-")
            || name == "srv7-reliable-ram"
            || name.starts_with("m09-treasure-")
            || super::super::qc_chests_fixtures::matches(name)
            || super::super::qc_lizard_sanctuary_fixtures::matches_world(name)
            || name.starts_with("engoutfit-")
            || yakchal
            || name == "engitem-targuna-selected-tool"
            || name == "engitem-native-seal-paint"
            || name == super::super::engitem_seal_paint_lost_ack_fixtures::NAME
        {
            Harness::create_quest_reward(
                admin,
                "quest_rewards",
                !name.ends_with("pirate") && !name.contains("-male-"),
            )
            .await
        } else {
            Harness::create_with_admission_seed(
                admin,
                "quest_world_callbacks",
                m07_realm || (m07_machinery && !m07_machinery_level49),
                false,
            )
            .await
        }
        .map_err(|e| format!("callback harness: {e}"))?;
        if name == "qengine-rewards-goblin-signs" {
            let version: String = sqlx::query_scalar("SHOW server_version")
                .fetch_one(&h.pool)
                .await?;
            eprintln!("QUESTPC7_GOBLIN_SIGNS POSTGRES_STARTED version={version}");
        }

        if name == "mintwallin-cyclops-scene" {
            eprintln!(
                "POSTGRES_CASE_STARTED mintwallin-cyclops-scene after PostgreSQL fixture initialization"
            );
        }
        if name.starts_with("authored-") {
            eprintln!("POSTGRES_CASE_STARTED {name} after PostgreSQL fixture initialization");
        }
        if m07_machinery_level49 || (m07_too_hot && !too_hot_research) {
            // Seed a separate historical character, as the shared harness does;
            // never bypass the progression owner's typed successor guard.
            sqlx::query(
                "INSERT INTO game_character_progression_state VALUES \
                (encode($1,'hex')::uuid,1,$2,999,'profile-1','ruleset-1','content-1',\
                 'simulation-1','evidence-1','declaration-1','policy-1','reward-1')",
            )
            .bind(id(41).as_slice())
            .bind(if m07_too_hot {
                if name.ends_with("-level79") {
                    79_i64
                } else {
                    80_i64
                }
            } else {
                49_i64
            })
            .execute(&h.pool)
            .await?;
        }
        if small_ruby || carried_step || native_tower || name == "triangle-tower-wall" {
            let version: String = sqlx::query_scalar("SELECT current_setting('server_version')")
                .fetch_one(&h.pool)
                .await?;
            if native_tower {
                eprintln!("POSTGRES_DATABASE_READY {name} native_scene_pending version={version}");
            } else if carried_step {
                eprintln!("POSTGRES_DATABASE_READY l6_carried_step version={version}");
            } else if name == "triangle-tower-wall" {
                eprintln!("POSTGRES_DATABASE_READY triangle_tower_wall version={version}");
            } else {
                eprintln!("POSTGRES_DATABASE_READY l6_small_ruby_native_pickup version={version}");
            }
        }
        let recovery = if koshei
            || name == "threatened-dreams-npc-reconnect"
            || classic_native == Some("key-door-recovery")
        {
            let source = super::super::house_transfer_fixtures::RecoverySource::start(&h).await?;
            super::super::house_transfer_fixtures::prepare_owned_session(&h).await?;
            Some(source)
        } else {
            prepare_current_session(&h)
                .await
                .map_err(|e| format!("callback session: {e}"))?;
            None
        };
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(|e| format!("callback authority: {e:?}"))?;
        let mut deps = Dependencies::new()?;
        let (controller, activated) = if mimar {
            super::super::mimar_encounter_fixtures::generation(deps.admitted.world_id)?
        } else {
            super::super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                deps.admitted.world_id,
                "content-1",
            )?
        };
        let generation = controller.active().ok_or("generation")?;
        let world = if cartography {
            cartography_case::world(generation.native_gameplay().ok_or("native Cartography")?)?
        } else if thieves {
            // The Cathedral note places Item 7872, which the map takes from the active content.
            super::super::q115_thieves_guild_fixtures::world(Some(
                generation
                    .native_gameplay()
                    .ok_or("Thieves Guild native policies")?,
            ))?
        } else if inquisition_reward {
            use crate::map::overlay::TilePos;
            super::super::source_world_crop::compiled_region(
                TilePos {
                    x: trigger.x - 2,
                    y: trigger.y - 2,
                    floor: trigger.floor,
                },
                TilePos {
                    x: trigger.x + 2,
                    y: trigger.y + 2,
                    floor: trigger.floor,
                },
                TilePos {
                    x: start.x,
                    y: start.y,
                    floor: start.floor,
                },
                generation
                    .native_gameplay()
                    .ok_or("Inquisition reward native profiles")?,
            )?
        } else if demon_access {
            demon_helmet::world(
                generation
                    .native_gameplay()
                    .ok_or("Demon Helmet native content")?,
                name,
            )?
        } else if orcsoberfest {
            super::super::qc_pinned_world::crop(
                generation
                    .native_gameplay()
                    .ok_or("festival native policies")?,
                start,
                &[trigger, callback.teleport.ok_or("festival island landing")?],
            )?
        } else if oteryn_gameplay_quests::quest::world_callbacks::light_period::owns(&callback) {
            use crate::map::overlay::TilePos;
            let start = TilePos {
                x: start.x,
                y: start.y,
                floor: start.floor,
            };
            let source = TilePos {
                x: trigger.x,
                y: trigger.y,
                floor: trigger.floor,
            };
            super::super::source_world_crop::world(
                start,
                source,
                start,
                generation
                    .native_gameplay()
                    .ok_or("light-period native policies")?,
            )?
        } else if name.starts_with("banshees-fourth-seal") {
            let [offering] = callback.offerings.as_slice() else {
                return Err("fourth-seal offering".into());
            };
            super::super::qc_pinned_world::crop(
                generation
                    .native_gameplay()
                    .ok_or("native fourth-seal policies")?,
                start,
                &[
                    trigger,
                    offering.position,
                    callback.teleport.ok_or("fourth-seal landing")?,
                ],
            )?
        } else if calassa {
            calassa_comb_door::world(
                generation
                    .native_gameplay()
                    .ok_or("Calassa native policies")?,
                &callback,
                start,
            )?
        } else if inquisition_ward {
            use crate::map::overlay::TilePos;
            let landing = callback.teleport.ok_or("ward landing")?;
            let retreat = callback.failure_teleport.ok_or("ward retreat")?;
            super::super::source_world_crop::compiled_regions(
                TilePos {
                    x: landing.x.min(retreat.x),
                    y: start.y.min(retreat.y),
                    floor: landing.floor.min(retreat.floor),
                },
                TilePos {
                    x: trigger.x,
                    y: trigger.y.max(retreat.y).max(landing.y),
                    floor: trigger.floor,
                },
                TilePos {
                    x: start.x,
                    y: start.y,
                    floor: start.floor,
                },
                generation.native_gameplay().ok_or("ward native policies")?,
            )?
        } else if liquid_black {
            seashell::world(
                generation
                    .native_gameplay()
                    .ok_or("seashell native policies")?,
            )?
        } else if tinder_ice {
            use crate::map::overlay::TilePos;
            super::super::source_world_crop::compiled_region(
                TilePos {
                    x: trigger.x - 1,
                    y: trigger.y - 1,
                    floor: trigger.floor,
                },
                TilePos {
                    x: trigger.x + 1,
                    y: trigger.y + 1,
                    floor: trigger.floor,
                },
                TilePos {
                    x: start.x,
                    y: start.y,
                    floor: start.floor,
                },
                generation
                    .native_gameplay()
                    .ok_or("Chyllfroest native content")?,
            )?
        } else if let Some(document) = &document {
            let points = document.map_points()?;
            super::super::qc_pinned_world::world_near(
                generation
                    .native_gameplay()
                    .ok_or("journey document policies")?,
                &points,
            )?
        } else if let Some(route) = classic_native {
            super::super::classic_quest_native_fixtures::world(
                generation
                    .native_gameplay()
                    .ok_or("classic quest policies")?,
                route,
                start,
            )?
        } else if courtyard_sightline {
            super::super::qc_pinned_world::crop(
                generation
                    .native_gameplay()
                    .ok_or("courtyard native policies")?,
                start,
                &[trigger, courtyard::DIAL],
            )?
        } else if bigfoot_daily {
            super::super::bigfoot_dailies_fixtures::world(
                name,
                generation
                    .native_gameplay()
                    .ok_or("Bigfoot native content")?,
            )?
        } else if lantern_standard {
            super::super::qc_pinned_world::crop(
                generation
                    .native_gameplay()
                    .ok_or("Lantern Standard native policies")?,
                start,
                &[trigger, lantern::CONTACT],
            )?
        } else if make_believe {
            super::super::qc_pinned_world::world_near(
                generation
                    .native_gameplay()
                    .ok_or("Make Believe native policies")?,
                &[
                    (WAYLAND.x, WAYLAND.y),
                    (POCARO.x, POCARO.y),
                    (STOREHOUSE.x, STOREHOUSE.y),
                ],
            )?
        } else if hot_cuisine_books {
            use crate::map::overlay::TilePos;
            super::super::source_world_crop::world(
                TilePos {
                    x: 33064,
                    y: 32529,
                    floor: -5,
                },
                TilePos {
                    x: 33066,
                    y: 32531,
                    floor: -5,
                },
                TilePos {
                    x: start.x,
                    y: start.y,
                    floor: start.floor,
                },
                generation
                    .native_gameplay()
                    .ok_or("native cookbook policies")?,
            )?
        } else if crystal_journey {
            let tile = |p: Position| crate::map::overlay::TilePos {
                x: p.x,
                y: p.y,
                floor: p.floor,
            };
            super::super::source_world_crop::world(
                tile(crystal_warlord::NPC),
                tile(crystal_warlord::START),
                tile(crystal_warlord::START),
                generation
                    .native_gameplay()
                    .ok_or("Crystal Warlord policies")?,
            )?
        } else if let Some(access) = classic_access {
            let native = generation
                .native_gameplay()
                .ok_or("native pinned world policies")?;
            if super::super::classic_quest_parity_fixtures::ICE_DELIVERY.contains(&access.name) {
                super::super::classic_quest_parity_fixtures::ice_delivery_world(native, access)?
            } else {
                super::super::qc_pinned_world::crop(
                    native,
                    access.start,
                    &[access.source, access.destination],
                )?
            }
        } else if alawars_vault {
            super::super::alawars_vault_journey_fixtures::world(
                generation
                    .native_gameplay()
                    .ok_or("Alawar native content")?,
            )?
        } else if koshei {
            super::super::koshei_the_deathless_journey_fixtures::world(
                generation
                    .native_gameplay()
                    .ok_or("Koshei native content")?,
            )?
        } else if spirithunters {
            super::super::spirithunters_fixtures::world(
                generation
                    .native_gameplay()
                    .ok_or("Spirithunters native policies")?,
                &callback,
            )?
        } else if explorer {
            super::super::explorer_society_journey_fixtures::world(
                generation
                    .native_gameplay()
                    .ok_or("Explorer native policies")?,
            )?
        } else if frontier {
            super::super::new_frontier_journey_fixtures::world(
                generation
                    .native_gameplay()
                    .ok_or("Frontier native policies")?,
            )?
        } else if pinned_qc_world {
            super::super::qc_pinned_world::world(
                generation
                    .native_gameplay()
                    .ok_or("native pinned world policies")?,
            )?
        } else if m03_use {
            super::super::qengine_m03_use_fixtures::world(
                generation
                    .native_gameplay()
                    .ok_or("machine native policies")?,
            )?
        } else if qd_world {
            super::super::qd_world_fixtures::world(
                name,
                generation.native_gameplay().ok_or("qd native policies")?,
            )?
        } else if phosphorus_fight {
            super::super::phosphorus_fight_fixtures::world(
                generation
                    .native_gameplay()
                    .ok_or("Phosphorus native policies")?,
            )?
        } else if phosphorus_field {
            super::super::phosphorus_field_fixtures::world(
                generation
                    .native_gameplay()
                    .ok_or("Phosphorus native policies")?,
            )?
        } else if light {
            super::super::thalassara_light_fixtures::world(
                generation
                    .native_gameplay()
                    .ok_or("Thalassara native policies")?,
            )?
        } else if maior {
            super::super::maior_native_fixtures::world(
                generation
                    .native_gameplay()
                    .ok_or("native Maior Domus source")?,
            )?
        } else if mimar {
            super::super::mimar_encounter_fixtures::world(
                generation.native_gameplay().ok_or("native Mimar source")?,
            )?
        } else if recifar {
            super::super::recifar_fixtures::world(
                generation
                    .native_gameplay()
                    .ok_or("native Recifar source")?,
                start,
            )?
        } else if magnolia {
            super::super::magnolia_fixtures::world(
                generation
                    .native_gameplay()
                    .ok_or("native Magnolia source")?,
                start,
            )?
        } else if within_timira {
            super::super::timira_fixtures::world(
                generation.native_gameplay().ok_or("native Timira source")?,
                start,
            )?
        } else if within_mountains {
            super::super::mountainous_fixtures::world(
                generation
                    .native_gameplay()
                    .ok_or("native Mountainous Matters source")?,
            )?
        } else if within_nihaka {
            super::super::nihaka_fixtures::world(
                generation
                    .native_gameplay()
                    .ok_or("native Moonfall wedding source")?,
            )?
        } else if within_lovers {
            super::super::lovers_fixtures::world(
                generation
                    .native_gameplay()
                    .ok_or("native wedding omens source")?,
            )?
        } else if within_observatory {
            super::super::observatory_fixtures::world(
                generation
                    .native_gameplay()
                    .ok_or("native observatory source")?,
            )?
        } else if within_coastal {
            super::super::shards_research_fixtures::coastal_world(
                generation
                    .native_gameplay()
                    .ok_or("native Marapur coast source")?,
                start,
                coastal_timira,
            )?
        } else if shards_research {
            super::super::shards_research_fixtures::world(
                generation
                    .native_gameplay()
                    .ok_or("Marapur research source")?,
                start,
                full_shards,
            )?
        } else if cook_journey {
            super::super::cook_journey_fixtures::world(
                generation.native_gameplay().ok_or("native Cook quest")?,
            )?
        } else if annual_vintage {
            super::super::annual_vintage_journey_fixtures::world(
                generation
                    .native_gameplay()
                    .ok_or("native winterberry cellar")?,
            )?
        } else if pirate_torch {
            super::super::pirate_torch_journey_fixtures::world(
                generation.native_gameplay().ok_or("native Torch voyage")?,
            )?
        } else if full_bewitched {
            super::super::qready1_world_clocks_fixtures::bewitched_world(
                generation.native_gameplay().ok_or("native Bewitched")?,
                &callback,
            )?
        } else if engenc_asura {
            super::super::engenc_asura_dispatch_fixtures::world(
                generation.native_gameplay().ok_or("native Asura")?,
                name,
            )?
        } else if q115_pits {
            super::super::qengine_m03_pits_fixtures::trap_world(
                generation.native_gameplay().ok_or("Pits native policies")?,
                &callback,
                start,
            )?
        } else if m03_pits {
            super::super::qengine_m03_pits_fixtures::world(
                generation.native_gameplay().ok_or("Pits native policies")?,
            )?
        } else if griffinclaw {
            q115_druid_griffinclaw::world(
                generation.native_gameplay().ok_or("flower policies")?,
                &callback,
            )?
        } else if m44_flower {
            super::super::m44_flower_lifecycle_fixtures::world(
                generation.native_gameplay().ok_or("flower policies")?,
            )?
        } else if lions_fountain {
            super::super::q115_lions_rock_fixtures::world(
                generation.native_gameplay().ok_or("fountain policies")?,
            )?
        } else if m44_amphora {
            super::super::m44_amphora_lifecycle_fixtures::world(
                generation.native_gameplay().ok_or("amphora policies")?,
            )?
        } else if nomads_window {
            super::super::qengine_m02_use_fixtures::world(
                generation
                    .native_gameplay()
                    .ok_or("Nomads native policies")?,
            )?
        } else if elemental_pin {
            super::super::qn1_elemental_world_pin_fixtures::world(
                generation.native_gameplay().ok_or("elemental policies")?,
                name.starts_with("qn1-elemental-energy-"),
            )?
        } else if qready_workbench {
            super::super::qready1_workbenches_fixtures::world(
                generation
                    .native_gameplay()
                    .ok_or("workbench native policies")?,
                name,
            )?
        } else if spike_pad {
            super::super::qengine_kill_stories_fixtures::pad_world(
                generation.native_gameplay().ok_or("native")?,
                start.y,
            )?
        } else if iglues || source_reward {
            use crate::map::overlay::TilePos;
            let tile = TilePos {
                x: trigger.x,
                y: trigger.y,
                floor: trigger.floor,
            };
            let spawn = TilePos {
                x: start.x,
                y: start.y,
                floor: start.floor,
            };
            let min = TilePos {
                x: tile.x.min(spawn.x),
                y: tile.y.min(spawn.y),
                ..tile
            };
            let max = TilePos {
                x: tile.x.max(spawn.x),
                y: tile.y.max(spawn.y),
                ..tile
            };
            let native = generation.native_gameplay().ok_or("native")?;
            super::super::source_world_crop::world(min, max, spawn, native)?
        } else if qready_craft {
            super::super::qready1_crafting_fixtures::world(
                generation
                    .native_gameplay()
                    .ok_or("grinder native policies")?,
            )?
        } else if name.starts_with("qengine-rewards-m39-tomes") {
            super::super::m39_tomes_journey_fixtures::world::build(
                generation
                    .native_gameplay()
                    .ok_or("Tomes native profiles")?,
            )?
        } else if last_creep {
            super::super::m23_last_creep_fixtures::world(
                generation.native_gameplay().ok_or("Last Creep native")?,
            )?
        } else if m49 {
            super::super::m49_elemental_arrival_fixtures::world(
                generation.native_gameplay().ok_or("Elemental policies")?,
                name,
            )?
        } else if qm03 {
            super::super::qm03_world_admission_fixtures::world(
                name,
                generation.native_gameplay().ok_or("M03 native policies")?,
            )?
        } else if gravedigger {
            drefia::world(
                generation.native_gameplay().ok_or("Drefia policies")?,
                &callback,
            )?
        } else if let Some(dive) = retained_dive {
            dive.world(generation.native_gameplay().ok_or("native dive policies")?)?
        } else if sea_serpent_telescope {
            use crate::map::overlay::TilePos;
            let source = TilePos {
                x: trigger.x,
                y: trigger.y,
                floor: trigger.floor,
            };
            let lookout = TilePos {
                x: start.x,
                y: start.y,
                floor: start.floor,
            };
            super::super::source_world_crop::world(
                source,
                lookout,
                lookout,
                generation.native_gameplay().ok_or("telescope policies")?,
            )?
        } else if qm47 {
            super::super::qm47_mead_dispatch_fixtures::world(
                generation.native_gameplay().ok_or("mead policies")?,
            )?
        } else if qm50 {
            super::super::qm50_elevator_fixtures::world(
                generation.native_gameplay().ok_or("elevator policies")?,
            )?
        } else if m44_lions {
            super::super::m44_lions_lifecycle_fixtures::world(
                generation.native_gameplay().ok_or("lions policies")?,
            )?
        } else if m44_children {
            super::super::m44_children_lifecycle_fixtures::world(
                generation.native_gameplay().ok_or("children policies")?,
            )?
        } else if m44 {
            super::super::m44_source_lifecycle_fixtures::world(
                generation.native_gameplay().ok_or("source policies")?,
                curos,
            )?
        } else if barbarian_horn {
            super::super::qm48_mammoth_fixtures::horn_world(
                generation.native_gameplay().ok_or("native horn policies")?,
                trigger,
            )?
        } else if qm48 {
            super::super::qm48_mammoth_fixtures::world(
                generation.native_gameplay().ok_or("mammoth policies")?,
            )?
        } else if m01b_explore {
            super::super::m01b_explore_fixtures::world(
                generation
                    .native_gameplay()
                    .ok_or("native explore policies")?,
                name,
            )?
        } else if paradox_journey {
            super::super::paradox_tower_journey_fixtures::world(
                generation
                    .native_gameplay()
                    .ok_or("Paradox native policies")?,
            )?
        } else if native_upper {
            super::super::l6_paradox_upper_fixtures::world(
                generation
                    .native_gameplay()
                    .ok_or("native upper policies")?,
                name,
            )?
        } else if native_story {
            super::super::l6_paradox_story_fixtures::world(
                generation
                    .native_gameplay()
                    .ok_or("native story policies")?,
                name.ends_with("-riddler"),
            )?
        } else if diprath_room {
            super::super::l6_diprath_room_fixtures::world(
                generation
                    .native_gameplay()
                    .ok_or("Diprath native policies")?,
            )?
        } else if native_signs {
            super::super::l6_native_signs_fixtures::world(
                generation.native_gameplay().ok_or("native sign policies")?,
            )?
        } else if native_flames {
            super::super::l6_native_flames_fixtures::world(
                generation
                    .native_gameplay()
                    .ok_or("native flame policies")?,
            )?
        } else if native_room {
            super::super::l6_native_rooms_fixtures::world(
                generation.native_gameplay().ok_or("native room policies")?,
                name,
            )?
        } else if native_altar {
            super::super::l6_floor_native_fixtures::world(
                generation
                    .native_gameplay()
                    .ok_or("native altar policies")?,
            )?
        } else if native_gate {
            super::super::l6_shared_gate_native_fixtures::world(
                generation.native_gameplay().ok_or("native gate policies")?,
                name,
            )?
        } else if native_tower {
            super::super::l6_paradox_native_fixtures::world(
                generation
                    .native_gameplay()
                    .ok_or("native tower policies")?,
                name,
            )?
        } else if native_switch {
            super::super::l6_shared_switch_native_fixtures::world(
                generation
                    .native_gameplay()
                    .ok_or("native switch policies")?,
                name,
            )?
        } else if tomb_native {
            super::super::l6_tomb_native_fixtures::world(
                generation.native_gameplay().ok_or("native Tomb policies")?,
                callback.selector.unique.ok_or("source UID")?,
                trigger,
            )?
        } else if small_ruby {
            super::super::l6_world_pickups_fixtures::small_ruby(
                generation
                    .native_gameplay()
                    .ok_or("native pickup policies")?,
            )?
        } else if spirit {
            super::super::l6_spirit_fixtures::world(
                generation
                    .native_gameplay()
                    .ok_or("native Spirit policies")?,
            )?
        } else if tower_defence {
            super::super::tower_defence_journey_fixtures::world(
                generation
                    .native_gameplay()
                    .ok_or("Tower Defence policies")?,
            )?
        } else if too_hot_finale {
            too_hot_finale::world(
                generation
                    .native_gameplay()
                    .ok_or("Brainstealer native policies")?,
            )?
        } else if too_hot_research {
            super::super::too_hot_research_fixtures::world(
                generation.native_gameplay().ok_or("Too Hot policies")?,
            )?
        } else if m07_too_hot {
            super::super::m07_too_hot_columns_fixtures::world(
                generation.native_gameplay().ok_or("Too Hot policies")?,
            )?
        } else if m07_repair {
            super::super::m07_machinery_repairs_fixtures::world(
                generation
                    .native_gameplay()
                    .ok_or("Machinery repair policies")?,
            )?
        } else if m07_machinery {
            super::super::m07_machinery_burn_fixtures::world(
                generation.native_gameplay().ok_or("Machinery policies")?,
                name,
            )?
        } else if demon_oak {
            demon_oak::world(generation.native_gameplay().ok_or("Oak policies")?, trigger)?
        } else if m07_realm {
            super::super::m07_realm_trials_fixtures::world(
                generation.native_gameplay().ok_or("Realm policies")?,
            )?
        } else if m07_lion || lion_trial {
            super::super::m07_lion_offerings_fixtures::world(
                generation.native_gameplay().ok_or("native Lion policies")?,
                callback
                    .key
                    .strip_prefix("oteryn:quest-callback/")
                    .ok_or("Lion callback key")?,
            )?
        } else if nightmare_document {
            super::super::nightmare_document_levers_fixtures::nightmare_world(
                generation
                    .native_gameplay()
                    .ok_or("native Dreamer policies")?,
                &callback,
            )?
        } else if dread_lord {
            super::super::m07_dreamer_levers_fixtures::dread_lord_world(
                generation
                    .native_gameplay()
                    .ok_or("native Dreamer policies")?,
                &callback,
            )?
        } else if dreamer_riddle {
            m07_dreamer_riddle_fixtures::world(
                generation
                    .native_gameplay()
                    .ok_or("native Dreamer policies")?,
                &callback,
                variant.starts_with("solved"),
            )?
        } else if m07_dreamer {
            super::super::m07_dreamer_levers_fixtures::world(
                generation
                    .native_gameplay()
                    .ok_or("native Dreamer policies")?,
            )?
        } else if outlaw_treasure {
            super::super::outlaw_camp_treasure_fixtures::world(
                generation
                    .native_gameplay()
                    .ok_or("native Outlaw Camp policies")?,
            )?
        } else if mead {
            super::super::l6_mead_fixtures::world(
                generation.native_gameplay().ok_or("native Mead policies")?,
            )?
        } else if super::super::qh_authored_cases_fixtures::is_case(name) {
            super::super::qh_authored_cases_fixtures::world(
                name,
                generation.native_gameplay().ok_or("qh native policies")?,
            )?
        } else {
            world
        };
        let world = if bear_switch {
            super::super::source_world_crop::compiled_region(
                crate::map::overlay::TilePos {
                    x: 32144,
                    y: 32100,
                    floor: -11,
                },
                crate::map::overlay::TilePos {
                    x: 32150,
                    y: 32108,
                    floor: -11,
                },
                crate::map::overlay::TilePos {
                    x: start.x,
                    y: start.y,
                    floor: start.floor,
                },
                generation.native_gameplay().ok_or("native bear room")?,
            )?
        } else if elvenbane {
            super::super::source_world_crop::compiled_region(
                crate::map::overlay::TilePos {
                    x: 32584,
                    y: 31638,
                    floor: -8,
                },
                crate::map::overlay::TilePos {
                    x: 32599,
                    y: 31653,
                    floor: -3,
                },
                crate::map::overlay::TilePos {
                    x: trigger.x,
                    y: trigger.y,
                    floor: trigger.floor,
                },
                generation.native_gameplay().ok_or("native")?,
            )?
        } else {
            world
        };
        let world = if tibia_tales_physical {
            super::super::tibia_tales_fixtures::physical_world(
                trigger,
                generation.native_gameplay().ok_or("native")?,
            )?
        } else if tibia_tales_hallowed {
            super::super::tibia_tales_fixtures::hallowed_world(
                generation.native_gameplay().ok_or("native")?,
            )?
        } else if matches!(name, "qengine-rewards-smith-story" | "authored-smith-cache") {
            world_with_native_items(
                &callback,
                trigger,
                &super::super::questpc7_smith_fixtures::terrain(),
                generation.native_gameplay().ok_or("native")?,
                &super::super::questpc7_smith_fixtures::items(),
            )?
        } else if name == "qengine-rewards-hot-corpses" {
            world_with_objects(
                &callback,
                trigger,
                &super::super::questpc7_hot_corpses_fixtures::terrain(),
                &[],
            )?
        } else if matches!(
            name,
            "qengine-rewards-goblin-stalkers" | "qengine-rewards-goblin-slug"
        ) {
            world_with_objects(
                &callback,
                trigger,
                &super::super::questpc7_goblin_fixtures::stalker_objects(),
                &[],
            )?
        } else if name == "qengine-rewards-goblin-trunks" {
            world_with_native_items(
                &callback,
                trigger,
                &super::super::questpc7_goblin_fixtures::trunk_objects(),
                generation.native_gameplay().ok_or("native")?,
                &super::super::questpc7_goblin_fixtures::trunk_items(),
            )?
        } else if name == "qengine-rewards-goblin-perfume-finish" {
            world_with_native_items(
                &callback,
                trigger,
                &[],
                generation.native_gameplay().ok_or("native")?,
                &[(super::super::questpc7_goblin_fixtures::PERFUME_GAS, 17681)],
            )?
        } else if name == "qengine-rewards-goblin-pond" {
            let p = Position {
                x: 33134,
                y: 32093,
                floor: -10,
            };
            world_with_native_items(
                &callback,
                trigger,
                &super::super::questpc7_goblin_fixtures::pond_objects(),
                generation.native_gameplay().ok_or("native")?,
                &[(p, 9527)],
            )?
        } else if name == "qengine-rewards-goblin-signs" {
            world_with_native_items(
                &callback,
                trigger,
                &super::super::questpc7_goblin_fixtures::sign_objects(),
                generation.native_gameplay().ok_or("native")?,
                &super::super::questpc7_goblin_fixtures::sign_native_items(),
            )?
        } else if feaster {
            world_with_native_items(
                &callback,
                trigger,
                &super::super::questpc7_feaster_fixtures::objects()?,
                generation.native_gameplay().ok_or("native")?,
                &super::super::questpc7_feaster_fixtures::native_items()?,
            )?
        } else if name == "qengine-rewards-forgotten-story" {
            world_with_native_items(
                &callback,
                trigger,
                &super::super::questpc7_forgotten_story_fixtures::objects()?,
                generation.native_gameplay().ok_or("native")?,
                &super::super::questpc7_forgotten_story_fixtures::native_items(),
            )?
        } else if name == "qengine-rewards-heart-story" {
            world_with_native_items(
                &callback,
                trigger,
                &super::super::questpc7_heart_story_fixtures::objects()?,
                generation.native_gameplay().ok_or("native")?,
                &super::super::questpc7_heart_story_fixtures::native_items(),
            )?
        } else if name == "questpc7-hydra" {
            world_with_native_items(
                &callback,
                trigger,
                &[(
                    Position {
                        x: 33004,
                        y: 32664,
                        floor: -3,
                    },
                    1063,
                )],
                generation.native_gameplay().ok_or("native")?,
                &[(
                    Position {
                        x: 33004,
                        y: 32664,
                        floor: -3,
                    },
                    4839,
                )],
            )?
        } else {
            world
        };

        let initial_level: Option<u32> = match name {
            // Kesar checks the live level as well as the durable Stag prerequisite.
            "catalogue-npc" => Some(250),
            // Ongulf's last report asks for level 77.
            "qengine-rewards-m39-tomes-new-horizons" => Some(77),
            _ if custom.is_some_and(|case| case.level.is_some()) => {
                custom.and_then(|case| case.level)
            }
            // The quest admits level 100; the Firewalker Boots it ends with are worn from 130.
            beregar_railway::NAME => Some(130),
            "qengine-rewards-grimvale-story" if variant == "ancient-feud" => callback
                .effects
                .encounter
                .as_ref()
                .map(|room| room.minimum_level),
            // The seeded tracks of these journeys need a Character past its initial revision.
            demon_oak::NAME | demon_oak::REWARD => Some(120),
            super::super::isle_of_evil_corpse_claims_fixtures::NAME => Some(8),
            // Vascalir offers mission 02 only up to level five.
            _ if rookie_pile => Some(5),
            // Senja’s trapped corridor damages the walker before the lever.
            _ if alawars_vault => Some(150),
            // Koshei has 3000 health and heals himself for 67 health a second on average
            // (koshei_the_deathless.lua: 30 percent a second for 150 to 300). The starter staff
            // must deal clearly more than that through his resistance, defence and armor.
            _ if koshei => Some(1_900),
            // The trapped Senja corridor damages the walker before the lever.
            _ if alawars_vault => Some(150),
            _ if magnolia || full_shards => Some(550),
            _ if phosphorus_field => Some(1_000),
            _ if light || phosphorus_fight => Some(300),
            _ if within_timira
                || coastal_timira
                || name == super::super::shards_research_fixtures::NAME =>
            {
                Some(250)
            }
            _ if mimar => Some(350),
            // The starter staff still has to land a real hit through the mine leader's
            // physical resistance, defence and armor, independent of the content digest's rolls.
            new_frontier_journey_fixtures::NAME
            | new_frontier_journey_fixtures::POLISHER_RETRY
            | new_frontier_journey_fixtures::HORIZONS => Some(300),
            super::super::classic_quest_parity_fixtures::NPC_CASE => Some(8),
            "qengine-rewards-l2-elementalist-story" => Some(8),
            "regional-hunt-dialogue-daniel" => Some(29),
            _ if regional_hunt_dialogue => Some(60),
            "catalogue-npc-calendar" | "catalogue-npc-scoped" | "questpc2-henricus-start" => {
                Some(35)
            }
            "questpc7-eligibility-high"
            | "questpc7-eligibility-outfit-high"
            | super::super::questpc7_eligibility_fixtures::OUTFIT_JOURNAL_CASE => Some(1000),
            MAKE_BELIEVE_CASE => Some(300),
            "qengine-rewards-feaster-prefix" | "qengine-rewards-feaster-thaian" => Some(250),
            "questpc7-ferumbras" | "qengine-rewards-heart-story" => Some(150),
            "questpc7-grave" => Some(250),
            // The Yalaharian outfit asks for level 80.
            _ if name.starts_with("engoutfit-source") => Some(80),
            "questpc7-outfits-formal" => Some(20),
            "questpc7-outfits-fiend" | "questpc7-outfits-inquisition" => Some(250),
            _ if paradox_source_probe => Some(30),
            // Paying for the amulet now reaches the authored Koshei admission.
            _ if cyclops_amulet => Some(40),
            too_hot_finale::NAME => Some(250),
            super::super::too_hot_research_fixtures::NAME => Some(80),
            _ => None,
        };
        if let Some(initial_level) = initial_level {
            // The subject starts at the published native prerequisite level;
            // no subject quest progress is arranged by this fixture.
            let policy = generation
                .native_gameplay()
                .and_then(|n| n.progression())
                .ok_or("native progression")?
                .policy_for("profile-1", "ruleset-1", "content-1")
                .map_err(debug)?;
            let binding =
                crate::gameplay_transport::SessionProgressionBinding::from_content(policy);
            let xp = binding
                .policy
                .thresholds
                .iter()
                .find(|t| t.level == initial_level)
                .ok_or("native initial level threshold")?
                .minimum_experience
                .get();
            let inserted = sqlx::query("INSERT INTO game_character_progression_state VALUES(encode($1,'hex')::uuid,1,$2,$3,'profile-1','ruleset-1','content-1',$4,$5,$6,$7,$8)")
                .bind(id(41).as_slice()).bind(i64::from(initial_level)).bind(xp).bind(&binding.context.simulation).bind(&binding.context.evidence)
                .bind(&binding.context.declaration).bind(&binding.policy_revision).bind(&binding.reward_revision).execute(&h.pool).await?;
            assert_eq!(inserted.rows_affected(), 1);
            // The live actor is initialized as a Monk; the durable build carries the same
            // class, so the classed level projection is the one eligibility reads. The build
            // is the receipt-backed `none` -> `monk` choice at r1 -> r2 that the deferred
            // Character consistency guard accepts (same chain as the atelier fixture).
            let mut tx = h.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role=replica")
                .execute(&mut *tx)
                .await?;
            for advance in [
                "UPDATE game_character_roots SET character_revision=2 WHERE character_id=encode($1,'hex')::uuid AND character_revision=1",
                "UPDATE game_character_progression_state SET character_revision=2 WHERE character_id=encode($1,'hex')::uuid AND character_revision=1",
            ] {
                let advanced = sqlx::query(advance)
                    .bind(id(41).as_slice())
                    .execute(&mut *tx)
                    .await?;
                assert_eq!(advanced.rows_affected(), 1);
            }
            let skills = "0,0,10,0,10,0,10,0,10,0,10,0,10,0,10,0";
            let columns = "magic_level{s},mana_spent{s},fist_level{s},fist_tries{s},club_level{s},club_tries{s},sword_level{s},sword_tries{s},axe_level{s},axe_tries{s},distance_level{s},distance_tries{s},shielding_level{s},shielding_tries{s},fishing_level{s},fishing_tries{s}";
            let receipt = format!(
                "INSERT INTO game_character_build_receipts(build_occurrence_id,command_binding,policy_digest,character_id,original_character_revision,committed_character_revision,cause,level_before,level_after,experience_before,experience_after,vocation_before,{before},vocation_after,{after},stance_before,stance_after,profile_revision,ruleset_revision,content_revision,simulation_revision,evidence_revision,declaration_revision,policy_revision,reward_revision,committed_at) \
                 SELECT encode($2,'hex')::uuid,$3,$4,character_id,1,2,'vocation_choice',level,level,total_experience,total_experience,'none',{skills},'monk',{skills},NULL,NULL,profile_revision,ruleset_revision,content_revision,simulation_revision,evidence_revision,declaration_revision,policy_revision,reward_revision,1 \
                 FROM game_character_progression_state WHERE character_id=encode($1,'hex')::uuid",
                before = columns.replace("{s}", "_before"),
                after = columns.replace("{s}", "_after"),
            );
            let receipted = sqlx::query(sqlx::AssertSqlSafe(receipt))
                .bind(id(41).as_slice())
                .bind(id(119).as_slice())
                .bind([119_u8; 33].as_slice())
                .bind([119_u8; 32].as_slice())
                .execute(&mut *tx)
                .await?;
            assert_eq!(receipted.rows_affected(), 1);
            let built = sqlx::query(sqlx::AssertSqlSafe(format!(
                "INSERT INTO game_character_build_state(character_id,vocation,{plain},committed_character_revision,last_build_occurrence_id) VALUES(encode($1,'hex')::uuid,'monk',{skills},2,encode($2,'hex')::uuid)",
                plain = columns.replace("{s}", ""),
            )))
            .bind(id(41).as_slice())
            .bind(id(119).as_slice())
            .execute(&mut *tx)
            .await?;
            assert_eq!(built.rows_affected(), 1);
            tx.commit().await?;
        }

        let world = if beregar_journey {
            beregar_railway::world(
                generation
                    .native_gameplay()
                    .ok_or("Beregar native gameplay")?,
            )?
        } else if katana_lever {
            super::super::classic_katana_lever_fixtures::world(
                generation
                    .native_gameplay()
                    .ok_or("Katana native policies")?,
            )?
        } else if name == "questpc7-outfits-fiend" {
            super::super::quest_container_chests_fixtures::forgemaster::production_chests(
                generation
                    .native_gameplay()
                    .ok_or("Forgemaster native gameplay")?,
            )?
        } else if name.starts_with("qengine-rewards-l2-djinn-") {
            super::super::questl2_djinn_world::world()?
        } else if eroth_mirror {
            super::super::source_world_crop::compiled_region(
                crate::map::overlay::TilePos {
                    x: 32590,
                    y: 31643,
                    floor: -2,
                },
                crate::map::overlay::TilePos {
                    x: 32594,
                    y: 31647,
                    floor: -2,
                },
                crate::map::overlay::TilePos {
                    x: start.x,
                    y: start.y,
                    floor: start.floor,
                },
                generation.native_gameplay().ok_or("Elvenbane policies")?,
            )?
        } else if cursed_crystal_vortex {
            use crate::map::overlay::TilePos;
            let at = TilePos {
                x: start.x,
                y: start.y,
                floor: start.floor,
            };
            let landing =
                crate::gameplay_transport::quest_callbacks::temporary_portal::CARRIED_PORTALS[0]
                    .portal
                    .destination;
            super::super::source_world_crop::compiled_step_passage(
                [at, TilePos { x: at.x - 1, ..at }, landing],
                generation
                    .native_gameplay()
                    .ok_or("Cursed Crystal policies")?,
            )?
        } else if erayo {
            let landing = callback.teleport.ok_or("Erayo stair landing")?;
            let refusal = callback
                .failure_teleport
                .ok_or("Erayo refusal destination")?;
            let tile = |p: Position| crate::map::overlay::TilePos {
                x: p.x,
                y: p.y,
                floor: p.floor,
            };
            super::super::source_world_crop::compiled_step_passage(
                [tile(start), tile(landing), tile(refusal)],
                generation
                    .native_gameplay()
                    .ok_or("Erayo native policies")?,
            )?
        } else if beregar_foundation {
            super::super::source_world_crop::compiled_region(
                crate::map::overlay::TilePos {
                    x: start.x.min(trigger.x),
                    y: start.y.min(trigger.y),
                    floor: trigger.floor,
                },
                crate::map::overlay::TilePos {
                    x: start.x.max(trigger.x),
                    y: start.y.max(trigger.y),
                    floor: trigger.floor,
                },
                crate::map::overlay::TilePos {
                    x: start.x,
                    y: start.y,
                    floor: start.floor,
                },
                generation.native_gameplay().ok_or("Beregar policies")?,
            )?
        } else if cursed_crystal_stairs || beregar {
            let landing = stateless_destination.ok_or("Cursed Crystal stair landing")?;
            let tile = |position: Position| crate::map::overlay::TilePos {
                x: position.x,
                y: position.y,
                floor: position.floor,
            };
            super::super::source_world_crop::compiled_step_passage(
                [tile(start), tile(trigger), tile(landing)],
                generation
                    .native_gameplay()
                    .ok_or("Cursed Crystal policies")?,
            )?
        } else if sarina_vine {
            let landing = callback.teleport.ok_or("Sarina vine landing")?;
            let minimum = crate::map::overlay::TilePos {
                x: start.x.min(landing.x),
                y: start.y.min(landing.y),
                floor: start.floor.min(landing.floor),
            };
            let maximum = crate::map::overlay::TilePos {
                x: trigger.x.max(landing.x),
                y: trigger.y.max(landing.y),
                floor: trigger.floor.max(landing.floor),
            };
            super::super::source_world_crop::compiled_region(
                minimum,
                maximum,
                crate::map::overlay::TilePos {
                    x: start.x,
                    y: start.y,
                    floor: start.floor,
                },
                generation
                    .native_gameplay()
                    .ok_or("Cursed Crystal policies")?,
            )?
        } else if name == "qengine-rewards-l2-white-raven" {
            super::super::questl2_white_raven_world::world(
                generation.native_gameplay().ok_or("White Raven policies")?,
            )?
        } else {
            world
        };
        let cells = world
            .movement_cells(activated.qualified_room().movement_cells())
            .map_err(debug)?;
        let frame_binding = if native_crop || elemental_pin || inquisition_ward {
            world.frame_binding_digest(deps.admitted.world_id)
        } else {
            activated.frame_binding().digest()
        };
        let entry_floor = if cartography || city_story {
            start.floor
        } else {
            trigger.floor
        };
        let bundle_room = Some(
            activated
                .qualified_room()
                .bundle_view(
                    cells.clone(),
                    frame_binding,
                    world.map_revision_digest(),
                    crate::content::NativeEntryStart {
                        x: i32::from(start.x),
                        y: i32::from(start.y),
                        floor: -i16::from(entry_floor),
                    },
                )
                .ok_or("qualified native Bundle room")?,
        );
        let pin = ChannelContentPin::from_activation(
            deps.admitted.world_id,
            1,
            generation.identity().server_artifact_digest(),
            generation.identity().client_artifact_digest(),
            frame_binding,
            world.map_revision_digest(),
            (
                i32::from(start.x),
                i32::from(start.y),
                -i16::from(entry_floor),
            ),
        );
        let mut runtime = ChannelRuntimeV1::from_committed_assignment(
            deps.admitted.world_id,
            deps.admitted.channel_id,
            crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            if spirithunters {
                16
            } else if beregar_journey {
                9 // Player, seven contacts and Pythius.
            } else if explorer || demon_oak || document.is_some() {
                8 // Player and the source contacts or arena defenders.
            } else if m07_realm || name == "qengine-rewards-questpc4-native-tower-third" {
                4_104 // Quest callbacks must tolerate >4096 unrelated live creatures.
            } else if name == "qengine-rewards-qnpcfx-m10-inquisition"
                || name == "qengine-rewards-m39-tomes-new-horizons"
                || (native_story && name.ends_with("-riddler"))
            {
                7 // One player and six source contacts.
            } else if qm50 {
                8
            } else if name.starts_with("qengine-rewards-l12-") {
                128
            } else if name == "qengine-rewards-grimvale-story" {
                // Player, two retained afflicted guardians, two contacts, one active hunt.
                6
            } else if name == "qengine-rewards-heart-story" {
                // Player, six guardians, Anomaly's five waves of four Sparks and a gate, and Yana.
                33
            } else if name == "qengine-rewards-forgotten-story" {
                // Player, two contacts, ten slain Replicas, Lloyd and three forms of each of
                // his four prisms, and the five other retained guardians.
                31
            } else if variant == "revision_push" {
                3 // Player, Vascalir and the pushing peer.
            } else if name == "questpc7-ferumbras" {
                // Player, the retained previous guardian, one unowned Shell, and the final
                // fight's eight Splinters, eight Essences, Destabilized form and Shell.
                21
            } else if name == "questpc7-grave" {
                // Player, the slain guardians' corpses, King Zelos' sixteen source spawns and
                // the ritual's shards, masses, blood pools and soldiers.
                64
            } else if name == "questpc7-friends" {
                // Thirteen selected vendors/priests and one player; charge every actor slot.
                14
            } else if paradox_journey {
                8 // Pilgrim, six contacts, and the lever's timed Ghoul.
            } else if iceberg_journey {
                4 // Player and the raid wave's three Chakoya Windcallers.
            } else if name == "qengine-rewards-tibia-tales-spider-cult" {
                3 // Player, Daniel Steelsoul and the giant spider of a destroyed egg.
            } else if native_story
                || (native_upper && name.ends_with("-complete"))
                || matches!(
                    name,
                    "catalogue-npc-hero" | "catalogue-npc-scoped" | "token-exchanges"
                )
            {
                6
            } else if name == "authored-magic-sword" {
                9
            } else if thieves {
                12
            } else if name.starts_with("authored-trader") {
                7
            } else if name == "authored-treasure-island" || curos {
                3
            } else if frontier {
                12
            } else if name == "authored-secret-library" {
                // The completed-objective case captures two additional damage contributors.
                // Player, four NPCs and Oberon; the completed objective adds two peers.
                6 + 2 * usize::from(past_oberon_objective)
            } else if matches!(name, "authored-anniversary" | "authored-venore") {
                12
            } else if super::super::qh_authored_cases_fixtures::is_city(name) {
                // Two players, Iriana, Jimmy and the three assassins.
                7
            } else if matches!(name, "authored-life-ring-bridge" | "authored-torch") {
                3
            } else if name.starts_with("qengine-rewards-l2-djinn-") {
                18
            } else if barbarian {
                3 // One player, Sven and Dankwart.
            } else if tower_defence {
                4
            } else if too_hot_research {
                3
            } else if name == "classic-quests-npc" || twenty_miles {
                6
            } else if name.starts_with("spring_into_life/") {
                4
            } else if let Some(case) = custom {
                case.capacity
            } else if classic_npc || qd_world || firewater {
                5
            } else if monk {
                4
            } else if let Some(ritual) = &callback.effects.shared_ritual {
                2 + ritual
                    .waves
                    .iter()
                    .map(|wave| usize::from(wave.attempts))
                    .sum::<usize>()
            } else if timira_party {
                17 // Two players, Nilavarna, both naga waves, Timira and her peaceful NPC.
            } else if phosphorus_difficulty {
                32 // High difficulty adds Augurs and recurring Protectors to the hall.
            } else if full_asura
                || full_bewitched
                || annual_vintage
                || pirate_torch
                || cook_journey
                || shards_research
                || recifar
                || mimar
                || maior
                || light
                || phosphorus_field
                || phosphorus_fight
                || callback.effects.encounter.is_some()
                || inquisition_ward
            {
                16
            } else {
                2
            },
            pin,
        )
        .map_err(debug)?;
        // This generic bundle view has no qualified native onDeath source room.
        runtime.use_classic_creature_deaths().map_err(debug)?;
        let reservation = runtime
            .reserve_fresh_session(deps.admitted.game_session_id)
            .map_err(debug)?;
        deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        let origin = local(start);
        runtime
            .initialize_pinned_test_position(deps.actor, origin)
            .map_err(debug)?;
        deps.runtime = tokio::sync::Mutex::new(runtime);
        let premium = if custom.is_some_and(|case| case.premium)
            || beregar_journey
            || beregar_foundation
            || foolish_basket
            || barbarian
            || koshei
            || cook_journey
            || cook
            || recifar
            || shards_research
            || light
            || phosphorus_fight
            || name.starts_with("authored-")
            || name.starts_with("qengine-rewards-q115-")
            || name == "qengine-rewards-m39-tomes-new-horizons"
            || paradox_source_probe
            || name == "nx6-wayfarer"
            || name == "m07-carrot-premium"
            || m03_use
            || engenc_asura
            || m03_pits
            || classic_ice
            || classic_native == Some("nightmare-teddy")
            || premium_classic_reward
            || (m01b_explore && callback.admission.as_ref().is_some_and(|a| a.premium))
            // The Stampede binding carries its Premium admission on the quest.
            || name == super::super::m01c_stampede_entry_fixtures::NAME
            // Dreamer's Challenge carries its Premium admission on the quest too.
            || name == "dreamers-challenge-fire-bug-ignite"
            || matches!(
                name,
                "engnpc-m04" | "npc-item-exchanges" | "m42-hot-typed" | "m42-hot-final"
            )
            || name.contains("l6-beggar-")
            || name.contains("l1-yalaharian")
            // The outfit program reads the latched activation inside its transaction.
            || name.starts_with("engoutfit-source")
            || name == "npcfix-m38-mistrock"
            || name == "qengine-rewards-m01a-sven"
            || name == super::super::qd_world_fixtures::AHMET
            || (qm03 && name.ends_with("-premium"))
            || name.contains("l7-knight-")
            || name.contains("l8-")
            || name.contains("l9-")
            || name == super::super::between_the_lines_fixtures::PHILLIP_SCENARIO
            || name.contains("l10-documents-")
            || name.contains("l11-")
            || name.contains("l12-")
            || name.starts_with("qengine-rewards-qworld-phase-")
            || spirit
            || name.starts_with("qengine-rewards-questpc4-paradox")
            || name.contains("l13-")
        {
            use crate::gameplay_transport::spell_premium_coordinator::{
                SpellPremiumCoordinator, purchase_fixture,
            };
            let (consumer, clock, activation, _) =
                purchase_fixture::current(super::super::fixture::id(40));
            if phosphorus_fight || timira_party {
                let (_, _, _, teammate) = purchase_fixture::current(id(63));
                consumer.prove_for_test(teammate);
            }
            // Maior Domus is the first Premium reader of its node: nothing latched yet.
            if !maior {
                latch_premium(
                    &h.root,
                    &activation.activation_id,
                    activation.switch_over_us,
                    activation.switch_over_us + 60_000_000,
                )
                .await?;
            }
            Some(SpellPremiumCoordinator::new(
                consumer,
                Some(clock),
                Some(activation),
                Some(h.root.clone()),
            ))
        } else {
            None
        };
        let (consumer, clock, activation, _) =
            crate::gameplay_transport::spell_premium_coordinator::purchase_fixture::current(id(40));
        if mead || m07_lion || lion_trial || m44_lions || m07_realm || m07_too_hot {
            latch_premium(
                &h.root,
                &activation.activation_id,
                activation.switch_over_us,
                activation.switch_over_us + 60_000_000,
            )
            .await?;
        }
        let mead_premium =
            crate::gameplay_transport::spell_premium_coordinator::SpellPremiumCoordinator::new(
                consumer,
                Some(clock),
                Some(activation),
                Some(h.root.clone()),
            );
        let eligibility_premium = if cartography
            || spirithunters
            || nightmare_document
            || regional_hunt_dialogue
            || feaster
            || cyclops_amulet
            || orcsoberfest
            || matches!(
                name,
                "catalogue-npc"
                    | "sea-of-light"
                    | "qengine-rewards-joe-start"
                    | "qengine-rewards-l2-elementalist-story"
                    | "qengine-rewards-l2-festive-story"
                    | "qengine-rewards-l4-nobleman-story"
                    | "qengine-rewards-l6-amber-main-outfit-pin"
                    | "qengine-rewards-l6-citizen-rook-story"
                    | "qengine-rewards-l7-assassin-story"
                    | "qengine-rewards-l7-druid-story"
                    | "qengine-rewards-quest-slice-bloody-tusks"
            )
            || name.starts_with("engoutfit-source")
            || name == "catalogue-npc-inventory"
            || matches!(
                name,
                "catalogue-npc-end" | "catalogue-npc-calendar" | "catalogue-npc-scoped"
            )
            || name == "qengine-rewards-forgotten-story"
            || name == "qengine-rewards-heart-story"
            || name == "qengine-rewards-grimvale-story"
            || name == super::super::s06_ripptor_fixtures::NAME
            || name == "questpc7-grave"
            || name == "questpc7-ferumbras"
            || matches!(name, "questpc7-hero" | "questpc7-hero-shared")
            || name == "questpc7-hydra"
            || name == "questpc7-hoist-story"
            || (name.starts_with("questpc7-eligibility-") && !name.ends_with("no-premium"))
            || name.starts_with("questpc7-outfits-")
            || name.starts_with("qengine-rewards-civic-rathleton-")
            || name.starts_with("qengine-rewards-qb-")
            || name == "questpc7-friends-draconian-other-services"
            || name.starts_with("qengine-rewards-l1-warmaster")
            // Dorian enrols a current Premium account only.
            || name == "qengine-rewards-cq29-thieves"
            || (name.starts_with("qengine-rewards-l1-wayfarer") && !name.ends_with("-free"))
            || name == "qengine-rewards-elane-gloves-completed"
        {
            use crate::gameplay_transport::spell_premium_coordinator::{
                SpellPremiumCoordinator, purchase_fixture,
            };
            let premium_account = if name.ends_with("-free-account") {
                id(41)
            } else {
                id(40)
            };
            let (consumer, clock, activation, _) = purchase_fixture::current(premium_account);
            Some(SpellPremiumCoordinator::new(
                consumer,
                Some(clock),
                Some(activation),
                Some(h.root.clone()),
            ))
        } else {
            None
        };
        let hydra_reset_drain =
            crate::gameplay_transport::gameplay_drain::GameplayDrain::at_reset_epoch(1);
        let mut owner = deps.owner(&h, &authority);
        owner.premium_coordinator = premium.as_ref();
        if mead || m07_lion || lion_trial || m44_lions || m07_realm || m07_too_hot {
            owner.premium_coordinator = Some(&mead_premium);
        }
        if let Some(premium) = &eligibility_premium {
            owner.premium_coordinator = Some(premium);
            owner.admit_premium(id(40), deps.admitted.game_session_id);
            assert_eq!(
                owner
                    .session_premium_gate(deps.admitted.game_session_id)
                    .await
                    .premium_current(),
                !name.ends_with("-free-account")
            );
        }

        if let Some(recovery) = &recovery {
            owner.evidence = &recovery.evidence;
        }
        owner.active_generation = Some(generation);
        owner.movement_cells = (&cells).into();
        if let Some(room) = bundle_room.as_ref() {
            install_rooms(&mut owner, room, native_crop);
        }
        use oteryn_gameplay_quests::quest::{authored_bindings::Bindings, loader};
        let lowered = if name == "qengine-rewards-eroth-start" {
            // This crop exercises the legacy mirror route without the authored
            // journey's offer and mountain approach.
            loader::load_embedded_quest_state_with_bindings(
                "content-1",
                &Bindings {
                    schema: 1,
                    quests: Vec::new(),
                },
            )
        } else {
            loader::load_embedded_quest_state("content-1")
        }
        .map_err(debug)?;
        owner.quest_catalogue = Some(std::sync::Arc::new(lowered.catalogue().clone()));
        let journey_journal = if venore_journey {
            let quest = oteryn_gameplay_quests::quest::venore_predecessor::QUEST;
            let journal =
                oteryn_gameplay_quests::quest::log::loader::load_embedded_quest_log(&lowered)?;
            let index = journal
                .content
                .active()
                .quests()
                .iter()
                .position(|entry| entry.key == quest && entry.shown_in_quest_log)
                .ok_or_else(|| format!("no production quest log entry for {quest}"))?;
            owner.quest_log_content = Some(
                crate::gameplay_transport::quest_log::QuestLogLines::new(journal.content)
                    .ok_or("journey journal line bounds")?,
            );
            Some(u32::try_from(index)?)
        } else {
            None
        };

        if crystal_journey
            || cartography
            || iceberg_journey
            || barbarian
            || courtyard_sightline
            || name.starts_with("threatened-dreams-npc")
            || koshei
            || alawars_vault
            || (frontier && !recover_bait)
            || make_believe
            || name == super::super::questpc7_eligibility_fixtures::OUTFIT_JOURNAL_CASE
            || lantern_standard
            || full_asura
            || full_bewitched
            || annual_vintage
            || pirate_torch
            || cook_journey
            || shards_research
            || recifar
            || mimar
            || maior
            || light
            || phosphorus_field
            || phosphorus_fight
            || orcsoberfest
            || document.is_some()
        {
            let journal =
                oteryn_gameplay_quests::quest::log::loader::load_embedded_quest_log(&lowered)?;
            owner.quest_log_content = Some(
                crate::gameplay_transport::quest_log::QuestLogLines::new(journal.content)
                    .ok_or("journey journal line bounds")?,
            );
        }
        if draconia_escape {
            owner.quest_catalogue = Some(super::super::draconia_escape_fixtures::catalogue(
                &callback, name,
            )?);
        }
        if engenc_asura && !full_asura {
            owner.quest_catalogue = Some(std::sync::Arc::new(
                super::super::engenc_asura_dispatch_fixtures::catalogue(name)?,
            ));
        }
        if lions_fountain {
            owner.quest_catalogue = Some(std::sync::Arc::new(
                super::super::q115_lions_rock_fixtures::catalogue(lowered.catalogue())?,
            ));
        } else if m44_flower {
            owner.quest_catalogue = Some(std::sync::Arc::new(
                super::super::m44_flower_lifecycle_fixtures::catalogue(
                    owner.quest_catalogue.as_ref().ok_or("flower catalogue")?,
                    &callback,
                    name.ends_with("/later"),
                )?,
            ));
        } else if m44_amphora {
            owner.quest_catalogue = Some(std::sync::Arc::new(
                super::super::m44_source_lifecycle_fixtures::catalogue(
                    owner.quest_catalogue.as_ref().ok_or("amphora catalogue")?,
                    &callback,
                )?,
            ));
        } else if m44_lions {
            owner.quest_catalogue = Some(std::sync::Arc::new(
                super::super::m44_lions_lifecycle_fixtures::catalogue(
                    owner.quest_catalogue.as_ref().ok_or("lions catalogue")?,
                    &callback,
                    name.ends_with("/later"),
                )?,
            ));
        } else if m44 && !curos {
            owner.quest_catalogue = Some(std::sync::Arc::new(
                super::super::m44_source_lifecycle_fixtures::catalogue(
                    owner.quest_catalogue.as_ref().ok_or("source catalogue")?,
                    &callback,
                )?,
            ));
        }
        if barbarian_horn {
            owner.quest_catalogue = Some(std::sync::Arc::new(
                super::super::qm48_mammoth_fixtures::horn_catalogue(
                    owner.quest_catalogue.as_ref().ok_or("horn catalogue")?,
                    &callback,
                )?,
            ));
        }
        if qm48 {
            owner.quest_catalogue = Some(std::sync::Arc::new(
                super::super::qm48_mammoth_fixtures::catalogue(
                    owner.quest_catalogue.as_ref().ok_or("mammoth catalogue")?,
                    &callback,
                )?,
            ));
        }
        if mead {
            owner.quest_catalogue = Some(std::sync::Arc::new(
                super::super::l6_mead_fixtures::catalogue(
                    owner.quest_catalogue.as_ref().ok_or("Mead catalogue")?,
                    &callback,
                )?,
            ));
        }
        if name.starts_with("qengine-rewards-qworld-phase-") {
            owner.quest_catalogue = Some(std::sync::Arc::new(
                super::super::qworld_phase_steps_fixtures::catalogue(
                    owner.quest_catalogue.as_ref().ok_or("catalogue")?,
                )?,
            ));
        }
        if name.starts_with("qengine-rewards-questpc4-admission-")
            || name.starts_with("qengine-rewards-questpc4-puzzle-predicate")
            || lever_fixture
            || target_swap
            || failure_landing
            || name == "thais-lighthouse-portals-expiry"
            || name == "triangle-tower-lever"
        {
            assert!(
                owner
                    .states
                    .quest_callbacks
                    .fixture
                    .set(vec![callback.clone()])
                    .is_ok()
            );
        }
        let mut admitted = deps.admitted;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        // A read that ran out of its pass on a stalled host wrote nothing and is read once more.
        use crate::durability::DurabilityError::{
            CommitOutcomeUnknown, RootNotReady, RootPassDeadlineExceeded,
        };
        let read_fence = || owner.current_quest_fence_durable(admitted.game_session_id);
        let fence = match read_fence().await {
            Err(CommitOutcomeUnknown | RootNotReady | RootPassDeadlineExceeded) => {
                owner.root.await_ready().await?;
                read_fence().await
            }
            result => result,
        }
        .map_err(|error| format!("fence: {error:?}"))?
        .ok_or("fence")?;
        // Level refresh consumes the current actor lease installed by normal first entry.
        // This fixture uses its freshly read SQL fence, never the level-8 spell-state default.
        owner
            .runtime
            .lock()
            .await
            .bind_attacker_lease(
                deps.actor,
                admitted.game_session_id,
                crate::foundation::CharacterLease::new(
                    crate::foundation::CharacterId::decode(fence.character_id.as_bytes())
                        .map_err(debug)?,
                    fence.character_lease_generation,
                )
                .map_err(debug)?,
            )
            .map_err(debug)?;
        admitted.item_fence = Some(fence.item_fence());
        sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 4)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
        let activation_frame_binding = if elemental_pin {
            activated.frame_binding().digest()
        } else {
            frame_binding
        };
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid, encode($2,'hex')::uuid, 1, NULL, $3, $4, $5)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).bind(generation.identity().server_artifact_digest().as_slice())
            .bind(generation.identity().client_artifact_digest().as_slice()).bind(activation_frame_binding.as_slice()).execute(&h.pool).await?;
        if name == "authored-tinder-box" || last_creep {
            let event = if last_creep {
                "last_creep_standing"
            } else {
                "tinder_box"
            };
            Box::pin(super::super::seasonal_callbacks_fixtures::seed(
                &mut owner, &h, event, !offseason,
            ))
            .await?;
        }
        let fresh = super::super::fresh_fixture::fresh::Source::new(0)?.request()?;
        h.root
            .initialize_admission_equipment(
                &authority,
                &h.node,
                &fence.item_fence(),
                generation.identity().server_artifact_digest(),
                fresh.operation(),
            )
            .await
            .map_err(|e| format!("callback admission equipment: {e:?}"))?;
        let native = generation.native_gameplay().ok_or("native")?;
        let template = crate::durability::starter_grant::StarterTemplate {
            definition: crate::durability::item_mint::TypedDefinitionRef {
                family: "Item".into(),
                production_key: "oteryn:item.tibia.i2854".into(),
                revision_ref: "definition-r1".into(),
            },
            ..crate::durability::starter_grant::StarterTemplate::main()
        };
        if frontier && !recover_bait {
            let build = h
                .root
                .read_character_build_state(&authority, fence.character_id)
                .await
                .map_err(debug)?;
            super::super::annihilator_combat::prepare_supplies(&owner, &admitted, &build, false)
                .await?;
        } else {
            h.root
                .grant_starter_items(
                    &authority,
                    &h.node,
                    &fence.item_fence(),
                    &crate::gameplay_transport::item_ref_admission::NativeItemWeights(native),
                    &template,
                )
                .await
                .map_err(|e| format!("callback starter items: {e:?}"))?;
        }
        owner.admit_progression_session(&mut admitted).await;
        // Maior's two players initialize cast state from their own durable builds.
        if !maior {
            deps.initialize(&owner).await;
        }
        if matches!(name, "token-exchanges" | "authored-wrath-opening")
            && matches!(variant, "train-save" | "published-save" | "pre-zlak-save")
        {
            // Save pins belong to a character with committed history after creation.
            super::super::qengine_outfit_stories_fixtures::seed_quest_revision(
                &owner,
                admitted.game_session_id,
                118,
            )
            .await?;
        }
        if let Some(initial_level) = initial_level {
            // Initialization uses common cast fixtures; project the actually seeded
            // durable level before evaluating source NPC eligibility.
            owner.states.level_refresh.mark([fence.character_id]);
            pin_scenario_future!(
                owner.refresh_level_up_vitals(deps.actor, admitted.game_session_id)
            )
            .await;
            let runtime = owner.runtime.lock().await;
            let states = owner.states.spell_states.lock().await;
            assert_eq!(
                states
                    .get(&runtime, deps.actor, admitted.game_session_id)
                    .ok_or("seeded live character facts")?
                    .character_facts()
                    .level,
                initial_level,
                "source eligibility uses the actual durable starting level"
            );
        }
        if custom.is_some_and(|case| case.premium)
            || thieves
            || barbarian
            || beregar_journey
            || beregar_foundation
            || explorer
            || classic_ice
            || classic_native == Some("nightmare-teddy")
            || premium_classic_reward
            || name.contains("l8-hunter-")
            || koshei
            || cook
            || paradox_source_probe
            || paradox_journey
            || name == "nx6-wayfarer"
            || qm03
            || m07_too_hot
            || mead
            || (m01b_explore && callback.admission.as_ref().is_some_and(|a| a.premium))
            // The Stampede binding carries its Premium admission on the quest.
            || name == super::super::m01c_stampede_entry_fixtures::NAME
            // Dreamer's Challenge carries its Premium admission on the quest too.
            || name == "dreamers-challenge-fire-bug-ignite"
            || m07_lion
            || lion_trial
            || m44_lions
            || m07_realm
            || name == "npcfix-m38-mistrock"
            || name == super::super::qd_world_fixtures::AHMET
        {
            owner.admit_premium(id(40), admitted.game_session_id);
        }
        if custom.is_some_and(|case| case.premium) {
            // Settles the delivery latch, so that the first NPC talk already reads Premium.
            assert!(
                owner
                    .session_premium_gate(admitted.game_session_id)
                    .await
                    .premium_current()
            );
        }
        if classic_ice || name.contains("l8-hunter-") || paradox_journey {
            assert!(
                owner
                    .session_premium_gate(admitted.game_session_id)
                    .await
                    .premium_current()
            );
        }
        owner.admit_quest_session(&admitted).await;
        if beregar_journey {
            pin_scenario_future!(beregar_railway::exercise(&mut owner, &mut admitted, &h)).await?;
        } else if orcsoberfest {
            let in_season = !name.ends_with("-closed");
            let date = if in_season {
                "2026-10-09"
            } else {
                "2026-10-16"
            };
            // Seed the active reset pointer; the normal fenced STEP writes the score and journal.
            sqlx::query(
                "INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month) \
                 VALUES(encode($1,'hex')::uuid,1,$2,$3,$4,$5,$6,'TIBIA_SERVER_SAVE_BERLIN_06',1, \
                 ($7::text || ' 10:00 Europe/Berlin')::timestamptz,'2026-10')",
            )
            .bind(owner.world_id.as_bytes().as_slice())
            .bind(world.base().digest().as_slice())
            .bind(crate::map::overlay::map_revision(world.base()))
            .bind(generation.identity().server_artifact_digest().as_slice())
            .bind(generation.identity().client_artifact_digest().as_slice())
            .bind(frame_binding.as_slice())
            .bind(date)
            .execute(&h.pool)
            .await?;
            sqlx::query("INSERT INTO game_world_reset_active VALUES(encode($1,'hex')::uuid,1)")
                .bind(owner.world_id.as_bytes().as_slice())
                .execute(&h.pool)
                .await?;
            owner.reset_epoch = 1;
            let opened = in_season && !name.ends_with("-free-account");
            let payload = oteryn_protocol_oteryn::world_spatial::encode_step_intent(
                oteryn_protocol_oteryn::world_spatial::StepDirection::South,
            );
            let reply = wire(&owner, &mut admitted, 1, 1, payload.clone()).await?;
            if opened {
                assert_eq!(wire(&owner, &mut admitted, 1, 1, payload).await?, reply);
            }
            let expected = if opened {
                callback.teleport.ok_or("destination")?
            } else {
                trigger
            };
            assert_eq!(
                owner
                    .runtime
                    .lock()
                    .await
                    .read_actor_position(deps.actor)
                    .map_err(debug)?
                    .position(),
                local(expected),
            );
            let scores: Vec<(String, bool)> = sqlx::query_as(
                "SELECT season_start::text,(score->>'joined')::boolean FROM game_event_minigame_scores WHERE event_key='orcsoberfest'",
            ).fetch_all(&h.pool).await?;
            let state = h
                .root
                .read_character_quest_state(&authority, fence.character_id)
                .await
                .map_err(debug)?;
            let track = &callback.storage.first().ok_or("festival track")?.track;
            if opened {
                assert_eq!(scores, vec![(date.to_owned(), true)]);
                assert_eq!(state.tracks().get(track), Some(&1));
            } else {
                assert!(scores.is_empty());
                assert!(state.tracks().get(track).is_none_or(|value| *value == 0));
            }
            use oteryn_protocol_oteryn::quest_log::{
                COMMAND_TYPE_QUEST_LOG_QUERY, QuestLogQuery, QuestLogView, decode_quest_log,
                encode_quest_log_query,
            };
            super::super::qd_world_fixtures::select_talk_capabilities(
                &owner,
                &mut admitted,
                &[oteryn_protocol_oteryn::quest_log::CAPABILITY_QUEST_LOG_V1],
            )?;
            let command = admitted.continuity.next_command_id;
            let response = wire(
                &owner,
                &mut admitted,
                command,
                COMMAND_TYPE_QUEST_LOG_QUERY,
                encode_quest_log_query(&QuestLogQuery::ListOnly).map_err(debug)?,
            )
            .await?;
            let Some(QuestLogView::List(entries)) =
                decode_quest_log(&response).map_err(debug)?.view
            else {
                return Err("festival quest log list".into());
            };
            let journal =
                oteryn_gameplay_quests::quest::log::loader::load_embedded_quest_log(&lowered)?;
            let listed = journal.content.active().quests();
            assert_eq!(
                entries
                    .iter()
                    .find(|entry| {
                        usize::try_from(entry.quest_index)
                            .ok()
                            .and_then(|index| listed.get(index))
                            .is_some_and(|quest| quest.key == callback.quest)
                    })
                    .map(|entry| entry.completed),
                opened.then_some(false),
            );
            return Ok(());
        } else if cursed_crystal_vortex {
            pin_scenario_future!(super::vortex::exercise(&owner, &mut admitted, &h, trigger))
                .await?;
        } else if courtyard_sightline {
            pin_scenario_future!(courtyard::exercise(&mut owner, &mut admitted, &h)).await?;
        } else if lantern_standard {
            pin_scenario_future!(lantern::exercise(&mut owner, &mut admitted, &h)).await?;
        } else if let Some(document) = &document {
            let played =
                pin_scenario_future!(super::super::quest_journey_runner_fixtures::exercise(
                    &mut owner,
                    &mut admitted,
                    &h,
                    document,
                ))
                .await;
            // A failed document leaves no database behind.
            drop(owner);
            drop(authority);
            drop(seal);
            return played.and(h.cleanup().await);
        } else if let Some(route) = classic_native {
            pin_scenario_future!(super::super::classic_quest_native_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                route,
            ))
            .await?;
        } else if rookie_pile {
            pin_scenario_future!(super::super::q115_rookie_mission02_fixtures::exercise(
                &mut owner, &admitted, &h, &callback, variant,
            ))
            .await?;
        } else if koshei {
            pin_scenario_future!(
                super::super::koshei_the_deathless_journey_fixtures::exercise(
                    &mut owner,
                    &mut admitted,
                    &h,
                    &world,
                    name,
                ),
            )
            .await?;
        } else if spirithunters {
            pin_scenario_future!(super::super::spirithunters_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                &callback,
            ))
            .await?;
        } else if explorer {
            pin_scenario_future!(super::super::explorer_society_journey_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
            ))
            .await?;
        } else if m03_use {
            pin_scenario_future!(super::super::qengine_m03_use_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                &authority,
            ))
            .await?;
        } else if qd_world {
            pin_scenario_future!(super::super::qd_world_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                &authority,
                name,
            ))
            .await?;
        } else if engenc_asura {
            pin_scenario_future!(super::super::engenc_asura_dispatch_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                name,
            ))
            .await?;
        } else if q115_pits {
            Box::pin(super::super::qengine_m03_pits_fixtures::exercise_trap(
                &mut owner,
                &mut admitted,
                &callback,
            ))
            .await?;
        } else if m03_pits {
            pin_scenario_future!(super::super::qengine_m03_pits_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                &authority,
            ))
            .await?;
        } else if nomads_window {
            pin_scenario_future!(super::super::qengine_m02_use_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                &callback,
                name.ends_with("-wrong-order"),
            ))
            .await?;
        } else if elemental_pin {
            pin_scenario_future!(super::super::qn1_elemental_world_pin_fixtures::exercise(
                &owner,
                &h,
                name,
                deps.actor,
                fence.item_fence(),
                admitted,
            ))
            .await?;
        } else if qready_workbench {
            pin_scenario_future!(super::super::qready1_workbenches_fixtures::exercise(
                &owner,
                &mut admitted,
                &h,
                &callback,
                name,
            ))
            .await?;
        } else if source_reward {
            pin_scenario_future!(super::super::cq07_source_rewards::exercise(
                &owner,
                &mut admitted,
                &h,
                &callback,
            ))
            .await?;
        } else if spike_pad {
            pin_scenario_future!(super::super::qengine_kill_stories_fixtures::transform_pad(
                &mut owner,
                &mut admitted,
                &h,
                trigger,
            ))
            .await?;
        } else if name.starts_with("spike/nest-") {
            pin_scenario_future!(super::super::qengine_kill_stories_fixtures::recover_nest(
                &mut owner,
                &mut admitted,
                &h,
                trigger,
            ))
            .await?;
        } else if qready_craft {
            pin_scenario_future!(super::super::qready1_crafting_fixtures::exercise(
                &owner,
                &mut admitted,
                &h,
                &callback,
            ))
            .await?;
        } else if phosphorus_fight {
            owner.admit_premium(id(40), admitted.game_session_id);
            if phosphorus_difficulty {
                pin_scenario_future!(super::super::phosphorus_fight_fixtures::exercise_selected(
                    &mut owner,
                    &mut admitted,
                    &h
                ))
                .await?;
            } else {
                pin_scenario_future!(super::super::phosphorus_fight_fixtures::exercise(
                    &mut owner,
                    &mut admitted,
                    &h
                ))
                .await?;
            }
        } else if phosphorus_field {
            pin_scenario_future!(super::super::phosphorus_field_fixtures::exercise(
                &mut owner,
                &mut admitted
            ))
            .await?;
        } else if light {
            owner.admit_premium(id(40), admitted.game_session_id);
            pin_scenario_future!(super::super::thalassara_light_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h
            ))
            .await?;
        } else if maior {
            owner.admit_premium(id(40), admitted.game_session_id);
            pin_scenario_future!(super::super::maior_native_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
            ))
            .await?;
        } else if mimar {
            owner.admit_premium(id(40), admitted.game_session_id);
            pin_scenario_future!(super::super::mimar_encounter_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
            ))
            .await?;
        } else if doctor_marrow {
            owner.admit_premium(id(40), admitted.game_session_id);
            pin_scenario_future!(super::super::recifar_fixtures::exercise_marrow(
                &mut owner,
                &mut admitted,
                &h,
            ))
            .await?;
        } else if recifar_gong {
            owner.admit_premium(id(40), admitted.game_session_id);
            pin_scenario_future!(super::super::recifar_fixtures::exercise_gong(
                &mut owner,
                &mut admitted,
                &h,
            ))
            .await?;
        } else if recifar {
            owner.admit_premium(id(40), admitted.game_session_id);
            pin_scenario_future!(super::super::recifar_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
            ))
            .await?;
        } else if magnolia {
            owner.admit_premium(id(40), admitted.game_session_id);
            pin_scenario_future!(super::super::magnolia_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
            ))
            .await?;
        } else if seal_chapter {
            owner.admit_premium(id(40), admitted.game_session_id);
            pin_scenario_future!(
                super::super::shards_research_fixtures::seal_with_saved_blessed_flask(
                    &mut owner,
                    &mut admitted,
                    &h,
                )
            )
            .await?;
        } else if within_marapur {
            owner.admit_premium(id(40), admitted.game_session_id);
            pin_scenario_future!(super::super::shards_research_fixtures::assemble_the_asuri_talisman_and_enter_marapur(
                &mut owner, &mut admitted, &h,
            )).await?;
        } else if within_coastal {
            owner.admit_premium(id(40), admitted.game_session_id);
            pin_scenario_future!(
                super::super::shards_research_fixtures::brew_the_beaver_cure(
                    &mut owner,
                    &mut admitted,
                    &h,
                    coastal_timira,
                )
            )
            .await?;
        } else if within_secret {
            owner.admit_premium(id(40), admitted.game_session_id);
            pin_scenario_future!(
                super::super::shards_research_fixtures::uncover_three_secret_chambers(
                    &mut owner,
                    &mut admitted,
                    &h,
                )
            )
            .await?;
        } else if within_winter {
            owner.admit_premium(id(40), admitted.game_session_id);
            pin_scenario_future!(
                super::super::shards_research_fixtures::hunt_the_winter_bloom(
                    &mut owner,
                    &mut admitted,
                    &h,
                )
            )
            .await?;
        } else if within_aster {
            owner.admit_premium(id(40), admitted.game_session_id);
            pin_scenario_future!(
                super::super::shards_research_fixtures::hunt_the_moonlight_aster(
                    &mut owner,
                    &mut admitted,
                    &h,
                )
            )
            .await?;
        } else if timira_shore {
            owner.admit_premium(id(40), admitted.game_session_id);
            pin_scenario_future!(super::super::timira_fixtures::exercise_ordinary_water(
                &mut owner,
                &mut admitted,
                &h,
            ))
            .await?;
        } else if timira_ending {
            owner.admit_premium(id(40), admitted.game_session_id);
            pin_scenario_future!(super::super::timira_fixtures::exercise_ending(
                &mut owner,
                &mut admitted,
                &h,
            ))
            .await?;
        } else if timira_party {
            owner.admit_premium(id(40), admitted.game_session_id);
            pin_scenario_future!(super::super::timira_fixtures::exercise_party(
                &mut owner,
                &mut admitted,
                &h,
            ))
            .await?;
        } else if timira_bonus {
            owner.admit_premium(id(40), admitted.game_session_id);
            pin_scenario_future!(super::super::timira_fixtures::exercise_chests(
                &mut owner,
                &mut admitted,
                &h,
            ))
            .await?;
        } else if timira_waves {
            owner.admit_premium(id(40), admitted.game_session_id);
            pin_scenario_future!(super::super::timira_fixtures::exercise_waves(
                &mut owner,
                &mut admitted,
                &h,
            ))
            .await?;
        } else if within_timira {
            owner.admit_premium(id(40), admitted.game_session_id);
            pin_scenario_future!(super::super::timira_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
            ))
            .await?;
        } else if within_mountains {
            owner.admit_premium(id(40), admitted.game_session_id);
            pin_scenario_future!(super::super::mountainous_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
            ))
            .await?;
        } else if within_nihaka {
            owner.admit_premium(id(40), admitted.game_session_id);
            pin_scenario_future!(super::super::nihaka_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
            ))
            .await?;
        } else if within_lovers {
            owner.admit_premium(id(40), admitted.game_session_id);
            pin_scenario_future!(super::super::lovers_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
            ))
            .await?;
        } else if within_observatory {
            owner.admit_premium(id(40), admitted.game_session_id);
            pin_scenario_future!(super::super::observatory_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
            ))
            .await?;
        } else if within_tides {
            owner.admit_premium(id(40), admitted.game_session_id);
            pin_scenario_future!(super::super::shards_research_fixtures::investigate_asuri(
                &mut owner,
                &mut admitted,
                &h,
            ))
            .await?;
        } else if shards_research {
            owner.admit_premium(id(40), admitted.game_session_id);
            pin_scenario_future!(super::super::shards_research_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                initial_level.unwrap_or(250),
                full_shards,
            ))
            .await?;
        } else if cook_journey {
            owner.admit_premium(id(40), admitted.game_session_id);
            assert!(
                owner
                    .session_premium_gate(admitted.game_session_id)
                    .await
                    .premium_current()
            );
            if variant == super::super::cook_journey_fixtures::BULLWRECK_VARIANT {
                pin_scenario_future!(super::super::cook_journey_fixtures::exercise_bullwreck(
                    &mut owner,
                    &mut admitted,
                    &h,
                ))
                .await?;
            } else {
                pin_scenario_future!(super::super::cook_journey_fixtures::exercise(
                    &mut owner,
                    &mut admitted,
                    &h,
                ))
                .await?;
            }
        } else if annual_vintage {
            pin_scenario_future!(super::super::annual_vintage_journey_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
            ))
            .await?;
        } else if pirate_torch {
            pin_scenario_future!(super::super::pirate_torch_journey_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
            ))
            .await?;
        } else if full_bewitched {
            pin_scenario_future!(
                super::super::qready1_world_clocks_fixtures::bewitched_exercise(
                    &mut owner,
                    &mut admitted,
                    &h,
                    &callback,
                )
            )
            .await?;
        } else if name.starts_with("bewitched/offer-") {
            pin_scenario_future!(super::super::qready1_world_clocks_fixtures::bewitched(
                &mut owner,
                &mut admitted,
                &h,
                &callback,
            ))
            .await?;
        } else if name == "qready1-bewitched-contribution" {
            pin_scenario_future!(
                super::super::qready1_world_clocks_fixtures::legacy_bewitched(
                    &owner,
                    &mut admitted,
                    &h,
                    &callback,
                )
            )
            .await?;
        } else if matches!(
            name,
            "qready1-threatened-raven-herb" | "captain-iglues-left-chest"
        ) {
            pin_scenario_future!(super::super::qready1_world_clocks_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                &callback,
            ))
            .await?;
        } else if gravedigger {
            Box::pin(drefia::exercise(&mut owner, &mut admitted, &h, &callback)).await?;
        } else if let Some(dive) = retained_dive {
            Box::pin(dive.exercise(&owner, &mut admitted, &h)).await?;
        } else if name == "sea-serpent-telescope" {
            Box::pin(super::super::sea_serpent_fixtures::exercise(
                &owner,
                &mut admitted,
                &h,
                &callback,
            ))
            .await?;
        } else if qm47 {
            pin_scenario_future!(super::super::qm47_mead_dispatch_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                fence,
                &callback,
            ))
            .await?;
        } else if name == "barbarian-test-mead" {
            pin_scenario_future!(super::super::qm47_mead_fixtures::exercise(
                &mut owner, &admitted, &h, fence, &callback,
            ))
            .await?;
        } else if qm03 {
            pin_scenario_future!(super::super::qm03_world_admission_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                &callback,
                name,
            ))
            .await?;
        } else if qm50 {
            pin_scenario_future!(super::super::qm50_elevator_fixtures::exercise(
                &owner,
                &mut admitted,
                name.ends_with("-busy"),
            ))
            .await?;
        } else if alawars_vault {
            pin_scenario_future!(super::super::alawars_vault_journey_fixtures::exercise(
                &deps,
                &mut owner,
                &mut admitted,
                &h,
            ))
            .await?;
        } else if m01b_explore {
            pin_scenario_future!(super::super::m01b_explore_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                &callback,
            ))
            .await?;
        } else if tower_defence {
            pin_scenario_future!(super::super::tower_defence_journey_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                &authority,
            ))
            .await?;
        } else if too_hot_finale {
            Box::pin(too_hot_finale::exercise(
                &mut owner,
                &mut admitted,
                &h,
                &authority,
                &callback,
            ))
            .await?;
            if let Some(case) = custom {
                (case.play)(&mut owner, &mut admitted, &h).await?;
            }
        } else if too_hot_research {
            pin_scenario_future!(super::super::too_hot_research_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                &authority,
                &callback,
            ))
            .await?;
        } else if m07_too_hot {
            pin_scenario_future!(super::super::m07_too_hot_columns_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                fence,
                &callback,
            ))
            .await?;
        } else if m07_repair {
            pin_scenario_future!(super::super::m07_machinery_repairs_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                fence,
                &callback,
            ))
            .await?;
        } else if m07_machinery {
            pin_scenario_future!(super::super::m07_machinery_burn_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                fence,
                &callback,
            ))
            .await?;
        } else if name == demon_oak::REWARD {
            Box::pin(demon_oak::reward(
                &mut owner,
                &mut admitted,
                &h,
                fence,
                &callback,
            ))
            .await?;
        } else if demon_oak {
            Box::pin(demon_oak::exercise(
                &mut owner,
                &mut admitted,
                &h,
                fence,
                &callback,
            ))
            .await?;
        } else if m07_realm {
            pin_scenario_future!(super::super::m07_realm_trials_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                fence,
                &callback,
            ))
            .await?;
        } else if m07_lion {
            pin_scenario_future!(super::super::m07_lion_offerings_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                fence,
                &callback,
            ))
            .await?;
        } else if nightmare_document {
            Box::pin(
                super::super::nightmare_document_levers_fixtures::exercise_nightmare_document(
                    &mut owner,
                    &mut admitted,
                    &h,
                    fence.item_fence(),
                    &callback,
                ),
            )
            .await?;
        } else if dread_lord {
            pin_scenario_future!(
                super::super::m07_dreamer_levers_fixtures::exercise_dread_lord(
                    &mut owner,
                    &mut admitted,
                    &h,
                    fence.item_fence(),
                    &callback,
                    dread_lord_retirement,
                    dread_lord_rebuild,
                ),
            )
            .await?;
        } else if dreamer_riddle {
            Box::pin(m07_dreamer_riddle_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                &callback,
                variant,
            ))
            .await?;
        } else if m07_dreamer {
            pin_scenario_future!(super::super::m07_dreamer_levers_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                &callback,
            ))
            .await?;
        } else if draconia_escape {
            super::super::draconia_escape_fixtures::exercise(
                &owner,
                &mut admitted,
                &h,
                deps.actor,
                fence,
                &callback,
                name,
            )
            .await?;
        } else if erayo {
            Box::pin(super::super::assassin_erayo_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                &deps,
                fence,
                &callback,
                variant,
            ))
            .await?;
        } else if failure_landing {
            super::super::conditional_callback_failure_fixtures::exercise(
                &owner,
                &mut admitted,
                &h,
                deps.actor,
                fence,
                if name.ends_with("blocked") {
                    trigger
                } else {
                    callback.failure_teleport.ok_or("failure landing")?
                },
            )
            .await?;
        } else if sewer {
            super::super::pressure_plate_sewer_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                deps.actor,
                fence,
                trigger,
                name,
            )
            .await?;
        } else if elvenbane {
            super::super::elvenbane_native_goals_fixtures::exercise(&mut owner, &mut admitted, &h)
                .await?;
        } else if name == "questpc2-rotten-source-items" {
            super::super::questpc2_rotten_source_items_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
            )
            .await?;
        } else if outlaw_treasure {
            pin_scenario_future!(super::super::outlaw_camp_treasure_fixtures::exercise(
                &owner, admitted, &h,
            ))
            .await?;
        } else if mead {
            pin_scenario_future!(super::super::l6_mead_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                fence,
                &callback,
            ))
            .await?;
        } else if cook {
            pin_scenario_future!(super::super::q115_cook_fixtures::exercise(
                &owner, &admitted, &authority,
            ))
            .await?;
        } else if firewater {
            Box::pin(super::super::q115_firewater_fixtures::exercise(
                &mut owner, &admitted, &h, &authority,
            ))
            .await?;
        } else if reward_fluids {
            pin_scenario_future!(super::super::l6_reward_fluids_fixtures::exercise(
                &owner, admitted, &h, &authority,
            ))
            .await?;
        } else if small_ruby {
            pin_scenario_future!(super::super::l6_world_pickups_fixtures::exercise(
                &owner,
                &mut admitted,
                &h,
                0,
            ))
            .await?;
            if name.ends_with("-reset") {
                let mut next = super::super::l6_world_pickups_fixtures::cycle(
                    &owner,
                    admitted,
                    &h,
                    &authority,
                    bundle_room.as_ref().ok_or("native reset room")?,
                )
                .await?;
                drop(owner);
                let reset_world = super::super::l6_world_pickups_fixtures::small_ruby(
                    generation
                        .native_gameplay()
                        .ok_or("native pickup policies")?,
                )?;
                let reset_cells = reset_world
                    .movement_cells(activated.qualified_room().movement_cells())
                    .map_err(debug)?;
                let reset_frame = reset_world.frame_binding_digest(deps.admitted.world_id);
                let reset_room = activated
                    .qualified_room()
                    .bundle_view(
                        reset_cells.clone(),
                        reset_frame,
                        reset_world.map_revision_digest(),
                        crate::content::NativeEntryStart {
                            x: origin.x,
                            y: origin.y,
                            floor: origin.floor,
                        },
                    )
                    .ok_or("reset Bundle room")?;
                let reset_pin = ChannelContentPin::from_activation(
                    deps.admitted.world_id,
                    2,
                    generation.identity().server_artifact_digest(),
                    generation.identity().client_artifact_digest(),
                    reset_frame,
                    reset_world.map_revision_digest(),
                    (origin.x, origin.y, origin.floor),
                );
                let mut runtime = ChannelRuntimeV1::from_committed_assignment(
                    deps.admitted.world_id,
                    deps.admitted.channel_id,
                    crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
                    1,
                    2,
                    2,
                    "runtime-scope-assignment:2",
                    2,
                    reset_pin,
                )
                .map_err(debug)?;
                // This generic bundle view has no qualified native onDeath source room.
                runtime.use_classic_creature_deaths().map_err(debug)?;
                let reserved = runtime
                    .reserve_fresh_session(next.game_session_id)
                    .map_err(debug)?;
                deps.actor = runtime.commit_fresh_session(reserved).map_err(debug)?;
                runtime
                    .initialize_pinned_test_position(deps.actor, origin)
                    .map_err(debug)?;
                next.runtime_actor = Some(deps.actor);
                deps.admitted = next;
                deps.room = reset_room.clone();
                *deps.runtime.lock().await = runtime;
                let mut owner = deps.owner(&h, &authority);
                owner.active_generation = Some(generation);
                owner.movement_cells = (&reset_cells).into();
                owner.rooms = crate::gameplay_transport::SeamRooms::new(None, Some(&reset_room));
                owner.reset_epoch = h
                    .root
                    .active_world_reset_epoch(owner.world_id)
                    .await?
                    .ok_or("active reset epoch")?;
                deps.initialize(&owner).await;
                deps.bind_lease(next.item_fence.ok_or("fresh reset Item fence")?)
                    .await?;
                owner.admit_progression_session(&mut next).await;
                pin_scenario_future!(super::super::l6_world_pickups_fixtures::exercise(
                    &owner, &mut next, &h, 1,
                ))
                .await?;
                super::super::l6_world_pickups_fixtures::refuse_old_epoch(&owner, next, &h).await?;
                drop(owner);
                drop(authority);
                drop(seal);
                return h.cleanup().await;
            }
        } else if let Some(source_id) = super::super::l6_treasure_rewards_fixtures::source_id(name)
        {
            pin_scenario_future!(super::super::l6_treasure_rewards_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                fence,
                source_id,
            ))
            .await?;
        } else if m49 {
            pin_scenario_future!(super::super::m49_elemental_arrival_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                name,
                deps.actor,
            ))
            .await?;
        } else if griffinclaw {
            Box::pin(q115_druid_griffinclaw::exercise(
                &owner,
                &mut admitted,
                &h,
                &callback,
                fence,
            ))
            .await?;
        } else if m44_flower {
            pin_scenario_future!(super::super::m44_flower_lifecycle_fixtures::exercise(
                &owner,
                &mut admitted,
                &h,
                name.ends_with("/later"),
                name.ends_with("/uncertain"),
            ))
            .await?;
        } else if lions_fountain {
            Box::pin(super::super::q115_lions_rock_fixtures::exercise(
                &owner,
                &mut admitted,
                &h,
                fence,
                variant == "full",
            ))
            .await?;
        } else if m44_amphora {
            pin_scenario_future!(super::super::m44_amphora_lifecycle_fixtures::exercise(
                &owner,
                &mut admitted,
                &h,
            ))
            .await?;
        } else if m44_lions {
            pin_scenario_future!(super::super::m44_lions_lifecycle_fixtures::exercise(
                &owner,
                &mut admitted,
                &h,
                fence,
                &callback,
                name.ends_with("-uncertain"),
                name.ends_with("/later"),
            ))
            .await?;
        } else if m44_children {
            pin_scenario_future!(super::super::m44_children_lifecycle_fixtures::exercise(
                &owner,
                &mut admitted,
                &h,
            ))
            .await?;
        } else if curos {
            pin_scenario_future!(super::super::m44_source_lifecycle_fixtures::exercise_curos(
                &mut owner,
                &mut admitted,
                &h,
            ))
            .await?;
        } else if m44 {
            pin_scenario_future!(super::super::m44_source_lifecycle_fixtures::exercise(
                &owner,
                &mut admitted,
                &h,
            ))
            .await?;
        } else if barbarian_horn {
            pin_scenario_future!(super::super::qm48_mammoth_fixtures::exercise_horn(
                &owner,
                &mut admitted,
                &h,
                trigger,
            ))
            .await?;
        } else if qm48 {
            pin_scenario_future!(super::super::qm48_mammoth_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                mammoth_recovery,
            ))
            .await?;
        } else if name == "l6-stag-item-profile" {
            pin_scenario_future!(super::super::l6_stag_item_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                fence,
            ))
            .await?;
        } else if name == "l6-ruby-profile" {
            pin_scenario_future!(super::super::l6_ruby_profile_fixtures::exercise(&owner, &h))
                .await?;
        } else if floor_profiles {
            pin_scenario_future!(super::super::l6_floor_profiles_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                fence,
            ))
            .await?;
        } else if diprath_room {
            pin_scenario_future!(super::super::l6_diprath_room_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                name,
            ))
            .await?;
        } else if native_signs {
            pin_scenario_future!(super::super::l6_native_signs_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                name,
            ))
            .await?;
        } else if native_flames {
            pin_scenario_future!(super::super::l6_native_flames_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                name,
            ))
            .await?;
        } else if native_room {
            pin_scenario_future!(super::super::l6_native_rooms_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                name,
            ))
            .await?;
        } else if room_raise {
            pin_scenario_future!(super::super::l6_room_raise_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                name,
            ))
            .await?;
        } else if native_altar {
            pin_scenario_future!(super::super::l6_floor_native_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                fence,
                name,
            ))
            .await?;
        } else if floor_assembly {
            pin_scenario_future!(super::super::l6_floor_assembly_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                fence,
                name,
            ))
            .await?;
        } else if native_gate {
            pin_scenario_future!(super::super::l6_shared_gate_native_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                name,
            ))
            .await?;
        } else if shared_gate {
            pin_scenario_future!(super::super::l6_shared_gates_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                deps.actor,
                fence,
                trigger,
                name,
            ))
            .await?;
        } else if native_switch {
            pin_scenario_future!(super::super::l6_shared_switch_native_fixtures::exercise(
                &owner,
                &mut admitted,
                &h,
                trigger,
                name,
            ))
            .await?;
        } else if shared_switch && name.contains("-treasure-") {
            pin_scenario_future!(super::super::l6_shared_switch_treasure_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                trigger,
                name,
                deps.actor,
            ))
            .await?;
        } else if shared_switch && name.contains("-timer-") {
            pin_scenario_future!(super::super::l6_shared_switch_timers_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                trigger,
                name,
            ))
            .await?;
        } else if shared_switch {
            pin_scenario_future!(super::super::l6_shared_switches_fixtures::exercise(
                &owner,
                &mut admitted,
                &h,
                trigger,
            ))
            .await?;
        } else if carried_step {
            if name.contains("-present-") {
                let recipe = oteryn_gameplay_quests::quest::carried_step::recipes()
                    .iter()
                    .find(|r| Some(r.unique) == callback.selector.unique)
                    .ok_or("source key recipe")?;
                if tomb_native {
                    pin_scenario_future!(super::super::l6_tomb_native_fixtures::hunt_pass(
                        &owner, &admitted, &h, recipe,
                    ))
                    .await?;
                } else {
                    super::input_item(
                        &owner,
                        fence.item_fence(),
                        &oteryn_gameplay_quests::quest::world_callbacks::Offering {
                            position: trigger,
                            item: recipe.item.into(),
                            count: 1,
                        },
                        71,
                        true,
                    )
                    .await?;
                }
            }
            if carried_control_loss {
                let destination = stateless_destination.ok_or("source branch destination")?;
                pin_scenario_future!(super::super::l6_carried_step_fixtures::control_loss(
                    &owner,
                    &mut admitted,
                    &h,
                    deps.actor,
                    fence,
                    destination,
                ))
                .await?;
                drop(owner);
                drop(authority);
                drop(seal);
                return h.cleanup().await;
            }
            let destination = stateless_destination.ok_or("source branch destination")?;
            pin_scenario_future!(super::stateless::exercise(
                &owner,
                &mut admitted,
                &h,
                deps.actor,
                fence,
                &callback,
                destination,
            ))
            .await?;
            super::super::l6_carried_step_fixtures::verify(
                &owner,
                &mut admitted,
                &h,
                deps.actor,
                fence,
                name.contains("-present-"),
                tomb_native,
            )
            .await?;
        } else if ancient_instruments {
            pin_scenario_future!(super::super::l6_ancient_tombs_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                &authority,
                fence,
                trigger,
            ))
            .await?;
        } else if name == "triangle-tower-wall" {
            pin_scenario_future!(super::super::triangle_tower_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &world,
                &callback,
                trigger,
            ))
            .await?;
        } else if name == "m05-gnomus" {
            pin_scenario_future!(super::super::m05_gnomus_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                &authority,
            ))
            .await?;
        } else if name == "engoutfit-rock-steady" {
            pin_scenario_future!(super::super::engoutfit_fixtures::exercise_rock(
                &mut owner,
                &mut admitted,
                &h,
                &authority,
            ))
            .await?;
        } else if name.starts_with("engoutfit-source") {
            pin_scenario_future!(super::super::engoutfit_fixtures::exercise_source(
                &mut owner,
                &mut admitted,
                &h,
                &authority,
                name.ends_with("-fault"),
            ))
            .await?;
        } else if name == "m16-marker" {
            pin_scenario_future!(super::super::m16_personal_map_marker_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
            ))
            .await?;
        } else if name == "engnpc-m04" {
            pin_scenario_future!(super::super::engnpc_m04_completion_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                &authority,
            ))
            .await?;
        } else if name == "npc-item-exchanges" {
            pin_scenario_future!(super::super::npc_item_exchanges_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                &authority,
            ))
            .await?;
        } else if name == "m42-hot-final" {
            pin_scenario_future!(super::super::m42_hot_cuisine_fixtures::exercise_final(
                &mut owner,
                &mut admitted,
                &h,
                &authority,
            ))
            .await?;
        } else if name == "m42-hot-typed" {
            pin_scenario_future!(super::super::m42_hot_cuisine_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                &authority,
            ))
            .await?;
        } else if name == "sea-of-light" {
            Box::pin(super::super::sea_of_light_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                &authority,
            ))
            .await?;
        } else if name == "catalogue-npc-xp" {
            pin_scenario_future!(super::super::npc_program_fixtures::exercise_xp(
                &mut owner,
                &mut admitted,
                &h,
                &authority,
            ))
            .await?;
        } else if name == "catalogue-npc-calendar" {
            pin_scenario_future!(super::super::npc_program_fixtures::exercise_calendar(
                &mut owner,
                &mut admitted,
                &h,
            ))
            .await?;
        } else if name == "catalogue-npc-end" {
            pin_scenario_future!(super::super::npc_program_fixtures::exercise_end(
                &mut owner,
                &mut admitted,
            ))
            .await?;
        } else if name == "catalogue-npc-inventory" {
            pin_scenario_future!(super::super::npc_program_inventory_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &authority,
                &h,
            ))
            .await?;
        } else if name == "catalogue-npc" {
            pin_scenario_future!(super::super::npc_program_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                &authority,
            ))
            .await?;
        } else if liquid_black {
            Box::pin(seashell::exercise(
                &mut owner,
                &mut admitted,
                &h,
                &callback,
                variant == "lost-ack",
            ))
            .await?;
        } else if name == "engitem-native-seal-paint" {
            pin_scenario_future!(super::super::engitem_seal_paint_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                &callback,
                trigger,
            ))
            .await?;
        } else if name == super::super::engitem_seal_paint_lost_ack_fixtures::NAME {
            pin_scenario_future!(
                super::super::engitem_seal_paint_lost_ack_fixtures::exercise(
                    &mut owner,
                    &mut admitted,
                    &h,
                    &callback,
                ),
            )
            .await?;
        } else if yakchal {
            Box::pin(super::super::ice_islands_ritual_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                &callback,
            ))
            .await?;
        } else if name == "engitem-targuna-selected-tool" {
            pin_scenario_future!(super::super::srv7_reliable_ram_fixtures::exercise_selected(
                &mut owner,
                &mut admitted,
                &h,
                &callback,
                trigger,
            ))
            .await?;
        } else if name == "srv7-reliable-ram" {
            pin_scenario_future!(super::super::srv7_reliable_ram_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                &callback,
                trigger,
            ))
            .await?;
        } else if name == "galthen-tree" {
            Box::pin(
                super::super::world_callback_clocks_fixtures::exercise_galthen_tree(
                    &owner,
                    &mut admitted,
                    &h,
                    &callback,
                    variant == "full",
                ),
            )
            .await?;
        } else if name == "qengine-rewards-smith-story" {
            super::super::questpc7_smith_fixtures::exercise(&mut owner, &mut admitted, &h).await?;
        } else if name == "qengine-rewards-hot-corpses" {
            super::super::questpc7_hot_corpses_fixtures::exercise(&mut owner, &mut admitted, &h)
                .await?;
        } else if name == super::super::isle_of_evil_corpse_claims_fixtures::NAME {
            pin_scenario_future!(super::super::isle_of_evil_corpse_claims_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                trigger,
            ))
            .await?;
        } else if name == "qengine-rewards-goblin-slug" {
            super::super::questpc7_goblin_slug_fixtures::exercise(&mut owner, &mut admitted, &h)
                .await?;
        } else if name == "qengine-rewards-goblin-perfume-finish" {
            pin_scenario_future!(
                super::super::questpc7_goblin_fixtures::exercise_perfume_finish(
                    &mut owner,
                    &mut admitted,
                    &h,
                ),
            )
            .await?;
        } else if name == "qengine-rewards-goblin-perfume-items" {
            super::super::questpc7_goblin_fixtures::exercise_perfume_items(
                &mut owner,
                &mut admitted,
                &h,
            )
            .await?;
        } else if matches!(
            name,
            "qengine-rewards-goblin-stalkers" | "qengine-rewards-goblin-slug"
        ) {
            super::super::questpc7_goblin_fixtures::exercise_stalkers(
                &mut owner,
                &mut admitted,
                &h,
            )
            .await?;
        } else if name == "qengine-rewards-goblin-trunks" {
            super::super::questpc7_goblin_fixtures::exercise_trunks(&mut owner, &mut admitted, &h)
                .await?;
        } else if name == "qengine-rewards-goblin-pond" {
            super::super::questpc7_goblin_fixtures::exercise_pond(&mut owner, &mut admitted, &h)
                .await?;
        } else if name == "qengine-rewards-goblin-signs" {
            super::super::questpc7_goblin_fixtures::exercise_signs(&mut owner, &mut admitted, &h)
                .await?;
        } else if name == "qengine-rewards-goblin-intro" {
            super::super::questpc7_goblin_fixtures::exercise(&mut owner, &mut admitted, &h).await?;
        } else if name.starts_with("spring_into_life/") {
            Box::pin(seasonal_hatch::exercise(
                &mut owner,
                &mut admitted,
                &h,
                &callback,
                trigger,
                variant == "outside",
            ))
            .await?;
        } else if name == "qengine-rewards-feaster-thaian" {
            super::super::questpc7_feaster_thaian_fixtures::exercise(&mut owner, &mut admitted, &h)
                .await?;
        } else if feaster {
            super::super::questpc7_feaster_fixtures::exercise(&mut owner, &mut admitted, &h)
                .await?;
        } else if name == "qengine-rewards-forgotten-story" {
            super::super::questpc7_forgotten_story_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
            )
            .await?;
        } else if name == "qengine-rewards-heart-story" {
            super::super::questpc7_heart_story_fixtures::exercise(&mut owner, &mut admitted, &h)
                .await?;
        } else if name == "qengine-rewards-grimvale-story" {
            if variant == "ancient-feud" {
                super::super::questpc7_grimvale_story_fixtures::exercise_ancient_feud(
                    &mut owner,
                    &mut admitted,
                    &callback,
                )
                .await?;
            } else {
                super::super::questpc7_grimvale_story_fixtures::exercise(
                    &mut owner,
                    &mut admitted,
                    &h,
                )
                .await?;
            }
        } else if name == "qengine-rewards-grimvale-contacts" {
            super::super::questpc7_grimvale_fixtures::contacts(&mut owner, &mut admitted, &h)
                .await?;
        } else if name == "questpc7-grave" {
            super::super::questpc7_grave_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                grave_report_case,
                past_scarlett_objective,
            )
            .await?;
        } else if name == "questpc7-ferumbras" {
            super::super::questpc7_ferumbras_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                match variant {
                    "rift-runner" => {
                        Some(super::super::s06_rift_runner_fixtures::ScrollUse::Shortcut)
                    }
                    "rift-runner-inventory" => {
                        Some(super::super::s06_rift_runner_fixtures::ScrollUse::Inventory)
                    }
                    _ => None,
                },
            )
            .await?;
        } else if matches!(name, "questpc7-hero" | "questpc7-hero-shared") {
            super::super::questpc7_hero_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                name == "questpc7-hero-shared",
            )
            .await?;
        } else if name == "questpc7-hydra" {
            super::super::questpc7_hydra_fixtures::exercise(&mut owner, &mut admitted, &h).await?;
            // An activated pointer is a boot/reset-consumer precondition, as in
            // world_reset_map_pickup_postgres_tests; no subject quest/custody seed.
            sqlx::query("INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month) VALUES(encode($1,'hex')::uuid,1,$2,$6,$3,$4,$5,'TIBIA_SERVER_SAVE_BERLIN_06',1,statement_timestamp(),to_char(game_server_save_day(statement_timestamp()),'YYYY-MM'))")
                .bind(owner.world_id.as_bytes().as_slice()).bind(world.base().digest().as_slice())
                .bind(generation.identity().server_artifact_digest().as_slice()).bind(generation.identity().client_artifact_digest().as_slice())
                .bind(activated.frame_binding().digest().as_slice()).bind(crate::map::overlay::map_revision(world.base())).execute(&h.pool).await?;
            sqlx::query("INSERT INTO game_world_reset_active VALUES(encode($1,'hex')::uuid,1)")
                .bind(owner.world_id.as_bytes().as_slice())
                .execute(&h.pool)
                .await?;
            owner.reset_epoch = hydra_reset_drain.epoch();
            super::super::questpc7_hydra_fixtures::replenishment(&mut owner, &mut admitted, &h)
                .await?;
        } else if name == "questpc7-hoist-story" {
            super::super::questpc7_hoist_story_fixtures::exercise(&mut owner, &mut admitted, &h)
                .await?;
        } else if regional_hunt_dialogue {
            pin_scenario_future!(super::super::regional_hunt_save_fixtures::dialogue(
                &mut owner,
                &mut admitted,
                &h,
                name,
            ))
            .await?;
        } else if name == "regional-hunt-save" {
            pin_scenario_future!(super::super::regional_hunt_save_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                variant,
            ))
            .await?;
        } else if name == "token-exchanges" && variant == "emael" {
            pin_scenario_future!(super::super::emael_catalysts_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
            ))
            .await?;
        } else if name == "token-exchanges" && variant.starts_with("banner-return-") {
            pin_scenario_future!(super::super::banner_return_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                variant,
            ))
            .await?;
        } else if name == "token-exchanges" {
            if matches!(variant, "train-save" | "published-save") {
                super::super::token_exchanges_fixtures::seed_unfinished_exchanges(&h, variant)
                    .await?;
            }
            pin_scenario_future!(super::super::token_exchanges_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
            ))
            .await?;
        } else if hot_cuisine_books {
            super::super::m42_hot_cuisine_fixtures::exercise_books(&mut owner, &mut admitted, &h)
                .await?;
        } else if name == "questpc7-tokens" {
            super::super::questpc7_tokens_fixtures::exercise(&mut owner, &mut admitted, &h).await?;
        } else if name.starts_with("questpc7-hidden-") {
            super::super::questpc7_native_deaths_fixtures::exercise(&mut owner, &mut admitted, &h)
                .await?;
            if name == "questpc7-hidden-story" {
                super::super::questpc7_native_deaths_fixtures::reward(
                    &mut owner,
                    &mut admitted,
                    &h,
                )
                .await?;
            }
        } else if name == "questpc7-outfits-formal" {
            super::super::questpc7_formal_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                &callback,
            )
            .await?;
        } else if name.starts_with("questpc7-outfits-") {
            super::super::questpc7_outfit_items_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                name,
            )
            .await?;
        } else if foolish_basket && variant == "bozo" {
            super::super::what_a_foolish_quest_fixtures::exercise_bozo(
                &mut owner,
                &mut admitted,
                &h,
            )
            .await?;
        } else if foolish_basket {
            super::super::what_a_foolish_quest_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                &callback,
            )
            .await?;
        } else if name == "l1-warmaster-wardrobe" {
            super::super::questpc7_world_outfit_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                &callback,
                deps.actor,
            )
            .await?;
        } else if name.starts_with("questpc7-eligibility-") {
            super::super::questpc7_eligibility_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                name,
            )
            .await?;
        } else if name == super::super::questpc7_friends_fixtures::LEGACY_CASE {
            super::super::questpc7_friends_fixtures::exercise_legacy(&mut owner, &mut admitted, &h)
                .await?;
        } else if let Some(case) = name.strip_prefix("questpc7-friends-draconian-") {
            super::super::qc_npc_programmes_fixtures::exercise(&mut owner, &mut admitted, &h, case)
                .await?;
        } else if name == "questpc7-friends" {
            super::super::questpc7_friends_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                &authority,
            )
            .await?;
        } else if twenty_miles {
            pin_scenario_future!(super::super::qc_twenty_miles_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                name,
            ))
            .await?;
        } else if super::super::qc_lizard_sanctuary_fixtures::matches_world(name) {
            pin_scenario_future!(super::super::qc_lizard_sanctuary_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                &callback,
                trigger,
            ))
            .await?;
        } else if name == "questpc7-golden" {
            let commissioner = match variant {
                "legacy" => Some("oteryn:npc.king_tibianus"),
                "queen" => Some("oteryn:npc.queen_eloise"),
                "emperor" => Some("oteryn:npc.emperor_kruzak"),
                _ => None,
            };
            if let Some(npc) = commissioner {
                super::super::questpc7_golden_fixtures::legacy(
                    &mut owner,
                    &mut admitted,
                    &h,
                    &authority,
                    npc,
                )
                .await?;
            } else {
                super::super::questpc7_golden_fixtures::exercise(
                    &mut owner,
                    &mut admitted,
                    &h,
                    &authority,
                )
                .await?;
            }
        } else if outfit_world {
            pin_scenario_future!(super::super::qengine_access_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                deps.actor,
                fence,
                &callback,
                trigger,
            ))
            .await?;
        } else if super::super::qc_chests_fixtures::matches(name) {
            pin_scenario_future!(super::super::qc_chests_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                &callback,
                trigger,
            ))
            .await?;
        } else if name.starts_with("m09-treasure-") {
            pin_scenario_future!(super::super::m09_treasure_rewards_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                &callback,
                trigger,
            ))
            .await?;
        } else if paradox_journey {
            pin_scenario_future!(super::super::paradox_tower_journey_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                &authority,
                paradox_forfeit,
            ))
            .await?;
        } else if name.starts_with("qengine-rewards-tibia-tales-") {
            pin_scenario_future!(super::super::tibia_tales_fixtures::exercise(
                name,
                &mut owner,
                &mut admitted,
                &h,
                trigger,
            ))
            .await?;
        } else if let Some(access) = classic_access {
            pin_scenario_future!(
                super::super::classic_quest_parity_fixtures::access_exercise(
                    &mut owner,
                    &mut admitted,
                    &h,
                    access,
                ),
            )
            .await?;
        } else if name == super::super::ordinary_corpse_decay_fixtures::DRAG_SCENARIO {
            // Keep this nested native settlement out of the general reward
            // dispatcher's active poll frame.
            pin_scenario_future!(super::super::ordinary_corpse_decay_fixtures::exercise_drag(
                &owner, &admitted, &h,
            ))
            .await?;
        } else if last_creep {
            use super::super::m23_last_creep_fixtures::TrialScenario;
            let scenario = match name {
                "qengine-rewards-m23-last-creep-competition" => TrialScenario::Winner,
                "qengine-rewards-m23-last-creep-expired" => TrialScenario::Expired,
                _ => TrialScenario::Personal,
            };
            Box::pin(super::super::m23_last_creep_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                !offseason,
                scenario,
            ))
            .await?;
        } else if calassa {
            Box::pin(calassa_comb_door::exercise(
                &mut owner,
                &mut admitted,
                &h,
                &callback,
                start,
                name,
            ))
            .await?;
        } else if cartography {
            pin_scenario_future!(cartography_case::exercise(
                &mut owner,
                &mut admitted,
                &h,
                start
            ))
            .await?;
        } else if qengine_reward || shared_rewards {
            pin_scenario_future!(super::super::qengine_rewards_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                &authority,
                name,
            ))
            .await?;
        } else if name == super::super::m07_dreamer_ring_lost_ack_fixtures::NAME {
            pin_scenario_future!(super::super::m07_dreamer_ring_lost_ack_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                fence,
            ))
            .await?;
        } else if ring_offering {
            pin_scenario_future!(super::super::m07_dreamer_ring_offering_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                fence,
            ))
            .await?;
        } else if callback.key == oteryn_gameplay_quests::quest::dreamer_death_ring::RESET {
            pin_scenario_future!(super::super::m07_dreamer_ring_reset_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &callback,
                trigger,
            ))
            .await?;
        } else if carrot {
            pin_scenario_future!(super::super::m07_dreamer_carrot_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                &authority,
                fence,
                &callback,
                origin,
                name == "m07-carrot-premium",
            ))
            .await?;
        } else if lion_trial {
            pin_scenario_future!(super::super::m07_trials_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                &authority,
                fence,
                &callback,
                trigger,
            ))
            .await?;
        } else if callback.key == oteryn_gameplay_quests::quest::dreamer_fire_bug::IGNITE {
            pin_scenario_future!(super::super::m07_dreamer_fire_bug_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                &authority,
                fence,
                &callback,
                trigger,
            ))
            .await?;
        } else if name == "authored-magic-sword" {
            // Keep each full native route's nested connection futures off this shared future.
            pin_scenario_future!(super::super::questpc8_magic_sword_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
            ))
            .await?;
        } else if thieves {
            pin_scenario_future!(super::super::q115_thieves_guild_fixtures::journey(
                &mut owner,
                &mut admitted,
                &h,
            ))
            .await?;
        } else if name.starts_with("authored-trader") {
            pin_scenario_future!(super::super::questpc8_trader::exercise(
                &mut owner,
                &mut admitted,
                &h,
                name,
            ))
            .await?;
        } else if name == "authored-treasure-island" {
            pin_scenario_future!(super::super::questpc8_treasure_island_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
            ))
            .await?;
        } else if frontier {
            pin_scenario_future!(new_frontier_journey_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                name,
            ))
            .await?;
        } else if name == "authored-secret-library" {
            pin_scenario_future!(super::super::questpc8_secret_library_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                &deps,
                past_oberon_objective,
            ))
            .await?;
        } else if name == "authored-anniversary" {
            pin_scenario_future!(super::super::questpc8_anniversary_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
            ))
            .await?;
        } else if name == "authored-torch" {
            pin_scenario_future!(
                super::super::questpc8_bridge_routes_fixtures::exercise_torch(
                    &mut owner,
                    &mut admitted,
                    &h,
                ),
            )
            .await?;
        } else if name == "authored-life-ring-entry" {
            pin_scenario_future!(super::super::questpc8_life_ring_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
            ))
            .await?;
        } else if demon_access {
            Box::pin(demon_helmet::exercise(&mut owner, &mut admitted, name)).await?;
        } else if name == "authored-life-ring-bridge" {
            pin_scenario_future!(super::super::questpc8_life_ring_bridge_fixtures::exercise(
                &mut owner,
                &mut admitted,
            ))
            .await?;
        } else if let Some(route) = super::super::questpc8_retrieval_routes_fixtures::route(name) {
            pin_scenario_future!(super::super::questpc8_retrieval_routes_fixtures::exercise(
                route,
                &mut owner,
                &mut admitted,
                &h,
            ))
            .await?;
        } else if name == super::super::qh_authored_cases_fixtures::small_ruby::NAME {
            pin_scenario_future!(
                super::super::qh_authored_cases_fixtures::small_ruby::exercise(
                    &mut owner,
                    &mut admitted,
                    &h,
                    &deps,
                    &template,
                )
            )
            .await?;
        } else if super::super::qh_authored_cases_fixtures::is_case(name) {
            pin_scenario_future!(super::super::qh_authored_cases_fixtures::exercise(
                name,
                variant,
                &mut owner,
                &mut admitted,
                &h,
            ))
            .await?;
        } else if name == "authored-braindeath" {
            pin_scenario_future!(
                super::super::questpc8_authored_programmes_fixtures::exercise_braindeath(
                    &mut owner,
                    &mut admitted,
                    &h,
                ),
            )
            .await?;
        } else if name == "authored-kormarak" {
            pin_scenario_future!(super::super::questpc8_kormarak_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
            ))
            .await?;
        } else if name == "authored-smith-cache" {
            pin_scenario_future!(super::super::questpc8_smith_cache_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
            ))
            .await?;
        } else if tinder_ice {
            Box::pin(
                super::super::questpc8_authored_programmes_fixtures::exercise_tinder_ice(
                    &mut owner,
                    &mut admitted,
                    &h,
                    &callback,
                ),
            )
            .await?;
        } else if name == "authored-tinder-box" {
            pin_scenario_future!(
                super::super::questpc8_authored_programmes_fixtures::exercise_tinder_box(
                    &mut owner,
                    &mut admitted,
                    &h,
                    !offseason,
                    variant == "repeat",
                ),
            )
            .await?;
        } else if sarina_vine {
            use crate::map::view::{MapFacts, placement_key};
            use oteryn_protocol_oteryn::world_object::{decode_use_result, encode_use_intent};

            let selector = callback
                .selector
                .native
                .as_ref()
                .ok_or("Sarina vine selector")?;
            let landing = local(callback.teleport.ok_or("Sarina vine landing")?);
            let cells = owner.movement_cells();
            let destination = crate::content::LogicalCell {
                x: landing.x,
                y: landing.y,
                z: i32::from(landing.floor),
            };
            let tile = cells
                .spell_tiles()
                .lookup(cells.scope(), destination)
                .map_err(debug)?;
            assert!(
                !tile.flags().protection_zone,
                "Sarina vine landing has ordinary zone facts"
            );
            let key = placement_key(
                crate::map::overlay::TilePos {
                    x: trigger.x,
                    y: trigger.y,
                    floor: trigger.floor,
                },
                selector.ordinal,
            )
            .ok_or("Sarina vine placement")?;
            let mut placement = world.base().digest().to_vec();
            placement.extend_from_slice(&key.to_be_bytes());
            let session = admitted.game_session_id;
            {
                let mut states = owner.states.spell_states.lock().await;
                let now = owner.owner_now();
                let lock =
                    crate::gameplay_transport::pvp_live::lock_mut(&mut states, deps.actor, session);
                lock.on_aggression(now);
                assert!(lock.blocks_pz_entry(now));
            }
            for (command, destination) in [(1, local(start)), (2, landing)] {
                if command == 2 {
                    owner.clock_origin = owner
                        .clock_origin
                        .checked_sub(std::time::Duration::from_secs(120))
                        .ok_or("expire PZ lock")?;
                }
                let target = WorldObjectTarget {
                    placement: placement.clone(),
                    expected_revision: world.facts().object_revision(key),
                };
                let reply = wire(
                    &owner,
                    &mut admitted,
                    command,
                    2,
                    encode_use_intent(&target).map_err(debug)?,
                )
                .await?;
                let disposition = decode_use_result(&reply).map_err(debug)?;
                if command == 1 {
                    assert!(
                        matches!(
                            disposition,
                            UseDisposition::Rejected | UseDisposition::NotPossible
                        ),
                        "PZ-locked vine use returned {disposition:?}",
                    );
                } else {
                    assert_eq!(disposition, UseDisposition::Committed, "unlocked vine use");
                }
                assert_eq!(
                    owner
                        .runtime
                        .lock()
                        .await
                        .read_actor_position(deps.actor)
                        .map_err(debug)?
                        .position(),
                    destination,
                );
            }
        } else if inquisition_reward {
            Box::pin(super::super::inquisition_ward_fixtures::exercise_reward(
                &mut owner,
                &mut admitted,
                &h,
                &authority,
                &world,
                trigger,
            ))
            .await?;
        } else if inquisition_ward {
            Box::pin(super::super::inquisition_ward_fixtures::exercise(
                &owner,
                deps.actor,
                admitted.game_session_id,
                &callback,
                variant,
            ))
            .await?;
        } else if vampire_coffin {
            pin_scenario_future!(
                super::super::inquisition_coffin_recovery_fixtures::exercise(
                    &mut owner,
                    &mut admitted,
                    &h,
                    &callback,
                    variant,
                ),
            )
            .await?;
        } else if name == super::super::serpentine_tower_fixtures::NAME {
            pin_scenario_future!(super::super::serpentine_tower_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &world,
                &h,
                variant,
            ))
            .await?;
        } else if katana_lever {
            super::super::classic_katana_lever_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &world,
            )
            .await?;
        } else if name == "mintwallin-cyclops-scene" {
            pin_scenario_future!(super::super::questpc8_native_scenes_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &world,
            ))
            .await?;
        } else if name == "giant-smithhammer-asymmetric" {
            super::super::quest_l7_asymmetric_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &callback,
                trigger,
                &world,
            )
            .await?;
        } else if name.starts_with("formogar-hoist-") {
            super::super::questpc7_hoist_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                deps.actor,
                fence,
                &callback,
                trigger,
            )
            .await?;
        } else if ghost_cliff {
            use oteryn_protocol_oteryn::world_spatial::{StepDirection, StepDisposition};

            owner
                .runtime
                .lock()
                .await
                .set_staff_visibility(deps.actor, admitted.game_session_id, true, false)
                .map_err(debug)?;
            let outcome = crate::gameplay_transport::connection::regression_routed_step(
                &owner,
                admitted,
                deps.actor,
                StepDirection::East,
            )
            .await?;
            assert_eq!(outcome.disposition, StepDisposition::Moved);
            let position = owner
                .runtime
                .lock()
                .await
                .read_actor_position(deps.actor)
                .map_err(debug)?
                .position();
            assert_eq!(
                position,
                local(trigger),
                "the dry step commits but the Waterfall Cliff swimming landing is refused",
            );
            let map = owner.bundle_map().ok_or("Waterfall Cliff map")?;
            assert!(map.facts.movement_effects_since(0).is_empty());
        } else if beregar_foundation {
            Box::pin(super::super::beregar_railway_fixtures::exercise_foundation(
                &mut owner,
                &mut admitted,
                &h,
                fence,
                &callback,
                trigger,
            ))
            .await?;
        } else if outfit_world
            || (callback.effects != Default::default()
                && !name.starts_with("crystal-stairs-")
                // Blood Brothers has its own wire driver further down this chain.
                && !blood_brothers)
            || callback.quest == "oteryn:quest.waterfall_quest" && stateless_destination.is_none()
        {
            pin_scenario_future!(super::super::qengine_access_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                deps.actor,
                fence,
                &callback,
                trigger,
            ))
            .await?;
        } else if let Some(expected_destination) = stateless_destination {
            pin_scenario_future!(super::stateless::exercise(
                &owner,
                &mut admitted,
                &h,
                deps.actor,
                fence,
                &callback,
                expected_destination,
            ))
            .await?;
        } else if name.starts_with("dryad-garden-") {
            pin_scenario_future!(super::super::srvwld_dryad_garden_fixtures::exercise(
                &owner,
                &mut admitted,
                deps.actor,
                &callback,
                trigger,
                variant == "busy-holder",
            ))
            .await?;
        } else if name == "srv6-schrodinger-island" {
            pin_scenario_future!(super::super::srv6_island_title_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                &authority,
                &callback,
                origin,
            ))
            .await?;
        } else if bigfoot_daily {
            pin_scenario_future!(super::super::bigfoot_dailies_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                name,
            ))
            .await?;
        } else if name == "authored-wrath-crystals" {
            super::super::questpc8_wrath_crystals_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                &authority,
            )
            .await?;
        } else if name == "authored-wrath-hunt" {
            pin_scenario_future!(super::super::questpc8_wrath_hunt_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                &authority,
                variant == "legacy",
            ))
            .await?;
        } else if name == "nx6-wayfarer" {
            pin_scenario_future!(super::super::nx6_wayfarer_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                &authority,
            ))
            .await?;
        } else if name == "npcfix-m38-minzy" {
            pin_scenario_future!(super::super::npcfix_m38_minzy_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
            ))
            .await?;
        } else if name == "npcfix-m38-rascalio" {
            pin_scenario_future!(super::super::npcfix_m38_rascalio_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
            ))
            .await?;
        } else if name.starts_with("npcfix-m38-mistrock") {
            pin_scenario_future!(super::super::npcfix_m38_mistrock_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                &authority,
                !name.ends_with("-free"),
            ))
            .await?;
        } else if matches!(
            name,
            "catalogue-npc-father" | "catalogue-npc-legacy" | "fathers-burden-handins"
        ) {
            if sidec_npc {
                super::super::npc_program_fixtures::exercise_father(
                    &mut owner,
                    &mut admitted,
                    &h,
                    &authority,
                    name == "catalogue-npc-legacy",
                    name == "fathers-burden-handins",
                )
                .await?;
            } else {
                super::super::questpc8_npc_program_regressions_fixtures::exercise_father(
                    &mut owner,
                    &mut admitted,
                    &h,
                    &authority,
                    name == "catalogue-npc-legacy",
                    name == "fathers-burden-handins",
                )
                .await?;
            }
        } else if matches!(
            name,
            "catalogue-npc-hero" | "catalogue-npc-scoped" | "token-exchanges"
        ) {
            if sidec_npc {
                super::super::npc_program_fixtures::exercise_scoped(
                    &mut owner,
                    &mut admitted,
                    &h,
                    &authority,
                    name == "catalogue-npc-hero",
                )
                .await?;
            } else {
                super::super::questpc8_npc_program_regressions_fixtures::exercise_scoped(
                    &mut owner,
                    &mut admitted,
                    &h,
                    &authority,
                    name == "catalogue-npc-hero",
                )
                .await?;
            }
        } else if name == "authored-mystery-assembly" {
            super::super::questpc8_mystery_assembly_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                &authority,
            )
            .await?;
        } else if name == "authored-mystery-geometry" {
            super::super::questpc8_mystery_geometry_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                &authority,
            )
            .await?;
        } else if hunter_hymn {
            super::super::quest_hunter_hymn_fixtures::exercise(&mut owner, &mut admitted, &h)
                .await?;
        } else if name == "authored-colours-intake-claim" {
            super::super::questpc8_colours_opening_fixtures::intake_and_claim(
                &mut owner,
                &mut admitted,
                &h,
            )
            .await?;
        } else if name == "authored-colours-opening" {
            super::super::questpc8_colours_opening_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
            )
            .await?;
        } else if name == "authored-wrath-opening" {
            if let Some(pin) = match variant {
                "pre-zlak-save" => {
                    Some("1b0477703b4e5b6a3b0d31fbbc06f4c3f466db6f41cbca8d10d5935408eb0ea8")
                }
                "train-save" => {
                    Some("542b939eb16b9ce3692470efa448e7a90e5dfc3e409061960aa894cb90fd3ba6")
                }
                "published-save" => {
                    Some("6eaae3ce74eaedd8e8bd32d9714a148691090c7db9ba5be350f4f7bf6584c7b6")
                }
                _ => None,
            } {
                super::super::qc_pinned_world::seed_unfinished_state(
                    &h,
                    "oteryn:quest.wrath_of_the_emperor_quest",
                    pin,
                )
                .await?;
            }
            super::super::questpc8_wrath_opening_fixtures::exercise(&mut owner, &mut admitted, &h)
                .await?;
        } else if name == "authored-winterlight" {
            super::super::questpc8_winterlight_fixtures::exercise(&mut owner, &mut admitted, &h)
                .await?;
        } else if name == "authored-venore" {
            if let Some(index) = journey_journal {
                pin_scenario_future!(
                    super::super::venore_daily_tasks_quest_journey_fixtures::exercise(
                        &mut owner,
                        &mut admitted,
                        &h,
                        index,
                    )
                )
                .await?;
            } else {
                super::super::questpc8_venore_fixtures::exercise(&mut owner, &mut admitted, &h)
                    .await?;
            }
        } else if name == "authored-venore-supplies" {
            super::super::questpc8_venore_supplies_fixtures::exercise_supplies(
                &mut owner,
                &mut admitted,
                &h,
            )
            .await?;
        } else if name == "authored-static-constructors" {
            super::super::questpc8_static_constructors_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
            )
            .await?;
        } else if name == "authored-mystery-intro" {
            super::super::questpc8_mystery_fixtures::exercise_intro(
                &mut owner,
                &mut admitted,
                &h,
                &authority,
            )
            .await?;
        } else if let Some(case) = custom {
            (case.play)(&mut owner, &mut admitted, &h).await?;
        } else if name == "conditional-quest-greetings" {
            pin_scenario_future!(
                super::super::conditional_quest_greetings_fixtures::exercise(
                    &mut owner,
                    &mut admitted,
                    &h,
                    &authority,
                ),
            )
            .await?;
        } else if name == "threatened-dreams-npc-reconnect" && !variant.is_empty() {
            pin_scenario_future!(
                super::super::threatened_dreams_fixtures::exercise_other_reconnect(
                    &mut owner,
                    &mut admitted,
                    &h,
                    variant,
                )
            )
            .await?;
        } else if name.starts_with("threatened-dreams-npc") {
            pin_scenario_future!(super::super::threatened_dreams_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                &authority,
                name == "threatened-dreams-npc-reconnect",
            ))
            .await?;
        } else if name == "classic-rottin-disrepair" {
            pin_scenario_future!(super::super::classic_quests_fixtures::exercise_rottin(
                &mut owner,
                &mut admitted,
                &h,
                &authority,
            ))
            .await?;
        } else if name == "questpc2-hero-pipes" {
            super::super::questpc2_hero_rathleton_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                &authority,
            )
            .await?;
        } else if name.starts_with("questpc2-albinius-portals-") {
            super::super::questpc2_albinius_portals_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                &authority,
                name,
            )
            .await?;
        } else if name.starts_with("questpc2-albinius-") {
            super::super::questpc2_albinius_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                &authority,
                name,
            )
            .await?;
        } else if name == "questpc2-gnomus-ordnance" {
            let npc = super::super::questpc2_gnomus_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                &authority,
            )
            .await?;
            if matches!(variant, "escort" | "bonus") {
                super::super::questpc2_gnomus_fixtures::escort_turn_in(
                    &mut owner,
                    &mut admitted,
                    &h,
                    &authority,
                    npc,
                    variant == "bonus",
                )
                .await?;
            }
        } else if name == "questpc2-gerimor-assignments" {
            super::super::questpc2_gerimor_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                &authority,
            )
            .await?;
        } else if name == "questpc2-henricus-start" {
            super::super::questpc2_henricus_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                &authority,
            )
            .await?;
        } else if name == "questpc2-oldrak-npc" {
            super::super::questpc2_oldrak_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                &authority,
            )
            .await?;
        } else if name == "explorer-society-enrollment" {
            pin_scenario_future!(
                super::super::classic_quests_fixtures::exercise_explorer_enrollment(
                    &mut owner, &admitted, &authority,
                ),
            )
            .await?;
        } else if classic_npc {
            pin_scenario_future!(super::super::classic_quests_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                &authority,
            ))
            .await?;
        } else if name.starts_with("banshees-fourth-seal") {
            Box::pin(super::super::banshees_fourth_seal_fixtures::exercise(
                &owner,
                &mut admitted,
                &h,
                &callback,
                origin,
                name.ends_with("-splash"),
            ))
            .await?;
        } else if matches!(
            name,
            "outlaw-camp-entrance"
                | "banshees-first-seal-return"
                | "banshees-second-seal"
                | "banshees-final-battle-exit"
        ) {
            pin_scenario_future!(super::super::classic_quests_fixtures::exercise_step(
                &mut owner,
                &mut admitted,
                &h,
                &authority,
                &world,
                &callback,
                trigger,
                origin,
            ))
            .await?;
        } else if monk {
            pin_scenario_future!(super::super::monk_shrines_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                &authority,
                &world,
                name,
            ))
            .await?;
        } else if callback.key == oteryn_gameplay_quests::quest::rotten_blood::SACRIFICE {
            pin_scenario_future!(super::rotten_blood::exercise(
                &mut owner,
                &mut admitted,
                &h,
                &authority,
                fence,
                &callback,
                trigger,
                rotten_purchase,
            ))
            .await?;
        } else if reusable_tool {
            pin_scenario_future!(super::super::l6_reusable_tools_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                &authority,
                fence,
                if name.ends_with("multitool") {
                    "oteryn:item.tibia.i9598"
                } else {
                    "oteryn:item.tibia.i3304"
                },
            ))
            .await?;
        } else if blood_brothers {
            Box::pin(super::super::blood_brothers_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
                &callback,
                trigger,
            ))
            .await?;
        } else if callback.item_on_target.is_some()
            || name == "outlaw-camp-door"
            || name == "travelling-trader-delivery"
        {
            pin_scenario_future!(super::actions::exercise(
                &owner,
                &mut admitted,
                &h,
                &authority,
                fence,
                &callback,
                trigger,
                origin,
            ))
            .await?;
        } else if !lever_fixture && !callback.offerings.is_empty() {
            for (n, altar) in callback.offerings.iter().take(3).enumerate() {
                offering(&owner, fence.item_fence(), altar, u64::try_from(n)? + 1).await?;
            }
            let east = oteryn_protocol_oteryn::world_spatial::encode_step_intent(
                oteryn_protocol_oteryn::world_spatial::StepDirection::East,
            );
            wire(&owner, &mut admitted, 1, 1, east.clone()).await?;
            assert_eq!(
                deps.runtime
                    .lock()
                    .await
                    .read_actor_position(deps.actor)
                    .map_err(debug)?
                    .position(),
                local(trigger)
            );
            let burned: i64 =
                sqlx::query_scalar("SELECT count(*) FROM game_quest_callback_consumptions")
                    .fetch_one(&h.pool)
                    .await?;
            assert_eq!(burned, 0);
            offering(&owner, fence.item_fence(), &callback.offerings[3], 4).await?;
            wire(
                &owner,
                &mut admitted,
                2,
                1,
                oteryn_protocol_oteryn::world_spatial::encode_step_intent(
                    oteryn_protocol_oteryn::world_spatial::StepDirection::West,
                ),
            )
            .await?;
            wire(&owner, &mut admitted, 3, 1, east).await?;
            assert_eq!(
                deps.runtime
                    .lock()
                    .await
                    .read_actor_position(deps.actor)
                    .map_err(debug)?
                    .position(),
                local(callback.teleport.ok_or("teleport")?)
            );
            let burned: i64 =
                sqlx::query_scalar("SELECT count(*) FROM game_quest_callback_consumptions")
                    .fetch_one(&h.pool)
                    .await?;
            assert_eq!(burned, 4);
            let copy = h
                .root
                .read_character_quest_state(&authority, fence.character_id)
                .await
                .map_err(debug)?;
            assert_eq!(copy.tracks().get(&callback.storage[0].track), Some(&1));
        } else if name == "lions-rock-inner-sanctum-entry" {
            pin_scenario_future!(super::lions_rock::exercise(
                &mut owner,
                &mut admitted,
                &h,
                &authority,
                fence,
                &callback,
                origin,
            ))
            .await?;
        } else if name == "unnatural-selection-dance-native" {
            pin_scenario_future!(super::super::m40_native_dance_fixtures::exercise(
                &mut owner,
                &mut admitted,
                &h,
            ))
            .await?;
        } else if name == "unnatural-selection-dance-2" {
            pin_scenario_future!(super::unnatural_selection::exercise(
                &mut owner,
                &mut admitted,
                &h,
                &authority,
                fence,
                &callback,
                trigger,
            ))
            .await?;
        } else if name == "liquid-black-shortcut" {
            // The source shortcut has no text. Exercise the generic authored refusal message
            // without changing that source binding in production content.
            let mut message_callback = callback.clone();
            message_callback.failure_message = Some("Finish the visitor mission first.".into());
            assert!(
                owner
                    .states
                    .quest_callbacks
                    .fixture
                    .set(vec![message_callback])
                    .is_ok()
            );
            owner
                .states
                .chat
                .admit(admitted.game_session_id, "Callback", owner.owner_now());
            let step = oteryn_protocol_oteryn::world_spatial::encode_step_intent(
                oteryn_protocol_oteryn::world_spatial::StepDirection::East,
            );
            wire(&owner, &mut admitted, 1, 1, step.clone()).await?;
            assert!(owner.states.chat.drain(admitted.game_session_id).iter().any(|line|
                matches!(line, oteryn_protocol_oteryn::chat::ChatLine::Private { text, .. } if text == "Finish the visitor mission first.")));
            assert_eq!(
                deps.runtime
                    .lock()
                    .await
                    .read_actor_position(deps.actor)
                    .map_err(debug)?
                    .position(),
                origin
            );
            // Spectulus's machine conversation grants visitor stage 4. Restore
            // that prior progress so this test exercises only the shortcut.
            super::super::qengine_outfit_stories_fixtures::seed_quest_prerequisites(
                &h,
                &owner,
                &admitted,
                &[(
                    oteryn_gameplay_quests::quest::liquid_black::VISITOR.into(),
                    4,
                )],
                119,
            )
            .await?;
            owner
                .refresh_quest_session(admitted.game_session_id, false)
                .await;
            owner.clock_origin = owner
                .clock_origin
                .checked_sub(std::time::Duration::from_secs(2))
                .ok_or("clock")?;
            wire(&owner, &mut admitted, 2, 1, step).await?;
            assert_eq!(
                deps.runtime
                    .lock()
                    .await
                    .read_actor_position(deps.actor)
                    .map_err(debug)?
                    .position(),
                local(callback.teleport.ok_or("teleport")?)
            );
            let copy = h
                .root
                .read_character_quest_state(&authority, fence.character_id)
                .await
                .map_err(debug)?;
            assert_eq!(copy.tracks().get(&callback.storage[0].track), Some(&5));
        } else {
            let key =
                oteryn_world_bundle::bundle::placement_key(trigger.floor, trigger.x, trigger.y, 1)
                    .ok_or("key")?;
            let target = |revision| {
                let mut placement = world.base().digest().to_vec();
                placement.extend_from_slice(&key.to_be_bytes());
                WorldObjectTarget {
                    placement,
                    expected_revision: revision,
                }
            };
            if lever_fixture {
                for (n, altar) in callback.offerings.iter().take(3).enumerate() {
                    offering(&owner, fence.item_fence(), altar, u64::try_from(n)? + 1).await?;
                }
            }
            if bear_switch {
                assert_eq!(world.facts().action_at(key), Some(30006));
                assert!(!world.enterable(crate::map::overlay::TilePos {
                    x: 32145,
                    y: 32101,
                    floor: -11,
                }));
            }
            let result = wire(
                &owner,
                &mut admitted,
                1,
                2,
                oteryn_protocol_oteryn::world_object::encode_use_intent(&target(0))
                    .map_err(debug)?,
            )
            .await?;
            let expected = if lever_fixture {
                UseDisposition::Rejected
            } else {
                UseDisposition::Committed
            };
            assert_eq!(
                oteryn_protocol_oteryn::world_object::decode_use_result(&result).map_err(debug)?,
                expected
            );
            if lever_fixture {
                let untouched: i64 =
                    sqlx::query_scalar("SELECT count(*) FROM game_quest_callback_consumptions")
                        .fetch_one(&h.pool)
                        .await?;
                assert_eq!(untouched, 0);
                let copy = h
                    .root
                    .read_character_quest_state(&authority, fence.character_id)
                    .await
                    .map_err(debug)?;
                assert!(!copy.tracks().contains_key(&callback.storage[0].track));
                offering(&owner, fence.item_fence(), &callback.offerings[3], 4).await?;
                owner.clock_origin = owner
                    .clock_origin
                    .checked_sub(std::time::Duration::from_secs(2))
                    .ok_or("clock")?;
                let context = {
                    let runtime = deps.runtime.lock().await;
                    crate::durability::quest_world_callback::QuestWorldContext {
                        map_revision: crate::map::overlay::map_revision(world.base()),
                        content_revision: format!(
                            "sha256:{}",
                            runtime
                                .content_pin()
                                .server_artifact_digest()
                                .iter()
                                .map(|b| format!("{b:02x}"))
                                .collect::<String>()
                        ),
                        placement_context: runtime.content_pin().frame_binding_digest().to_vec(),
                        reset_epoch: owner.reset_epoch,
                        actor_placement: deps.actor.placement_identity(),
                        movement_revision: runtime
                            .read_actor_position(deps.actor)
                            .map_err(debug)?
                            .revision(),
                        party: Vec::new(),
                    }
                };
                owner
                    .states
                    .quest_callbacks
                    .interrupt_after_commit
                    .store(true, std::sync::atomic::Ordering::Release);
                let result = wire(
                    &owner,
                    &mut admitted,
                    2,
                    2,
                    oteryn_protocol_oteryn::world_object::encode_use_intent(&target(0))
                        .map_err(debug)?,
                )
                .await;
                assert!(
                    result.is_err(),
                    "an unknown result must close without an acknowledgement"
                );
                assert!(owner.has_pending_quest_callback(admitted.game_session_id));
                assert_eq!(
                    deps.runtime
                        .lock()
                        .await
                        .read_actor_position(deps.actor)
                        .map_err(debug)?
                        .position(),
                    origin
                );
                let burned: i64 =
                    sqlx::query_scalar("SELECT count(*) FROM game_quest_callback_consumptions")
                        .fetch_one(&h.pool)
                        .await?;
                assert_eq!(burned, 4);
                // Another session must not settle or project this disconnected player's
                // pending callback when its own command stream opens.
                let mut other = admitted;
                other.game_session_id =
                    crate::foundation::GameSessionId::decode(&id(51)).map_err(debug)?;
                other.continuity = crate::gameplay_transport::connection::SessionContinuity::FRESH;
                other.item_fence = None;
                {
                    let mut runtime = deps.runtime.lock().await;
                    let reservation = runtime
                        .reserve_fresh_session(other.game_session_id)
                        .map_err(debug)?;
                    let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
                    runtime
                        .initialize_pinned_test_position(
                            actor,
                            local(Position {
                                x: trigger.x - 2,
                                ..trigger
                            }),
                        )
                        .map_err(debug)?;
                    other.runtime_actor = Some(actor);
                }
                assert!(
                    wire(&owner, &mut other, 1, 999, Vec::new())
                        .await?
                        .is_empty()
                );
                assert!(owner.has_pending_quest_callback(admitted.game_session_id));
                assert_eq!(
                    deps.runtime
                        .lock()
                        .await
                        .read_actor_position(deps.actor)
                        .map_err(debug)?
                        .position(),
                    origin
                );
                // The next real dispatch reconciles the original USE before allowing input.
                let replay = wire(
                    &owner,
                    &mut admitted,
                    2,
                    2,
                    oteryn_protocol_oteryn::world_object::encode_use_intent(&target(0))
                        .map_err(debug)?,
                )
                .await?;
                assert_eq!(
                    oteryn_protocol_oteryn::world_object::decode_use_result(&replay)
                        .map_err(debug)?,
                    UseDisposition::Committed
                );
                assert!(!owner.has_pending_quest_callback(admitted.game_session_id));
                use crate::durability::quest_state::{
                    QuestCause, QuestTransitionOutcome, QuestTransitionRequest,
                };
                let request = QuestTransitionRequest {
                    transition_key: callback.key.clone(),
                    cause: QuestCause::Use(crate::foundation::CommandRef::new(
                        admitted.game_session_id,
                        crate::foundation::CommandId::new(2).map_err(debug)?,
                    )),
                };
                let catalogue = owner.quest_catalogue.clone().ok_or("catalogue")?;
                let permit = owner.optional_spell_lane_permit().await.ok_or("lane")?;
                let mut slot = owner.revision_sequencer.acquire(fence.character_id).await;
                assert!(matches!(
                    slot.commit_world_callback(
                        owner.root,
                        owner.character,
                        owner.holder,
                        fence,
                        request.clone(),
                        catalogue.clone(),
                        &permit,
                        context.clone(),
                        None,
                    )
                    .await
                    .map_err(debug)?,
                    QuestTransitionOutcome::AlreadyCommitted(_)
                ));
                // A generic quest caller cannot bypass the physical altar proof.
                assert!(matches!(slot.commit_quest_transition(owner.root, owner.character, owner.holder,
                    fence, request.clone(), catalogue.clone()).await,
                    Err(crate::durability::character_progression::CharacterProgressionError::InvalidInput)));
                let mut stale = fence;
                stale.character_lease_generation += 1;
                let fresh_request = QuestTransitionRequest {
                    cause: QuestCause::Use(crate::foundation::CommandRef::new(
                        admitted.game_session_id,
                        crate::foundation::CommandId::new(999).map_err(debug)?,
                    )),
                    ..request
                };
                assert!(matches!(slot.commit_world_callback_with_native_and_gate(
                    owner.root, owner.character, owner.holder,
                    stale, fresh_request, catalogue, &permit, context, None,
                    &owner.premium_coordinator,
                ).await,
                    Err(crate::durability::character_progression::CharacterProgressionError::AuthorityRejected)));
                drop(slot);
                drop(permit);
                let (proofs, receipts, remaining): (i64, i64, i64) = sqlx::query_as(
                    "SELECT (SELECT count(*) FROM game_quest_callback_consumptions), \
                     (SELECT count(*) FROM game_character_quest_receipts WHERE transition_key=$1), \
                     (SELECT count(*) FROM game_item_ground_locations g JOIN game_item_instances i USING(item_instance_id) WHERE i.definition_production_key=$2)")
                    .bind(&callback.key).bind(&callback.offerings[0].item).fetch_one(&h.pool).await?;
                assert_eq!((proofs, receipts, remaining), (4, 1, 0));
                let copy = h
                    .root
                    .read_character_quest_state(&authority, fence.character_id)
                    .await
                    .map_err(debug)?;
                assert_eq!(copy.tracks().get(&callback.storage[0].track), Some(&1));
                assert_eq!(
                    deps.runtime
                        .lock()
                        .await
                        .read_actor_position(deps.actor)
                        .map_err(debug)?
                        .position(),
                    local(callback.teleport.ok_or("teleport")?)
                );
            }
            if !lever_fixture {
                let bear_occupant = if bear_switch {
                    assert!(world.enterable(crate::map::overlay::TilePos {
                        x: 32145,
                        y: 32101,
                        floor: -11
                    }));
                    Some(
                        owner
                            .runtime
                            .lock()
                            .await
                            .admit_encounter_actor(
                                "oteryn:creature.rat",
                                20,
                                local(Position {
                                    x: 32145,
                                    y: 32101,
                                    floor: -11,
                                }),
                            )
                            .map_err(debug)?,
                    )
                } else {
                    None
                };
                for passage in &callback.passages {
                    assert!(world.enterable(crate::map::overlay::TilePos {
                        x: passage.position.x,
                        y: passage.position.y,
                        floor: passage.position.floor
                    }));
                }
                owner.clock_origin = owner
                    .clock_origin
                    .checked_sub(std::time::Duration::from_secs(2))
                    .ok_or("clock")?;
                let result = wire(
                    &owner,
                    &mut admitted,
                    2,
                    2,
                    oteryn_protocol_oteryn::world_object::encode_use_intent(&target(1))
                        .map_err(debug)?,
                )
                .await?;
                assert_eq!(
                    oteryn_protocol_oteryn::world_object::decode_use_result(&result)
                        .map_err(debug)?,
                    if callback.reversible {
                        UseDisposition::Committed
                    } else {
                        UseDisposition::NothingToUse
                    }
                );
                if callback.reversible {
                    if let Some(occupant) = bear_occupant {
                        assert_eq!(
                            owner
                                .runtime
                                .lock()
                                .await
                                .read_actor_position(occupant)
                                .map_err(debug)?
                                .position(),
                            local(Position {
                                x: 32145,
                                y: 32102,
                                floor: -11
                            })
                        );
                        assert!(!world.enterable(crate::map::overlay::TilePos {
                            x: 32145,
                            y: 32101,
                            floor: -11
                        }));
                    }
                    for passage in &callback.passages {
                        assert!(!world.enterable(crate::map::overlay::TilePos {
                            x: passage.position.x,
                            y: passage.position.y,
                            floor: passage.position.floor,
                        }));
                    }
                }
                if name == "giant-smithhammer" {
                    use crate::map::view::MapFacts;
                    let passage = &callback.passages[0];
                    let p = crate::map::overlay::TilePos {
                        x: passage.position.x,
                        y: passage.position.y,
                        floor: passage.position.floor,
                    };
                    let rock = crate::map::view::placement_key(p, 1).ok_or("rock key")?;
                    let rock_facts = world
                        .facts()
                        .quest_callback_replacement(rock, 389)
                        .ok_or("rock")?;
                    let lever_facts = |appearance| -> TestResult<_> {
                        let mut facts = world
                            .facts()
                            .quest_callback_replacement(key, 2772)
                            .ok_or("lever")?;
                        facts.appearance_id = appearance;
                        Ok(facts)
                    };
                    // Source lever.lua:7-12: the two discordant states do nothing.
                    // Alter only the remote rock through the existing map owner.
                    assert!(world.facts().apply_quest_callback(
                        rock,
                        0,
                        rock_facts,
                        &[rock],
                        &[],
                        false,
                        None,
                    ));
                    assert!(world.facts().base_hidden(rock));
                    for (command, revision, appearance) in [(3, 2, 2772), (4, 3, 2773)] {
                        if command == 4 {
                            assert!(world.facts().apply_quest_callback(
                                rock,
                                1,
                                rock_facts,
                                &[rock],
                                &[],
                                true,
                                None,
                            ));
                            assert!(world.facts().apply_quest_callback(
                                key,
                                2,
                                lever_facts(2773)?,
                                &[],
                                &[],
                                false,
                                None,
                            ));
                        }
                        owner.clock_origin = owner
                            .clock_origin
                            .checked_sub(std::time::Duration::from_secs(2))
                            .ok_or("clock")?;
                        let result = wire(
                            &owner,
                            &mut admitted,
                            command,
                            2,
                            oteryn_protocol_oteryn::world_object::encode_use_intent(&target(
                                revision,
                            ))
                            .map_err(debug)?,
                        )
                        .await?;
                        assert_eq!(
                            oteryn_protocol_oteryn::world_object::decode_use_result(&result)
                                .map_err(debug)?,
                            // The source returns true even when neither object changes.
                            UseDisposition::Committed,
                            "discordant lever {appearance} must not toggle"
                        );
                        assert_eq!(world.facts().object_revision(key), revision);
                        assert_eq!(world.facts().base_hidden(rock), appearance == 2772);
                    }
                    assert!(world.facts().apply_quest_callback(
                        rock,
                        2,
                        rock_facts,
                        &[rock],
                        &[],
                        false,
                        None,
                    ));
                    owner.clock_origin = owner
                        .clock_origin
                        .checked_sub(std::time::Duration::from_secs(2))
                        .ok_or("clock")?;
                    let result = wire(
                        &owner,
                        &mut admitted,
                        5,
                        2,
                        oteryn_protocol_oteryn::world_object::encode_use_intent(&target(3))
                            .map_err(debug)?,
                    )
                    .await?;
                    assert_eq!(
                        oteryn_protocol_oteryn::world_object::decode_use_result(&result)
                            .map_err(debug)?,
                        UseDisposition::Committed
                    );
                    assert_eq!(world.facts().object_revision(key), 4);
                    assert!(!world.facts().base_hidden(rock));
                    assert!(!world.enterable(p));
                }
            }
        }
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}
