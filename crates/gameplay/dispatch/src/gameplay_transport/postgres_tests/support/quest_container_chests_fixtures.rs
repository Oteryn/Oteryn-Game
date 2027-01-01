use super::fixture::{Harness, debug, id, run};

use super::quest_callbacks_fixtures::{source_world, wire_use_targets, wire_uses};

use super::{Dependencies, TestResult, prepare_current_session};

use crate::content::channel_content_pin::ChannelContentPin;

use crate::durability::item_mint::TypedDefinitionRef;

use crate::durability::reward_claim_mint::RewardClaimMintRequest;

use crate::foundation::{ChannelRuntimeV1, CommandId, CommandRef, MovementLocalPosition};

use crate::gameplay_transport::connection::{
    FirstEntryOutcome, FreshAdmissionAuthority, UseCommand,
};

use crate::gameplay_transport::item_ref_admission::{NativeItemWeights, generation_item_facts};

use oteryn_gameplay_quests::quest::QuestStateCatalogue;
use oteryn_protocol_oteryn::CommandStatus;
use std::sync::Arc;

use oteryn_protocol_oteryn::world_object::{UseDisposition, WorldObjectTarget};

/// Pythius must be defeated before his chest opens; the full journey earns the track.
/// The quest is Premium (the-hidden-city-of-beregar.json, `admission`).
pub(super) const FIREWALKER_CLAIM: &str =
    "oteryn:reward-claim.quest.u8_4.the_hidden_city_of_beregar.firewalker_boots";
/// The authored World callback owns that chest, so its mint is claimed under this key.
const FIREWALKER_CALLBACK: &str = "oteryn:quest-callback/beregar/firewalker-boots";
const PYTHIUS_DEFEATED: &str =
    "oteryn:quest-progress/quest/u8_4/the_hidden_city_of_beregar/pythius_defeated";

#[path = "quest_container_chests/forgemaster.rs"]
pub(super) mod forgemaster;

pub(super) use forgemaster::AccessPolicy as ForgemasterAccessPolicy;

/// The Channel keeps a session's command stream across transports. A fresh test owner has
/// none, so a session that already ran commands gets its stream back, with each earlier
/// command terminal. The next command has no record here: only durable truth can replay it.
fn continue_command_stream(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: &super::AdmittedSession,
) -> TestResult {
    use crate::gameplay_transport::session_ingress::{CommandAction, SessionCommandStream};

    let next = admitted.continuity.next_command_id;
    if next == 1 {
        return Ok(());
    }
    let generation = admitted.continuity.connection_generation;
    let mut opened = *admitted;
    opened.continuity.next_command_id = 1;
    let mut stream = SessionCommandStream::open(Some(&owner.states.command_ingress), &opened)
        .ok_or("continued command stream")?;
    for command in 1..next {
        // The last earlier result carries the session's current server sequence.
        let sequence = admitted
            .continuity
            .server_sequence
            .checked_sub(next - 1 - command)
            .filter(|sequence| *sequence > 0)
            .ok_or("earlier result sequence")?;
        assert!(matches!(
            stream.begin(command, generation, sequence - 1, false),
            Ok(CommandAction::Execute)
        ));
        let result = oteryn_protocol_oteryn::encode_command_result(
            generation,
            sequence,
            command,
            CommandStatus::Accepted,
            &[],
        )
        .map_err(debug)?;
        stream
            .terminalize(command, &result)
            .ok_or("earlier terminal result")?;
    }
    drop(stream);
    assert!(owner.states.command_ingress.resumable(admitted));
    Ok(())
}

async fn assert_qa_lantern_uses(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    deps: &Dependencies,
    pool: &sqlx::PgPool,
    mut admitted: super::AdmittedSession,
    mut item: [u8; 16],
) -> TestResult {
    use oteryn_protocol_oteryn::world_object::{UseIntent, UseTarget, encode_item_use_intent};

    super::track(owner, deps)?;
    admitted.runtime_actor = Some(deps.actor);
    admitted.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(
            owner.offered_capabilities(),
            &[4, 6, 11, 15, 18],
        )
        .ok_or("lantern capabilities")?;
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::Item(std::num::NonZeroU64::MIN),
        use_with: None,
        use_with_map_item: None,
        use_with_position: None,
    })
    .map_err(debug)?;
    let index = owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
        .and_then(|native| native.item_index())
        .ok_or("native item index")?;
    for (from, to) in [
        ("oteryn:item.tibia.i23738", "oteryn:item.tibia.i23734"),
        ("oteryn:item.tibia.i23734", "oteryn:item.tibia.i23738"),
    ] {
        super::m44_source_lifecycle_fixtures::wait_for_world_action(owner, &admitted).await?;
        let reference = index
            .definition_ref("Item", from, "definition-r1")
            .ok_or("lantern definition")?;
        let (next, disposition, _) = super::item_craft_fixtures::exchange(
            owner,
            admitted,
            admitted.continuity.next_command_id,
            &payload,
            Some(reference),
        )
        .await?;
        assert_eq!(disposition, UseDisposition::Committed, "{from} -> {to}");
        // A carried lantern USE consumes the selected instance and mints its successor.
        let rows: Vec<(Vec<u8>, String, i64)> = sqlx::query_as(
            "SELECT uuid_send(i.item_instance_id), i.definition_production_key, i.quantity
             FROM game_item_consume_transform_records r
             JOIN game_item_instances source ON source.item_instance_id = r.source_item_instance_id
             JOIN game_item_instances i ON i.minted_transaction_id = r.transaction_id
             JOIN game_item_container_entries e ON e.item_instance_id = i.item_instance_id
             WHERE r.source_item_instance_id = encode($1,'hex')::uuid
               AND r.game_session_id = encode($2,'hex')::uuid AND r.command_id = $3::text::numeric
               AND source.definition_production_key = $4 AND source.quantity = 0 AND source.lifecycle = 2
               AND i.lifecycle = 1 AND e.character_id = r.character_id
               AND e.parent_item_instance_id = r.parent_item_instance_id",
        )
        .bind(item.as_slice())
        .bind(admitted.game_session_id.as_bytes().as_slice())
        .bind(admitted.continuity.next_command_id.to_string())
        .bind(from)
        .fetch_all(pool)
        .await?;
        let [(successor, key, count)] = rows.as_slice() else {
            return Err("expected one carried successor of the exact lantern USE".into());
        };
        assert_eq!(
            (key.as_str(), *count),
            (to, 1),
            "minted lantern {from} -> {to}"
        );
        item = successor.as_slice().try_into()?;
        admitted = next;
    }
    Ok(())
}

#[derive(Clone, Copy)]
pub(super) enum Case {
    TreasureOccurrence,
    Authored,
    Bear,
    Key,
    Choice,
    ChoiceDoor,
    ChoiceCaptured,
    Text,
    RootText,
    CrystalKey,
    FullCharge,
    Full,
    FullNoCollectRetry,
    Forgemaster,
    ForgemasterChoices { policy: ForgemasterAccessPolicy },
    MinimumCapacity,
    Weight,
    DemonBoots,
    DemonHelmet,
    DemonShield,
    Catalogue,
}

pub(super) fn execute(case: Case, marker: &'static str) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let started = std::time::Instant::now();
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(move || scenario(case).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "reward container scenario panicked")??;
    println!("{marker} POSTGRES_CASE_COMPLETED {:?}", started.elapsed());
    Ok(())
}

fn definition(key: &str) -> TypedDefinitionRef {
    TypedDefinitionRef {
        family: "Item".into(),
        production_key: key.into(),
        revision_ref: "definition-r1".into(),
    }
}

fn scenario(case: Case) -> TestResult {
    scenario_case(case, None, None, None, false, None)
}

pub(super) struct CatalogueBatch<'a> {
    pub(super) template: &'a super::fixture::MigratedDatabaseTemplate,
    pub(super) quests: Arc<QuestStateCatalogue>,
    pub(super) pinned_world: Option<&'a crate::map::boot::BundleWorld>,
    pub(super) use_classic_regions: bool,
}

pub(super) fn embedded_catalogue() -> TestResult<Arc<QuestStateCatalogue>> {
    let loaded = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
        .map_err(debug)?;
    Ok(Arc::new(loaded.catalogue().clone()))
}

pub(super) fn catalogue_scenario(
    chest: &super::quest_catalogue_chests_fixtures::CatalogueChest,
    activation: &super::quest_catalogue_chests_fixtures::CatalogueActivation,
) -> TestResult {
    scenario_case(
        Case::Catalogue,
        Some(chest),
        Some(activation),
        None,
        false,
        None,
    )
}

pub(super) fn check_minimum_capacity(
    chest: &super::quest_catalogue_chests_fixtures::CatalogueChest,
    activation: &super::quest_catalogue_chests_fixtures::CatalogueActivation,
    world: &crate::map::boot::BundleWorld,
) -> TestResult {
    scenario_case(
        Case::MinimumCapacity,
        Some(chest),
        Some(activation),
        None,
        false,
        Some(world),
    )
}

pub(super) fn catalogue_scenario_on_retained_map(
    chest: &super::quest_catalogue_chests_fixtures::CatalogueChest,
    activation: &super::quest_catalogue_chests_fixtures::CatalogueActivation,
    world: &crate::map::boot::BundleWorld,
) -> TestResult {
    scenario_case(
        Case::Catalogue,
        Some(chest),
        Some(activation),
        None,
        false,
        Some(world),
    )
}

pub(super) fn catalogue_scenario_in_batch(
    chest: &super::quest_catalogue_chests_fixtures::CatalogueChest,
    activation: &super::quest_catalogue_chests_fixtures::CatalogueActivation,
    batch: &CatalogueBatch,
    committed: bool,
) -> TestResult {
    scenario_case(
        Case::Catalogue,
        Some(chest),
        Some(activation),
        Some(batch),
        committed,
        None,
    )
}

