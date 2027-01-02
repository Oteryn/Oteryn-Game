//! W19 novelty actions enter through real ordinary USE and retain one durable outcome.
use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::foundation::{ChannelContentPin, ChannelRuntimeV1, MovementLocalPosition};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    FirstEntryOutcome, FreshAdmissionAuthority, UseCommand,
};
use crate::gameplay_transport::item_view::ItemKey;
use oteryn_gameplay_items::novelty_items::{self, NoveltyEffects};
use oteryn_protocol_oteryn::world_object::{
    UseDisposition, UseIntent, UseTarget, encode_item_use_intent,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Case {
    SecretServiceKit,
    Costume,
    Dice,
    DiceStreak,
    Trumpet,
    LiveTrumpet,
    RuntimeRoleTrumpet,
    Rocket,
    Hat,
    HatInBag,
    VoodooSuccess,
    VoodooFailure,
    VoodooWithoutTarget,
    VoodooFarTarget,
    Present,
    Charm,
    CharmHeld,
    GroundCharm,
    ChristmasCard,
    Blackjack,
    Amulet,
    AmuletInBag,
    DefinitionWatch(u32),
    DefinitionWatchReadFailure,
    DefinitionLanternBusyWrite,
    CarriedLanternClue { has_key: bool },
    GroundDice,
    GroundCarrot,
    MapCarrot,
    GroundLanternOff,
    GroundLanternOn,
    DefinitionLanternOff,
    DefinitionLanternOn,
    EquippedLantern,
    GroundRocket,
    GroundSpecialFirework,
    GroundTrumpet,
    NestedCostume,
    NestedTrumpet,
    GroundCostume,
    GroundPresent,
    GroundVoodoo,
    PendingLifecycle,
    FeroxaTrap,
    FeroxaTrapOutside,
}
impl Case {
    fn key(self) -> &'static str {
        match self {
            Self::SecretServiceKit => "oteryn:item.tibia.i397",
            Self::Costume | Self::NestedCostume | Self::GroundCostume => "oteryn:item.tibia.i653",
            // A watch writes nothing; the lantern is the carried item whose USE has a write.
            Self::GroundLanternOff
            | Self::DefinitionLanternOff
            | Self::DefinitionLanternBusyWrite => "oteryn:item.tibia.i23738",
            Self::GroundLanternOn | Self::DefinitionLanternOn | Self::EquippedLantern => {
                "oteryn:item.tibia.i23734"
            }
            Self::DefinitionWatch(2906) | Self::DefinitionWatchReadFailure => {
                "oteryn:item.tibia.i2906"
            }
            Self::DefinitionWatch(_) => "oteryn:item.tibia.i6091",
            Self::CarriedLanternClue { .. } => "oteryn:item.tibia.i23734",
            Self::GroundCarrot | Self::MapCarrot => "oteryn:item.tibia.i3595",
            Self::Dice | Self::DiceStreak | Self::GroundDice => "oteryn:item.tibia.i5792",
            Self::Trumpet | Self::LiveTrumpet | Self::RuntimeRoleTrumpet | Self::GroundTrumpet | Self::NestedTrumpet => "oteryn:item.tibia.i6572",
            Self::Rocket | Self::GroundRocket | Self::PendingLifecycle => "oteryn:item.tibia.i6576",
            Self::GroundSpecialFirework => "oteryn:item.tibia.i37448",
            Self::Hat | Self::HatInBag => "oteryn:item.tibia.i6578",
            Self::VoodooSuccess
            | Self::VoodooFailure
            | Self::VoodooWithoutTarget
            | Self::VoodooFarTarget
            | Self::GroundVoodoo => "oteryn:item.tibia.i3002",
            Self::Present | Self::GroundPresent => "oteryn:item.tibia.i906",
            Self::Charm | Self::CharmHeld | Self::GroundCharm => "oteryn:item.tibia.i10345",
            Self::ChristmasCard => "oteryn:item.tibia.i6387",
            Self::Blackjack => "oteryn:item.tibia.i11586",
            Self::Amulet | Self::AmuletInBag => "oteryn:item.tibia.i22767",
            Self::FeroxaTrap | Self::FeroxaTrapOutside => "oteryn:item.tibia.i22074",
        }
    }
    /// The equipment slot from which the item is used.
    fn slot(self) -> Option<i16> {
        match self {
            Self::Hat => Some(1),
            Self::Amulet => Some(7),
            Self::EquippedLantern => Some(10),
            _ => None,
        }
    }
    fn ground(self) -> bool {
        matches!(
            self,
            Self::GroundDice
                | Self::GroundCarrot
                | Self::GroundLanternOff
                | Self::GroundLanternOn
                | Self::GroundRocket
                | Self::GroundSpecialFirework
                | Self::GroundTrumpet
                | Self::GroundCostume
                | Self::GroundPresent
                | Self::GroundCharm
                | Self::GroundVoodoo
                | Self::FeroxaTrap
                | Self::FeroxaTrapOutside
        )
    }
    fn feroxa(self) -> bool { matches!(self, Self::FeroxaTrap | Self::FeroxaTrapOutside) }
    fn origin(self) -> MovementLocalPosition {
        match self {
            Self::CarriedLanternClue { has_key } => MovementLocalPosition {
                x: 32890,
                y: 31619,
                floor: if has_key { 9 } else { 11 },
            },
            Self::FeroxaTrap => MovementLocalPosition { x: 33419, y: 31540, floor: 11 },
            Self::FeroxaTrapOutside => MovementLocalPosition { x: 33420, y: 31540, floor: 11 },
            _ => MovementLocalPosition { x: 6, y: 0, floor: 7 },
        }
    }
    fn nested(self) -> bool {
        matches!(self, Self::NestedCostume | Self::NestedTrumpet)
    }
    fn trumpet(self) -> bool {
        matches!(
            self,
            Self::Trumpet | Self::GroundTrumpet | Self::NestedTrumpet
        )
    }
    fn live_trumpet(self) -> bool {
        matches!(self, Self::LiveTrumpet | Self::RuntimeRoleTrumpet)
    }
    fn refused(self) -> bool {
        matches!(
            self,
            Self::HatInBag
                | Self::AmuletInBag
                | Self::VoodooWithoutTarget
                | Self::VoodooFarTarget
                | Self::FeroxaTrapOutside
        )
    }
}
#[test]
fn qn5_feroxa_trap_ground_use_is_fenced_and_replay_safe() -> TestResult { run_case(Case::FeroxaTrap) }
#[test]
fn qn5_feroxa_trap_ground_use_checks_actor_room_boundary() -> TestResult { run_case(Case::FeroxaTrapOutside) }
#[test]
fn secret_service_carried_kit_consumes_once_and_projects_timed_source_colours() -> TestResult {
    run_case(Case::SecretServiceKit)
}

