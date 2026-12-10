use super::fixture::{Harness, debug, id};

use super::{Dependencies, TestResult, reset};

use crate::content::{NpcDataCatalogue, npc_catalogue_preproduction_limits};

use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::capabilities::{
    BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
};
use crate::gameplay_transport::connection::{AdmittedSession, FreshAdmissionAuthority, UseCommand};

use crate::gameplay_transport::npc_talk::NpcTalkBook;

use crate::gameplay_transport::spell_premium_coordinator::purchase_fixture;

use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;

use super::f_p20_promotion_wire::{
    Confirmation, assert_old_generation_is_refused, assert_promotion_dialogue, purse,
};
use std::sync::Arc;

#[derive(Clone, Copy)]
enum Case {
    LowLevel,
    ExpiredQuote,
    WrongVocation,
    ConfirmedPurchase(&'static str),
    RecoveredPurchase,
}

#[test]
fn character_below_level_twenty_cannot_buy_promotion() -> TestResult {
    run("p20_promotion_low_level", Case::LowLevel)
}

#[test]
fn thirty_second_old_promotion_quote_cannot_charge_the_character() -> TestResult {
    run("p20_promotion_expired_quote", Case::ExpiredQuote)
}

#[test]
fn enpa_rudra_refuses_to_promote_a_knight() -> TestResult {
    run("p20_promotion_wrong_vocation", Case::WrongVocation)
}

#[test]
fn eligible_vocations_pay_twenty_thousand_gold_at_level_twenty() -> TestResult {
    for (name, vocation) in [
        ("p20_promotion_knight", "knight"),
        ("p20_promotion_druid", "druid"),
        ("p20_promotion_paladin", "paladin"),
        ("p20_promotion_sorcerer", "sorcerer"),
        ("p20_promotion_monk", "monk"),
    ] {
        run(name, Case::ConfirmedPurchase(vocation))?;
    }
    Ok(())
}

#[test]
fn promotion_receipt_recovers_after_lost_reply_and_premium_expiry_for_exactly_one_fee() -> TestResult
{
    run("p20_promotion_lost_reply", Case::RecoveredPurchase)
}

fn run(name: &'static str, case: Case) -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(async move |admin| {
        let h = Harness::create_with_admission_seed(admin, name, false, false).await?;
        let result = purchase(&h, case).await;
        let cleanup = h.cleanup().await;
        result.and(cleanup)?;
        println!("POSTGRES_CASE_COMPLETED {name}");
        Ok(())
    })
}