type NativeRegion = (&'static [u8], (u8, u16, u16));

fn restored_classic_region(unique: u16) -> Option<NativeRegion> {
    macro_rules! region {
        ($z:literal, $x:literal, $y:literal, $name:literal) => {
            Some((
                include_bytes!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../../../content/world/placements/",
                    $name
                )),
                ($z, $x, $y),
            ))
        };
    }
    match unique {
        6168 => region!(7, 128, 125, "region-z07-x128-y125.b3"),
        6219 => region!(9, 125, 121, "region-z09-x125-y121.b3"),
        5014 => region!(9, 125, 125, "region-z09-x125-y125.b3"),
        6146..=6148 => region!(9, 127, 124, "region-z09-x127-y124.b3"),
        6183 => region!(10, 129, 126, "region-z10-x129-y126.b3"),
        6162 | 6163 => region!(11, 125, 125, "region-z11-x125-y125.b3"),
        6192 => region!(11, 128, 127, "region-z11-x128-y127.b3"),
        5026 | 6120 | 6121 => region!(12, 125, 125, "region-z12-x125-y125.b3"),
        6080..=6082 => region!(14, 127, 125, "region-z14-x127-y125.b3"),
        5009 => region!(15, 126, 125, "region-z15-x126-y125.b3"),
        5016 => region!(15, 127, 125, "region-z15-x127-y125.b3"),
        _ => None,
    }
}

