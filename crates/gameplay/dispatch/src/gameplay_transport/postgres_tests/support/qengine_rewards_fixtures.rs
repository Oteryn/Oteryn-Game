#[path = "qengine_rewards/cq29_quest_contacts.rs"]
pub(super) mod cq29_quest_contacts;

use super::TestResult;
pub(super) use super::corpse_loot_fixtures::into_bag;
use crate::gameplay_transport::connection::FreshAdmissionAuthority;

use super::fixture::{Harness, debug};
use super::kill_reward_e2e_fixtures::scenario_thread;

use super::{AdmittedSession, ComposedFreshAdmission};

use crate::durability::character_authority::ReconciledCharacterAuthority;

use crate::durability::quest_state::{QuestCause, QuestTransitionOutcome, QuestTransitionRequest};

use crate::foundation::{CommandId, CommandRef};

use oteryn_gameplay_quests::quest::reward_callbacks::RewardCallback;

use oteryn_gameplay_quests::quest::world_callbacks::Position;

use oteryn_gameplay_quests::quest::{
    QuestComparison, QuestEffect, QuestEffectKind, QuestStateCatalogue, QuestTransition,
};

use oteryn_protocol_oteryn::npc_service::{NpcIntentDisposition, NpcTalkIntent};

use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;

use std::sync::Arc;

// Construct delegated futures in a separate frame before keeping them on the heap.
#[inline(never)]
fn pin_reward_fixture<F: std::future::Future>(make: impl FnOnce() -> F) -> std::pin::Pin<Box<F>> {
    Box::pin(make())
}

macro_rules! pin_reward_fixture {
    ($future:expr $(,)?) => {
        pin_reward_fixture(|| $future)
    };
}

const SPIRIT_QUEST: &str = "oteryn:quest.the_spirit_will_get_you_quest";
const SPIRIT_STAGE: &str = "oteryn:quest-progress/l6/spirit/stage";
const SPIRIT_COMPLETED_STAGE: i64 = 2;

pub(super) fn scenario(name: &'static str) -> TestResult {
    scenario_with_stack(name, scenario_thread::DEFAULT_STACK_BYTES)
}

pub(super) fn scenario_on_large_stack(name: &'static str) -> TestResult {
    scenario_with_stack(name, scenario_thread::LARGE_STACK_BYTES)
}

fn scenario_with_stack(name: &'static str, minimum_stack_bytes: usize) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let started = std::time::Instant::now();
    let scenario = move || {
        super::quest_world_callbacks_fixtures::scenario(
            name,
            if name.starts_with("qengine-rewards-q115-") {
                if name.ends_with("-mitmah") {
                    Position {
                        x: 34066,
                        y: 31409,
                        floor: -11,
                    }
                } else {
                    Position {
                        x: 34007,
                        y: 31696,
                        floor: -10,
                    }
                }
            } else if name == super::tower_defence_journey_fixtures::NAME {
                super::tower_defence_journey_fixtures::START
            } else if name == super::crystal_warlord_outfits_journey_fixtures::NAME {
                super::crystal_warlord_outfits_journey_fixtures::START
            } else if name == super::s06_ripptor_fixtures::NAME {
                super::s06_ripptor_fixtures::GNOMADNESS_CELL
            } else if name.starts_with("qengine-rewards-qworld-phase-") {
                super::qworld_phase_steps_fixtures::SOURCE
            } else if name.starts_with("qengine-rewards-l12-cave-explorer") {
                Position {
                    x: 32246,
                    y: 32600,
                    floor: -14,
                }
            } else if name.starts_with("questpc2-gnomus-ordnance#") {
                let rules = oteryn_gameplay_quests::quest::world_callbacks::escort::rules()?;
                *rules
                    .first()
                    .and_then(|rule| rule.positions.first())
                    .ok_or("escort endpoint")?
            } else if name == cq29_quest_contacts::THIEVES {
                cq29_quest_contacts::VASE
            } else if matches!(
                name,
                super::newhaven_gustavo_fixtures::NAME
                    | super::newhaven_gustavo_fixtures::PUBLISHED_SAVE
            ) {
                super::newhaven_gustavo_fixtures::START
            } else if matches!(
                name,
                "qengine-rewards-eroth-start" | "qengine-rewards-eroth-legacy"
            ) {
                EROTH_CRYSTAL
            } else if name == super::between_the_lines_fixtures::PHILLIP_SCENARIO {
                super::between_the_lines_fixtures::PHILLIP
            } else if name == "qengine-rewards-l10-documents-brotherhood-story" {
                super::qengine_document_stories_fixtures::BONE_MASTER
            } else if name == "qengine-rewards-l2-white-raven" {
                Position {
                    x: 32248,
                    y: 31866,
                    floor: -8,
                }
            } else if name.starts_with("qengine-rewards-fibula-completion") {
                Position {
                    x: 32219,
                    y: 32401,
                    floor: -10,
                }
            } else if name.starts_with("qengine-rewards-questpc4-paradox-upper-") {
                super::l6_paradox_upper_fixtures::start(name)
            } else if name.starts_with("qengine-rewards-questpc4-paradox-story-") {
                super::l6_paradox_story_fixtures::start()
            } else if name.starts_with("qengine-rewards-questpc4-native-tower-") {
                super::l6_paradox_native_fixtures::trigger(name)
            } else if name == "qengine-rewards-m56-wax" {
                Position {
                    x: 31942,
                    y: 32936,
                    floor: -10,
                }
            } else if matches!(
                name,
                "qengine-rewards-m56-wax-corner" | "qengine-rewards-m56-wax-edge-outside"
            ) {
                super::m56_cursed_crystal_wax_fixtures::trigger(name)
            } else if name.starts_with("qengine-rewards-questpc4-admission-") {
                super::l6_world_admission_fixtures::trigger(name)
            } else {
                Position {
                    x: 33294,
                    y: 31677,
                    floor: -15,
                }
            },
            false,
        )
    };
    let stack_bytes = if matches!(
        name,
        super::ordinary_corpse_decay_fixtures::DRAG_SCENARIO
            | super::ordinary_corpse_decay_fixtures::MINT_SCENARIO
            | super::s06_frosty_sleighs_fixtures::UPGRADES
            | super::s06_ripptor_fixtures::NAME
            | "qengine-rewards-frosty-sleighs"
            | "qengine-rewards-frosty-sleighs-legacy-dialogue"
            | "qengine-rewards-m25-galthen-native-deaths-ancient-aucar"
    ) {
        // These composed PostgreSQL fixtures overflowed the 128 MiB scenario thread in
        // debug builds. Keep their deeply nested reward and item-dispatch futures bounded
        // to a dedicated, sufficiently sized stack.
        scenario_thread::LARGE_STACK_BYTES
    } else if name.starts_with("qengine-rewards-qb-")
        || name.starts_with("qengine-rewards-l12-cave-explorer")
        || name.starts_with("qengine-rewards-cq29-")
        || name.ends_with("-main-outfit-pin")
    {
        // Composed reward and item dispatch exceed the default stack in debug builds.
        128 << 20
    } else {
        scenario_thread::DEFAULT_STACK_BYTES
    };
    let result =
        scenario_thread::run_with_stack(name, stack_bytes.max(minimum_stack_bytes), scenario);
    eprintln!(
        "POSTGRES_CASE_COMPLETED {name} duration={:?} success={}",
        started.elapsed(),
        result.is_ok()
    );
    result
}

pub(super) async fn talk(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    npc: EntityRef,
    id: u64,
    text: &str,
) -> TestResult<NpcIntentDisposition> {
    Ok(talk_outcome(owner, admitted, npc, id, text)
        .await?
        .disposition)
}

pub(super) async fn talk_outcome(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    npc: EntityRef,
    id: u64,
    text: &str,
) -> TestResult<crate::gameplay_transport::npc_command::NpcTalkOutcome> {
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(std::time::Duration::from_secs(2))
        .ok_or("clock")?;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|_| "fence")?
        .ok_or("fence")?;
    let actor = admitted.runtime_actor.ok_or("actor")?;
    let outcome = pin_reward_fixture!(owner.npc_talk(
        actor,
        crate::gameplay_transport::connection::UseCommand {
            game_session_id: admitted.game_session_id,
            command_id: id,
            item_fence: Some(fence.item_fence()),
        },
        NpcTalkIntent {
            npc_actor: npc,
            text: text.into(),
        },
    ))
    .await;
    assert!(
        !outcome.unknown,
        "NPC command {id} ({text}) must have a known outcome"
    );
    Ok(outcome)
}