#[test]
fn novelty_costume_commits_condition_once() -> TestResult {
    run_case(Case::Costume)
}
#[test]
fn novelty_dice_commits_exact_face_once() -> TestResult {
    run_case(Case::Dice)
}
#[test]
fn novelty_dice_three_sixes_reset_and_replay_grants_once() -> TestResult {
    run_case(Case::DiceStreak)
}
#[test]
fn novelty_trumpet_commits_original_absolute_deadline() -> TestResult {
    run_case(Case::Trumpet)
}
#[test]
fn novelty_carried_trumpet_expiry_pushes_inventory_to_idle_session() -> TestResult {
    let Ok(_admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else { return Ok(()) };
    run_case(Case::LiveTrumpet)
}
#[test]
fn novelty_source_cycle_commits_carried_trumpet_expiry_as_runtime_role() -> TestResult {
    let Ok(_admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else { return Ok(()) };
    run_case(Case::RuntimeRoleTrumpet)
}
#[test]
fn novelty_carried_rocket_commits_ten_health_loss_once() -> TestResult {
    run_case(Case::Rocket)
}
#[test]
fn novelty_equipped_hat_preserves_item_and_retains_donor_cues_once() -> TestResult {
    run_case(Case::Hat)
}
#[test]
fn novelty_hat_in_backpack_refuses_without_progress_or_effect() -> TestResult {
    run_case(Case::HatInBag)
}
#[test]
fn novelty_christmas_card_is_kept() -> TestResult {
    run_case(Case::ChristmasCard)
}
#[test]
fn novelty_pot_of_blackjack_is_eaten_once_and_fills_for_ten_minutes() -> TestResult {
    run_case(Case::Blackjack)
}
#[test]
fn novelty_worn_amulet_works_once_and_then_recharges() -> TestResult {
    run_case(Case::Amulet)
}
#[test]
fn novelty_amulet_in_backpack_refuses_without_receipt() -> TestResult {
    run_case(Case::AmuletInBag)
}
#[test]
fn novelty_voodoo_success_targets_player_without_consumption() -> TestResult {
    run_case(Case::VoodooSuccess)
}
#[test]
fn novelty_voodoo_failure_is_a_retained_no_consume_outcome() -> TestResult {
    run_case(Case::VoodooFailure)
}
#[test]
fn novelty_voodoo_without_player_refuses_without_receipt() -> TestResult {
    run_case(Case::VoodooWithoutTarget)
}
#[test]
fn novelty_explosive_present_commits_consumption_and_donor_cues_once() -> TestResult {
    run_case(Case::Present)
}

#[test]
fn novelty_definition_probe_commit_loss_is_a_sequenced_read_refusal() -> TestResult {
    run_case(Case::DefinitionWatchReadFailure)
}
#[test]
fn novelty_definition_write_waits_for_a_busy_holder() -> TestResult {
    run_case(Case::DefinitionLanternBusyWrite)
}

async fn definition_watch_refusal(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: crate::gameplay_transport::connection::AdmittedSession,
    reference: std::num::NonZeroU32,
    case: Case,
) -> TestResult {
    use super::cyclopedia_fixtures::support::exchange;
    use crate::gameplay_transport::novelty_item_use::{
        BEFORE_NOVELTY_WRITE, NOVELTY_PROBE_COMMIT_LOSS,
    };
    use oteryn_protocol_oteryn::{
        CommandStatus,
        item_view::CAPABILITY_ITEM_VIEW_MOVE_V1,
        world_map::CAPABILITY_WORLD_MAP_VIEW_V1,
        world_object::{self as wire, CAPABILITY_ITEM_USE_V1},
        world_spatial_entities::CAPABILITY_WORLD_SPATIAL_ENTITIES,
    };
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };

    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        owner.offered_capabilities(),
        &[
            CAPABILITY_ITEM_VIEW_MOVE_V1,
            CAPABILITY_WORLD_SPATIAL_ENTITIES,
            CAPABILITY_ITEM_USE_V1,
            CAPABILITY_WORLD_MAP_VIEW_V1,
        ],
    )
    .ok_or("watch USE capabilities")?;
    owner.states.chat.admit(admitted.game_session_id, "Item user", owner.owner_now());
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::ItemByDefinition(reference),
        use_with: None,
        use_with_map_item: None,
        use_with_position: None,
    })
    .map_err(debug)?;

    let first = admitted.continuity.next_command_id;
    if case == Case::DefinitionLanternBusyWrite {
        let write = Arc::new((tokio::sync::Notify::new(), tokio::sync::Notify::new()));
        let using = BEFORE_NOVELTY_WRITE.scope(
            std::cell::Cell::new(Some(Arc::clone(&write))),
            exchange(owner, &mut admitted, first, wire::COMMAND_TYPE_USE_INTENT, &payload),
        );
        let contend = async {
            write.0.notified().await;
            super::maintain_ready(owner.root).await?;
            let held = crate::gameplay_transport::fixture_checkout(
                owner.root.checkout_semantic_pass(),
            )?;
            write.1.notify_one();
            // The connection owner parks the refused USE and takes the holder ticket for it.
            // `has_holder_waiter` sees only its own owner's ticket, so both run as one owner.
            while !owner.root.has_holder_waiter() {
                tokio::time::sleep(std::time::Duration::from_millis(1)).await;
            }
            held.run(|_, _| Box::pin(async { Ok(()) })).await?;
            Ok::<_, Box<dyn std::error::Error>>(())
        };
        let (reply, ()) = tokio::time::timeout(
            std::time::Duration::from_secs(30),
            crate::durability::DurabilityRoot::with_holder_owner(async {
                tokio::try_join!(using, contend)
            }),
        )
        .await??;
        assert_eq!(reply.0, CommandStatus::Accepted, "a busy holder only delays the USE");
        return Ok(());
    }
    let armed = Arc::new(AtomicBool::new(true));
    let reply = NOVELTY_PROBE_COMMIT_LOSS
        .scope(
            armed.clone(),
            exchange(owner, &mut admitted, first, wire::COMMAND_TYPE_USE_INTENT, &payload),
        )
        .await;
    assert!(!armed.load(Ordering::Acquire), "the novelty probe reached COMMIT");
    assert_eq!(reply?.0, CommandStatus::Rejected);
    super::maintain_ready(owner.root).await?;
    assert_eq!(
        exchange(owner, &mut admitted, first + 1, wire::COMMAND_TYPE_USE_INTENT, &payload).await?.0,
        CommandStatus::Accepted,
    );
    Ok(())
}