fn scenario_case(
    case: Case,
    catalogue: Option<&super::quest_catalogue_chests_fixtures::CatalogueChest>,
    activation: Option<&super::quest_catalogue_chests_fixtures::CatalogueActivation>,
    batch: Option<&CatalogueBatch>,
    committed: bool,
    retained: Option<&crate::map::boot::BundleWorld>,
) -> TestResult {
    let (claim, chest, unique, root_key, expected) = match case {
        Case::Catalogue | Case::MinimumCapacity => {
            let chest = catalogue.ok_or("catalogue chest")?;
            (
                chest.claim.as_str(),
                chest.position,
                chest.unique,
                chest.root.as_str(),
                chest
                    .contents
                    .iter()
                    .map(|(key, count, number)| (key.as_str(), *count, *number))
                    .collect(),
            )
        }
        Case::ForgemasterChoices { .. } => (
            forgemaster::CLAIM,
            if matches!(
                case,
                Case::ForgemasterChoices {
                    policy: forgemaster::AccessPolicy::Verified
                }
            ) {
                forgemaster::SERVED_CHEST
            } else {
                forgemaster::CHEST
            },
            57244,
            "oteryn:item.tibia.i49530",
            vec![],
        ),
        Case::Authored | Case::Forgemaster => (
            "oteryn:reward-claim.quest.u6_4.demon_helmet.rewards.steel_boots",
            (33313, 31574, -15),
            if matches!(case, Case::Forgemaster) {
                57237
            } else {
                0
            },
            "oteryn:item.tibia.i3554",
            vec![],
        ),
        Case::DemonBoots => (
            "oteryn:reward-claim.quest.u6_4.demon_helmet.rewards.steel_boots",
            (33313, 31574, -15),
            6029,
            "oteryn:item.tibia.i3554",
            vec![],
        ),
        Case::DemonHelmet => (
            "oteryn:reward-claim.quest.u6_4.demon_helmet.rewards.demon_helmet",
            (33313, 31575, -15),
            6030,
            "oteryn:item.tibia.i3387",
            vec![],
        ),
        Case::DemonShield => (
            "oteryn:reward-claim.quest.u6_4.demon_helmet.rewards.demon_shield",
            (33313, 31576, -15),
            6031,
            "oteryn:item.tibia.i3420",
            vec![],
        ),
        Case::RootText => (
            "oteryn:reward-claim.kv.powerbolt2",
            (32814, 32281, -8),
            6112,
            "oteryn:item.tibia.i2821",
            vec![],
        ),
        Case::CrystalKey => (
            "oteryn:reward-claim.quest.key.id3002",
            (32802, 31576, -7),
            6093,
            "oteryn:item.tibia.i2969",
            vec![],
        ),
        Case::FullCharge => (
            "oteryn:reward-claim.kv.madmageroom3",
            (32572, 32195, -14),
            6082,
            "oteryn:item.tibia.i3081",
            vec![],
        ),
        Case::Key => (
            "oteryn:reward-claim.quest.u6_1.emperors_cookies.rewards.cookies",
            (32648, 31905, -3),
            5004,
            "oteryn:item.tibia.i2853",
            vec![
                ("oteryn:item.tibia.i2970", 1_i64, 3801_i32),
                ("oteryn:item.tibia.i3598", 27, 0),
            ],
        ),
        Case::Choice | Case::ChoiceDoor | Case::ChoiceCaptured => (
            "oteryn:reward-claim.quest.u7_24.the_annihilator.reward",
            (33233, 31656, -13),
            6088,
            "oteryn:item.tibia.i2856",
            vec![("oteryn:item.tibia.i3213", 1, 0)],
        ),
        Case::Text => (
            "oteryn:reward-claim.quest.u7_9.dreamers_challenge.bplong_sword",
            (32860, 32249, -9),
            6195,
            "oteryn:item.tibia.i2854",
            vec![
                ("oteryn:item.tibia.i2816", 1, 0),
                ("oteryn:item.tibia.i3285", 1, 0),
                ("oteryn:item.tibia.i3352", 1, 0),
                ("oteryn:item.tibia.i3558", 1, 0),
            ],
        ),
        _ => (
            "oteryn:reward-claim.kv.bear_chest1",
            (32146, 32097, -11),
            6114,
            "oteryn:item.tibia.i2853",
            vec![
                ("oteryn:item.tibia.i3447", 12, 0),
                ("oteryn:item.tibia.i3031", 40, 0),
            ],
        ),
    };
    let mut phase = super::quest_catalogue_chests_fixtures::profile_phases(claim);
    run(async |admin| {
        let harness = if let Some(batch) = batch {
            Harness::create_from_template(admin, "quest_container", batch.template).await?
        } else {
            Harness::create_with_admission_seed(admin, "quest_container", false, false).await?
        };
        phase("database_create");
        prepare_current_session(&harness).await?;
        if catalogue.is_some_and(|chest| chest.unique == 0) {
            eprintln!(
                "POSTGRES_CASE_STARTED native-source-alias after PostgreSQL fixture initialization"
            );
        }
        if matches!(case, Case::Authored) {
            eprintln!("QUESTPC8_AUTHORED_PLACEMENT POSTGRES_CONNECTED");
        }
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        if matches!(case, Case::ChoiceDoor) {
            let version: String = sqlx::query_scalar("SHOW server_version_num")
                .fetch_one(&harness.pool)
                .await?;
            println!("ANNIHILATOR_REWARD_DOOR POSTGRES_CASE_OBSERVED server_version_num={version}");
            assert!(
                oteryn_gameplay_quests::quest::world_callbacks::load()?
                    .iter()
                    .any(|row| row.key == "oteryn:quest-callback/annihilator-reward-door"),
                "source reward door callback missing"
            );
        }
        let captured_choices = if matches!(case, Case::ChoiceCaptured) {
            let version: String = sqlx::query_scalar("SHOW server_version_num")
                .fetch_one(&harness.pool)
                .await?;
            println!(
                "ANNIHILATOR_CAPTURED_CHESTS POSTGRES_CASE_OBSERVED server_version_num={version}"
            );
            Some(super::annihilator_door::captured_chest_selectors()?)
        } else {
            None
        };
        phase("session_prepare");
        let production_forgemaster = matches!(
            case,
            Case::ForgemasterChoices {
                policy: forgemaster::AccessPolicy::Verified
            }
        );
        let mut deps = Dependencies::new()?;
        phase("dependencies");
        let owned_activation;
        let (controller, activated_pin) = if let Some(activation) = activation {
            activation
        } else {
            owned_activation =
                super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                    deps.admitted.world_id,
                    "content-1",
                )?;
            &owned_activation
        };
        let generation = controller.active().ok_or("active generation")?;
        let native = generation.native_gameplay().ok_or("native")?;
        let pinned_completion_chest = catalogue.is_some_and(|chest| {
            super::qc_pinned_world::COMPLETION_CHEST_UIDS.contains(&chest.unique)
        });
        let classic_region = batch
            .filter(|batch| batch.use_classic_regions)
            .and(catalogue)
            .and_then(|case| restored_classic_region(case.unique));
        let grease_shelf = unique == 6290;
        let strong_potions = claim == super::strong_potions_quest_journey_fixtures::CLAIM;
        let start = if let Some(world) = retained {
            (world.start().x, world.start().y)
        } else if grease_shelf {
            (chest.0, chest.1 + 1)
        } else if classic_region.is_some() {
            match unique {
                5009 | 5014 | 6146..=6148 | 6080..=6082 | 6219 => (chest.0, chest.1 + 1),
                5026 | 6120 | 6121 => (chest.0, chest.1 - 1),
                6183 => (chest.0 + 1, chest.1 - 1),
                6192 => (chest.0, chest.1),
                _ => (chest.0 - 1, chest.1),
            }
        } else if committed {
            match unique {
                6038 | 6113 | 6155 | 6196 => (chest.0, chest.1 + 1),
                5008 | 6171 | 6176 | 6178 => (chest.0 + 1, chest.1),
                6299 | 6300 | 6308 => (chest.0, chest.1 + 1),
                _ => (chest.0 - 1, chest.1),
            }
        } else {
            (
                chest.0 - u16::from(!matches!(case, Case::ChoiceDoor)),
                chest.1,
            )
        };
        let use_source_start = committed
            || classic_region.is_some()
            || grease_shelf
            || retained.is_some()
            || strong_potions;
        let pinned_source = pinned_completion_chest || use_source_start;
        let corrected_reward = committed && matches!(unique, 6196 | 6202 | 6310);
        // The Ornamented Shield chest needs an enterable neighbor selected after boot.
        let choose_approach_after_boot = corrected_reward || committed && unique == 6062;
        let world = if let Some(world) = retained {
            world.fresh_channel_for_test()?
        } else if strong_potions {
            super::strong_potions_quest_journey_fixtures::source_world(native)?
        } else if grease_shelf {
            let source = crate::map::overlay::TilePos {
                x: chest.0,
                y: chest.1,
                floor: chest.2,
            };
            let south = crate::map::overlay::TilePos {
                y: start.1,
                ..source
            };
            super::source_world_crop::world(source, south, south, native)?
        } else if choose_approach_after_boot {
            super::qc_pinned_world::world_near(native, &[(chest.0, chest.1)])?
        } else if committed && classic_region.is_none() {
            use oteryn_gameplay_quests::quest::world_callbacks::Position;
            let floor = chest.2;
            super::qc_pinned_world::crop(
                native,
                Position {
                    x: start.0,
                    y: start.1,
                    floor,
                },
                &[Position {
                    x: chest.0,
                    y: chest.1,
                    floor,
                }],
            )?
        } else if pinned_completion_chest {
            match batch.and_then(|batch| batch.pinned_world) {
                Some(pinned_world) => pinned_world.fresh_channel_for_test()?,
                None => super::qc_pinned_world::world(native)?,
            }
        } else if let Some((bytes, region)) = classic_region {
            use super::l6_world_pickups_fixtures::{NativeCrop, native_crop};
            native_crop(
                native,
                NativeCrop {
                    bytes,
                    region,
                    bounds: (
                        chest.0.min(start.0),
                        chest.1.min(start.1),
                        chest.0.max(start.0) + 1,
                        chest.1.max(start.1) + 1,
                    ),
                    start,
                    expected: Vec::new(),
                },
            )?
        } else if matches!(case, Case::Choice | Case::ChoiceDoor | Case::ChoiceCaptured) {
            super::quest_callbacks_fixtures::source_world_choices_with_door(
                chest,
                captured_choices.as_deref().unwrap_or(&[
                    (33227, 6085),
                    (33229, 6086),
                    (33231, 6087),
                    (33233, 6088),
                ]),
                2472,
                matches!(case, Case::ChoiceDoor).then_some(native),
            )?
        } else if production_forgemaster {
            forgemaster::production_chests(native)?
        } else if matches!(case, Case::ForgemasterChoices { .. }) {
            super::quest_callbacks_fixtures::source_world_choices(
                chest,
                &forgemaster::selectors().collect::<Vec<_>>(),
                2472,
            )?
        } else if let Some(chest) = catalogue {
            super::quest_catalogue_chests_fixtures::catalogue_source_world(chest)?
        } else {
            let appearance = if let Some(chest) = catalogue {
                chest.appearance
            } else {
                match case {
                    Case::Text | Case::RootText => 4240,
                    Case::CrystalKey => 2474,
                    _ => 2472,
                }
            };
            source_world(chest, unique, appearance, 0)?
        };
        let start_floor = if strong_potions {
            world.start().floor
        } else {
            chest.2
        };
        let start = if strong_potions {
            (world.start().x, world.start().y)
        } else if corrected_reward && unique == 6196 {
            // The loose book blocks boot on this approach, but its ground is walkable.
            assert!(
                world
                    .base()
                    .tile(start.0, start.1, chest.2)
                    .is_some_and(|tile| tile.walkable())
            );
            start
        } else if choose_approach_after_boot {
            // Boot uses the published entry. Stage USE at an enterable neighbor.
            let at = [
                (-1, 0),
                (0, 1),
                (1, 0),
                (0, -1),
                (-1, 1),
                (1, 1),
                (-1, -1),
                (1, -1),
            ]
            .into_iter()
            .map(|(dx, dy)| crate::map::overlay::TilePos {
                x: chest.0.saturating_add_signed(dx),
                y: chest.1.saturating_add_signed(dy),
                floor: chest.2,
            })
            .find(|at| world.enterable(*at))
            .ok_or("no enterable chest approach")?;
            (at.x, at.y)
        } else {
            start
        };
        let mut authored_shard = None;
        let report = if production_forgemaster {
            crate::content::world_reward_claims::bind_embedded_reward_claims(
                world.base().as_ref(),
                &|item| {
                    native
                        .item_policy(item.key().as_str(), item.revision().as_str())
                        .is_some_and(|policy| policy.record().admission.materializable)
                },
            )?
        } else if matches!(case, Case::ForgemasterChoices { .. }) {
            let shard = forgemaster::claim_shard();
            let report = crate::content::world_reward_claims::bind_reward_claims(
                world.base().as_ref(),
                &[&shard],
                &|_| true,
            )?;
            authored_shard = Some(shard);
            report
        } else if matches!(case, Case::Authored | Case::Forgemaster) {
            // Exercise an authored selector on a real map without borrowing a source UID.
            let mut definition = None;
            for shard in crate::content::world_reward_claims::REWARD_CLAIM_SHARDS {
                let shard: serde_json::Value = serde_json::from_str(shard)?;
                for row in shard["records"].as_array().ok_or("records")? {
                    if row["definition"]["identity"]["key"] == claim {
                        definition = Some(row["definition"].clone());
                    }
                }
            }
            let mut definition = definition.ok_or("authored fixture reward")?;
            definition["placements"][0]["source_binding"] = serde_json::json!({
                "project_position": {"x":chest.0,"y":chest.1,"z":-chest.2},
                "native_ordinal":1
            });
            for invalid in 0..7 {
                let mut bad = definition.clone();
                match invalid {
                    0 => bad["placements"][0]["source_binding"]["native_ordinal"] = 0.into(),
                    1 => bad["placements"][0]["source_binding"]["native_ordinal"] = 2.into(),
                    2 => bad["placements"][0]["source_binding"]["native_ordinal"] = 256.into(),
                    3 => bad["placements"][0]["source_binding"]["native_ordinal"] = (-1).into(),
                    4 => {
                        bad["placements"][0]["source_binding"]["legacy_unique_ids"] =
                            serde_json::json!([])
                    }
                    5 => bad["placements"][0]["appearance_tibia_id"] = 2473.into(),
                    _ => {
                        bad["placements"][0]["source_binding"]["project_position"]["x"] =
                            (chest.0 + 1).into()
                    }
                }
                let bad = serde_json::json!({"records":[{"definition":bad}]}).to_string();
                let refused = crate::content::world_reward_claims::bind_reward_claims(
                    world.base().as_ref(),
                    &[&bad],
                    &|_| true,
                )?;
                assert!(
                    refused.served.is_empty(),
                    "invalid authored selector {invalid}"
                );
            }
            let shard = serde_json::json!({"records":[{"definition":definition}]}).to_string();
            let report = crate::content::world_reward_claims::bind_reward_claims(
                world.base().as_ref(),
                &[&shard],
                &|_| true,
            )?;
            authored_shard = Some(shard);
            report
        } else {
            crate::content::world_reward_claims::bind_embedded_reward_claims(
                world.base().as_ref(),
                &|_| true,
            )?
        };
        assert_eq!(
            report.served.iter().any(|row| row.key.as_str() == claim),
            catalogue.is_none_or(|chest| chest.servable),
            "source namespace must match the native World binder"
        );
        phase("world_binding");
        // Quest-coupled source chests need the real catalogue at every owner,
        // including command and cold replay, just as they do at channel boot.
        let embedded_catalogue = match batch {
            Some(batch) => Arc::clone(&batch.quests),
            None => embedded_catalogue()?,
        };
        let quest_catalogue = report
            .served
            .iter()
            .any(|claim| {
                claim
                    .placements
                    .iter()
                    .any(|bound| bound.placement.quest_transition.is_some())
            })
            .then(|| Arc::clone(&embedded_catalogue));
        phase("quest_catalogue");
        let hunter = retained.is_some() && unique == 6191;
        let cells = world
            .movement_cells(if hunter || strong_potions || matches!(case, Case::ChoiceDoor) {
                activated_pin.qualified_room().movement_cells()
            } else {
                deps.room.movement_cells()
            })
            .map_err(debug)?;
        let frame_binding = if pinned_source {
            world.frame_binding_digest(deps.admitted.world_id)
        } else {
            activated_pin.frame_binding().digest()
        };
        let pin = ChannelContentPin::from_activation(
            deps.admitted.world_id,
            1,
            generation.identity().server_artifact_digest(),
            generation.identity().client_artifact_digest(),
            frame_binding,
            world.map_revision_digest(),
            (
                i32::from(if use_source_start {
                    start.0
                } else {
                    chest.0 - 1
                }),
                i32::from(start.1),
                -i16::from(start_floor),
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
            2,
            pin,
        )
        .map_err(debug)?;
        let reservation = runtime
            .reserve_fresh_session(deps.admitted.game_session_id)
            .map_err(debug)?;
        deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .initialize_pinned_test_position(
                deps.actor,
                MovementLocalPosition {
                    x: i32::from(start.0),
                    y: i32::from(start.1),
                    floor: -i16::from(start_floor),
                },
            )
            .map_err(debug)?;
        deps.runtime = tokio::sync::Mutex::new(runtime);
        let current = crate::durability::fresh_admission::FreshAdmissionStore::from_root(
            harness.root.clone(),
        )
        .current_session_at(deps.admitted.game_session_id)
        .await?
        .0;
        deps.runtime
            .lock()
            .await
            .bind_attacker_lease(
                deps.actor,
                deps.admitted.game_session_id,
                current.current_character_lease(),
            )
            .map_err(debug)?;
        let fence = crate::gameplay_transport::item_fence_of(current).ok_or("fence")?;
        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&harness.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
            .bind(id(42).as_slice()).bind(id(43).as_slice())
            .bind(generation.identity().server_artifact_digest().as_slice())
            .bind(generation.identity().client_artifact_digest().as_slice())
            .bind(frame_binding.as_slice()).execute(&harness.pool).await?;
        let weights = NativeItemWeights(native);
        let fresh = super::fresh_fixture::fresh::Source::new(0)?.request()?;
        harness
            .root
            .initialize_admission_equipment(
                &authority,
                &harness.node,
                &fence,
                generation.identity().server_artifact_digest(),
                fresh.operation(),
            )
            .await
            .map_err(debug)?;
        let template = crate::durability::starter_grant::StarterTemplate {
            definition: definition("oteryn:item.tibia.i2854"),
            ..crate::durability::starter_grant::StarterTemplate::main()
        };
        harness
            .root
            .grant_starter_items(&authority, &harness.node, &fence, &weights, &template)
            .await
            .map_err(debug)?;
        let mut admitted = deps.admitted;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence = Some(fence);
        let target_at = |x| -> TestResult<WorldObjectTarget> {
            let ordinal = if pinned_source {
                let source = catalogue.ok_or("completion chest")?;
                let tile = world
                    .base()
                    .tile(x, chest.1, chest.2)
                    .ok_or("live chest tile")?;
                if (committed && unique == 6310) || (retained.is_some() && unique == 6191) {
                    // This source UID binds through the shipped alias on a wholly untagged tile.
                    let ordinal = super::qc_pinned_world::ordinal(tile, source.appearance, None)?;
                    assert!(tile.unique(ordinal).is_none());
                    let bound = report
                        .served
                        .iter()
                        .find(|row| row.key.as_str() == claim)
                        .and_then(|row| {
                            row.placements
                                .iter()
                                .find(|p| (p.cell.x, p.cell.y, p.cell.floor) == chest)
                        })
                        .ok_or("untagged source alias")?;
                    assert_eq!(
                        oteryn_world_bundle::bundle::placement_key(chest.2, x, chest.1, ordinal),
                        Some(bound.bundle_placement_key),
                    );
                    ordinal
                } else {
                    super::qc_pinned_world::ordinal(tile, source.appearance, Some(unique))?
                }
            } else if production_forgemaster {
                2
            } else {
                1
            };
            let key = oteryn_world_bundle::bundle::placement_key(chest.2, x, chest.1, ordinal)
                .ok_or("placement")?;
            let mut placement = world.base().digest().to_vec();
            placement.extend_from_slice(&key.to_be_bytes());
            Ok(WorldObjectTarget {
                placement,
                expected_revision: 0,
            })
        };
        let target = target_at(chest.0)?;
        phase("actor_and_equipment");
        if let Case::ForgemasterChoices { policy } = case {
            let mut owner = deps.owner(&harness, &authority);
            owner.active_generation = Some(generation);
            owner.movement_cells = (&cells).into();
            if production_forgemaster {
                owner.quest_catalogue = Some(embedded_catalogue.clone());
                admitted.runtime_actor = Some(deps.actor);
            } else {
                let served = report
                    .served
                    .iter()
                    .find(|row| row.key.as_str() == claim)
                    .ok_or("Forgemaster claim binding")?;
                let digest = served.authority_digest;
                let selected = served
                    .placements
                    .iter()
                    .find(|row| (row.cell.x, row.cell.y, row.cell.floor) == chest)
                    .ok_or("Forgemaster target binding")?;
                let map = owner.bundle_map().ok_or("Forgemaster bundle map")?;
                let guarded = forgemaster::catalogue(digest, forgemaster::AccessPolicy::Verified)?;
                assert!(
                    crate::gameplay_transport::native_claim_reward::admits_forgemaster_claim(
                        map,
                        served,
                        selected,
                        Some(guarded.as_ref()),
                    ),
                    "the fixture chest must pass with both access requirements and the shared marker"
                );
                assert!(
                    owner
                        .states
                        .quest_callbacks
                        .reward_claims_fixture
                        .set(vec![authored_shard.ok_or("Forgemaster choice shard")?])
                        .is_ok()
                );
                owner.quest_catalogue = Some(forgemaster::catalogue(digest, policy)?);
            }
            owner.admit_progression_session(&mut admitted).await;
            owner.admit_quest_session(&admitted).await;
            deps.initialize(&owner).await;
            if policy == forgemaster::AccessPolicy::Verified {
                let before =
                    forgemaster::use_chest(&mut owner, &admitted, deps.actor, 1, &target).await?;
                assert_eq!(before, UseDisposition::Rejected);
                assert_eq!(forgemaster::claim_count(&harness).await?, 0);
            }
            if production_forgemaster {
                forgemaster::ask_for_key(&harness, &mut owner, &admitted, fence.character_id)
                    .await?;
            } else {
                forgemaster::allow_access(&owner, &admitted).await?;
            }
            let result =
                forgemaster::use_chest(&mut owner, &admitted, deps.actor, 2, &target).await?;
            if policy != forgemaster::AccessPolicy::Verified {
                assert_eq!(result, UseDisposition::NotPossible);
                assert_eq!(forgemaster::claim_count(&harness).await?, 0);
                drop(owner);
                drop(authority);
                drop(seal);
                return harness.cleanup().await;
            }
            assert_eq!(result, UseDisposition::Committed);
            if production_forgemaster {
                let claim = report
                    .served
                    .iter()
                    .find(|row| row.key.as_str() == claim)
                    .ok_or("production Forgemaster claim")?;
                forgemaster::assert_production_choices(&claim.placements)?;
                let map = owner.bundle_map().ok_or("Forgemaster bundle map")?;
                for placement in &claim.placements {
                    assert!(
                        crate::gameplay_transport::native_claim_reward::admits_forgemaster_claim(
                            map,
                            claim,
                            placement,
                            owner.quest_catalogue.as_deref(),
                        ),
                        "production Forgemaster reward callback rejected: {:?}",
                        placement.reward_callback
                    );
                }
            }
            let alternate = target_at(chest.0 - 2)?;
            assert_eq!(
                forgemaster::use_chest(&mut owner, &admitted, deps.actor, 3, &alternate).await?,
                UseDisposition::Rejected
            );
            assert_eq!(forgemaster::claim_count(&harness).await?, 1);
            let quest = harness
                .root
                .read_character_quest_state(&authority, fence.character_id)
                .await
                .map_err(debug)?;
            assert_eq!(quest.tracks().get(forgemaster::CLAIMED), Some(&1));
            let bag = harness
                .root
                .read_character_backpack(&authority, fence.character_id)
                .await
                .map_err(debug)?
                .ok_or("Forgemaster backpack")?;
            assert_eq!(bag.entries.len(), 1);
            assert_eq!(bag.entries[0].item.definition.production_key, root_key);
            drop(owner);
            drop(authority);
            drop(seal);
            return harness.cleanup().await;
        }
        if matches!(case, Case::Forgemaster) {
            let mut owner = deps.owner(&harness, &authority);
            let shard = authored_shard.ok_or("unguarded claim fixture")?;
            assert!(
                owner
                    .states
                    .quest_callbacks
                    .reward_claims_fixture
                    .set(vec![shard])
                    .is_ok()
            );
            owner.active_generation = Some(generation);
            owner.quest_catalogue = Some(std::sync::Arc::clone(&embedded_catalogue));
            owner.movement_cells = (&cells).into();
            owner.admit_progression_session(&mut admitted).await;
            owner.admit_quest_session(&admitted).await;
            deps.initialize(&owner).await;
            let current = owner
                .current_quest_fence(admitted.game_session_id)
                .await
                .map_err(|()| "Forgemaster claim fence read failed")?
                .ok_or("Forgemaster claim fence")?;
            let result = owner
                .use_world_object(
                    deps.actor,
                    crate::gameplay_transport::connection::UseCommand {
                        game_session_id: admitted.game_session_id,
                        command_id: 1,
                        item_fence: Some(current.item_fence()),
                    },
                    target,
                )
                .await;
            assert_eq!(result.disposition, UseDisposition::NotPossible);
            let writes: i64 =
                sqlx::query_scalar("SELECT count(*) FROM game_reward_claim_mint_reservations")
                    .fetch_one(&harness.pool)
                    .await?;
            assert_eq!(writes, 0);
            drop(owner);
            drop(authority);
            drop(seal);
            return harness.cleanup().await;
        }
        if matches!(case, Case::ChoiceDoor) {
            {
                let mut owner = deps.owner(&harness, &authority);
                owner.active_generation = Some(generation);
                owner.quest_catalogue = quest_catalogue.clone();
                owner.movement_cells = (&cells).into();
                owner.admit_progression_session(&mut admitted).await;
                deps.initialize(&owner).await;
                let key =
                    oteryn_world_bundle::bundle::placement_key(chest.2, chest.0 - 1, chest.1, 1)
                        .ok_or("door")?;
                super::annihilator_door::exercise(
                    &owner,
                    &mut admitted,
                    deps.actor,
                    &target,
                    key,
                    &harness,
                )
                .await?;
                let bag = harness
                    .root
                    .read_character_backpack(&authority, fence.character_id)
                    .await
                    .map_err(debug)?
                    .ok_or("backpack")?;
                assert_eq!(bag.entries.len(), 1);
                assert_eq!(bag.entries[0].item.definition.production_key, root_key);
                let counts: (i64, i64, i64) = sqlx::query_as("SELECT \
                    (SELECT count(*) FROM game_reward_claims WHERE claim_production_key=$1), \
                    (SELECT count(*) FROM game_item_nested_entries), \
                    (SELECT count(*) FROM game_account_achievements WHERE achievement_key='oteryn:achievement/annihilator')")
                    .bind(claim).fetch_one(&harness.pool).await?;
                assert_eq!(counts, (1, 1, 1));
            }
            phase("remaining_checks");
            drop(authority);
            drop(seal);
            let cleaned = harness.cleanup().await;
            phase("cleanup");
            return cleaned;
        }
        let paradox_reward = super::source_quest_rewards_fixtures::paradox_reward(claim);
        let premium_chest = super::source_quest_rewards_fixtures::premium_chest(claim);
        let firewalker = claim == FIREWALKER_CLAIM;
        let claim_key = if firewalker {
            FIREWALKER_CALLBACK
        } else {
            claim
        };
        let needs_early_premium = paradox_reward || premium_chest || strong_potions || firewalker;
        let early_premium = if needs_early_premium {
            super::source_quest_rewards_fixtures::reward_premium(&harness, claim).await?
        } else {
            None
        };
        if premium_chest {
            let free = super::source_quest_rewards_fixtures::free_account(&harness);
            let mut owner = deps.owner(&harness, &authority);
            owner.premium_coordinator = Some(&free);
            owner.active_generation = Some(generation);
            owner.movement_cells = (&cells).into();
            owner.quest_catalogue = Some(std::sync::Arc::clone(&embedded_catalogue));
            owner.admit_progression_session(&mut admitted).await;
            owner.admit_quest_session(&admitted).await;
            deps.initialize(&owner).await;
            owner.admit_premium(id(40), admitted.game_session_id);
            assert!(
                !owner
                    .session_premium_gate(admitted.game_session_id)
                    .await
                    .premium_current()
            );
            let before =
                super::source_quest_rewards_fixtures::premium_claim_snapshot(&harness).await?;
            assert_eq!(
                wire_use_targets(&owner, admitted, &[(1, &target)]).await?,
                [(CommandStatus::Rejected, UseDisposition::Rejected)]
            );
            assert_eq!(
                super::source_quest_rewards_fixtures::premium_claim_snapshot(&harness).await?,
                before,
                "{claim}"
            );
        }
        // `discover` walks on a clock moved ahead; later owners share the same runtime and
        // must not take its clock back.
        let clock_origin = {
            let mut owner = deps.owner(&harness, &authority);
            owner.premium_coordinator = early_premium.as_ref();
            if premium_chest || strong_potions || firewalker {
                owner.admit_premium(id(40), admitted.game_session_id);
            }
            if let Some(shard) = &authored_shard {
                assert!(
                    owner
                        .states
                        .quest_callbacks
                        .reward_claims_fixture
                        .set(vec![shard.clone()])
                        .is_ok()
                );
            }
            owner.active_generation = Some(generation);
            owner.movement_cells = (&cells).into();
            owner.quest_catalogue = Some(std::sync::Arc::clone(&embedded_catalogue));
            owner.admit_progression_session(&mut admitted).await;
            owner.admit_quest_session(&admitted).await;
            deps.initialize(&owner).await;
            if paradox_reward {
                super::source_quest_rewards_fixtures::admit_reward_character(
                    &owner, &admitted, claim,
                )
                .await?;
                super::l6_paradox_fixtures::raise_level(
                    &owner, &admitted, &authority, &harness, 30,
                )
                .await?;
                let outcome = owner
                    .use_object(
                        deps.actor,
                        UseCommand {
                            game_session_id: admitted.game_session_id,
                            command_id: 9_001,
                            item_fence: admitted.item_fence,
                        },
                        target.clone(),
                    )
                    .await;
                assert_eq!(outcome.disposition, UseDisposition::Rejected);
                let count: i64 =
                    sqlx::query_scalar("SELECT count(*) FROM game_reward_claim_mint_receipts")
                        .fetch_one(&harness.pool)
                        .await?;
                assert_eq!(count, 0, "the unlearned character cannot claim a cache");
                super::source_quest_rewards_fixtures::seed_paradox_reward_progress(
                    &owner, &admitted, &harness,
                )
                .await?;
            }
            if firewalker {
                super::qengine_outfit_stories_fixtures::seed_quest_prerequisites(
                    &harness,
                    &owner,
                    &admitted,
                    &[(PYTHIUS_DEFEATED.to_owned(), 1)],
                    1,
                )
                .await?;
            }
            // `discover` selects the item capabilities. A join with them refuses the stale
            // fence before the USE is read, so the stale probe keeps the earlier selection.
            let probe_capabilities = admitted.continuity.selected_capabilities;
            if strong_potions {
                use crate::gameplay_transport::capabilities::SelectedCapabilities;
                admitted.continuity.selected_capabilities =
                    SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 13, 15, 16])
                        .ok_or("Strong Potions journey capabilities")?;
                super::strong_potions_quest_journey_fixtures::discover(
                    &mut owner, &mut admitted, &harness,
                )
                .await?;
            }
            let mut stale = admitted;
            stale.continuity.selected_capabilities = probe_capabilities;
            let mut stale_fence = fence;
            stale_fence.character_lease_generation += 1;
            stale.item_fence = Some(stale_fence);
            assert_eq!(
                wire_uses(&owner, stale, &[stale.continuity.next_command_id], &target)
                    .await?,
                [UseDisposition::Rejected]
            );
            let count: i64 =
                sqlx::query_scalar("SELECT count(*) FROM game_reward_claim_mint_reservations")
                    .fetch_one(&harness.pool)
                    .await?;
            assert_eq!(
                count, 0,
                "stale authority cannot reserve any part of the reward"
            );
            owner.clock_origin
        };
        let full = matches!(case, Case::Full | Case::FullNoCollectRetry);
        if full || matches!(case, Case::Weight | Case::MinimumCapacity) {
            // Establish real durable before-state through the existing leaf
            // owner. The tested action remains the literal native chest USE.
            let backpack = generation_item_facts(native, &template.definition).map_err(debug)?;
            let coin = generation_item_facts(native, &definition("oteryn:item.tibia.i3031"))
                .map_err(debug)?;
            let burdens = if full {
                vec![(coin, 1); 20]
            } else {
                let level: i64 = sqlx::query_scalar("SELECT level FROM game_character_progression_state WHERE character_id=encode($1,'hex')::uuid")
                    .bind(fence.character_id.as_bytes().as_slice()).fetch_one(&harness.pool).await?;
                let vocation: Option<String> = sqlx::query_scalar("SELECT vocation FROM game_character_build_state WHERE character_id=encode($1,'hex')::uuid")
                    .bind(fence.character_id.as_bytes().as_slice()).fetch_optional(&harness.pool).await?;
                let capacity =
                    oteryn_gameplay_items::item_capacity::project_global_capacity_centi_oz(
                        u32::try_from(level)?,
                        vocation.as_deref().unwrap_or("none"),
                    )
                    .map_err(debug)?;
                let root = generation_item_facts(native, &definition(root_key)).map_err(debug)?;
                let root_weight = u64::from(root.weight.ok_or("native root weight")?);
                let backpack_weight = u64::from(backpack.weight.ok_or("native backpack weight")?);
                let mut child_weight = 0_u64;
                for (key, count, _) in &expected {
                    let child = generation_item_facts(native, &definition(key)).map_err(debug)?;
                    child_weight += u64::from(child.weight.ok_or("native child weight")?)
                        * u64::try_from(*count)?;
                }
                // The carrier has room for more chain helmets than backpack slots, so
                // plate armors (a native quest reward) take the bulk.
                let burden = |key: &str| -> TestResult<_> {
                    let item = generation_item_facts(native, &definition(key)).map_err(debug)?;
                    let weight = u64::from(item.weight.ok_or("native burden weight")?);
                    Ok((item, weight))
                };
                let (plate, plate_weight) = burden("oteryn:item.tibia.i3357")?;
                let (helmet, helmet_weight) = burden("oteryn:item.tibia.i3352")?;
                let (platinum, platinum_weight) = burden("oteryn:item.tibia.i3035")?;
                let coin_weight = u64::from(coin.weight.ok_or("native coin weight")?);
                assert!(plate_weight > 0 && helmet_weight > 0 && platinum_weight > 0);
                assert!(coin_weight > 0 && child_weight > 0);
                let minimum_only = matches!(case, Case::MinimumCapacity);
                let budget = capacity
                    .checked_sub(
                        backpack_weight + root_weight + if minimum_only { child_weight } else { 0 },
                    )
                    .ok_or("capacity for root")?;
                let plates = budget / plate_weight;
                let budget = budget % plate_weight;
                let helmets = budget / helmet_weight;
                let budget = budget % helmet_weight;
                // Platinum weighs ten gold coins, so gold only tops up what remains.
                let mut platinums = budget / platinum_weight;
                let budget = budget - platinums * platinum_weight;
                let mut coins = budget / coin_weight;
                let carried = backpack_weight
                    + plates * plate_weight
                    + helmets * helmet_weight
                    + platinums * platinum_weight
                    + coins * coin_weight;
                assert!(carried <= capacity, "the before-state itself must fit");
                assert!(carried + root_weight <= capacity, "the empty root must fit");
                if minimum_only {
                    assert_eq!(carried + root_weight + child_weight, capacity);
                } else {
                    assert!(
                        carried + root_weight + child_weight > capacity,
                        "only including the actual source children must cause refusal"
                    );
                }
                let maximum = match coin.stack {
                    crate::durability::item_transfer::ItemStackClass::Stackable {
                        proven_maximum: Some(maximum),
                    } if (1..=100).contains(&maximum) => u64::from(maximum),
                    _ => return Err("native coin stack maximum".into()),
                };
                let mut burdens = vec![(plate, 1); usize::try_from(plates)?];
                burdens.extend(vec![(helmet, 1); usize::try_from(helmets)?]);
                while platinums > 0 {
                    let count = platinums.min(100);
                    burdens.push((platinum.clone(), u32::try_from(count)?));
                    platinums -= count;
                }
                while coins > 0 {
                    let count = coins.min(maximum);
                    burdens.push((coin.clone(), u32::try_from(count)?));
                    coins -= count;
                }
                assert!(
                    burdens.len()
                        < usize::try_from(backpack.container_capacity.ok_or("backpack capacity")?)?,
                    "the incoming root still needs a free direct slot"
                );
                println!(
                    "W15B_CONTAINER_WEIGHT_BOUNDARY capacity={capacity} before={carried} root={root_weight} children={child_weight} entries={}",
                    burdens.len()
                );
                burdens
            };
            for (index, (item, quantity)) in burdens.into_iter().enumerate() {
                let request = RewardClaimMintRequest {
                    cooldown_hours: None,
                    backpack_outputs: false,
                    additional_items: Vec::new(),
                    command: CommandRef::new(
                        admitted.game_session_id,
                        CommandId::new(100 + u64::try_from(index)?).map_err(debug)?,
                    ),
                    claim: TypedDefinitionRef {
                        family: "RewardClaim".into(),
                        production_key: format!("fixture:reward.container-burden.{index}"),
                        revision_ref: "definition-r1".into(),
                    },
                    source_placement: "fixture:placement.container-burden".into(),
                    item,
                    quantity,
                    contents: Vec::new(),
                    root_text: None,
                    root_fluid_subtype: None,
                    root_charges_remaining: None,
                    backpack: backpack.clone(),
                    content_revision: "content-1".into(),
                    ruleset_revision: "ruleset-1".into(),
                    sim_revision: "sim-1".into(),
                    achievement: None,
                    quest_transition: None,
                    key_number: None,
                };
                let mut candidate = harness
                    .root
                    .freeze_reward_claim_mint(&authority, &harness.node, fence, request)
                    .await
                    .map_err(debug)?;
                harness
                    .root
                    .commit_reward_claim_mint(&authority, &harness.node, fence, &mut candidate)
                    .await
                    .map_err(debug)?;
            }
            {
                let mut owner = deps.owner(&harness, &authority);
                if let Some(shard) = &authored_shard {
                    assert!(
                        owner
                            .states
                            .quest_callbacks
                            .reward_claims_fixture
                            .set(vec![shard.clone()])
                            .is_ok()
                    );
                }
                owner.active_generation = Some(generation);
                owner.movement_cells = (&cells).into();
                owner.quest_catalogue = Some(std::sync::Arc::clone(&embedded_catalogue));
                owner.admit_progression_session(&mut admitted).await;
                owner.admit_quest_session(&admitted).await;
                deps.initialize(&owner).await;
                let collect_retry = || -> TestResult<Option<std::time::Instant>> {
                    Ok(owner.states.quest_sessions.lock().map_err(debug)?
                        .get(&admitted.game_session_id).ok_or("admitted quest session")?.retry_at)
                };
                let retry_before = collect_retry()?;
                assert_eq!(
                    wire_use_targets(
                        &owner,
                        admitted,
                        &[(1, &target), (1, &target), (2, &target)]
                    )
                    .await?,
                    [
                        (CommandStatus::Rejected, UseDisposition::Rejected),
                        (CommandStatus::DuplicateReplay, UseDisposition::Rejected),
                        (CommandStatus::Rejected, UseDisposition::Rejected),
                    ]
                );
                if matches!(case, Case::FullNoCollectRetry) {
                    assert_eq!(collect_retry()?, retry_before, "a refused chest schedules no Collect retry");
                }
            }
            let counts:(i64,i64,i64) = sqlx::query_as("SELECT \
                (SELECT count(*) FROM game_reward_claims WHERE claim_production_key=$1), \
                (SELECT count(*) FROM game_reward_claim_mint_reservations WHERE claim_production_key=$1), \
                (SELECT count(*) FROM game_item_nested_entries)")
                .bind(claim).fetch_one(&harness.pool).await?;
            assert_eq!(
                counts,
                (0, 0, 0),
                "room/weight refusal must leave no partial or pending reward"
            );
            assert_eq!(super::quest_collect_owed_fixtures::outcome_count(&harness).await?, 0);
        } else if catalogue.is_some_and(|chest| !chest.servable) {
            // A Canary-only UID cannot acquire a Crystal World binding just
            // because its numeric value matches. This negative source-alias
            // case executes USE and must not qualify the unbound placement.
            assert!(report.unbound.iter().any(|row| row.claim == claim
                && row.reason
                    == crate::content::world_reward_claims::UnboundReason::NoCrystalUniqueId));
            let mut owner = deps.owner(&harness, &authority);
            if let Some(shard) = &authored_shard {
                assert!(
                    owner
                        .states
                        .quest_callbacks
                        .reward_claims_fixture
                        .set(vec![shard.clone()])
                        .is_ok()
                );
            }
            owner.active_generation = Some(generation);
            owner.quest_catalogue = quest_catalogue.clone();
            owner.movement_cells = (&cells).into();
            owner.admit_progression_session(&mut admitted).await;
            deps.initialize(&owner).await;
            assert_eq!(
                wire_use_targets(
                    &owner,
                    admitted,
                    &[(1, &target), (1, &target), (2, &target)]
                )
                .await?,
                [
                    (CommandStatus::Accepted, UseDisposition::NothingToUse),
                    (CommandStatus::DuplicateReplay, UseDisposition::NothingToUse),
                    (CommandStatus::Accepted, UseDisposition::NothingToUse),
                ]
            );
            let counts: (i64, i64) = sqlx::query_as("SELECT \
                (SELECT count(*) FROM game_reward_claims WHERE claim_production_key=$1), \
                (SELECT count(*) FROM game_reward_claim_mint_receipts WHERE claim_production_key=$1)")
                .bind(claim).fetch_one(&harness.pool).await?;
            assert_eq!(counts, (0, 0), "unbound donor UID must mint nothing");
        } else {
            let alternate =
                if matches!(case, Case::Choice | Case::ChoiceDoor | Case::ChoiceCaptured) {
                    target_at(33231)?
                } else {
                    target.clone()
                };
            let premium = if needs_early_premium {
                early_premium
            } else {
                super::source_quest_rewards_fixtures::reward_premium(&harness, claim).await?
            };
            let mut first_root = None;
            // Replay the first USE before the next USE replaces the terminal record.
            // A new owner then starts at the same command to prove durable replay.
            for cold_replay in [false, true] {
                let mut owner = deps.owner(&harness, &authority);
                owner.clock_origin = clock_origin;
                owner.premium_coordinator = premium.as_ref();
                if let Some(shard) = &authored_shard {
                    assert!(
                        owner
                            .states
                            .quest_callbacks
                            .reward_claims_fixture
                            .set(vec![shard.clone()])
                            .is_ok()
                    );
                }
                owner.active_generation = Some(generation);
                owner.movement_cells = (&cells).into();
                owner.quest_catalogue = Some(std::sync::Arc::clone(&embedded_catalogue));
                owner.admit_progression_session(&mut admitted).await;
                owner.admit_quest_session(&admitted).await;
                deps.initialize(&owner).await;
                super::source_quest_rewards_fixtures::admit_reward_character(
                    &owner, &admitted, claim,
                )
                .await?;
                continue_command_stream(&owner, &admitted)?;
                phase("owner_admission");
                if !cold_replay && pinned_source {
                    expose_reward(&owner, &admitted, &target).await?;
                }
                if matches!(case, Case::TreasureOccurrence) {
                    use super::cyclopedia_fixtures::support::exchange;
                    use crate::gameplay_transport::capabilities::{
                        BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
                    };
                    use oteryn_protocol_oteryn::world_object::{
                        CAPABILITY_GAMEPLAY_OCCURRENCES_V1, COMMAND_TYPE_USE_INTENT,
                        decode_use_reward_result, encode_use_intent,
                    };
                    let payload = encode_use_intent(&target).map_err(debug)?;
                    let mut connection = admitted;
                    connection.continuity.selected_capabilities = SelectedCapabilities::select(
                        BUNDLE_WORLD_OFFERED_CAPABILITIES,
                        if cold_replay {
                            &[]
                        } else {
                            &[CAPABILITY_GAMEPLAY_OCCURRENCES_V1]
                        },
                    )
                    .ok_or("treasure capability")?;
                    let (status, wire) = exchange(
                        &owner,
                        &mut connection,
                        1,
                        COMMAND_TYPE_USE_INTENT,
                        &payload,
                    )
                    .await?;
                    assert_eq!(status, CommandStatus::Accepted);
                    if cold_replay {
                        assert_eq!(
                            wire,
                            [0x08, 0x01],
                            "legacy USE stays byte-for-byte unchanged"
                        );
                    } else {
                        let event: Vec<u8> = sqlx::query_scalar(
                            "SELECT uuid_send(event_id) FROM game_reward_claim_mint_receipts WHERE claim_production_key=$1",
                        ).bind(claim).fetch_one(&harness.pool).await?;
                        let event: [u8; 16] =
                            event.try_into().map_err(|_| "reward event ID length")?;
                        assert_eq!(
                            decode_use_reward_result(&wire),
                            Ok((UseDisposition::Committed, None, Some(event)))
                        );
                        assert_eq!(
                            exchange(
                                &owner,
                                &mut connection,
                                1,
                                COMMAND_TYPE_USE_INTENT,
                                &payload
                            )
                            .await?,
                            (CommandStatus::DuplicateReplay, wire),
                        );
                    }
                    continue;
                }
                let outfox = claim == super::source_quest_rewards_fixtures::OUTFOX_CLAIM;
                if !cold_replay {
                    super::nightmare_teddy_hunt::qualify(&owner, &admitted, claim).await?;
                }
                if hunter && !cold_replay {
                    enter_crossbow_room(&mut owner, &mut admitted).await?;
                }
                if !cold_replay && outfox {
                    super::source_quest_rewards_fixtures::accept_outfox_mission(
                        &mut owner,
                        &mut admitted,
                    )
                    .await?;
                }
                let check_lantern = committed
                    && cold_replay
                    && claim == "oteryn:reward-claim.kv.ghostsilver_lantern_quest";
                let mut connection = admitted;
                let command = admitted.continuity.next_command_id;
                if cold_replay {
                    assert_eq!(
                        super::quest_callbacks_fixtures::wire_use_targets_retained(
                            &owner,
                            &mut connection,
                            &[(command, &target)],
                        )
                        .await?,
                        [(CommandStatus::Accepted, UseDisposition::Committed),]
                    );
                } else {
                    assert_eq!(
                        wire_use_targets(
                            &owner,
                            admitted,
                            &[(command, &target), (command, &target), (command + 1, &alternate)]
                        )
                        .await?,
                        [
                            (CommandStatus::Accepted, UseDisposition::Committed),
                            (CommandStatus::DuplicateReplay, UseDisposition::Committed),
                            // A World-owned chest refuses a repeated use with
                            // its "it is empty" answer; a RewardClaim chest
                            // reports NothingToUse.
                            if firewalker
                                || !outfox
                                    && super::source_quest_rewards_fixtures::legacy_world_owned(
                                        claim,
                                    )?
                            {
                                (CommandStatus::Rejected, UseDisposition::Rejected)
                            } else {
                                (CommandStatus::Accepted, UseDisposition::NothingToUse)
                            },
                        ],
                        "{claim} at {chest:?}"
                    );
                }
                phase(if cold_replay {
                    "cold_replay"
                } else {
                    "use_and_repeat"
                });
                let bag = harness
                    .root
                    .read_character_backpack(&authority, fence.character_id)
                    .await
                    .map_err(debug)?
                    .ok_or("backpack")?;
                assert_eq!(bag.entries.len(), 1);
                let root = &bag.entries[0].item;
                assert_eq!(root.quantity, catalogue.map_or(1, |chest| chest.quantity));
                assert_eq!(root.definition.production_key, root_key);
                if let Some(original) = first_root {
                    assert_eq!(root.item_instance_id, original)
                } else {
                    first_root = Some(root.item_instance_id)
                }
                let children:Vec<(String,i64,i32)> = sqlx::query_as("SELECT i.definition_production_key,i.quantity,COALESCE(k.key_number,0) \
                    FROM game_item_nested_entries e JOIN game_item_instances i USING(item_instance_id) \
                    LEFT JOIN game_item_keys k USING(item_instance_id) WHERE e.parent_item_instance_id=encode($1,'hex')::uuid ORDER BY e.placement_ordinal")
                    .bind(root.item_instance_id.as_slice()).fetch_all(&harness.pool).await?;
                assert_eq!(
                    children,
                    expected
                        .iter()
                        .map(|(key, count, number)| ((*key).into(), *count, *number))
                        .collect::<Vec<_>>()
                );
                let counts:(i64,i64,i64,i64) = sqlx::query_as("SELECT \
                    (SELECT count(*) FROM game_reward_claims WHERE claim_production_key=$1), \
                    (SELECT count(*) FROM game_reward_claim_mint_receipts), \
                    (SELECT count(*) FROM game_item_audit_outbox WHERE item_instance_id=encode($2,'hex')::uuid OR item_instance_id IN (SELECT item_instance_id FROM game_item_nested_entries WHERE parent_item_instance_id=encode($2,'hex')::uuid)), \
                    (SELECT count(DISTINCT created_xact_id::text) FROM game_item_audit_outbox WHERE item_instance_id=encode($2,'hex')::uuid OR item_instance_id IN (SELECT item_instance_id FROM game_item_nested_entries WHERE parent_item_instance_id=encode($2,'hex')::uuid))")
                    .bind(claim_key).bind(root.item_instance_id.as_slice()).fetch_one(&harness.pool).await?;
                if hunter {
                    let track: i64 = sqlx::query_scalar("SELECT value FROM game_character_quest_tracks WHERE character_id=encode($1,'hex')::uuid AND track_key='oteryn:quest-progress/quest/u7_8/hunter_outfits/elane_crossbow'")
                        .bind(fence.character_id.as_bytes().as_slice()).fetch_one(&harness.pool).await?;
                    assert_eq!(track, 1);
                }
                assert_eq!(counts, (1, 1, 1 + expected.len() as i64, 1));
                if paradox_reward {
                    let completed: bool = sqlx::query_scalar("SELECT completed_character_revision IS NOT NULL FROM game_character_quest_states WHERE character_id=encode($1,'hex')::uuid AND quest_key='oteryn:quest.the_paradox_tower_quest'")
                        .bind(fence.character_id.as_bytes().as_slice())
                        .fetch_one(&harness.pool).await?;
                    assert!(completed);
                }
                if let Some(chest) = catalogue {
                    let texts: Vec<(String, String)> = sqlx::query_as("SELECT i.definition_production_key,t.text \
                        FROM game_item_texts t JOIN game_item_instances i USING(item_instance_id) \
                        WHERE i.item_instance_id=encode($1,'hex')::uuid OR i.item_instance_id IN \
                        (SELECT item_instance_id FROM game_item_nested_entries WHERE parent_item_instance_id=encode($1,'hex')::uuid) \
                        ORDER BY i.definition_production_key,t.text")
                        .bind(root.item_instance_id.as_slice()).fetch_all(&harness.pool).await?;
                    let mut expected_texts = chest.texts.clone();
                    expected_texts.sort();
                    assert_eq!(texts, expected_texts, "complete source text plan");
                    super::quest_catalogue_chests_fixtures::assert_charges(
                        &harness.pool,
                        root.item_instance_id,
                        chest,
                    )
                    .await?;
                    let fluids: Vec<(String, i32)> = sqlx::query_as("SELECT i.definition_production_key,f.fluid_subtype::integer FROM game_item_fluid_states f JOIN game_item_instances i USING(item_instance_id) WHERE i.item_instance_id=encode($1,'hex')::uuid OR i.item_instance_id IN (SELECT item_instance_id FROM game_item_nested_entries WHERE parent_item_instance_id=encode($1,'hex')::uuid) ORDER BY i.definition_production_key")
                        .bind(root.item_instance_id.as_slice()).fetch_all(&harness.pool).await?;
                    let mut expected_fluids = chest.fluids.clone();
                    expected_fluids.sort();
                    assert_eq!(fluids, expected_fluids, "exact source fluid state");
                    let number: Option<i32> = sqlx::query_scalar("SELECT key_number FROM game_item_keys WHERE item_instance_id=encode($1,'hex')::uuid")
                        .bind(root.item_instance_id.as_slice()).fetch_optional(&harness.pool).await?;
                    assert_eq!(number, chest.key_number, "source root key number");
                    if retained.is_some()
                        && let Some(number) = chest.key_number
                    {
                        let keys: Vec<i32> =
                            sqlx::query_scalar("SELECT key_number FROM game_item_keys")
                                .fetch_all(&harness.pool)
                                .await?;
                        assert_eq!(keys, [number], "exactly one source key minted");
                    }
                    // Exact donor defaults are independent of the generated
                    // recipe's count: every charged leaf is one full instance.
                    for (key, charges) in [
                        ("oteryn:item.tibia.i3054", 200),
                        ("oteryn:item.tibia.i3056", 200),
                        ("oteryn:item.tibia.i3082", 50),
                        ("oteryn:item.tibia.i3083", 150),
                        ("oteryn:item.tibia.i3084", 250),
                        ("oteryn:item.tibia.i3085", 200),
                        ("oteryn:item.tibia.i3284", 1),
                    ] {
                        if chest.charges.iter().any(|(partial, _)| partial == key)
                            || (root_key != key
                                && !expected.iter().any(|(child, _, _)| *child == key))
                        {
                            continue;
                        }
                        use crate::content::ReferenceItemField::Known;
                        let policy = native
                            .item_policy(key, "definition-r1")
                            .ok_or("native full-charge profile")?;
                        assert!(matches!(&policy.record().semantics.charges,
                            Known(value) if value.count == Known(charges)));
                        let states: i64 = sqlx::query_scalar("SELECT count(*) FROM game_item_timed_states t \
                            JOIN game_item_instances i USING(item_instance_id) \
                            WHERE i.definition_production_key=$2 AND (i.item_instance_id=encode($1,'hex')::uuid \
                            OR i.item_instance_id IN (SELECT item_instance_id FROM game_item_nested_entries \
                                WHERE parent_item_instance_id=encode($1,'hex')::uuid))")
                            .bind(root.item_instance_id.as_slice()).bind(key)
                            .fetch_one(&harness.pool).await?;
                        assert_eq!(states, 0, "fresh {key} uses its full definition charges");
                    }
                }
                if matches!(case, Case::CrystalKey) {
                    let key: (i32,bool,bool) = sqlx::query_as("SELECT k.key_number, \
                        k.minted_transaction_id=r.transaction_id,k.created_xact_id=r.created_xact_id \
                        FROM game_item_keys k JOIN game_reward_claim_mint_receipts r USING(item_instance_id) \
                        WHERE k.item_instance_id=encode($1,'hex')::uuid")
                        .bind(root.item_instance_id.as_slice()).fetch_one(&harness.pool).await?;
                    assert_eq!(key, (3002, true, true));
                }
                if matches!(case, Case::FullCharge) {
                    use crate::content::ReferenceItemField::Known;
                    let policy = native
                        .item_policy(root_key, "definition-r1")
                        .ok_or("native charge profile")?;
                    assert!(
                        matches!(&policy.record().semantics.charges,
                        Known(charges) if charges.count == Known(5)),
                        "native full charges must match source five"
                    );
                    let states: i64 = sqlx::query_scalar("SELECT count(*) FROM game_item_timed_states WHERE item_instance_id=encode($1,'hex')::uuid")
                        .bind(root.item_instance_id.as_slice()).fetch_one(&harness.pool).await?;
                    assert_eq!(
                        states, 0,
                        "the existing timed owner interprets absent state as full definition values"
                    );
                }
                if matches!(case, Case::RootText) {
                    let text: (String,i64,i64,bool,bool,bool) = sqlx::query_as("SELECT \
                        encode(sha256(convert_to(t.text,'UTF8')),'hex'),octet_length(t.text)::bigint, \
                        t.text_revision::bigint,t.writer_character_id IS NULL, \
                        t.written_at=to_timestamp(r.occurred_at::double precision/1000.0), \
                        t.text=r.root_text AND r.root_text=v.root_text AND x.last_revision=1 \
                          AND r.contents_capacity IS NULL AND r.contents_plan='[]'::jsonb \
                        FROM game_item_texts t JOIN game_item_text_revisions x USING(item_instance_id) \
                        JOIN game_reward_claim_mint_receipts r USING(item_instance_id) \
                        JOIN game_reward_claim_mint_reservations v ON v.transaction_id=r.transaction_id \
                        WHERE t.item_instance_id=encode($1,'hex')::uuid")
                        .bind(root.item_instance_id.as_slice()).fetch_one(&harness.pool).await?;
                    assert_eq!(
                        text,
                        (
                            "82c070d062d19713a8dcb51b748174e179a9570800e07a316e209d641708119f"
                                .into(),
                            1484,
                            1,
                            true,
                            true,
                            true
                        ),
                        "existing source LF normalization is part of the exact frozen body"
                    );
                    let writes: i64 =
                        sqlx::query_scalar("SELECT count(*) FROM game_item_text_write_receipts")
                            .fetch_one(&harness.pool)
                            .await?;
                    assert_eq!(writes, 0);
                }
                if matches!(case, Case::Text) {
                    // This certifies the source book's durable Text grant, not
                    // a READ/TextWindow transport that this repository lacks.
                    let texts: Vec<(String,String,i64,i64,bool,bool,bool)> = sqlx::query_as("SELECT \
                        i.definition_production_key,encode(sha256(convert_to(t.text,'UTF8')),'hex'), \
                        octet_length(t.text)::bigint,t.text_revision::bigint,t.writer_character_id IS NULL, \
                        t.written_at=to_timestamp(r.occurred_at::double precision/1000.0), \
                        t.text=r.contents_plan->0->>'text' AND x.last_revision=1 \
                        FROM game_item_nested_entries e JOIN game_item_instances i USING(item_instance_id) \
                        JOIN game_item_texts t USING(item_instance_id) JOIN game_item_text_revisions x USING(item_instance_id) \
                        JOIN game_reward_claim_mint_receipts r ON r.item_instance_id=e.parent_item_instance_id \
                        WHERE e.parent_item_instance_id=encode($1,'hex')::uuid")
                        .bind(root.item_instance_id.as_slice()).fetch_all(&harness.pool).await?;
                    assert_eq!(
                        texts,
                        vec![(
                            "oteryn:item.tibia.i2816".into(),
                            "484f70e524471dc25e2dc695deae9e697aa11497a1d6d7d6d32b2e79f3d7f476"
                                .into(),
                            478,
                            1,
                            true,
                            true,
                            true
                        )]
                    );
                    let writes: i64 =
                        sqlx::query_scalar("SELECT count(*) FROM game_item_text_write_receipts")
                            .fetch_one(&harness.pool)
                            .await?;
                    assert_eq!(
                        writes, 0,
                        "authored text must not forge a player rewrite receipt"
                    );
                }
                if check_lantern {
                    assert_qa_lantern_uses(
                        &owner,
                        &deps,
                        &harness.pool,
                        connection,
                        root.item_instance_id,
                    )
                    .await?;
                }
                phase("receipt_verification");
            }
            let achievements:i64 = sqlx::query_scalar("SELECT count(*) FROM game_account_achievements WHERE achievement_key='oteryn:achievement/annihilator'")
                .fetch_one(&harness.pool).await?;
            assert_eq!(
                achievements,
                i64::from(
                    matches!(case, Case::Choice | Case::ChoiceDoor | Case::ChoiceCaptured)
                        || catalogue.is_some_and(|chest| chest.achievement)
                )
            );
            if matches!(case, Case::Text) {
                let valid: (bool,bool,bool,bool,bool,bool) = sqlx::query_as("SELECT \
                    game_reward_claim_contents_plan_valid(contents_plan,contents_capacity), \
                    game_reward_claim_contents_plan_valid(contents_plan#-'{0,text}',contents_capacity), \
                    game_reward_claim_contents_plan_valid(jsonb_set(contents_plan,'{0,text}','42'),contents_capacity), \
                    game_reward_claim_contents_plan_valid(jsonb_set(contents_plan,'{0,text}',to_jsonb(repeat('x',7997))),contents_capacity), \
                    game_reward_claim_contents_plan_valid(jsonb_set(contents_plan,'{0,text}',to_jsonb(repeat('x',4001))),contents_capacity), \
                    game_reward_claim_contents_plan_valid(jsonb_set(contents_plan,'{0,quantity}','2'),contents_capacity) \
                    FROM game_reward_claim_mint_receipts WHERE claim_production_key=$1")
                    .bind(claim).fetch_one(&harness.pool).await?;
                assert_eq!(
                    valid,
                    (true, false, false, false, false, false),
                    "text plan must remain complete, bounded and singleton"
                );
            }
            // A later transaction cannot truncate the frozen plan to make a
            // partial reward look complete. The immutable owner guard rejects it.
            let mutation = if expected.is_empty() {
                "UPDATE game_reward_claim_mint_reservations SET root_text=COALESCE(root_text,'')||'tamper' WHERE claim_production_key=$1"
            } else {
                "UPDATE game_reward_claim_mint_reservations SET contents_plan=contents_plan-0 WHERE claim_production_key=$1"
            };
            let changed = sqlx::query(mutation)
                .bind(claim_key)
                .execute(&harness.pool)
                .await;
            assert!(
                matches!(changed,Err(sqlx::Error::Database(ref error)) if error.code().as_deref()==Some("23514"))
            );
        }
        phase("remaining_checks");
        drop(authority);
        drop(seal);
        let cleaned = harness.cleanup().await;
        phase("cleanup");
        cleaned
    })
}