fn offer_words(key: &str) -> &'static [&'static str] {
    let key = key.strip_suffix("-full-outfit").unwrap_or(key);
    if key.contains("/l2-efreet-") || key.contains("/l2-marid-") {
        return match key.rsplit('/').next().unwrap_or(key) {
            "l2-efreet-thief-report" => &["mission", "yes"],
            "l2-marid-cookbook" => &["cookbook"],
            "l2-marid-spy-report-issue" => &["spyreport"],
            "l2-efreet-lamp-issue" | "l2-marid-lamp-issue" => &["lamp"],
            "l2-efreet-supplies" | "l2-marid-spy-mission" | "l2-marid-cheese-request" => &[],
            _ => &["mission"],
        };
    }

    if key.ends_with("/l2-white-raven-brooch") {
        return &["brooch", "yes"];
    }
    if key.ends_with("/l2-white-raven-catacombs") {
        return &["fugio"];
    }
    if key.ends_with("/l2-white-raven-diary") {
        return &["diary"];
    }

    if key.contains("/l2-cael-tome-") {
        return &["tome"];
    }
    if key.ends_with("/l2-zalamon-tome") {
        return &["mission"];
    }
    if key.ends_with("/l2-bone-start") {
        return &["mission"];
    }

    match key.rsplit('/').next().unwrap_or(key) {
        "fibula-key-first" | "fibula-key-repeat" => &["key"],
        "fibula-complete" => &["expedition"],
        "l13-rift-first" | "l13-rift-second" => &["addon"],
        "m09-rookie-mission11" => &["yes"],
        "m09-tower" => &["mission"],
        "knight-sword" => &["forge"],
        "qb-barbarian-ajax-axe-start" => &["present", "yes"],
        "qb-barbarian-ajax-crude-iron" => &["crude iron"],
        "qb-barbarian-ajax-fangs" => &["behemoth fang"],
        "qb-barbarian-ajax-gelagos" => &["gelagos"],
        "qb-barbarian-ajax-leather" => &["lizard leather"],
        "qb-barbarian-ajax-ore" => &["iron ore"],
        "qb-barbarian-ajax-please" => &["mine", "no", "no", "no", "say please"],
        "qb-barbarian-bron-cloth" => &["red piece of cloth"],
        "qb-barbarian-bron-person" => &["brother is right. fist not always good.", "person"],
        "qb-barbarian-bron-start" => &["violence", "yes"],
        "qb-barbarian-bron-sweat" => &["warrior's sweat"],
        "qb-barbarian-bron-task" => &["yes", "yes"],
        "qb-barbarian-bron-yarn" => &["spider silk"],
        "qb-citizen-backpack-start" => &["addon", "backpack"],
        "qb-citizen-backpack-materials" => &["addon"],
        "qb-citizen-hat-start" | "qb-citizen-hat" => &["hat"],
        "qb-warrior-shoulder-start" => &["earn", "yes"],
        "qb-warrior-shoulder-bones" => &["hardened bones"],
        "qb-warrior-shoulder-claw" => &["dragon claw"],
        "qb-warrior-shoulder-shells" => &["turtle shells"],
        "qb-warrior-shoulder-spirit" => &["fighting spirit"],
        "qb-warrior-sword" => &["forge"],
        "questpc7-golden-base" => &["base outfit"],
        "questpc7-golden-gloves" => &["boots and gloves"],
        "questpc7-golden-helmet" => &["golden helmet"],
        "qnpcfx-koshei-start" => &["amulet"],
        "l1-warmaster-crest" => &["crest"],
        "l1-wayfarer-cape" => &["cape"],
        "l1-yalaharian-sage" | "l1-yalaharian-villain" => &["addon"],
        "l1-warmaster-tribal" => &["tribal crest"],
        "l1-wayfarer-hat" => &["hat"],
        "l2-wizard-start" => &["outfit", "yes"],
        "l2-wizard-shield" => &["shield"],
        "l2-wizard-mail" => &["mail"],
        "l2-wizard-legs" => &["legs"],
        "l2-wizard-skull" => &["ring"],
        "l2-wizard-flowers-start" => &["addon", "yes"],
        "l2-wizard-flowers" => &["orchid"],
        "l2-battle-mage-book"
        | "l2-battle-mage-book-complete"
        | "l2-battle-mage-epaulettes"
        | "l2-battle-mage-epaulettes-complete" => &["addon", "yes", "yes"],
        "l2-elementalist-start" | "l2-elementalist-base" => &["slime", "yes"],
        "l2-festive-mask-start" | "l2-festive-feather-start" => &["addons"],
        "l3-demon-base"
        | "l3-demon-shield"
        | "l3-demon-helmet"
        | "l3-demon-shield-complete"
        | "l3-demon-helmet-complete" => &["outfit", "yes"],
        "l4-nobleman-first-start" => &["addon", "yes", "dress", "yes", "yes"],
        "l4-nobleman-second-start" => &["addon", "yes", "hat", "yes", "yes"],
        "l4-nobleman-first" | "l4-nobleman-second" => &["addon"],
        "l4-royal-costume-base" => &["outfit", "yes", "armor"],
        "l4-royal-costume-shield" => &["outfit", "yes", "shield"],
        "l4-royal-costume-crown" => &["outfit", "yes", "crown"],
        "l6-citizen-rook-backpack-start" => &["addon", "backpack"],
        "l6-citizen-rook-backpack-materials" => &["backpack"],
        "l6-citizen-rook-hat-start" | "l6-citizen-rook-hat" => &["hat"],
        "l7-knight-helmet-start" => &["task", "yes"],
        "l7-knight-fangs" => &["behemoth fang"],
        "l7-knight-helmet" => &["ramsay the reckless helmet"],
        "l7-knight-sweat" => &["sweat"],
        "l7-knight-steel" => &["royal steel"],
        "l7-druid-body" => &["paws"],
        "l7-druid-hat-start" => &["addon", "faolan", "yes"],
        "l7-druid-griffinclaw" => &["griffinclaw"],
        "l7-druid-water-start" | "l7-druid-dust-start" | "l7-druid-chain-start" => &["task"],
        "l7-druid-water" => &["waterskin"],
        "l7-druid-dust" => &["dust"],
        "l7-druid-chain" => &["chain"],
        "l7-druid-hat" | "l7-druid-hat-female" => &["addon"],
        "l7-assassin-base-start" => &["sober", "potion", "yes"],
        "l7-assassin-eyes" => &["30 bonelord eyes"],
        "l7-assassin-scales" => &["10 red dragon scales"],
        "l7-assassin-lizard" => &["30 lizard scales"],
        "l7-assassin-fins" => &["20 fish fins"],
        "l7-assassin-vampire" => &["20 vampire dust"],
        "l7-assassin-demon" => &["10 demon dust"],
        "l7-assassin-sweat" => &["warrior's sweat"],
        "l7-assassin-first-start" => &["addon", "yes"],
        "l7-assassin-blue" => &["50 blue cloth"],
        "l7-assassin-green" => &["50 green cloth"],
        "l7-assassin-red" => &["50 red cloth"],
        "l7-assassin-brown" => &["50 brown cloth"],
        "l7-assassin-yellow" => &["50 yellow cloth"],
        "l7-assassin-white" => &["50 white cloth"],
        "l7-assassin-yarn" => &["10 spools of yarn"],
        "l11-makeshift-base" => &["salvage"],
        "l11-dream-warrior-task-base" | "l11-dream-warrior-undal-base" => &["talk"],
        "l11-dream-warrior-first"
        | "l11-dream-warrior-second"
        | "l11-dream-warrior-undal-first"
        | "l11-dream-warrior-undal-second" => &["addon", "yes", "yes"],
        "between-the-lines-phillip-accept" => &["book"],
        "l10-brotherhood-join" | "l10-nightmare-join" => &["join", "yes"],
        "l10-brotherhood-officer"
        | "l10-nightmare-officer"
        | "l10-brotherhood-dread-lord"
        | "l10-brotherhood-leader"
        | "l10-nightmare-leader"
        | "l10-nightmare-lord-protector" => &["advancement"],
        "l10-golden-base" => &["outfit", "yes", "armor"],
        "l10-golden-boots" => &["outfit", "yes", "boots"],
        "l10-golden-helmet" => &["outfit", "yes", "helmet"],
        "l9-soil-guardian-base" => &["basic soil guardian outfit"],
        "l9-soil-guardian-first" => &["addition to the soil guardian outfit"],
        "l9-crystal-warlord-base" => &["basic crystal warlord outfit"],
        "l9-crystal-warlord-first" => &["addition to the crystal warlord armor outfit"],
        "l9-gnomish-supply" => &["supply"],
        "l9-afflicted-pouch" => &["medicine"],
        "l8-hunter-start" => &["addon", "task", "yes"],
        "l8-hunter-crossbow" => &["crossbow"],
        "l8-hunter-leather" => &["leather"],
        "l8-hunter-wings" => &["chicken wing"],
        "l8-hunter-hat" => &["steel"],
        "l8-hunter-gloves"
        | "l8-hunter-elane-gloves"
        | "l8-hunter-elane-gloves-sale"
        | "elane-gloves"
        | "elane-gloves-sale" => &["sniper gloves"],
        "l8-mage-male-wand-start" => &["angelina", "yes"],
        "l8-mage-male-wands" => &["wand"],
        "l8-mage-male-sulphur" => &["sulphur"],
        "l8-mage-male-soul" => &["soul stone"],
        "l8-mage-male-ankhs" => &["ankh"],
        "l8-mage-male-hat" => &["proof"],
        "l8-mage-female-belt-start" => &["vial", "yes"],
        "l8-mage-female-belt" => &["prize"],
        "l8-mage-female-hat-start" => &["outfit", "tiara", "yes"],
        "l8-dream-warden-mask" => &["dream warden mask"],
        "l8-dream-warden-claw" => &["dream warden claw"],
        "l8-mage-female-wings" => &["bat wings"],
        "l8-mage-female-cloth" => &["red cloth"],
        "l8-mage-female-fur" => &["ape fur"],
        "l8-mage-female-orchids" => &["holy orchids"],
        "l8-mage-female-yarn" => &["yarn"],
        "l8-mage-female-lizard" => &["lizard scales"],
        "l8-mage-female-scales" => &["red dragon scales"],
        "l8-mage-female-sulphur" => &["sulphur"],
        "l8-mage-female-vampire" => &["vampire dust"],
        "l7-assassin-second-start" => &["addon", "yes"],
        "l6-beggar-start" => &["outfit", "yes"],
        "l6-beggar-cloth" => &["20 brown pieces of cloth"],
        "l6-beggar-leather" => &["50 minotaur leathers"],
        "l6-beggar-wings" => &["10 bat wings"],
        "l6-beggar-blossoms" => &["30 heaven blossoms"],
        "l6-beggar-base" => &["outfit"],
        "l6-beggar-first-start" => &["outfit", "yes"],
        "l6-beggar-first-materials" => &["100 ape fur"],
        "l6-beggar-staff-start" => &["addon", "staff", "yes"],
        "l6-beggar-staff" => &["staff"],
        "l6-druid-rook-body" => &["paws"],
        "l5-norseman-first-shards" | "l5-norseman-second-shards" => &["shard"],
        "l5-oriental-female-first-start" | "l5-oriental-male-first-start" => &["outfit", "yes"],
        "l5-oriental-female-comb" | "l5-oriental-male-comb" => &["mermaid's comb"],
        "l5-oriental-female-second-start" => &["task", "yes"],
        "l5-oriental-female-ape-fur" => &["ape fur"],
        "l5-oriental-female-fish-fins" => &["fish fins"],
        "l5-oriental-female-wings" => &["enchanted chicken wings"],
        "l5-oriental-female-blue-cloth" => &["blue cloth"],
        "l4-pirate-sabre-start" => &["task", "yes"],
        "l4-pirate-eye-patches" => &["eye patches"],
        "l4-pirate-peg-legs" => &["peg legs"],
        "l4-pirate-hooks" => &["pirate hooks"],
        "l4-pirate-hat-start" => &["addon", "task", "yes"],
        "l4-pirate-hat" => &["task"],
        "hallowed-holy-water" => &["holy water"],
        "sam-backpack" => &["old backpack", "yes"],
        "deepling-helmet" => &[
            "flou", "explain", "yes", "no", "yes", "yes", "yes", "helmet",
        ],
        "qnpcfx-oldrak-begin" => &["demon oak"],
        "qnpcfx-oldrak-hallowed-axe" => &["axe"],
        "qnpcfx-inquisition-join" => &["join"],
        "qnpcfx-inquisition-report" => &["mission"],
        "qnpcfx-inquisition-kulag_guard" | "qnpcfx-inquisition-grof_guard" => &["trouble"],
        "qnpcfx-inquisition-tim_guard" | "qnpcfx-inquisition-walter_guard" => {
            &["trouble", "authorities", "avoided"]
        }
        "qnpcfx-inquisition-miles_guard" => &[
            "trouble",
            "foresight of the authorities",
            "also for the gods",
        ],
        _ => &[],
    }
}

pub(super) async fn acknowledge_probe(
    client: &mut tokio::io::DuplexStream,
    generation: u64,
    payload: &[u8],
) -> Result<(), String> {
    use tokio::io::AsyncWriteExt;
    let probe =
        oteryn_protocol_oteryn::decode_liveness_probe(payload).map_err(|e| format!("{e:?}"))?;
    let frame = oteryn_protocol_oteryn::encode_liveness_ack(generation, probe, 0)
        .map_err(|e| format!("{e:?}"))?;
    client
        .write_all(
            &u32::try_from(frame.len())
                .map_err(|e| e.to_string())?
                .to_be_bytes(),
        )
        .await
        .map_err(|e| e.to_string())?;
    client.write_all(&frame).await.map_err(|e| e.to_string())
}

// A conversation spans several commands on ONE connection. Re-opening the
// one-command movement helper correctly clears conversation engagement.
pub(super) async fn wire_grant(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    npc: EntityRef,
    callback: &RewardCallback,
) -> TestResult<(
    NpcIntentDisposition,
    Vec<oteryn_protocol_oteryn::appearance::Catalogue>,
    u64,
)> {
    wire_reward(owner, admitted, npc, callback, true).await
}

pub(super) async fn wire_reward(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    npc: EntityRef,
    callback: &RewardCallback,
    expect_outfit: bool,
) -> TestResult<(
    NpcIntentDisposition,
    Vec<oteryn_protocol_oteryn::appearance::Catalogue>,
    u64,
)> {
    wire_reward_with_prefix_refusal(owner, admitted, npc, callback, expect_outfit, None).await
}

pub(super) async fn wire_reward_with_prefix_refusal(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    npc: EntityRef,
    callback: &RewardCallback,
    expect_outfit: bool,
    prefix_refusal: Option<u64>,
) -> TestResult<(
    NpcIntentDisposition,
    Vec<oteryn_protocol_oteryn::appearance::Catalogue>,
    u64,
)> {
    let greeting = match callback.npc.as_str() {
        "oteryn:npc.alesar" | "oteryn:npc.baa_leal" | "oteryn:npc.gabel" | "oteryn:npc.malor" => {
            "djanni'hah"
        }
        "oteryn:npc.bo_ques" => "djanni'hah",
        "oteryn:npc.king_tibianus" => "Hail King!",
        "oteryn:npc.rata_mari" => "piedpiper",
        _ => "hi",
    };
    let words: Vec<_> = std::iter::once(greeting)
        .chain(offer_words(&callback.key).iter().copied())
        .chain(std::iter::once(callback.keywords[0].as_str()))
        .collect();
    wire_conversation_with_prefix_refusal(
        owner,
        admitted,
        npc,
        callback,
        expect_outfit,
        words,
        prefix_refusal,
    )
    .await
}

pub(super) async fn wire_conversation(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    npc: EntityRef,
    callback: &RewardCallback,
    expect_outfit: bool,
    words: Vec<&str>,
) -> TestResult<(
    NpcIntentDisposition,
    Vec<oteryn_protocol_oteryn::appearance::Catalogue>,
    u64,
)> {
    wire_conversation_with_prefix_refusal(
        owner,
        admitted,
        npc,
        callback,
        expect_outfit,
        words,
        None,
    )
    .await
}