async fn purchase(h: &Harness, case: Case) -> TestResult {
    // https://tibia.fandom.com/wiki/Vocation_Promotion documents level 20,
    // 20,000 gp and the vocation-specific promotion giver Enpa Rudra.
    let (npc_stem, level, expected) = match case {
        Case::LowLevel => (
            "king_tibianus",
            19,
            "You are not eligible for this service yet.",
        ),
        Case::ExpiredQuote => ("king_tibianus", 20, "The offer has expired."),
        Case::WrongVocation => (
            "enpa_rudra",
            20,
            "You are not eligible for this service yet.",
        ),
        Case::ConfirmedPurchase("monk") => ("enpa_rudra", 20, "You are now promoted."),
        Case::ConfirmedPurchase(_) | Case::RecoveredPurchase => {
            ("king_tibianus", 20, "You are now promoted.")
        }
    };
    let vocation = match case {
        Case::ConfirmedPurchase(vocation) => vocation,
        _ => "knight",
    };
    reset();
    // Compile content before opening the admission holder; cold Native setup can exceed
    // the holder's idle lifetime on a contended CI worker.
    let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, pin) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(world, "content-1")?;
    let recovery = super::house_transfer_fixtures::RecoverySource::start(h).await?;
    let request = super::house_transfer_fixtures::prepare_owned_session_request(h).await?;
    super::tutorial_vitals_fixture::publish_native_activation(h, &pin).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let active = controller.active().ok_or("active content")?;
    let room = pin.qualified_room().clone();
    let dependencies = Dependencies::with_content(
        pin.into_channel_pin(),
        room,
        active
            .native_gameplay()
            .ok_or("native gameplay")?
            .spell_book()
            .clone(),
    )?;
    let (coordinator, expire) = purchase_fixture::expiring_travel(id(40), &h.root).await?;
    let mut owner = dependencies.owner(h, &authority);
    owner.active_generation = Some(active);
    owner.evidence = &recovery.evidence;
    owner.premium_coordinator = Some(&coordinator);
    owner.admit_premium(id(40), dependencies.admitted.game_session_id);
    assert!(owner.premium_gate(id(40)).await.premium_current());
    let catalogue = NpcDataCatalogue::load(
        std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../content")),
        std::ffi::OsStr::new("world"),
        npc_catalogue_preproduction_limits(),
    )
    .map_err(debug)?;
    let model = catalogue.service_model_for_project().map_err(debug)?;
    owner
        .states
        .chat
        .install_npc_talk(Arc::new(NpcTalkBook::from_model(&model)));
    let session = dependencies.admitted.game_session_id;
    owner
        .states
        .chat
        .admit(session, "Fixture Hero", owner.owner_now());
    owner.states.chat.set_npc_service(session);
    let mut admitted = dependencies.admitted;
    super::srx3_activity_source_fixture::prepare_player_with_operation(
        h,
        &owner,
        &mut admitted,
        level,
        vocation,
        request.operation(),
    )
    .await?;
    let npc_key = format!("oteryn:npc.{npc_stem}");
    let [npc] = super::classic_quests_fixtures::install(&owner, &admitted, [&npc_key]).await?;
    super::item_look_fixtures::seed_main_backpack(h, &[("oteryn:item.tibia.i3043", 5)]).await?;
    let fence = admitted.item_fence.ok_or("active item fence")?;

    let position = async || {
        dependencies
            .runtime
            .lock()
            .await
            .read_actor_position(dependencies.actor)
            .map(|p| p.position())
            .map_err(debug)
    };
    let placement_before = position().await?;
    let before = purse(h).await?;
    assert_eq!(before, (0, 0, 0, 5));
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        BUNDLE_WORLD_OFFERED_CAPABILITIES,
        &[
            oteryn_protocol_oteryn::npc_service::CAPABILITY_NPC_SERVICE_V1,
            oteryn_protocol_oteryn::cyclopedia_character::CAPABILITY_CYCLOPEDIA_CHARACTER_V1,
        ],
    )
    .ok_or("NPC service capability")?;
    let (disconnected, purchase_frame) = assert_promotion_dialogue(
        h,
        &owner,
        admitted,
        npc,
        if npc_stem == "king_tibianus" {
            "Hail King!"
        } else {
            "hi"
        },
        match case {
            Case::ExpiredQuote => Confirmation::Expired,
            Case::RecoveredPurchase => Confirmation::DropReply,
            _ => Confirmation::Current,
        },
        expected,
    )
    .await?;
    if matches!(case, Case::ConfirmedPurchase(_) | Case::RecoveredPurchase) {
        assert_eq!(purse(h).await?, (1, 1, 1, 3));
        let fee: i64 =
            sqlx::query_scalar("SELECT fee_gold_units FROM game_character_npc_purchase_receipts")
                .fetch_one(&h.pool)
                .await?;
        assert_eq!(fee, 20_000);
        // https://tibia.fandom.com/wiki/Vocation_Promotion gives the 30% death
        // experience reduction. The canonical level 20 to 21 span is 17,200.
        assert_eq!(death_forecast(&owner, admitted).await?, (20, true, 12_040));
        expire();
        assert!(!owner.premium_gate(id(40)).await.premium_current());
        assert_eq!(death_forecast(&owner, admitted).await?, (20, false, 17_200));
        // Retry without acknowledging the purchase reply, using the original command identity.
        let replay = owner
            .resume_npc_bank(
                dependencies.actor,
                UseCommand {
                    game_session_id: session,
                    command_id: 3,
                    item_fence: Some(fence),
                },
            )
            .await
            .ok_or("recoverable promotion receipt")?;
        assert_eq!(replay.disposition, NpcIntentDisposition::Ok);
        assert_eq!(
            replay.conversation.ok_or("recovered confirmation")?.lines,
            [expected]
        );
        assert_eq!(purse(h).await?, (1, 1, 1, 3));
        if matches!(case, Case::RecoveredPurchase) {
            assert_old_generation_is_refused(&owner, disconnected, &purchase_frame).await?;
            assert_eq!(purse(h).await?, (1, 1, 1, 3));
        }
    } else {
        assert_eq!(purse(h).await?, before);
        assert_eq!(position().await?, placement_before);
    }
    Ok(())
}

