//! Commands that memory answers alone do not wait while another owner has the write connection.
use super::TestResult;
use super::fixture::{Harness, debug};
use super::memory_cast_fixtures::prove;
use super::two_player_world_fixtures::run_two_players;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::observe_passes;
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::capabilities::{OfferedCapability, SelectedCapabilities};
use crate::gameplay_transport::connection::{AdmittedSession, FreshAdmissionAuthority, UseCommand};
use oteryn_protocol_oteryn::attack::{AttackIntentDisposition, FightModes};
use oteryn_protocol_oteryn::inventory_capacity::CAPABILITY_INVENTORY_CAPACITY_V1;
use oteryn_protocol_oteryn::pvp_expert::{ExpertFightModes, ExpertMode};
use oteryn_protocol_oteryn::refusal_detail::RefusalDetail;
use oteryn_protocol_oteryn::{ClientCommandView, item_forge, stash};
use std::time::Duration;

/// An answer that waited for the write connection would take longer.
const AT_ONCE: Duration = Duration::from_millis(500);

#[test]
fn a_dismount_beside_a_held_writer_asks_the_database_nothing_postgres() -> TestResult {
    run_two_players("dismount_beside_writes", dismount)
}

#[test]
fn expert_modes_beside_a_held_writer_come_from_the_proven_copies_postgres() -> TestResult {
    run_two_players("expert_beside_writes", expert_modes)
}

#[test]
fn a_look_beside_a_held_writer_searches_no_receipt_postgres() -> TestResult {
    run_two_players("look_no_receipt", receipts)
}

#[test]
fn cap_beside_a_held_writer_gives_up_soon_postgres() -> TestResult {
    run_two_players("cap_beside_writes", cap)
}

async fn dismount(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    _harness: &Harness,
    [player, _]: [AdmittedSession; 2],
) -> TestResult {
    let actor = player.runtime_actor.ok_or("actor")?;
    let session = player.game_session_id;
    let fence = player.item_fence.ok_or("item fence")?;
    owner
        .runtime
        .lock()
        .await
        .set_riding(actor, session, 140, 99)
        .map_err(debug)?;
    let held =
        crate::gameplay_transport::fixture_checkout(owner.root.checkout_ready()).map_err(debug)?;
    let leave = async |item_fence: Option<CurrentCharacterItemFence>| {
        let command = UseCommand {
            game_session_id: session,
            command_id: 1,
            item_fence,
        };
        observe_passes(tokio::time::timeout(
            AT_ONCE,
            owner.set_mount(actor, command, false),
        ))
        .await
    };
    let looks = async || {
        owner
            .runtime
            .lock()
            .await
            .actor_motion(actor)
            .map(|motion| (motion.2, motion.3))
    };

    let mut replaced = fence;
    replaced.character_lease_generation += 1;
    for stale in [None, Some(replaced)] {
        let (left, _) = leave(stale).await;
        assert_eq!(left?, Err(RefusalDetail::AuthorityChanged));
        assert_eq!(
            looks().await,
            Some((140, 99)),
            "a stale fence changes nothing"
        );
    }
    let (left, passes) = leave(Some(fence)).await;
    assert_eq!(left?, Ok(()));
    assert_eq!(passes, 0, "riding is not stored");
    assert_eq!(looks().await, Some((0, 0)));
    drop(held);
    Ok(())
}

async fn expert_modes(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    _harness: &Harness,
    [player, _]: [AdmittedSession; 2],
) -> TestResult {
    let actor = player.runtime_actor.ok_or("actor")?;
    let session = player.game_session_id;
    let fence = player.item_fence.ok_or("item fence")?;
    let copies = &owner.states.owner_copies;
    prove(owner).await?;
    let _ = copies.note(session);
    prove(owner).await?;
    let known = |optional_pvp, unskulled| -> TestResult {
        use crate::durability::spell_field_policy::FieldWorldType;
        copies.install_world(
            copies.note_world(),
            if optional_pvp {
                FieldWorldType::NoPvp
            } else {
                FieldWorldType::Pvp
            },
        );
        let mut copies = copies.lock().ok_or("the copies")?;
        let entry = copies.sessions.get_mut(&session).ok_or("the session")?;
        entry.identity = Some((&fence).into());
        entry.unskulled = unskulled;
        Ok(())
    };
    let red_fist = ExpertFightModes {
        modes: FightModes {
            secure: false,
            ..FightModes::DEFAULT
        },
        expert: ExpertMode::RedFist,
    };
    let held =
        crate::gameplay_transport::fixture_checkout(owner.root.checkout_ready()).map_err(debug)?;
    let choose = async |modes| {
        observe_passes(tokio::time::timeout(
            AT_ONCE,
            owner.set_expert_fight_modes(actor, session, 1, modes),
        ))
        .await
    };
    let chosen = async || {
        owner
            .states
            .attack
            .lock()
            .await
            .expert_modes(actor, session)
    };

    // A World with optional PvP has no expert modes.
    known(true, false)?;
    let (set, passes) = choose(red_fist).await;
    assert_eq!(set?.map_err(debug)?, AttackIntentDisposition::Ok);
    assert_eq!(passes, 0);
    assert_eq!(chosen().await.expert, ExpertMode::Dove);

    // Elsewhere a possible black skull is still read, and so is a mode that depends on the World.
    let before = chosen().await;
    let white_hand = ExpertFightModes {
        expert: ExpertMode::WhiteHand,
        ..red_fist
    };
    for (unskulled, modes) in [(false, red_fist), (true, white_hand)] {
        known(false, unskulled)?;
        let (set, _) = choose(modes).await;
        assert!(
            !matches!(set, Ok(Ok(AttackIntentDisposition::Ok))),
            "{modes:?} needs the stored facts"
        );
        assert_eq!(chosen().await, before);
    }
    known(false, true)?;
    let (set, passes) = choose(red_fist).await;
    assert_eq!(set?.map_err(debug)?, AttackIntentDisposition::Ok);
    assert_eq!(passes, 0);
    assert_eq!(chosen().await, red_fist);
    drop(held);
    Ok(())
}