#[test]
fn novelty_definition_watch_uses_world_clock() -> TestResult {
    run_case(Case::DefinitionWatch(2906))?;
    run_case(Case::DefinitionWatch(6091))
}

#[test]
fn novelty_carried_lantern_clue_uses_current_key_custody() -> TestResult {
    run_case(Case::CarriedLanternClue { has_key: false })?;
    run_case(Case::CarriedLanternClue { has_key: true })
}

#[test]
fn novelty_ground_dice_uses_map_handle_and_exact_source_position() -> TestResult {
    run_case(Case::GroundDice)
}
#[test]
fn novelty_ground_lantern_turns_on() -> TestResult {
    run_case(Case::GroundLanternOff)
}
#[test]
fn novelty_ground_lantern_turns_off() -> TestResult {
    run_case(Case::GroundLanternOn)
}
#[test]
fn novelty_definition_toggles_equipped_lantern_in_place() -> TestResult {
    run_case(Case::EquippedLantern)
}
#[test]
fn novelty_definition_lantern_toggles() -> TestResult {
    run_case(Case::DefinitionLanternOff)?;
    run_case(Case::DefinitionLanternOn)
}
#[test]
fn novelty_ground_rocket_consumes_without_health_loss() -> TestResult {
    run_case(Case::GroundRocket)
}
#[test]
fn novelty_ground_special_firework_is_taken_from_its_tile_once() -> TestResult {
    run_case(Case::GroundSpecialFirework)
}
#[test]
fn map_carrot_use_and_replay_postgres() -> TestResult {
    run_case(Case::MapCarrot)
}