async fn death_forecast(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult<(u32, bool, u64)> {
    use oteryn_protocol_oteryn::cyclopedia_character::{
        COMMAND_TYPE_CYCLOPEDIA_CHARACTER_TAB, protection,
    };
    let reply = owner
        .cyclopedia_character_wire(
            admitted,
            4,
            COMMAND_TYPE_CYCLOPEDIA_CHARACTER_TAB,
            &[protection::SELECTOR],
        )
        .await
        .map_err(|()| "death forecast route refused")?;
    let forecast = protection::Forecast::decode(&reply).ok_or("death forecast reply")?;
    Ok((
        forecast.level,
        forecast.promotion_benefit,
        forecast.pve.experience_lost,
    ))
}
use super::fixture::{Harness, debug, id};

use super::{Dependencies, TestResult, reset};

use crate::content::{NpcDataCatalogue, npc_catalogue_preproduction_limits};

use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::capabilities::{
    BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
};
use crate::gameplay_transport::connection::{AdmittedSession, FreshAdmissionAuthority, UseCommand};

use crate::gameplay_transport::npc_talk::NpcTalkBook;

use crate::gameplay_transport::spell_premium_coordinator::purchase_fixture;

use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;

use super::f_p20_promotion_wire::{
    Confirmation, assert_old_generation_is_refused, assert_promotion_dialogue, purse,
};
use std::sync::Arc;

#[derive(Clone, Copy)]
enum Case {
    LowLevel,
    ExpiredQuote,
    WrongVocation,
    ConfirmedPurchase(&'static str),
    RecoveredPurchase,
}

#[test]
fn character_below_level_twenty_cannot_buy_promotion() -> TestResult {
    run("p20_promotion_low_level", Case::LowLevel)
}

#[test]
fn thirty_second_old_promotion_quote_cannot_charge_the_character() -> TestResult {
    run("p20_promotion_expired_quote", Case::ExpiredQuote)
}

#[test]
fn enpa_rudra_refuses_to_promote_a_knight() -> TestResult {
    run("p20_promotion_wrong_vocation", Case::WrongVocation)
}

#[test]
fn eligible_vocations_pay_twenty_thousand_gold_at_level_twenty() -> TestResult {
    for (name, vocation) in [
        ("p20_promotion_knight", "knight"),
        ("p20_promotion_druid", "druid"),
        ("p20_promotion_paladin", "paladin"),
        ("p20_promotion_sorcerer", "sorcerer"),
        ("p20_promotion_monk", "monk"),
    ] {
        run(name, Case::ConfirmedPurchase(vocation))?;
    }
    Ok(())
}

#[test]
fn promotion_receipt_recovers_after_lost_reply_and_premium_expiry_for_exactly_one_fee() -> TestResult
{
    run("p20_promotion_lost_reply", Case::RecoveredPurchase)
}

fn run(name: &'static str, case: Case) -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(async move |admin| {
        let h = Harness::create_with_admission_seed(admin, name, false, false).await?;
        let result = purchase(&h, case).await;
        let cleanup = h.cleanup().await;
        result.and(cleanup)?;
        println!("POSTGRES_CASE_COMPLETED {name}");
        Ok(())
    })
}