pub(super) async fn wire_conversation_with_prefix_refusal(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    npc: EntityRef,
    callback: &RewardCallback,
    expect_outfit: bool,
    words: Vec<&str>,
    prefix_refusal: Option<u64>,
) -> TestResult<(
    NpcIntentDisposition,
    Vec<oteryn_protocol_oteryn::appearance::Catalogue>,
    u64,
)> {
    use crate::foundation::{MessageType, decode_wire_envelope};
    use crate::gameplay_transport::connection::{ConnectionEnd, IDLE_LIVENESS, serve_admitted};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(std::time::Duration::from_secs(2))
        .ok_or("clock")?;
    let last = admitted.continuity.next_command_id + u64::try_from(words.len())? - 1;
    let prefix_refusal = prefix_refusal.map(|offset| admitted.continuity.next_command_id + offset);
    assert!(prefix_refusal.is_none_or(|command| command < last));
    let generation = admitted.continuity.connection_generation;
    let frames = words
        .into_iter()
        .enumerate()
        .map(|(i, text)| {
            let payload =
                oteryn_protocol_oteryn::npc_service::encode_npc_talk_intent(&NpcTalkIntent {
                    npc_actor: npc,
                    text: text.into(),
                })
                .map_err(debug)?;
            oteryn_protocol_oteryn::encode_client_command(
                generation,
                &oteryn_protocol_oteryn::ClientCommandValue {
                    command_id: admitted.continuity.next_command_id + u64::try_from(i)?,
                    command_type: 7,
                    payload: &payload,
                },
            )
            .map_err(debug)
        })
        .collect::<TestResult<Vec<_>>>()?;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let expected_outfits = if expect_outfit && !callback.outfits.is_empty() {
        let fence = owner
            .current_quest_fence(admitted.game_session_id)
            .await
            .map_err(|_| "fence")?
            .ok_or("fence")?;
        let state = owner
            .root
            .read_current_character_appearance_state(owner.character, owner.holder, fence, vec![])
            .await
            .map_err(debug)?;
        callback
            .outfits
            .iter()
            .filter(|target| {
                target.sex.is_none_or(|sex| {
                    matches!(
                        (sex, state.sex),
                        (
                            oteryn_gameplay_quests::quest::reward_callbacks::CreationSex::Female,
                            crate::domain::appearance::Sex::Female
                        ) | (
                            oteryn_gameplay_quests::quest::reward_callbacks::CreationSex::Male,
                            crate::domain::appearance::Sex::Male
                        )
                    )
                })
            })
            .cloned()
            .collect::<Vec<_>>()
    } else if expect_outfit {
        callback.outfit.iter().cloned().collect()
    } else {
        vec![]
    };
    let callback_key = callback.key.clone();
    let peer = tokio::spawn(async move {
        let mut catalogues = Vec::new();
        let mut said = Vec::new();
        let mut result = None;
        let mut window = tokio::time::Instant::now();
        for (index, frame) in frames.iter().enumerate() {
            // Drive the actual NPC0-RL-04 admission window, rather than
            // disabling its limiter for Navigator's ten-message conversation.
            if index != 0 && index % 4 == 0 {
                tokio::time::sleep_until(window + std::time::Duration::from_secs(1)).await;
                window = tokio::time::Instant::now();
            }
            client
                .write_all(
                    &u32::try_from(frame.len())
                        .map_err(|e| e.to_string())?
                        .to_be_bytes(),
                )
                .await
                .map_err(|e| e.to_string())?;
            client.write_all(frame).await.map_err(|e| e.to_string())?;
            loop {
                let mut prefix = [0; 4];
                client
                    .read_exact(&mut prefix)
                    .await
                    .map_err(|e| e.to_string())?;
                let mut bytes = vec![0; u32::from_be_bytes(prefix) as usize];
                client
                    .read_exact(&mut bytes)
                    .await
                    .map_err(|e| e.to_string())?;
                let envelope = decode_wire_envelope(&bytes).map_err(|e| format!("{e:?}"))?;
                if envelope.message_type() == MessageType::LivenessProbe {
                    acknowledge_probe(&mut client, generation, envelope.payload()).await?;
                }
                if envelope.message_type() == MessageType::StateDelta {
                    let delta = oteryn_protocol_oteryn::decode_state_delta(envelope.payload())
                        .map_err(|e| format!("{e:?}"))?;
                    if delta.domain_id == 7 {
                        said.push(String::from_utf8_lossy(delta.payload).into_owned());
                    }
                    if delta.domain_id == 21
                        && delta.delta_type
                            == oteryn_protocol_oteryn::appearance::DELTA_TYPE_APPEARANCE_CATALOGUE
                    {
                        catalogues.push(
                            oteryn_protocol_oteryn::appearance::Catalogue::decode(delta.payload)
                                .map_err(|e| format!("{e:?}"))?,
                        );
                    }
                }
                if envelope.message_type() == MessageType::CommandResult {
                    let command = oteryn_protocol_oteryn::decode_command_result(envelope.payload())
                        .map_err(|e| format!("{e:?}"))?;
                    let disposition =
                        oteryn_protocol_oteryn::npc_service::decode_npc_intent_result(
                            command.payload,
                        )
                        .map_err(|e| {
                            format!(
                                "talk command {} answered {:?} error {}: {e:?}",
                                command.command_id, command.status, command.error_code
                            )
                        })?;
                    if command.command_id == last {
                        result = Some(disposition);
                    } else {
                        assert_eq!(
                            disposition,
                            if prefix_refusal == Some(command.command_id) {
                                NpcIntentDisposition::Rejected
                            } else {
                                NpcIntentDisposition::Ok
                            },
                            "conversation command {}",
                            command.command_id
                        );
                    }
                    if (index + 1) % 4 == 0 {
                        window = tokio::time::Instant::now();
                    }
                    break;
                }
            }
        }
        let has_outfit = |catalogues: &[oteryn_protocol_oteryn::appearance::Catalogue]| {
            expected_outfits.iter().all(|expected| {
                catalogues.iter().any(|c| {
                    c.outfits.iter().any(|o| {
                        o.key == expected.outfit
                            && o.permitted_addons & expected.addons == expected.addons
                    })
                })
            })
        };
        let mut shut = result.is_some_and(|disposition| disposition != NpcIntentDisposition::Ok)
            || has_outfit(&catalogues);
        if shut {
            client.shutdown().await.map_err(|e| e.to_string())?;
        }
        // Keep the real connection alive until the normal appearance refresh
        // publishes the earned choice, then drain effects through EOF.
        let drain_deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            let mut prefix = [0; 4];
            match tokio::time::timeout_at(drain_deadline, client.read_exact(&mut prefix))
                .await
                .map_err(|_| format!("earned appearance catalogue for {callback_key} did not arrive after {result:?}: {said:?}"))?
            {
                Ok(_) => {}
                Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
                Err(e) => return Err(e.to_string()),
            }
            let mut bytes = vec![0; u32::from_be_bytes(prefix) as usize];
            client
                .read_exact(&mut bytes)
                .await
                .map_err(|e| e.to_string())?;
            let envelope = decode_wire_envelope(&bytes).map_err(|e| format!("{e:?}"))?;
            if !shut && envelope.message_type() == MessageType::LivenessProbe {
                acknowledge_probe(&mut client, generation, envelope.payload()).await?;
            }
            if envelope.message_type() == MessageType::StateDelta {
                let delta = oteryn_protocol_oteryn::decode_state_delta(envelope.payload())
                    .map_err(|e| format!("{e:?}"))?;
                if delta.domain_id == 7 {
                    said.push(String::from_utf8_lossy(delta.payload).into_owned());
                }
                if delta.domain_id == 21
                    && delta.delta_type
                        == oteryn_protocol_oteryn::appearance::DELTA_TYPE_APPEARANCE_CATALOGUE
                {
                    catalogues.push(
                        oteryn_protocol_oteryn::appearance::Catalogue::decode(delta.payload)
                            .map_err(|e| format!("{e:?}"))?,
                    );
                }
            }
            if !shut && has_outfit(&catalogues) {
                client.shutdown().await.map_err(|e| e.to_string())?;
                shut = true;
            }
        }
        Ok::<_, String>((result.ok_or("no reward result")?, catalogues, last))
    });
    let end =
        pin_reward_fixture!(serve_admitted(&mut server, *admitted, owner, IDLE_LIVENESS)).await;
    if let ConnectionEnd::AdmittedThenClosed(_, error) = &end {
        eprintln!("qengine reward wire last_command={last} closed={error:?}");
    }
    drop(server);
    if let ConnectionEnd::AdmittedThenDisconnected(a) | ConnectionEnd::AdmittedThenClosed(a, _) =
        end
    {
        *admitted = a;
    }
    peer.await?.map_err(Into::into)
}

pub(super) async fn seed(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    callback: &RewardCallback,
    ordinal: u64,
) -> TestResult {
    let canonical = owner.quest_catalogue.as_ref().ok_or("quest catalogue")?;
    let mut tracks = callback
        .storage
        .iter()
        .map(|state| state.track.as_str())
        .chain(callback.requires.iter().map(|state| state.track.as_str()))
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .map(|key| canonical.track(key).cloned().ok_or("track"))
        .collect::<Result<Vec<_>, _>>()?;
    let setup = "oteryn:quest-transition/qengine-rewards-fixture-ready";
    let mut transitions = vec![QuestTransition {
        world_change: None,
        key: setup.into(),
        quest: callback.quest.clone(),
        effects: callback
            .storage
            .iter()
            .map(|s| QuestEffect {
                track: s.track.clone(),
                from: QuestComparison::Any,
                effect: QuestEffectKind::Set(s.minimum),
            })
            .collect(),
        completes: false,
        experience: None,
    }];
    transitions.push(
        canonical
            .transition(&callback.key)
            .cloned()
            .ok_or("reward transition")?,
    );
    let spirit_completion = "oteryn:quest-transition/qengine-rewards-fixture-spirit";
    let mut setup_steps = vec![setup];
    if callback
        .requires_completed_quests
        .iter()
        .any(|quest| quest == SPIRIT_QUEST)
    {
        // The hand-in cases start after the separately qualified Crone quest.
        tracks.push(
            canonical
                .track(SPIRIT_STAGE)
                .cloned()
                .ok_or("Spirit stage")?,
        );
        transitions.push(QuestTransition {
            world_change: None,
            key: spirit_completion.into(),
            quest: SPIRIT_QUEST.into(),
            effects: vec![QuestEffect {
                track: SPIRIT_STAGE.into(),
                from: QuestComparison::Any,
                effect: QuestEffectKind::Set(SPIRIT_COMPLETED_STAGE),
            }],
            completes: true,
            experience: None,
        });
        setup_steps.push(spirit_completion);
    }
    let catalogue = Arc::new(
        QuestStateCatalogue::new(canonical.content_revision(), tracks, transitions)
            .map_err(debug)?,
    );
    owner.quest_catalogue = Some(Arc::clone(&catalogue));
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|_| "fence")?
        .ok_or("fence")?;
    let mut slot = owner.revision_sequencer.acquire(fence.character_id).await;
    for (step, ordinal) in setup_steps.into_iter().zip(ordinal..) {
        let outcome = slot
            .commit_quest_transition(
                owner.root,
                owner.character,
                owner.holder,
                fence,
                QuestTransitionRequest {
                    transition_key: step.into(),
                    cause: QuestCause::Command(CommandRef::new(
                        admitted.game_session_id,
                        CommandId::new(ordinal).map_err(debug)?,
                    )),
                },
                Arc::clone(&catalogue),
            )
            .await
            .map_err(|e| format!("reward fixture seed: {e:?}"))?;
        assert!(matches!(outcome, QuestTransitionOutcome::Committed(_)));
    }
    drop(slot);
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
    Ok(())
}

async fn drop_quoted_glove(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    h: &Harness,
    command_id: u64,
    glove: &str,
) -> TestResult {
    use crate::gameplay_transport::connection::UseCommand;
    use crate::gameplay_transport::item_move::{ItemMoveStep, item_move};
    use crate::gameplay_transport::item_view::{ItemKey, ItemViewContinuity, SessionItemView};
    use oteryn_protocol_oteryn::item_view::{
        ItemMoveDestination, ItemMoveIntent, ItemMoveOutcome, ItemMoveSelection, WorldTilePosition,
        encode_item_move_intent_for,
    };

    let actor = admitted.runtime_actor.ok_or("glove seller")?;
    let session = admitted.game_session_id;
    let item: sqlx::types::Uuid = sqlx::query_scalar(
        "SELECT item_instance_id FROM game_item_instances WHERE lifecycle=1 AND definition_production_key=$1",
    )
    .bind(glove)
    .fetch_one(&h.pool)
    .await?;
    let mut view = SessionItemView::resume(ItemViewContinuity::default())
        .with_map_view()
        .with_equip_drop();
    let snapshot = owner
        .observe_character_inventory(actor, session)
        .await
        .ok_or("inventory")?;
    view.snapshot(snapshot, None).map_err(debug)?;
    let source = view
        .table()
        .handle(&ItemKey::Instance(*item.as_bytes()))
        .ok_or("carried glove")?;
    let at = owner
        .runtime
        .lock()
        .await
        .read_actor_position(actor)
        .map_err(debug)?
        .position();
    let selection = ItemMoveSelection {
        equip_drop: true,
        world_interaction: true,
        ..Default::default()
    };
    let payload = encode_item_move_intent_for(
        &ItemMoveIntent {
            source,
            destination: ItemMoveDestination::Ground(WorldTilePosition {
                x: at.x,
                y: at.y,
                floor: at.floor,
            }),
        },
        selection,
    )
    .map_err(debug)?;
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(|()| "glove fence")?
        .ok_or("glove fence")?;
    let command = UseCommand {
        game_session_id: session,
        command_id,
        item_fence: Some(fence.item_fence()),
    };
    assert!(matches!(
        item_move(owner, actor, command, &payload, selection, false, &mut view).await,
        ItemMoveStep::Result(ItemMoveOutcome::Moved, _)
    ));
    Ok(())
}

pub(super) async fn counts(h: &Harness) -> TestResult<(i64, i64, i64, i64)> {
    Ok(sqlx::query_as("SELECT (SELECT count(*) FROM game_quest_reward_sources),(SELECT count(*) FROM game_quest_callback_consumptions),(SELECT count(*) FROM game_reward_claim_mint_receipts),(SELECT count(*) FROM game_account_appearance_unlock_receipts)").fetch_one(&h.pool).await?)
}

async fn capacity_refusal(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    npc: EntityRef,
    command: u64,
    callback: &RewardCallback,
) -> TestResult {
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|_| "fence")?
        .ok_or("fence")?;
    let bag_source = oteryn_gameplay_quests::quest::world_callbacks::Offering {
        position: Position {
            x: 33293,
            y: 31677,
            floor: -15,
        },
        item: "oteryn:item.tibia.i2854".into(),
        count: 1,
    };
    super::quest_world_callbacks_fixtures::input_item(
        owner,
        fence.item_fence(),
        &bag_source,
        300,
        true,
    )
    .await?;
    let bag:sqlx::types::Uuid=sqlx::query_scalar("SELECT i.item_instance_id FROM game_item_container_entries e JOIN game_item_instances i USING(item_instance_id) WHERE i.definition_production_key='oteryn:item.tibia.i2854' LIMIT 1").fetch_one(&h.pool).await?;
    let input:sqlx::types::Uuid=sqlx::query_scalar("SELECT i.item_instance_id FROM game_item_container_entries e JOIN game_item_instances i USING(item_instance_id) WHERE i.definition_production_key=$1 LIMIT 1").bind(&callback.take[0].item).fetch_one(&h.pool).await?;
    into_bag(owner, admitted, *input.as_bytes(), *bag.as_bytes(), 8000).await?;
    let native = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .ok_or("native")?;
    let facts = crate::gameplay_transport::item_ref_admission::generation_item_facts(
        native,
        &crate::durability::item_mint::TypedDefinitionRef {
            family: "Item".into(),
            production_key: bag_source.item.clone(),
            revision_ref: "definition-r1".into(),
        },
    )
    .map_err(debug)?;
    let capacity = facts.container_capacity.ok_or("capacity")?;
    for n in 1..capacity {
        super::quest_world_callbacks_fixtures::input_item(
            owner,
            fence.item_fence(),
            &oteryn_gameplay_quests::quest::world_callbacks::Offering {
                item: "oteryn:item.tibia.i3031".into(),
                count: 100,
                ..bag_source.clone()
            },
            300 + u64::from(n),
            true,
        )
        .await?;
    }
    let occupied: i64 = sqlx::query_scalar("SELECT count(*) FROM game_item_container_entries WHERE character_id=encode($1,'hex')::uuid")
        .bind(fence.character_id.as_bytes().as_slice()).fetch_one(&h.pool).await?;
    assert_eq!(
        occupied,
        i64::from(capacity),
        "the refusal fixture must fill every main backpack slot"
    );
    let before = counts(h).await?;
    let quantity: i64 =
        sqlx::query_scalar("SELECT quantity FROM game_item_instances WHERE item_instance_id=$1")
            .bind(input)
            .fetch_one(&h.pool)
            .await?;
    assert_eq!(
        talk(owner, admitted, npc, command, &callback.keywords[0]).await?,
        NpcIntentDisposition::Rejected
    );
    assert_eq!(
        counts(h).await?,
        before,
        "capacity refusal rolls back inputs, output and source"
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>(
            "SELECT quantity FROM game_item_instances WHERE item_instance_id=$1"
        )
        .bind(input)
        .fetch_one(&h.pool)
        .await?,
        quantity
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM game_item_nested_entries WHERE item_instance_id=$1"
        )
        .bind(input)
        .fetch_one(&h.pool)
        .await?,
        1
    );
    let coin:sqlx::types::Uuid=sqlx::query_scalar("SELECT i.item_instance_id FROM game_item_container_entries e JOIN game_item_instances i USING(item_instance_id) WHERE i.definition_production_key='oteryn:item.tibia.i3031' ORDER BY i.item_instance_id LIMIT 1").fetch_one(&h.pool).await?;
    into_bag(owner, admitted, *coin.as_bytes(), *bag.as_bytes(), 8001).await?;
    Ok(())
}