/// The catalogue cases exercise rewards, while the full journeys cast Destroy Field.
/// Check the covered USE through the owner before arranging an exposed source tile.
pub(super) async fn expose_reward(
    owner: &super::ComposedFreshAdmission<'_, '_, '_>,
    admitted: &super::AdmittedSession,
    target: &WorldObjectTarget,
) -> TestResult {
    use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::native_combat_cast::base_field::BaseField;
    let key = u64::from_be_bytes(*target.placement.last_chunk().ok_or("claim placement")?);
    let (pos, ordinal) = crate::map::view::placement_of(key).ok_or("claim position")?;
    let map = owner.bundle_map().ok_or("claim map")?;
    let native = owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
        .ok_or("claim gameplay")?;
    let Some(field) = BaseField::visible_above(map, native, pos, Some(ordinal)).map_err(debug)?
    else {
        return Ok(());
    };
    assert!(
        matches!(
            field.fact.item.key.as_str(),
            "candidate:item/2123" | "oteryn:item.tibia.i2123"
        ),
        "unexpected field at {pos:?}"
    );
    let outcome = owner
        .use_object(
            admitted.runtime_actor.ok_or("claim actor")?,
            UseCommand {
                game_session_id: admitted.game_session_id,
                command_id: 9100 + admitted.continuity.next_command_id,
                item_fence: admitted.item_fence,
            },
            target.clone(),
        )
        .await;
    assert_eq!(outcome.disposition, UseDisposition::NothingToUse, "covered reward at {pos:?}");
    let instance = field.fact.instance_key.clone();
    field.reserve(&instance).ok_or("unbound source fire")?.publish();
    Ok(())
}