async fn purchase(h: &Harness, case: Case) -> TestResult {
    // https://tibia.fandom.com/wiki/Vocation_Promotion documents level 20,
    // 20,000 gp and the vocation-specific promotion giver Enpa Rudra.
    let (npc_stem, level, expected) = match case {
        Case::LowLevel => (
            "king_tibianus",
            19,
            "You are not eligible for this service yet.",
        ),
        Case::ExpiredQuote => ("king_tibianus", 20, "The offer has expired."),
        Case::WrongVocation => (
            "enpa_rudra",
            20,
            "You are not eligible for this service yet.",
        ),
        Case::ConfirmedPurchase("monk") => ("enpa_rudra", 20, "You are now promoted."),
        Case::ConfirmedPurchase(_) | Case::RecoveredPurchase => {
            ("king_tibianus", 20, "You are now promoted.")
        }
    };
    let vocation = match case {
        Case::ConfirmedPurchase(vocation) => vocation,
        _ => "knight",
    };
    reset();
    // Compile content before opening the admission holder; cold Native setup can exceed
    // the holder's idle lifetime on a contended CI worker.
    let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, pin) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(world, "content-1")?;
    let recovery = super::house_transfer_fixtures::RecoverySource::start(h).await?;
    let request = super::house_transfer_fixtures::prepare_owned_session_request(h).await?;
    super::tutorial_vitals_fixture::publish_native_activation(h, &pin).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let active = controller.active().ok_or("active content")?;
    let room = pin.qualified_room().clone();
    let dependencies = Dependencies::with_content(
        pin.into_channel_pin(),
        room,
        active
            .native_gameplay()
            .ok_or("native gameplay")?
            .spell_book()
            .clone(),
    )?;
    let (coordinator, expire) = purchase_fixture::expiring_travel(id(40), &h.root).await?;
    let mut owner = dependencies.owner(h, &authority);
    owner.active_generation = Some(active);
    owner.evidence = &recovery.evidence;
    owner.premium_coordinator = Some(&coordinator);
    owner.admit_premium(id(40), dependencies.admitted.game_session_id);
    assert!(owner.premium_gate(id(40)).await.premium_current());
    let catalogue = NpcDataCatalogue::load(
        std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../content")),
        std::ffi::OsStr::new("world"),
        npc_catalogue_preproduction_limits(),
    )
    .map_err(debug)?;
    let model = catalogue.service_model_for_project().map_err(debug)?;
    owner
        .states
        .chat
        .install_npc_talk(Arc::new(NpcTalkBook::from_model(&model)));
    let session = dependencies.admitted.game_session_id;
    owner
        .states
        .chat
        .admit(session, "Fixture Hero", owner.owner_now());
    owner.states.chat.set_npc_service(session);
    let mut admitted = dependencies.admitted;
    super::srx3_activity_source_fixture::prepare_player_with_operation(
        h,
        &owner,
        &mut admitted,
        level,
        vocation,
        request.operation(),
    )
    .await?;
    let npc_key = format!("oteryn:npc.{npc_stem}");
    let [npc] = super::classic_quests_fixtures::install(&owner, &admitted, [&npc_key]).await?;
    super::item_look_fixtures::seed_main_backpack(h, &[("oteryn:item.tibia.i3043", 5)]).await?;
    let fence = admitted.item_fence.ok_or("active item fence")?;

    let position = async || {
        dependencies
            .runtime
            .lock()
            .await
            .read_actor_position(dependencies.actor)
            .map(|p| p.position())
            .map_err(debug)
    };
    let placement_before = position().await?;
    let before = purse(h).await?;
    assert_eq!(before, (0, 0, 0, 5));
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        BUNDLE_WORLD_OFFERED_CAPABILITIES,
        &[
            oteryn_protocol_oteryn::npc_service::CAPABILITY_NPC_SERVICE_V1,
            oteryn_protocol_oteryn::cyclopedia_character::CAPABILITY_CYCLOPEDIA_CHARACTER_V1,
        ],
    )
    .ok_or("NPC service capability")?;
    let disconnected = assert_promotion_dialogue(
        h,
        &owner,
        admitted,
        npc,
        if npc_stem == "king_tibianus" {
            "Hail King!"
        } else {
            "hi"
        },
        match case {
            Case::ExpiredQuote => Confirmation::Expired,
            Case::RecoveredPurchase => Confirmation::DropReply,
            _ => Confirmation::Current,
        },
        expected,
    )
    .await?;
    if matches!(case, Case::ConfirmedPurchase(_) | Case::RecoveredPurchase) {
        assert_eq!(purse(h).await?, (1, 1, 1, 3));
        let fee: i64 =
            sqlx::query_scalar("SELECT fee_gold_units FROM game_character_npc_purchase_receipts")
                .fetch_one(&h.pool)
                .await?;
        assert_eq!(fee, 20_000);
        // https://tibia.fandom.com/wiki/Vocation_Promotion gives the 30% death
        // experience reduction. The canonical level 20 to 21 span is 17,200.
        assert_eq!(death_forecast(&owner, admitted).await?, (20, true, 12_040));
        expire();
        assert!(!owner.premium_gate(id(40)).await.premium_current());
        assert_eq!(death_forecast(&owner, admitted).await?, (20, false, 17_200));
        // Retry without acknowledging the purchase reply, using the original command identity.
        let replay = owner
            .resume_npc_bank(
                dependencies.actor,
                UseCommand {
                    game_session_id: session,
                    command_id: 3,
                    item_fence: Some(fence),
                },
            )
            .await
            .ok_or("recoverable promotion receipt")?;
        assert_eq!(replay.disposition, NpcIntentDisposition::Ok);
        assert_eq!(
            replay.conversation.ok_or("recovered confirmation")?.lines,
            [expected]
        );
        assert_eq!(purse(h).await?, (1, 1, 1, 3));
        if matches!(case, Case::RecoveredPurchase) {
            assert_old_generation_is_refused(&owner, disconnected, npc).await?;
            assert_eq!(purse(h).await?, (1, 1, 1, 3));
        }
    } else {
        assert_eq!(purse(h).await?, before);
        assert_eq!(position().await?, placement_before);
    }
    Ok(())
}

async fn death_forecast(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult<(u32, bool, u64)> {
    use oteryn_protocol_oteryn::cyclopedia_character::{
        COMMAND_TYPE_CYCLOPEDIA_CHARACTER_TAB, protection,
    };
    let reply = owner
        .cyclopedia_character_wire(
            admitted,
            4,
            COMMAND_TYPE_CYCLOPEDIA_CHARACTER_TAB,
            &[protection::SELECTOR],
        )
        .await
        .map_err(|()| "death forecast route refused")?;
    let forecast = protection::Forecast::decode(&reply).ok_or("death forecast reply")?;
    Ok((
        forecast.level,
        forecast.promotion_benefit,
        forecast.pve.experience_lost,
    ))
}