#[path = "qengine_rewards/rathleton_civic.rs"]
mod rathleton_civic;

// Lane futures stay on the heap: adding a story must not enlarge every scenario frame.
pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    name: &str,
) -> TestResult {
    if name.starts_with("qengine-rewards-quest-slice-") {
        return Box::pin(super::quest_completion_slice_fixtures::exercise(
            owner, admitted, h, authority, name,
        ))
        .await;
    }
    // Keep each route's future state out of this shared dispatcher's inline state.
    if name == super::s06_ripptor_fixtures::NAME {
        return pin_reward_fixture!(super::s06_ripptor_fixtures::exercise(owner, admitted, h))
            .await;
    }
    if name == super::s06_frosty_sleighs_fixtures::UPGRADES {
        return pin_reward_fixture!(super::s06_frosty_sleighs_fixtures::upgrades(
            owner, admitted, h
        ))
        .await;
    }
    if name.starts_with("qengine-rewards-q115-") && name != "qengine-rewards-q115-inactive" {
        return pin_reward_fixture!(q115_ancient_aucar(owner, admitted, h, name)).await;
    }
    if matches!(
        name,
        "qengine-rewards-frosty-sleighs" | "qengine-rewards-frosty-sleighs-legacy-dialogue"
    ) {
        return pin_reward_fixture!(super::s06_frosty_sleighs_fixtures::exercise(
            owner,
            admitted,
            h,
            name == "qengine-rewards-frosty-sleighs-legacy-dialogue",
        ))
        .await;
    }
    if name == "qengine-rewards-stampor" {
        return pin_reward_fixture!(super::s06_stampor_fixtures::exercise(owner, admitted, h))
            .await;
    }
    if name == "qengine-rewards-cartography-held" {
        return pin_reward_fixture!(super::qengine_level_stories_fixtures::cartography_held(
            owner, admitted, h,
        ))
        .await;
    }
    if name == super::afflicted_loot_fixtures::HUNT {
        return pin_reward_fixture!(super::afflicted_loot_fixtures::hunt(owner, admitted, h)).await;
    }
    if name.starts_with("qengine-rewards-civic-rathleton-") {
        return pin_reward_fixture!(rathleton_civic::exercise(
            owner,
            admitted,
            h,
            name.ends_with("-replay"),
        ))
        .await;
    }
    if name == "qengine-rewards-black-bert-arthei" {
        return pin_reward_fixture!(questl2_djinn_journeys::black_bert(owner, admitted, h)).await;
    }
    if name == "qengine-rewards-storkus-dust" {
        return pin_reward_fixture!(super::vampire_hunter_journey::dust(owner, admitted, h)).await;
    }
    if let Some(mission_stage) = match name {
        "qengine-rewards-storkus-direct-dust" => Some(1),
        "qengine-rewards-storkus-dust-without-referral" => Some(0),
        _ => None,
    } {
        return pin_reward_fixture!(super::vampire_hunter_journey::direct_dust(
            owner,
            admitted,
            h,
            mission_stage,
        ))
        .await;
    }
    if name == "qengine-rewards-storkus-empty-dust" {
        return pin_reward_fixture!(super::vampire_hunter_journey::empty_dust(
            owner, admitted, h
        ))
        .await;
    }
    if name == "qengine-rewards-swamp-fever" {
        return Box::pin(super::worldchg_swamp_fever_fixtures::exercise(
            owner, admitted, h,
        ))
        .await;
    }
    if name == "qengine-rewards-vampire-hunter" {
        return pin_reward_fixture!(super::vampire_hunter_journey::exercise(owner, admitted, h))
            .await;
    }
    if name == "qengine-rewards-vampire-hunter-loot" {
        return pin_reward_fixture!(super::vampire_hunter_journey::loot(owner, admitted, h)).await;
    }
    if name == "qengine-rewards-classic-prisoner" {
        return pin_reward_fixture!(super::classic_prisoner_fixtures::exercise(
            owner, admitted, h
        ))
        .await;
    }
    if name.starts_with("qengine-rewards-fibula-completion") {
        return pin_reward_fixture!(super::questpc6_fibula_completion_fixtures::exercise(
            owner, admitted, h, name,
        ))
        .await;
    }
    if name == super::horse_station_rental_fixtures::NAME {
        return Box::pin(super::horse_station_rental_fixtures::exercise(
            owner, admitted, h,
        ))
        .await;
    }
    if name == "qengine-rewards-fibula-native-goals" {
        return pin_reward_fixture!(super::questpc6_native_goals_fixtures::exercise(
            owner, admitted, h
        ))
        .await;
    }
    if name.starts_with("qengine-rewards-fibula-key-") {
        return pin_reward_fixture!(super::questpc6_fibula_purchase_fixtures::exercise(
            owner, admitted, h, name,
        ))
        .await;
    }
    if name == cq29_quest_contacts::THIEVES || name == cq29_quest_contacts::SENTRY {
        return pin_reward_fixture!(cq29_quest_contacts::exercise(owner, admitted, h, name)).await;
    }
    if matches!(
        name,
        super::newhaven_gustavo_fixtures::NAME | super::newhaven_gustavo_fixtures::PUBLISHED_SAVE
    ) {
        return pin_reward_fixture!(super::newhaven_gustavo_fixtures::exercise(
            owner,
            admitted,
            h,
            name == super::newhaven_gustavo_fixtures::PUBLISHED_SAVE,
        ))
        .await;
    }
    if name == "qengine-rewards-l2-white-raven" {
        return pin_reward_fixture!(questl2_passages::white_raven(owner, admitted, h)).await;
    }
    if name == super::classic_quest_parity_fixtures::NPC_CASE {
        return pin_reward_fixture!(super::classic_quest_parity_fixtures::npc_exercise(
            owner, admitted, h
        ))
        .await;
    }
    if name.starts_with("qengine-rewards-l2-djinn-") {
        return pin_reward_fixture!(questl2_djinn_journeys::exercise(owner, admitted, h, name))
            .await;
    }
    if name == super::ordinary_corpse_content_fixtures::NAME {
        return pin_reward_fixture!(super::ordinary_corpse_content_fixtures::exercise(
            owner, admitted, h
        ))
        .await;
    }
    if name == super::ordinary_corpse_decay_fixtures::MINT_SCENARIO {
        return pin_reward_fixture!(super::ordinary_corpse_decay_fixtures::exercise_mint(
            owner, admitted, h
        ))
        .await;
    }
    if name == super::corpse_decay_fixtures::ROUND_SCENARIO {
        return pin_reward_fixture!(super::corpse_decay_fixtures::qualify_round(
            owner, admitted, h
        ))
        .await;
    }
    if name == super::corpse_decay_fixtures::LIVENESS_SCENARIO {
        return pin_reward_fixture!(super::corpse_decay_fixtures::qualify_liveness(
            owner, admitted, h
        ))
        .await;
    }
    if matches!(
        name,
        super::corpse_decay_fixtures::BATCH_SCENARIO
            | super::corpse_decay_fixtures::POISON_SCENARIO
    ) {
        return pin_reward_fixture!(super::corpse_decay_fixtures::qualify_batch(
            owner,
            admitted,
            h,
            name == super::corpse_decay_fixtures::POISON_SCENARIO
        ))
        .await;
    }
    if name == super::ordinary_corpse_slice2_fixtures::NAME {
        return pin_reward_fixture!(super::ordinary_corpse_slice2_fixtures::exercise(
            owner, admitted, h
        ))
        .await;
    }
    if name == super::terrified_elephant_corpse_decay_fixtures::NAME {
        return pin_reward_fixture!(super::terrified_elephant_corpse_decay_fixtures::exercise(
            owner, admitted, h,
        ))
        .await;
    }
    if name.starts_with("qengine-rewards-m25-galthen-native-deaths") {
        return pin_reward_fixture!(super::m25_galthen_native_death_fixtures::exercise(
            owner, admitted, h, name,
        ))
        .await;
    }
    if name == "qengine-rewards-m09-rookie" {
        return pin_reward_fixture!(super::m09_rookie_reward_fixtures::exercise(
            owner, admitted, h, authority,
        ))
        .await;
    }
    if name == "qengine-rewards-m37-peter" {
        return pin_reward_fixture!(super::questpc8_npc_teleport_story_fixtures::exercise(
            owner, admitted, h, authority,
        ))
        .await;
    }
    if name == super::questpc8_npc_teleport_story_fixtures::RAPANAIO {
        return pin_reward_fixture!(
            super::questpc8_npc_teleport_story_fixtures::exercise_rapanaio(
                owner, admitted, h, authority,
            )
        )
        .await;
    }
    if name.starts_with("qengine-rewards-m56-wax") {
        return pin_reward_fixture!(super::m56_cursed_crystal_wax_fixtures::exercise(
            owner,
            admitted,
            h,
            name.ends_with("-outside"),
        ))
        .await;
    }
    if name.starts_with("qengine-rewards-m09-tower-") {
        return pin_reward_fixture!(super::m09_multi_rewards_fixtures::exercise(
            owner, admitted, h, authority, name,
        ))
        .await;
    }
    if name.starts_with("qengine-rewards-qworld-phase-") {
        return pin_reward_fixture!(super::qworld_phase_steps_fixtures::exercise(
            owner, admitted, h, authority, name,
        ))
        .await;
    }
    if name == "qengine-rewards-questpc5-personal-map-query" {
        return pin_reward_fixture!(super::questpc5_personal_map_marks_fixtures::exercise(
            owner, admitted, h,
        ))
        .await;
    }
    if name.starts_with("qengine-rewards-m23-last-creep") {
        use super::m23_last_creep_fixtures::TrialScenario;
        let scenario = match name {
            "qengine-rewards-m23-last-creep-competition" => TrialScenario::Winner,
            "qengine-rewards-m23-last-creep-expired" => TrialScenario::Expired,
            _ => TrialScenario::Personal,
        };
        return Box::pin(super::m23_last_creep_fixtures::exercise(
            owner, admitted, h, true, scenario,
        ))
        .await;
    }
    if name == "qengine-rewards-srvgap-disguise" {
        return pin_reward_fixture!(super::srvgap_quest_disguise_fixtures::exercise(
            owner, admitted, h
        ))
        .await;
    }
    if name.starts_with("qengine-rewards-qworld-phase-") {
        return pin_reward_fixture!(super::qworld_phase_steps_fixtures::exercise(
            owner, admitted, h, authority, name,
        ))
        .await;
    }
    if name == "qengine-rewards-m39-any-topic" {
        return pin_reward_fixture!(m39_any_topic::exercise(owner, admitted, h)).await;
    }
    if name.starts_with("qengine-rewards-m39-tomes") {
        return pin_reward_fixture!(super::m39_tomes_journey_fixtures::exercise(
            owner, admitted, h, name
        ))
        .await;
    }
    if name.starts_with("qengine-rewards-m39-bone") {
        return pin_reward_fixture!(super::m39_bone_journey_fixtures::exercise(
            owner, admitted, h, authority, name,
        ))
        .await;
    }
    if name == "qengine-rewards-m39-any-topic" {
        return pin_reward_fixture!(m39_any_topic::exercise(owner, admitted, h)).await;
    }
    if name == "qengine-rewards-authored-imported-talk-group" {
        return pin_reward_fixture!(super::qengine_m01a_imported_talk_fixtures::exercise_group(
            owner, admitted, h,
        ))
        .await;
    }
    if name == "qengine-rewards-m01a-sven" {
        return pin_reward_fixture!(super::qengine_m01a_sven_fixtures::exercise(
            owner, admitted, h, authority,
        ))
        .await;
    }
    if name == "qengine-rewards-m01a-starter-routes" {
        return pin_reward_fixture!(super::qengine_m01a_starter_routes_fixtures::exercise(
            owner, admitted, h, authority,
        ))
        .await;
    }
    if name == "qengine-rewards-q115-inactive" {
        return Box::pin(
            super::qengine_m01a_production_talk_fixtures::inactive_occurrence(owner, admitted, h),
        )
        .await;
    }
    if name == "qengine-rewards-m01a-production-pirate-talk" {
        return pin_reward_fixture!(super::qengine_m01a_production_talk_fixtures::exercise(
            owner, admitted, h,
        ))
        .await;
    }
    if name == "qengine-rewards-authored-imported-talk-group" {
        return pin_reward_fixture!(super::qengine_m01a_imported_talk_fixtures::exercise_group(
            owner, admitted, h,
        ))
        .await;
    }
    if name == "qengine-rewards-authored-imported-talk" {
        return pin_reward_fixture!(super::qengine_m01a_imported_talk_fixtures::exercise(
            owner, admitted, h,
        ))
        .await;
    }
    if name == "qengine-rewards-m01c-collection" {
        return pin_reward_fixture!(super::m01c_collection_fixtures::exercise(
            owner, admitted, h
        ))
        .await;
    }
    if name.starts_with("qengine-rewards-qnpcfx-m10-") {
        return pin_reward_fixture!(super::qnpcfx_m10_fixtures::exercise(
            owner, admitted, h, authority, name,
        ))
        .await;
    }
    if name.starts_with("qengine-rewards-rookgaard-") {
        return pin_reward_fixture!(super::rookgaard_exchanges_fixtures::exercise(
            owner, admitted, h, name
        ))
        .await;
    }
    if name.starts_with("qengine-rewards-qnpcfx-koshei") {
        return pin_reward_fixture!(super::qnpcfx_koshei_fixtures::exercise(
            owner,
            admitted,
            h,
            authority,
            name.ends_with("-bank"),
        ))
        .await;
    }
    if name.starts_with("qengine-rewards-questpc4-paradox-upper-") {
        return pin_reward_fixture!(super::l6_paradox_upper_fixtures::exercise(
            owner, admitted, h, authority, name,
        ))
        .await;
    }
    if name.starts_with("qengine-rewards-questpc4-paradox-story-") {
        return pin_reward_fixture!(super::l6_paradox_story_fixtures::exercise(
            owner, admitted, h, authority, name,
        ))
        .await;
    }
    if name.starts_with("qengine-rewards-questpc4-native-tower-") {
        return pin_reward_fixture!(super::l6_paradox_native_fixtures::exercise(
            owner, admitted, h, name
        ))
        .await;
    }
    if name.starts_with("qengine-rewards-questpc4-admission-") {
        return pin_reward_fixture!(super::l6_world_admission_fixtures::exercise(
            owner, admitted, h, authority, name,
        ))
        .await;
    }
    if name.starts_with("qengine-rewards-questpc4-puzzle-") {
        return pin_reward_fixture!(super::l6_world_puzzles_fixtures::exercise(
            owner, admitted, h, name
        ))
        .await;
    }
    if name.starts_with("qengine-rewards-questpc4-paradox") {
        return pin_reward_fixture!(super::l6_paradox_fixtures::exercise(
            owner, admitted, h, authority, name,
        ))
        .await;
    }
    if name == "qengine-rewards-questpc4-spirit" {
        return pin_reward_fixture!(super::l6_spirit_fixtures::exercise(
            owner, admitted, h, authority
        ))
        .await;
    }
    if name.starts_with("qengine-rewards-world-clock") {
        return pin_reward_fixture!(super::world_callback_clocks_fixtures::exercise(
            owner,
            admitted,
            h,
            name.ends_with("-full"),
        ))
        .await;
    }
    if name == "qengine-rewards-authored-native-admission" {
        return pin_reward_fixture!(
            super::authored_world_rewards_fixtures::exercise_native_admission(owner, admitted, h,)
        )
        .await;
    }
    if matches!(
        name,
        "qengine-rewards-authored-world-rewards" | "qengine-rewards-authored-world-rewards-full"
    ) {
        return pin_reward_fixture!(super::authored_world_rewards_fixtures::exercise(
            owner,
            admitted,
            h,
            name.ends_with("-full"),
        ))
        .await;
    }
    if matches!(
        name,
        "qengine-rewards-authored-kills" | "qengine-rewards-authored-kills-burst"
    ) {
        return pin_reward_fixture!(super::authored_kill_bindings_fixtures::exercise(
            owner,
            admitted,
            h,
            name.ends_with("-burst"),
        ))
        .await;
    }
    if name == "qengine-rewards-authored-bindings" {
        return pin_reward_fixture!(super::authored_quest_bindings_fixtures::exercise(
            owner, admitted, h
        ))
        .await;
    }
    if name == "qengine-rewards-forbidden-fruit" {
        return pin_reward_fixture!(forbidden_fruit(owner, admitted, h)).await;
    }
    if name == super::quest_live_progress_fixtures::CASE {
        return Box::pin(super::quest_live_progress_fixtures::exercise(
            owner, admitted, h,
        ))
        .await;
    }
    if name == "qengine-rewards-l13-rift-story" {
        return pin_reward_fixture!(super::qengine_endgame_stories_fixtures::rift(
            owner, admitted, h, authority,
        ))
        .await;
    }
    if name.starts_with("qengine-rewards-l12-") {
        return pin_reward_fixture!(super::qengine_kill_stories_fixtures::exercise(
            owner, admitted, h, authority, name,
        ))
        .await;
    }
    if name.starts_with("qengine-rewards-l11-") {
        return pin_reward_fixture!(super::qengine_level_stories_fixtures::exercise(
            owner, admitted, h, authority, name,
        ))
        .await;
    }
    if name == super::between_the_lines_fixtures::PHILLIP_SCENARIO {
        return pin_reward_fixture!(super::between_the_lines_fixtures::phillip(
            owner, admitted, h, authority
        ))
        .await;
    }
    if name.starts_with("qengine-rewards-l10-documents-") {
        return pin_reward_fixture!(super::qengine_document_stories_fixtures::exercise(
            owner, admitted, h, authority, name,
        ))
        .await;
    }
    if name.starts_with("qengine-rewards-l9-") {
        return pin_reward_fixture!(super::qengine_voucher_stories_fixtures::exercise(
            owner, admitted, h, name,
        ))
        .await;
    }
    if name.starts_with("qengine-rewards-l10-")
        || name.starts_with("qengine-rewards-l8-")
        || name.starts_with("qengine-rewards-l7-")
        || name.starts_with("qengine-rewards-l2-")
        || name.starts_with("qengine-rewards-l3-")
        || name.starts_with("qengine-rewards-l4-")
        || name.starts_with("qengine-rewards-l5-")
        || name.starts_with("qengine-rewards-l6-")
        || name.starts_with("qengine-rewards-qb-")
    {
        return pin_reward_fixture!(super::qengine_outfit_stories_fixtures::exercise(
            owner, admitted, h, authority, name,
        ))
        .await;
    }
    if name == "qengine-rewards-eroth-legacy" {
        return pin_reward_fixture!(eroth_legacy_save(owner, admitted, h, authority)).await;
    }
    if name == "qengine-rewards-eroth-start" || name == "qengine-rewards-joe-start" {
        let (npc, words, track, value) = if name.ends_with("eroth-start") {
            (
                "oteryn:npc.eroth",
                &["hi", "mission", "yes"][..],
                "oteryn:quest-progress/quest/u8_1/to_blind_the_enemy/questline",
                1,
            )
        } else {
            (
                "oteryn:npc.one_eyed_joe",
                &["hi", "mission", "yes", "yes"][..],
                "oteryn:quest-progress/quest/u10_70/the_cursed_crystal/questline",
                0,
            )
        };
        let [npc] = super::classic_quests_fixtures::install(owner, admitted, [npc]).await?;
        let first = admitted.continuity.next_command_id;
        for (offset, word) in words.iter().enumerate() {
            assert_eq!(
                talk(owner, admitted, npc, first + u64::try_from(offset)?, word).await?,
                NpcIntentDisposition::Ok,
                "{word}"
            );
        }
        assert_eq!(
            super::classic_quests_fixtures::progress(owner, admitted, authority, track).await?,
            value,
        );
        if name.ends_with("eroth-start") {
            eroth_crystal(owner, admitted, h, authority, track).await?;
        }
        return Ok(());
    }
    if name == "qengine-rewards-l1-legacy-decaying" {
        return pin_reward_fixture!(legacy_decaying(owner, admitted, h)).await;
    }
    let account_set = name.ends_with("-account-set");
    let key = match name.trim_end_matches("-account-set") {
        "qengine-rewards-l1-warmaster-tribal" | "qengine-rewards-l1-warmaster-tribal-owned" => {
            "l1-warmaster-tribal"
        }
        "qengine-rewards-l1-wayfarer-hat" => "l1-wayfarer-hat",
        "qengine-rewards-l1-yalaharian-base-palimuth"
        | "qengine-rewards-l1-yalaharian-base-palimuth-villain" => "l1-yalaharian-base-palimuth",
        "qengine-rewards-l1-yalaharian-base-yalahari" => "l1-yalaharian-base-yalahari",
        "qengine-rewards-l1-yalaharian-villain" => "l1-yalaharian-villain",
        "qengine-rewards-l1-warmaster" | "qengine-rewards-l1-warmaster-owned" => {
            "l1-warmaster-crest"
        }
        "qengine-rewards-l1-wayfarer"
        | "qengine-rewards-l1-wayfarer-free"
        | "qengine-rewards-l1-wayfarer-addon-only" => "l1-wayfarer-cape",
        "qengine-rewards-l1-yalaharian" => "l1-yalaharian-sage",
        "qengine-rewards-elane-gloves-free" | "qengine-rewards-elane-gloves-completed" => {
            "elane-gloves-sale"
        }
        "qengine-rewards-pirate" => "pirate-sabre",
        "qengine-rewards-knight" => "knight-sword",
        "qengine-rewards-deepling" => "deepling-helmet",
        "qengine-rewards-hallowed" => "hallowed-holy-water",
        "qengine-rewards-outfox" => "outfox-helmet",
        "qengine-rewards-backpack" => "sam-backpack",
        _ => return Err("unknown reward scenario".into()),
    };
    let elane_sale = match name {
        "qengine-rewards-elane-gloves-free" => {
            Some("oteryn:quest-reward/chosen/hunter-outfits/elane-gloves-sale")
        }
        "qengine-rewards-elane-gloves-completed" => {
            Some("oteryn:quest-reward/l8-hunter-elane-gloves-sale")
        }
        _ => None,
    };
    let callback = oteryn_gameplay_quests::quest::reward_callbacks::load()?
        .into_iter()
        .find(|c| elane_sale.map_or_else(|| c.key.ends_with(key), |sale| c.key == sale))
        .ok_or("callback")?;
    let mut setup = callback.clone();
    if name == "qengine-rewards-l1-yalaharian-base-palimuth-villain" {
        // Palimuth's source completion at questline 52 does not test the side.
        // Keep the actual callback unchanged while arranging the opposite side.
        setup
            .storage
            .retain(|state| !state.track.ends_with("/side_decision"));
        for state in &mut setup.storage {
            if state.track.ends_with("/door_to_reward") || state.track.ends_with("/mission10") {
                state.minimum = -1;
            }
        }
        setup
            .storage
            .push(oteryn_gameplay_quests::quest::world_callbacks::Storage {
                set_if: None,
                read_only: false,
                at_least: false,
                add: None,
                increment: false,
                track: "oteryn:quest-progress/quest/u8_4/in_service_of_yalahar/side_decision"
                    .into(),
                minimum: 2,
                maximum: 2,
                set: 2,
                preserve: true,
            });
    }
    if key.starts_with("l1-warmaster-")
        || key.starts_with("l1-wayfarer-")
        // The bound rewards own the Yalahar tracks; a generic write is refused.
        || key.starts_with("l1-yalaharian-")
        || key == "elane-gloves-sale"
    {
        if key.starts_with("l1-yalaharian-")
            && let Some(minimum) = callback.minimum_level
        {
            // Palimuth offers the addons to a current Premium account only.
            owner.admit_premium(super::fixture::id(40), admitted.game_session_id);
            // The offers read the settled Premium activation from memory.
            assert!(
                owner
                    .session_premium_gate(admitted.game_session_id)
                    .await
                    .premium_current()
            );
            let mut tx = h.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role = replica")
                .execute(&mut *tx)
                .await?;
            sqlx::query("UPDATE game_character_progression_state SET total_experience=GREATEST(total_experience,(50*$1::bigint*$1*$1-300*$1*$1+850*$1-600)/3),level=GREATEST(level,$1) WHERE character_id=encode($2,'hex')::uuid")
                .bind(i64::from(minimum))
                .bind(super::fixture::id(41).as_slice())
                .execute(&mut *tx)
                .await?;
            tx.commit().await?;
            // The dialogue rules read the level of the live Character.
            let actor = admitted.runtime_actor.ok_or("actor")?;
            let runtime = owner.runtime.lock().await;
            let mut states = owner.states.spell_states.lock().await;
            let live = states
                .get_mut(&runtime, actor, admitted.game_session_id)
                .ok_or("live state")?;
            live.facts.level = live.facts.level.max(minimum);
        }
        // Keep the production catalogue so either addon and its completion branch
        // can be reached after the first exchange.
        let mut prerequisites = setup
            .storage
            .iter()
            // An unset donor storage (-1) is a track nobody has written yet.
            .filter(|state| state.minimum >= 0)
            .map(|state| (state.track.clone(), state.minimum))
            .collect::<Vec<_>>();
        if setup
            .requires_completed_quests
            .iter()
            .any(|quest| quest == SPIRIT_QUEST)
        {
            // The Crone's offer reads the stage written with the completion.
            prerequisites.push((SPIRIT_STAGE.into(), SPIRIT_COMPLETED_STAGE));
        }
        if setup
            .requires_completed_quests
            .iter()
            .any(|quest| quest == "oteryn:quest.blood_brothers_quest")
        {
            // Palimuth's crest lines also read the last mission of the completed quest.
            prerequisites.push((
                "oteryn:quest-progress/quest/u8_4/blood_brothers/mission10".into(),
                2,
            ));
        }
        if !prerequisites.is_empty() || !setup.requires_completed_quests.is_empty() {
            super::qengine_outfit_stories_fixtures::seed_quest_prerequisites_and_completions(
                h,
                owner,
                admitted,
                &prerequisites,
                &setup.requires_completed_quests,
                150,
            )
            .await?;
            owner
                .refresh_quest_session(admitted.game_session_id, false)
                .await;
        }
    } else if !matches!(key, "outfox-helmet" | "hallowed-holy-water") {
        seed(owner, admitted, &setup, 9000).await?;
    }
    let (npc, amanda) = if key == "hallowed-holy-water" {
        // The grave callbacks protect this track against generic quest writes.
        // Enter Costello's exchange through Amanda's actual acceptance.
        let [costello, amanda] = super::classic_quests_fixtures::install(
            owner,
            admitted,
            [callback.npc.as_str(), "oteryn:npc.amanda"],
        )
        .await?;
        (costello, Some(amanda))
    } else {
        let [npc] =
            super::classic_quests_fixtures::install(owner, admitted, [callback.npc.as_str()])
                .await?;
        (npc, None)
    };
    let mut selected = admitted
        .continuity
        .selected_capabilities
        .as_slice()
        .to_vec();
    selected.extend([3, 6, 25]);
    selected.sort_unstable();
    selected.dedup();
    let offered = crate::gameplay_transport::appearance_change::offer::offered(
        owner.offered_capabilities(),
        owner.appearance_available(),
    );
    admitted.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(&offered, &selected)
            .ok_or("capabilities")?;
    assert!(admitted.continuity.selected_capabilities.contains(3));
    assert!(admitted.continuity.selected_capabilities.contains(6));
    assert!(admitted.continuity.selected_capabilities.contains(25));
    if let Some(amanda) = amanda {
        let acceptance = oteryn_gameplay_quests::quest::reward_callbacks::load()?
            .into_iter()
            .find(|row| row.key == "oteryn:quest-reward/tibia-tales/hallowed-accept")
            .ok_or("Amanda's Hallowed Ground acceptance")?;
        assert_eq!(
            wire_conversation(
                owner,
                admitted,
                amanda,
                &acceptance,
                false,
                vec!["hi", "mission", "yes", "bye"],
            )
            .await?
            .0,
            NpcIntentDisposition::Ok,
        );
        for state in &callback.storage {
            assert_eq!(
                super::classic_quests_fixtures::progress(owner, admitted, authority, &state.track)
                    .await?,
                state.minimum,
            );
        }
    }
    let first = admitted.continuity.next_command_id;
    assert_eq!(
        talk(owner, admitted, npc, first, "hi").await?,
        NpcIntentDisposition::Ok
    );
    let mut command = admitted.continuity.next_command_id;
    if key == "outfox-helmet" {
        for word in ["mission", "yes"] {
            assert_eq!(
                talk(owner, admitted, npc, command, word).await?,
                NpcIntentDisposition::Ok
            );
            command += 1;
        }
        let sessions = owner
            .states
            .quest_sessions
            .lock()
            .map_err(|_| "quest sessions")?;
        let copy = sessions
            .get(&admitted.game_session_id)
            .and_then(|state| state.copy.as_ref())
            .ok_or("quest copy")?;
        assert!(
            copy.meets_door_storage(41492),
            "Budrik opens the real Mining Helmet door"
        );
    }
    let offers = offer_words(key);
    for offer in offers {
        let sam_confirmation = key == "sam-backpack" && *offer == "yes";
        let before_confirmation = if sam_confirmation {
            Some(counts(h).await?)
        } else {
            None
        };
        let outcome = talk_outcome(owner, admitted, npc, command, offer).await?;
        assert_eq!(
            outcome.disposition,
            NpcIntentDisposition::Ok,
            "{key}: {offer} must advance the conversation"
        );
        if let Some(before_confirmation) = before_confirmation {
            assert!(
                outcome.conversation.is_some_and(|conversation| conversation
                    .lines
                    .iter()
                    .any(|line| line.contains("Is it in pristine condition?"))),
                "Sam must ask for a second confirmation"
            );
            assert_eq!(
                counts(h).await?,
                before_confirmation,
                "Sam's first yes must leave quest reward receipts unchanged"
            );
        }
        command += 1;
    }
    let at = Position {
        x: 33293,
        y: 31677,
        floor: -15,
    };
    if elane_sale.is_some() {
        assert_eq!(
            owner
                .states
                .npc_conversations
                .fixture_quest_topic(admitted.game_session_id)?,
            0,
            "Elane offers information without carried gloves"
        );
        let glove = callback.take.first().ok_or("glove sale input")?;
        let fence = owner
            .current_quest_fence(admitted.game_session_id)
            .await
            .map_err(|()| "glove fence")?
            .ok_or("glove fence")?;
        super::quest_world_callbacks_fixtures::input_item(
            owner,
            fence.item_fence(),
            &oteryn_gameplay_quests::quest::world_callbacks::Offering {
                position: at,
                item: glove.item.clone(),
                count: glove.count,
            },
            199,
            true,
        )
        .await?;
        assert_eq!(
            talk(owner, admitted, npc, command, "sniper gloves").await?,
            NpcIntentDisposition::Ok,
        );
        command += 1;
        assert_eq!(
            owner
                .states
                .npc_conversations
                .fixture_quest_topic(admitted.game_session_id)?,
            callback.topic,
            "carried gloves open a sale quote"
        );
        // Confirm after the quoted gloves leave carried custody.
        drop_quoted_glove(owner, admitted, h, command, &glove.item).await?;
        command += 1;
    }
    let before = counts(h).await?;
    // Missing inputs must refuse without even a consumption receipt or progress change.
    if !callback.take.is_empty() || !callback.present.is_empty() {
        // Palimuth answers "Come back when you do." and drops the offer; the others stay silent.
        let palimuth = matches!(key, "l1-yalaharian-sage" | "l1-yalaharian-villain");
        assert_eq!(
            talk(owner, admitted, npc, command, &callback.keywords[0]).await?,
            if palimuth {
                NpcIntentDisposition::Ok
            } else {
                NpcIntentDisposition::Rejected
            }
        );
        command += 1;
        assert_eq!(counts(h).await?, before);
        for s in &callback.storage {
            let kept = if key == "outfox-helmet" {
                1
            } else if key.starts_with("l1-") || key == "elane-gloves-sale" {
                // These routes leave an unset donor storage unwritten, which reads as 0.
                s.minimum.max(0)
            } else {
                s.minimum
            };
            assert_eq!(
                super::classic_quests_fixtures::progress(owner, admitted, authority, &s.track)
                    .await?,
                kept
            );
        }
    }
    for (i, input) in callback.take.iter().chain(&callback.present).enumerate() {
        let fence = owner
            .current_quest_fence(admitted.game_session_id)
            .await
            .map_err(|_| "fence")?
            .ok_or("fence")?;
        // Two separate stacks prove aggregation rather than a single-stack >= check.
        let portions = if input.count > 1 {
            vec![input.count / 2, input.count - input.count / 2 + 7]
        } else {
            vec![input.count]
        };
        for (j, count) in portions.into_iter().enumerate() {
            super::quest_world_callbacks_fixtures::input_item(
                owner,
                fence.item_fence(),
                &oteryn_gameplay_quests::quest::world_callbacks::Offering {
                    position: at,
                    item: input.item.clone(),
                    count,
                },
                200 + u64::try_from(i * 2 + j)?,
                true,
            )
            .await?;
        }
        if i + 1 < callback.take.len() + callback.present.len() {
            assert_eq!(
                talk(owner, admitted, npc, command, &callback.keywords[0]).await?,
                NpcIntentDisposition::Rejected
            );
            command += 1;
            assert_eq!(
                counts(h).await?,
                before,
                "one present input cannot be partially consumed"
            );
        }
    }
    if key == "outfox-helmet" {
        capacity_refusal(owner, admitted, h, npc, command, &callback).await?;
        command += 1;
    }
    if key == "sam-backpack" {
        let fence = owner
            .current_quest_fence(admitted.game_session_id)
            .await
            .map_err(|_| "fence")?
            .ok_or("fence")?;
        super::quest_world_callbacks_fixtures::input_item(
            owner,
            fence.item_fence(),
            &oteryn_gameplay_quests::quest::world_callbacks::Offering {
                position: at,
                item: "oteryn:item.tibia.i3031".into(),
                count: 1,
            },
            245,
            true,
        )
        .await?;
        let bag: sqlx::types::Uuid = sqlx::query_scalar("SELECT item_instance_id FROM game_item_instances WHERE lifecycle=1 AND definition_production_key=$1 LIMIT 1")
            .bind(&callback.take[0].item).fetch_one(&h.pool).await?;
        let coin: sqlx::types::Uuid = sqlx::query_scalar("SELECT item_instance_id FROM game_item_instances WHERE lifecycle=1 AND definition_production_key='oteryn:item.tibia.i3031' ORDER BY item_instance_id LIMIT 1")
            .fetch_one(&h.pool).await?;
        into_bag(owner, admitted, *coin.as_bytes(), *bag.as_bytes(), 8100).await?;
        let before = counts(h).await?;
        assert_eq!(
            talk(owner, admitted, npc, command, &callback.keywords[0]).await?,
            NpcIntentDisposition::Rejected
        );
        assert_eq!(
            counts(h).await?,
            before,
            "a filled hand-in container and its contents stay intact"
        );
        let main: sqlx::types::Uuid = sqlx::query_scalar("SELECT item_instance_id FROM game_item_container_slots WHERE character_id=encode($1,'hex')::uuid")
            .bind(fence.character_id.as_bytes().as_slice()).fetch_one(&h.pool).await?;
        into_bag(owner, admitted, *coin.as_bytes(), *main.as_bytes(), 8101).await?;
    }
    let mut held_evidence = Vec::new();
    for evidence in &callback.present {
        let item: sqlx::types::Uuid = sqlx::query_scalar("SELECT item_instance_id FROM game_item_instances WHERE lifecycle=1 AND definition_production_key=$1 ORDER BY item_instance_id LIMIT 1")
            .bind(&evidence.item).fetch_one(&h.pool).await?;
        let fence = owner
            .current_quest_fence(admitted.game_session_id)
            .await
            .map_err(|_| "fence")?
            .ok_or("fence")?;
        super::quest_world_callbacks_fixtures::input_item(
            owner,
            fence.item_fence(),
            &oteryn_gameplay_quests::quest::world_callbacks::Offering {
                position: at,
                item: "oteryn:item.tibia.i2854".into(),
                count: 1,
            },
            300,
            true,
        )
        .await?;
        let bag: sqlx::types::Uuid = sqlx::query_scalar("SELECT i.item_instance_id FROM game_item_container_entries e JOIN game_item_instances i USING(item_instance_id) WHERE i.lifecycle=1 AND i.definition_production_key='oteryn:item.tibia.i2854' ORDER BY i.item_instance_id LIMIT 1")
            .fetch_one(&h.pool).await?;
        into_bag(owner, admitted, *item.as_bytes(), *bag.as_bytes(), 8200).await?;
        held_evidence.push(item);
    }
    let only = name.ends_with("-addon-only");
    let free = name == "qengine-rewards-l1-wayfarer-free";
    let owned = name.ends_with("-owned");
    if key.starts_with("l1-warmaster-") || (key.starts_with("l1-wayfarer-") && !only && !free) {
        let outfit = callback.outfit.as_ref().ok_or("outfit")?;
        let mut keys = vec![outfit.grant_key(0)];
        if owned {
            keys.push(outfit.grant_key(outfit.addons));
        }
        if account_set {
            // Pre-existing account entitlement with no local complementary quest track.
            keys.push(outfit.grant_key(3 - outfit.addons));
        }
        let fence = owner
            .current_quest_fence(admitted.game_session_id)
            .await
            .map_err(|_| "fence")?
            .ok_or("fence")?;
        for (index, key) in keys.iter().enumerate() {
            let event = format!("qengine-l1-existing-grant-{index}");
            sqlx::query(
                "WITH receipt AS (
                    INSERT INTO game_account_appearance_unlock_receipts
                        (grant_occurrence_id,account_id,unlock_key,content_revision,
                         granting_character_id,source_kind,source_event_id)
                    SELECT gen_random_uuid(),account_id,$1,$2,character_id,'quest',$3
                    FROM game_character_roots WHERE character_id=encode($4,'hex')::uuid
                    RETURNING account_id,unlock_key,grant_occurrence_id
                 )
                 INSERT INTO game_account_appearance_unlocks(account_id,unlock_key,grant_occurrence_id)
                 SELECT account_id,unlock_key,grant_occurrence_id FROM receipt",
            )
            .bind(key)
            .bind(oteryn_gameplay_quests::quest::reward_callbacks::PROVENANCE)
            .bind(event.as_bytes())
            .bind(fence.character_id.as_bytes().as_slice())
            .execute(&h.pool)
            .await?;
        }
    }
    let original = counts(h).await?;
    let (disposition, catalogues, committed_command) =
        wire_reward(owner, admitted, npc, &callback, !free && !only && !owned).await?;
    command = committed_command;
    if free || owned {
        assert_eq!(disposition, NpcIntentDisposition::Rejected);
        assert_eq!(
            counts(h).await?,
            original,
            "refusal keeps the carried input"
        );
        return Ok(());
    }
    assert_eq!(disposition, NpcIntentDisposition::Ok);
    if only {
        let outfit = callback.outfit.as_ref().ok_or("outfit")?;
        let unlocks: Vec<String> = sqlx::query_scalar(
            "SELECT unlock_key FROM game_account_appearance_unlocks WHERE unlock_key = ANY($1)",
        )
        .bind([outfit.grant_key(0), outfit.grant_key(outfit.addons)].as_slice())
        .fetch_all(&h.pool)
        .await?;
        assert_eq!(unlocks, vec![outfit.grant_key(outfit.addons)]);
        assert_eq!(counts(h).await?.3, original.3 + 1);
        return Ok(());
    }
    if let Some(outfit) = &callback.outfit {
        assert!(
            catalogues.iter().any(|catalogue| catalogue
                .outfits
                .iter()
                .any(|option| option.key == outfit.outfit
                    && option.permitted_addons & outfit.addons == outfit.addons)),
            "the real connection must publish the earned outfit/addon in its client catalogue delta"
        );
    }
    let after = counts(h).await?;
    assert_eq!(after.0, original.0 + 1);
    assert_eq!(after.2, original.2 + i64::from(callback.give.is_some()));
    if callback.outfit.is_some() {
        assert!(after.3 > original.3);
    }
    for s in &callback.storage {
        assert_eq!(
            super::classic_quests_fixtures::progress(owner, admitted, authority, &s.track).await?,
            s.set
        );
    }
    for input in &callback.take {
        let consumed:i64=sqlx::query_scalar("SELECT coalesce(sum(quantity),0)::bigint FROM game_quest_callback_consumptions WHERE transition_key=$1 AND before_item->>'definition_production_key'=$2").bind(&callback.key).bind(&input.item).fetch_one(&h.pool).await?;
        assert_eq!(consumed, i64::from(input.count));
        if input.count > 1 {
            let remaining: i64 = sqlx::query_scalar("SELECT coalesce(sum(quantity),0)::bigint FROM game_item_instances WHERE lifecycle=1 AND definition_production_key=$1")
                .bind(&input.item).fetch_one(&h.pool).await?;
            assert_eq!(remaining, 7, "only the required stack count is removed");
        }
    }
    for item in held_evidence {
        assert_eq!(
            sqlx::query_scalar::<_, i64>(
                "SELECT count(*) FROM game_item_nested_entries WHERE item_instance_id=$1"
            )
            .bind(item)
            .fetch_one(&h.pool)
            .await?,
            1,
            "the exact original crest stays in its closed nested custody"
        );
    }
    for evidence in &callback.present {
        let remaining: i64 = sqlx::query_scalar("SELECT coalesce(sum(quantity),0)::bigint FROM game_item_instances WHERE lifecycle=1 AND definition_production_key=$1")
            .bind(&evidence.item).fetch_one(&h.pool).await?;
        assert_eq!(remaining, i64::from(evidence.count));
        let consumed: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_quest_callback_consumptions WHERE transition_key=$1",
        )
        .bind(&callback.key)
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(
            consumed, 0,
            "possession keeps the original crest and custody receipt"
        );
    }
    if let Some(reward) = &callback.give {
        let minted: (String, i64) = sqlx::query_as(
            "SELECT i.definition_production_key, i.quantity
             FROM game_quest_reward_sources s
             JOIN game_reward_claim_mint_receipts m ON m.transaction_id = s.mint_transaction_id
             JOIN game_item_instances i USING (item_instance_id)
             WHERE s.transition_key = $1 AND s.cause_ordinal = $2::text::numeric",
        )
        .bind(&callback.key)
        .bind(command.to_string())
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(minted, (reward.item.clone(), i64::from(reward.count)));
    }
    if let Some(achievement) = &callback.achievement {
        assert_eq!(
            sqlx::query_scalar::<_, i64>(
                "SELECT count(*) FROM game_account_achievements WHERE achievement_key=$1"
            )
            .bind(achievement)
            .fetch_one(&h.pool)
            .await?,
            i64::from(!callback.achievement_requires_full_outfit || account_set)
        );
    }
    let yalahari_achievement = match key {
        "l1-yalaharian-sage" => Some("oteryn:achievement/yalahari_of_wisdom"),
        "l1-yalaharian-villain" => Some("oteryn:achievement/yalahari_of_power"),
        _ => None,
    };
    if let Some(expected) = yalahari_achievement {
        let granted: Vec<String> = sqlx::query_scalar(
            "SELECT achievement_key FROM game_account_achievements WHERE achievement_key IN ('oteryn:achievement/yalahari_of_wisdom','oteryn:achievement/yalahari_of_power')",
        )
        .fetch_all(&h.pool)
        .await?;
        assert_eq!(granted, [expected]);
    }
    // Literal transport replay cannot take items or repeat either value grant.
    assert_eq!(
        oteryn_protocol_oteryn::npc_service::decode_npc_intent_result(
            &super::quest_world_callbacks_fixtures::wire(
                owner,
                admitted,
                command,
                7,
                oteryn_protocol_oteryn::npc_service::encode_npc_talk_intent(&NpcTalkIntent {
                    npc_actor: npc,
                    text: callback.keywords[0].clone()
                })
                .map_err(debug)?
            )
            .await?
        )
        .map_err(debug)?,
        NpcIntentDisposition::Ok
    );
    assert_eq!(counts(h).await?, after);
    if name == "qengine-rewards-l1-yalaharian-base-palimuth-villain" {
        assert_eq!(
            super::classic_quests_fixtures::progress(
                owner,
                admitted,
                authority,
                "oteryn:quest-progress/quest/u8_4/in_service_of_yalahar/side_decision",
            )
            .await?,
            2,
            "Palimuth's base reward must preserve the chosen side"
        );
    }
    if let Some(outfit) = &callback.outfit {
        let observation = owner
            .appearance_observation(
                admitted.runtime_actor.ok_or("actor")?,
                admitted.game_session_id,
                vec![],
            )
            .await
            .ok_or("appearance observation")?;
        let option = observation
            .catalogue
            .outfits
            .iter()
            .find(|o| o.key == outfit.outfit)
            .ok_or("earned outfit absent from client catalogue")?;
        assert_eq!(option.permitted_addons & outfit.addons, outfit.addons);
        if key.starts_with("l1-yalaharian-") {
            assert_eq!(
                option.permitted_addons, outfit.addons,
                "Palimuth and Azerus sides must never grant each other's addon"
            );
        }
        let bytes = observation.catalogue.encode().map_err(debug)?;
        assert_eq!(
            oteryn_protocol_oteryn::appearance::Catalogue::decode(&bytes).map_err(debug)?,
            observation.catalogue
        );
        let expected_look = match key {
            "pirate-sabre" => 151,
            "knight-sword" => 139,
            "l1-warmaster-crest" | "l1-warmaster-tribal" => 336,
            "l1-wayfarer-cape" | "l1-wayfarer-hat" => 366,
            "l1-yalaharian-sage"
            | "l1-yalaharian-villain"
            | "l1-yalaharian-base-palimuth"
            | "l1-yalaharian-base-yalahari" => 324,
            _ => 464,
        };
        assert_eq!(
            option.look_type, expected_look,
            "the durable creation sex selects its donor look"
        );
        // A client can select the earned choice through its normal command, and
        // the appearance owner then publishes that exact look and addon mask.
        let change = oteryn_protocol_oteryn::appearance::Change {
            context: observation.catalogue.context,
            expected_root_revision: observation.catalogue.root_revision,
            prior: observation.catalogue.selected.clone(),
            selection: oteryn_protocol_oteryn::appearance::Selection {
                outfit_key: outfit.outfit.clone(),
                colours: [0; 4],
                addons: outfit.addons,
                mount_key: None,
            },
            content_revision: owner
                .appearance_context()
                .ok_or("cosmetics")?
                .1
                .content_revision()
                .into(),
        };
        let next = admitted.continuity.next_command_id;
        let result = super::quest_world_callbacks_fixtures::wire(
            owner,
            admitted,
            next,
            25,
            change.encode().map_err(debug)?,
        )
        .await?;
        let change_result =
            oteryn_protocol_oteryn::appearance::ChangeResult::decode(&result).map_err(debug)?;
        assert!(
            matches!(
                change_result,
                oteryn_protocol_oteryn::appearance::ChangeResult::Committed(_)
            ),
            "earned outfit selection: {change_result:?}"
        );
        let actor = admitted.runtime_actor.ok_or("actor")?;
        let current = owner
            .appearance_observation(
                actor,
                admitted.game_session_id,
                vec![EntityRef {
                    identity: actor.placement_identity(),
                    generation: actor.actor_local_generation(),
                }],
            )
            .await
            .ok_or("selected look")?;
        assert!(current.bindings.iter().any(|b|matches!(b.look,oteryn_protocol_oteryn::appearance::Look::Outfit {look_type,addons,..} if look_type==expected_look && addons==outfit.addons)));
    }
    // A new command after completion cannot create a second source receipt.
    let next = admitted.continuity.next_command_id;
    let _ = talk(owner, admitted, npc, next, &callback.keywords[0]).await?;
    assert_eq!(counts(h).await?, after);
    if let Some((complement, achievement)) = match key {
        "l1-warmaster-crest" => Some(("l1-warmaster-tribal", "master_of_war")),
        "l1-warmaster-tribal" => Some(("l1-warmaster-crest", "master_of_war")),
        "l1-wayfarer-cape" => Some(("l1-wayfarer-hat", "peazzekeeper")),
        "l1-wayfarer-hat" => Some(("l1-wayfarer-cape", "peazzekeeper")),
        _ => None,
    } {
        let earned = || {
            sqlx::query_scalar::<_, i64>(
                "SELECT count(*) FROM game_account_achievements WHERE achievement_key=$1",
            )
            .bind(format!("oteryn:achievement/{achievement}"))
            .fetch_one(&h.pool)
        };
        if account_set {
            assert_eq!(
                earned().await?,
                1,
                "the other addon was already owned by the account"
            );
            let local_addon = callback
                .storage
                .iter()
                .find(|state| !state.preserve)
                .ok_or("local addon progress")?;
            super::qengine_outfit_stories_fixtures::seed_quest_prerequisites(
                h,
                owner,
                admitted,
                &[(local_addon.track.clone(), local_addon.minimum)],
                151,
            )
            .await?;
            owner
                .refresh_quest_session(admitted.game_session_id, false)
                .await;
            let input = callback.take.first().ok_or("addon hand-in item")?;
            let fence = owner
                .current_quest_fence(admitted.game_session_id)
                .await
                .map_err(|_| "fence")?
                .ok_or("fence")?;
            super::quest_world_callbacks_fixtures::input_item(
                owner,
                fence.item_fence(),
                &oteryn_gameplay_quests::quest::world_callbacks::Offering {
                    position: at,
                    item: input.item.clone(),
                    count: input.count,
                },
                322,
                true,
            )
            .await?;
            let before_retry = counts(h).await?;
            let (duplicate, _, _) = wire_reward(owner, admitted, npc, &callback, false).await?;
            assert_eq!(duplicate, NpcIntentDisposition::Rejected);
            assert_eq!(
                counts(h).await?,
                before_retry,
                "an owned addon cannot charge again"
            );
            assert_eq!(earned().await?, 1);
            return Ok(());
        }
        assert_eq!(
            earned().await?,
            0,
            "a single addon does not complete the outfit"
        );
        let complement = oteryn_gameplay_quests::quest::reward_callbacks::load()?
            .into_iter()
            .find(|callback| callback.key.ends_with(complement))
            .ok_or("complementary addon")?;
        if key.starts_with("l1-wayfarer-") {
            let (refused, _, _) = wire_reward(owner, admitted, npc, &complement, false).await?;
            assert_eq!(refused, NpcIntentDisposition::Rejected);
            assert_eq!(
                counts(h).await?,
                after,
                "the addon still needs its hand-in item"
            );
        }
        let input = complement.take.first().ok_or("complementary trade item")?;
        let fence = owner
            .current_quest_fence(admitted.game_session_id)
            .await
            .map_err(|_| "fence")?
            .ok_or("fence")?;
        super::quest_world_callbacks_fixtures::input_item(
            owner,
            fence.item_fence(),
            &oteryn_gameplay_quests::quest::world_callbacks::Offering {
                position: at,
                item: input.item.clone(),
                count: input.count,
            },
            320,
            true,
        )
        .await?;
        if key.starts_with("l1-wayfarer-") {
            let premium = owner.premium_coordinator.take();
            let (refused, _, _) = wire_reward(owner, admitted, npc, &complement, false).await?;
            owner.premium_coordinator = premium;
            assert_eq!(refused, NpcIntentDisposition::Rejected);
            assert_eq!(counts(h).await?, after, "the hand-in needs current Premium");
            assert_eq!(earned().await?, 0);
        }
        let (disposition, catalogues, _) = wire_grant(owner, admitted, npc, &complement).await?;
        assert_eq!(disposition, NpcIntentDisposition::Ok);
        assert_eq!(earned().await?, 1, "the second addon completes the outfit");
        let completed = counts(h).await?;
        assert_eq!(completed.0, after.0 + 1);
        assert_eq!(completed.1, after.1 + 1);
        let outfit = callback.outfit.as_ref().ok_or("addon outfit")?;
        assert!(catalogues.iter().any(|catalogue| {
            catalogue
                .outfits
                .iter()
                .any(|option| option.key == outfit.outfit && option.permitted_addons == 3)
        }));
        let command = admitted.continuity.next_command_id;
        let _ = talk(owner, admitted, npc, command, "yes").await?;
        assert_eq!(earned().await?, 1);
        assert_eq!(counts(h).await?, completed);
    }
    if key == "pirate-sabre" {
        // Arrange a prior account entitlement, as when a sibling Character
        // already finished this quest. Progress can still advance without
        // replacing either immutable appearance receipt.
        seed(owner, admitted, &callback, 9001).await?;
        let (disposition, _, _) = wire_grant(owner, admitted, npc, &callback).await?;
        assert_eq!(disposition, NpcIntentDisposition::Ok);
        let retained = counts(h).await?;
        assert_eq!(retained.0, after.0 + 1);
        assert_eq!(retained.3, after.3);
        for s in &callback.storage {
            assert_eq!(
                super::classic_quests_fixtures::progress(owner, admitted, authority, &s.track)
                    .await?,
                s.set
            );
        }
    }
    Ok(())
}