#[test]
fn ground_carrot_feeds_spends_one_piece_and_sounds_once_postgres() -> TestResult {
    run_case(Case::GroundCarrot)
}

#[test]
fn novelty_ground_trumpet_keeps_ground_order_and_original_deadline() -> TestResult {
    run_case(Case::GroundTrumpet)
}
#[test]
fn novelty_nested_costume_uses_open_container_handle_and_replays() -> TestResult {
    run_case(Case::NestedCostume)
}
#[test]
fn novelty_nested_trumpet_expires_in_its_actual_container() -> TestResult {
    run_case(Case::NestedTrumpet)
}

#[test]
fn novelty_ground_costume_changes_player_and_consumes_ground_bag() -> TestResult {
    run_case(Case::GroundCostume)
}
#[test]
fn novelty_ground_present_retains_player_cue_position() -> TestResult {
    run_case(Case::GroundPresent)
}
#[test]
fn a_blessing_charm_grants_its_blessing_once() -> TestResult {
    run_case(Case::Charm)
}
#[test]
fn a_blessing_charm_stays_when_its_blessing_is_held() -> TestResult {
    run_case(Case::CharmHeld)
}
#[test]
fn a_blessing_charm_on_the_floor_grants_its_blessing_once() -> TestResult {
    run_case(Case::GroundCharm)
}
#[test]
fn novelty_ground_voodoo_preserves_source_and_targets_player() -> TestResult {
    run_case(Case::GroundVoodoo)
}

#[test]
fn novelty_cancelled_use_reconciles_committed_rollback_and_unknown_before_control_loss()
-> TestResult {
    run_case(Case::PendingLifecycle)
}

#[path = "novelty_items/pending.rs"]
mod pending;

fn run_case(case: Case) -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        eprintln!("W19 POSTGRES_CASE_COMPLETED status=SKIPPED no_admin_url");
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(move || scenario(case).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "novelty scenario thread")??;
    Ok(())
}
#[path = "novelty_items/scenario.rs"]
mod scenario;
use scenario::scenario;

#[test]
fn novelty_voodoo_far_target_refuses_without_receipt_or_private_effect() -> TestResult {
    run_case(Case::VoodooFarTarget)
}