async fn receipts(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    _harness: &Harness,
    [player, _]: [AdmittedSession; 2],
) -> TestResult {
    let browse = stash::encode_stash_query(
        stash::StashIntent {
            page: 0,
            action: stash::StashAction::Browse,
        },
        None,
    )
    .map_err(debug)?;
    let inspect = stash::encode_stash_row_intent(stash::StashRowIntent {
        row: [1; 16],
        action: stash::StashRowAction::Inspect,
    })
    .map_err(debug)?;
    let add = stash::encode_stash_row_intent(stash::StashRowIntent {
        row: [1; 16],
        action: stash::StashRowAction::LootAdd,
    })
    .map_err(debug)?;
    let forge = |operation, occurrence| {
        item_forge::Request {
            operation,
            occurrence,
            first_item: None,
            second_item: None,
            boost: false,
            protect: false,
            history_limit: 0,
        }
        .encode()
        .ok_or("forge request")
    };
    let history = forge(item_forge::Operation::QueryHistory, [0; 16])?;
    let limit = forge(item_forge::Operation::DustLimit, [1; 16])?;
    let held =
        crate::gameplay_transport::fixture_checkout(owner.root.checkout_ready()).map_err(debug)?;
    for (looks, command_type, payload) in [
        (true, stash::COMMAND_TYPE_STASH_INTENT, browse.as_slice()),
        (
            true,
            stash::COMMAND_TYPE_STASH_ROW_ACTION,
            inspect.as_slice(),
        ),
        (
            true,
            item_forge::COMMAND_TYPE_ITEM_FORGE,
            history.as_slice(),
        ),
        (false, stash::COMMAND_TYPE_STASH_ROW_ACTION, add.as_slice()),
        (false, item_forge::COMMAND_TYPE_ITEM_FORGE, limit.as_slice()),
        // What does not decode may still have a receipt.
        (
            false,
            stash::COMMAND_TYPE_STASH_INTENT,
            [0xFF_u8].as_slice(),
        ),
    ] {
        let command = ClientCommandView {
            command_id: 1,
            command_type,
            payload,
        };
        let (found, passes) = observe_passes(tokio::time::timeout(
            AT_ONCE,
            owner.replay_or_fence(player, command),
        ))
        .await;
        assert_eq!(
            matches!(found, Ok(Ok(None))),
            looks,
            "command {command_type}"
        );
        assert!(!looks || passes == 0, "command {command_type}");
    }
    drop(held);
    Ok(())
}

async fn cap(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    _harness: &Harness,
    [mut player, _]: [AdmittedSession; 2],
) -> TestResult {
    player.continuity.selected_capabilities = SelectedCapabilities::select(
        &[OfferedCapability {
            id: CAPABILITY_INVENTORY_CAPACITY_V1,
            requires: &[],
        }],
        &[CAPABILITY_INVENTORY_CAPACITY_V1],
    )
    .ok_or("capacity selection")?;
    let held =
        crate::gameplay_transport::fixture_checkout(owner.root.checkout_ready()).map_err(debug)?;
    let read = tokio::time::timeout(
        Duration::from_millis(750),
        owner.observe_inventory_capacity(player),
    )
    .await?;
    assert!(read.is_none(), "the next poll reads it");
    drop(held);
    assert!(owner.observe_inventory_capacity(player).await.is_some());
    Ok(())
}