// Crystal 201189f8 storages.lua:722 maps door action 40793 to HunterHatAddon.
async fn enter_crossbow_room(
    owner: &mut super::ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut super::AdmittedSession,
) -> TestResult {
    use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;
    let [elane] = super::classic_quests_fixtures::install_with_offsets(
        owner, admitted, ["oteryn:npc.elane"], Some([(1, 0)]),
    ).await?;
    for (id, word) in [(9000, "hi"), (9001, "addon"), (9002, "task"), (9003, "yes"), (9004, "yes")] {
        assert_eq!(
            super::qengine_rewards_fixtures::talk(owner, admitted, elane, id, word).await?,
            NpcIntentDisposition::Ok,
            "{word}"
        );
    }
    let map = owner.bundle_map().ok_or("crossbow map")?;
    let mut placement = map.overlay.base().digest().to_vec();
    let key = oteryn_world_bundle::bundle::placement_key(-10, 32369, 32796, 2)
        .ok_or("crossbow door")?;
    placement.extend_from_slice(&key.to_be_bytes());
    let fence = owner.current_quest_fence(admitted.game_session_id).await
        .map_err(|_| "quest fence")?.ok_or("quest fence")?;
    let result = owner.use_object(
        admitted.runtime_actor.ok_or("actor")?,
        UseCommand {
            game_session_id: admitted.game_session_id,
            command_id: 9005,
            item_fence: Some(fence.item_fence()),
        },
        WorldObjectTarget { placement, expected_revision: 0 },
    ).await;
    assert_eq!(result.disposition, UseDisposition::Committed, "crossbow door");
    Ok(())
}