const EROTH_CRYSTAL: Position = Position {
    x: 32592,
    y: 31645,
    floor: -2,
};

async fn eroth_legacy_save(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    authority: &ReconciledCharacterAuthority<'_, '_>,
) -> TestResult {
    let track = "oteryn:quest-progress/quest/u8_1/to_blind_the_enemy/questline";
    for key in [
        "oteryn:quest-callback/elvenbane-mirror-crystal",
        "oteryn:quest-callback/to-blind-the-enemy/mirror",
    ] {
        assert!(
            owner
                .callback_content()
                .iter()
                .any(|callback| callback.key == key)
        );
    }
    super::qengine_outfit_stories_fixtures::seed_quest_prerequisites(
        h,
        owner,
        admitted,
        &[(track.into(), 1)],
        0xa5,
    )
    .await?;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(debug)?
        .ok_or("Eroth item fence")?;
    super::quest_world_callbacks_fixtures::input_item(
        owner,
        fence.item_fence(),
        &oteryn_gameplay_quests::quest::world_callbacks::Offering {
            position: EROTH_CRYSTAL,
            item: "oteryn:item.tibia.i3463".into(),
            count: 1,
        },
        7040,
        true,
    )
    .await?;
    eroth_crystal(owner, admitted, h, authority, track).await?;
    assert_eq!(
        super::classic_quests_fixtures::progress(
            owner,
            admitted,
            authority,
            "oteryn:quest-progress/to-blind-the-enemy/mission",
        )
        .await?,
        0,
        "the legacy crystal does not advance the authored mission"
    );
    Ok(())
}

async fn eroth_crystal(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    track: &str,
) -> TestResult {
    use crate::map::view::MapFacts as _;

    assert_eq!(questl2_journeys::quantity(h, 3463).await?, 1);
    admitted.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(
            owner.offered_capabilities(),
            &[3, 4, 6, 11, 15, 18],
        )
        .ok_or("mirror USE capabilities")?;
    assert_eq!(
        super::tibia_tales_fixtures::use_tool_at(owner, admitted, EROTH_CRYSTAL, 2, 3463).await?,
        oteryn_protocol_oteryn::world_object::UseDisposition::Committed,
    );
    assert_eq!(questl2_journeys::quantity(h, 3463).await?, 0);
    assert_eq!(
        super::classic_quests_fixtures::progress(owner, admitted, authority, track).await?,
        2,
    );
    let map = owner.bundle_map().ok_or("Elvenbane map")?;
    let key = oteryn_world_bundle::bundle::placement_key(
        EROTH_CRYSTAL.floor,
        EROTH_CRYSTAL.x,
        EROTH_CRYSTAL.y,
        2,
    )
    .ok_or("crystal placement")?;
    assert!(map.facts.base_hidden(key));
    let reset = map
        .facts
        .next_movement_decay_time()
        .ok_or("crystal reset")?;
    assert_eq!(map.facts.expire_movement_items(reset - 1), 0);
    assert_eq!(map.facts.expire_movement_items(reset), 1);
    assert!(!map.facts.base_hidden(key));
    Ok(())
}

// Arrange an entitlement written by the accepted pre-callback owner, then use
// the real client appearance command. No new reward grant is used in this case.
async fn legacy_decaying(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    use oteryn_protocol_oteryn::appearance::{Change, ChangeResult, Selection};
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|_| "fence")?
        .ok_or("fence")?;
    let account: sqlx::types::Uuid = sqlx::query_scalar(
        "SELECT account_id FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(fence.character_id.as_bytes().as_slice())
    .fetch_one(&h.pool)
    .await?;
    let mut receipt_id = [0x91; 16];
    receipt_id[6] = 0x81;
    let receipt_id = sqlx::types::Uuid::from_bytes(receipt_id);
    let key = "oteryn:appearance-grant/quest/rotten-blood/decaying-defender-base";
    sqlx::query("INSERT INTO game_account_appearance_unlock_receipts(grant_occurrence_id,account_id,unlock_key,content_revision,granting_character_id,source_kind,source_event_id) VALUES($1,$2,$3,'owner-pr2784-decaying-defender-base-v1',encode($4,'hex')::uuid,'quest',$5)")
        .bind(receipt_id).bind(account).bind(key).bind(fence.character_id.as_bytes().as_slice())
        .bind(b"qengine-l1-existing-entitlement".as_slice()).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_account_appearance_unlocks(account_id,unlock_key,grant_occurrence_id) VALUES($1,$2,$3)")
        .bind(account).bind(key).bind(receipt_id).execute(&h.pool).await?;
    let actor = admitted.runtime_actor.ok_or("actor")?;
    owner
        .runtime
        .lock()
        .await
        .bind_attacker_lease(
            actor,
            admitted.game_session_id,
            crate::foundation::CharacterLease::new(
                crate::foundation::CharacterId::decode(fence.character_id.as_bytes())
                    .map_err(debug)?,
                fence.character_lease_generation,
            )
            .map_err(debug)?,
        )
        .map_err(debug)?;
    let mut selected = admitted
        .continuity
        .selected_capabilities
        .as_slice()
        .to_vec();
    selected.extend([3, 6, 25]);
    selected.sort_unstable();
    selected.dedup();
    let offered = crate::gameplay_transport::appearance_change::offer::offered(
        owner.offered_capabilities(),
        owner.appearance_available(),
    );
    admitted.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(&offered, &selected)
            .ok_or("appearance capability")?;
    let observed = owner
        .appearance_observation(actor, admitted.game_session_id, vec![])
        .await
        .ok_or("legacy catalogue")?;
    assert!(
        observed
            .catalogue
            .outfits
            .iter()
            .any(|entry| entry.key == "oteryn:outfit.decaying_defender")
    );
    // A pre-merge NX-5 selection must remain valid under its original key too.
    let outfit = "oteryn:content.outfit.decaying_defender_outfits";
    let option = observed
        .catalogue
        .outfits
        .iter()
        .find(|entry| entry.key == outfit)
        .ok_or("legacy Decaying Defender entitlement is missing from the native catalogue")?;
    assert_eq!((option.look_type, option.permitted_addons), (1663, 0));
    let change = Change {
        context: observed.catalogue.context,
        expected_root_revision: observed.catalogue.root_revision,
        prior: observed.catalogue.selected,
        selection: Selection {
            outfit_key: outfit.into(),
            colours: [0; 4],
            addons: 0,
            mount_key: None,
        },
        content_revision: owner
            .appearance_context()
            .ok_or("cosmetics")?
            .1
            .content_revision()
            .into(),
    };
    let next = admitted.continuity.next_command_id;
    let result = super::quest_world_callbacks_fixtures::wire(
        owner,
        admitted,
        next,
        25,
        change.encode().map_err(debug)?,
    )
    .await?;
    assert!(matches!(
        ChangeResult::decode(&result).map_err(debug)?,
        ChangeResult::Committed(_)
    ));
    let retained: sqlx::types::Uuid = sqlx::query_scalar("SELECT grant_occurrence_id FROM game_account_appearance_unlocks WHERE account_id=$1 AND unlock_key=$2")
        .bind(account).bind(key).fetch_one(&h.pool).await?;
    assert_eq!(
        retained, receipt_id,
        "selection preserves the original immutable grant receipt"
    );
    Ok(())
}

#[path = "qengine_rewards/questl2_djinn_journeys.rs"]
mod questl2_djinn_journeys;

#[path = "qengine_rewards/questl2_journeys.rs"]
pub(super) mod questl2_journeys;

#[path = "qengine_rewards/m39_any_topic.rs"]
pub(super) mod m39_any_topic;

#[path = "qengine_rewards/questl2_passages.rs"]
pub(super) mod questl2_passages;

async fn forbidden_fruit(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    use super::qengine_voucher_stories_fixtures::{mint, quantity, use_native};
    use crate::gameplay_transport::capabilities::SelectedCapabilities;
    use oteryn_protocol_oteryn::item_view::CAPABILITY_ITEM_VIEW_MOVE_V1;
    use oteryn_protocol_oteryn::world_object::{CAPABILITY_ITEM_USE_V1, UseDisposition};
    use oteryn_protocol_oteryn::world_spatial_entities::CAPABILITY_WORLD_SPATIAL_ENTITIES;

    const FRUIT: u16 = 24966;
    let required = [
        CAPABILITY_ITEM_VIEW_MOVE_V1,
        CAPABILITY_WORLD_SPATIAL_ENTITIES,
        CAPABILITY_ITEM_USE_V1,
    ];
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &required)
            .ok_or("carried item view and USE capabilities")?;
    assert_eq!(
        admitted.continuity.selected_capabilities.as_slice(),
        required
    );
    let mut ordinal = 99300;
    for _ in 0..2 {
        mint(owner, admitted, FRUIT, 1, &mut ordinal).await?;
    }
    use_native(owner, admitted, FRUIT, UseDisposition::Committed).await?;
    assert_eq!(
        quantity(h, FRUIT).await?,
        1,
        "exact replay consumes nothing"
    );
    use_native(owner, admitted, FRUIT, UseDisposition::Rejected).await?;
    assert_eq!(quantity(h, FRUIT).await?, 1, "a second fruit is preserved");
    let grants: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_account_achievement_grant_requests \
         JOIN game_account_achievements USING (account_id, achievement_key) \
         WHERE achievement_key = 'oteryn:achievement/forbidden_fruit'",
    )
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(grants, 1);
    let eaten: i64 = sqlx::query_scalar(
        "SELECT value FROM game_character_quest_tracks \
         WHERE track_key = 'oteryn:quest-progress/crystalserver/quest/u11_02/forgotten_knowledge/forbidden_fruit'",
    )
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(eaten, 1);
    Ok(())
}

async fn q115_ancient_aucar(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    h: &Harness,
    name: &str,
) -> TestResult {
    use crate::durability::character_equipment::{EquipmentSnapshot, EquippedItem};
    use crate::durability::item_mint::TypedDefinitionRef;
    use crate::foundation::{CharacterId, CharacterLease};
    use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
    use sqlx::types::Uuid;

    let session = admitted.game_session_id;
    let actor = admitted.runtime_actor.ok_or("combat actor")?;
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(|_| "fence")?
        .ok_or("session")?;
    let character = Uuid::from_bytes(*fence.character_id.as_bytes());
    let native = owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
        .ok_or("native")?;
    let catalogue = owner.quest_catalogue.as_ref().ok_or("quest catalogue")?;
    let addon = if name.ends_with("-mitmah") { 2 } else { 1 };
    let transition =
        format!("oteryn:quest-transition/native-kills/m01c-ancient-aucar-addon{addon}");
    let counter = oteryn_gameplay_quests::quest::native_kills::counter_for(catalogue, &transition)
        .ok_or("counter")?;
    let reward = counter.outfit_reward.ok_or("reward")?;
    let grant = reward.outfit.grant_key(addon);
    let mut equipment = EquipmentSnapshot {
        character: *character.as_bytes(),
        content_digest: native.source_digest(),
        character_revision: fence.expected_character_revision.get(),
        revision: 1,
        combat_mode: None,
        items: Vec::new(),
    };
    let stale = name.ends_with("-stale");
    if !name.ends_with("-unequipped") && !reward.consume_equipped.is_empty() {
        // Seed ordinary durable custody; the kill, consumption and grant use real owners.
        let world = Uuid::from_bytes(*fence.runtime_scope.world_id().as_bytes());
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        let revision: String = sqlx::query_scalar("INSERT INTO game_character_equipment_state(character_id,revision)
            VALUES($1,1) ON CONFLICT(character_id) DO UPDATE SET revision=game_character_equipment_state.revision
            RETURNING revision::text").bind(character).fetch_one(&mut *tx).await?;
        equipment.revision = revision.parse()?;
        for input in &reward.consume_equipped {
            let item: Uuid = sqlx::query_scalar("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id)
                VALUES(game_character_uuid_v7(),$1,'Item',$2,'definition-r1',1,1,game_character_uuid_v7()) RETURNING item_instance_id")
                .bind(world).bind(&input.item).fetch_one(&mut *tx).await?;
            sqlx::query("INSERT INTO game_character_equipment_slots(character_id,slot,item_instance_id,world_id,placed_transaction_id)
                VALUES($1,$2,$3,$4,game_character_uuid_v7())")
                .bind(character).bind(i16::from(input.slot)).bind(item).bind(world).execute(&mut *tx).await?;
            equipment.items.push(EquippedItem {
                tier: 0,
                slot: input.slot,
                item_instance_id: *item.as_bytes(),
                definition: TypedDefinitionRef {
                    family: "Item".into(),
                    production_key: input.item.clone(),
                    revision_ref: "definition-r1".into(),
                },
                quantity: 1,
                state_revision: 1,
                wear: None,
            });
        }
        tx.commit().await?;
    }
    {
        let mut runtime = owner.runtime.lock().await;
        runtime
            .bind_attacker_lease(
                actor,
                session,
                CharacterLease::new(
                    CharacterId::decode(fence.character_id.as_bytes()).map_err(debug)?,
                    fence.character_lease_generation,
                )
                .map_err(debug)?,
            )
            .map_err(debug)?;
        native
            .install_companion_policies(&mut runtime)
            .map_err(debug)?;
        let attack = owner.states.attack.lock().await;
        attack
            .kills()
            .1
            .lock()
            .map_err(|_| "capture cache")?
            .install_equipment(&runtime, actor, session, equipment);
    }
    use super::qengine_kill_stories_fixtures::{drain_deaths, queue_death};
    let target = queue_death(owner, admitted, counter.creature, 60_321).await?;
    if stale {
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        sqlx::query(
            "UPDATE game_character_equipment_state SET revision=revision+1 WHERE character_id=$1",
        )
        .bind(character)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
    }
    drain_deaths(owner, admitted, &[target]).await?;
    let (grants, consumed, deaths): (i64, i64, i64) = sqlx::query_as(
        "SELECT
           (SELECT count(*) FROM game_account_appearance_unlock_receipts WHERE granting_character_id=$1 AND unlock_key=$2),
           (SELECT count(*) FROM game_quest_callback_consumptions WHERE character_id=$1 AND transition_key=$3),
           (SELECT count(*) FROM game_character_quest_receipts WHERE character_id=$1 AND transition_key=$3 AND cause_kind='creature_death')",
    ).bind(character).bind(grant).bind(transition).fetch_one(&h.pool).await?;
    if stale || name.ends_with("-unequipped") {
        assert_eq!((grants, consumed, deaths), (0, 0, 0));
    } else {
        assert_eq!(
            (grants, consumed, deaths),
            (1, i64::try_from(reward.consume_equipped.len())?, 1)
        );
    }
    Ok(())
}
