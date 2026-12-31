//! Krailos slice. Premium and nearby NPCs are arranged. The flask and
//! surrounding water come from the published source region.
use super::{
    AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult,
    classic_quest_native_fixtures::use_object,
    classic_quests_fixtures::{install_with_offsets, talk, talk_expecting},
    fixture::{Harness, debug, id, run},
    prepare_current_session,
    quest_collect_owed_fixtures::{receipts, track, tracks},
    quest_world_callbacks_fixtures::callback,
};
use crate::foundation::{ChannelContentPin, WorldId};
use crate::gameplay_transport::{
    connection::FreshAdmissionAuthority,
    spell_premium_coordinator::{SpellPremiumCoordinator, purchase_fixture},
};
use crate::map::overlay::TilePos;
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_protocol_oteryn::{npc_service::NpcIntentDisposition, world_object::UseDisposition};
use std::time::Instant;

#[test]
fn krailos_starts_and_daily_flask() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "krailos_starts_and_daily_flask",
        256 << 20,
        || {
            run(async move |admin| {
                let h = Harness::create_with_admission_seed(admin, "krailos", true, false).await?;
                let result = scenario(&h).await;
                h.cleanup().await?;
                result
            })
        },
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED krailos_starts_and_daily_flask duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

// Same admission and session fencing as quest_routes_fixtures::scenario.
async fn scenario(h: &Harness) -> TestResult {
    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world_id = WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, activated) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            world_id,
            "content-1",
        )?;
    let generation = controller.active().ok_or("generation")?;
    let pos = callback("authored-krailos-floating-green-flask")?
        .selector
        .native
        .ok_or("flask")?
        .position;
    let start = Position {
        x: pos.x - 1,
        ..pos
    };
    let tile = |x, y| TilePos {
        x,
        y,
        floor: pos.floor,
    };
    let map = super::source_world_crop::world(
        tile(pos.x - 3, pos.y - 3),
        tile(pos.x + 3, pos.y + 3),
        tile(start.x, start.y),
        generation.native_gameplay().ok_or("native")?,
    )?;
    let cells = map
        .movement_cells(activated.qualified_room().movement_cells())
        .map_err(debug)?;
    let frame = map.frame_binding_digest(world_id);
    let entry = (
        i32::from(start.x),
        i32::from(start.y),
        -i16::from(start.floor),
    );
    let room = activated
        .qualified_room()
        .bundle_view(
            cells.clone(),
            frame,
            map.map_revision_digest(),
            crate::content::NativeEntryStart {
                x: entry.0,
                y: entry.1,
                floor: entry.2,
            },
        )
        .ok_or("bundle room")?;
    let pin = ChannelContentPin::from_activation(
        world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        frame,
        map.map_revision_digest(),
        entry,
    );
    let deps = Dependencies::with_content_and_capacity(
        pin,
        crate::content::qualify_native_entry_room(world_id).map_err(debug)?,
        crate::spell::cast::v1_spell_book().map_err(debug)?,
        8,
    )?;
    let (consumer, clock, activation, _) = purchase_fixture::current(id(40));
    h.root
        .latch_premium_activation(
            &activation.activation_id,
            activation.switch_over_us,
            activation.switch_over_us + 60_000_000,
        )
        .await?;
    let premium = SpellPremiumCoordinator::new(
        consumer,
        Some(clock),
        Some(activation),
        Some(h.root.clone()),
    );
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    owner.rooms = crate::gameplay_transport::SeamRooms::new(Some(&room), Some(&room));
    owner.quest_catalogue = Some(std::sync::Arc::new(
        oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
            .map_err(debug)?
            .catalogue()
            .clone(),
    ));
    let mut admitted = deps.admitted;
    owner.premium_coordinator = Some(&premium);
    owner.admit_premium(id(40), admitted.game_session_id);
    assert!(
        owner
            .session_premium_gate(admitted.game_session_id)
            .await
            .premium_current()
    );
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice())
        .bind(generation.identity().server_artifact_digest().as_slice())
        .bind(generation.identity().client_artifact_digest().as_slice())
        .bind(frame.as_slice()).execute(&h.pool).await?;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(debug)?
        .ok_or("fence")?;
    let fresh = super::fresh_fixture::fresh::Source::new(0)?.request()?;
    h.root
        .initialize_admission_equipment(
            &authority,
            &h.node,
            &fence.item_fence(),
            generation.identity().server_artifact_digest(),
            fresh.operation(),
        )
        .await
        .map_err(debug)?;
    super::item_look_fixtures::seed_main_backpack(h, &[]).await?;
    super::qengine_outfit_stories_fixtures::seed_production_progression_context(
        h,
        &owner,
        admitted.game_session_id,
    )
    .await?;
    super::w11_journey_session::prepare(&deps, &owner, &mut admitted).await?;
    // Wire capabilities from support/classic_quest_native_fixtures.rs:903-918.
    admitted.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(
            owner.offered_capabilities(),
            &[
                4,
                6,
                11,
                oteryn_protocol_oteryn::world_spatial::CAPABILITY_PACED_MOVEMENT_V1,
                15,
                18,
                oteryn_protocol_oteryn::world_spatial::CAPABILITY_DIAGONAL_MOVEMENT_V1,
            ],
        )
        .ok_or("classic quest capabilities")?;
    exercise(&mut owner, &mut admitted, h).await
}

async fn exercise(
    o: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    let cb = callback("authored-krailos-floating-green-flask")?;
    let flask = cb.selector.native.ok_or("flask")?;
    let reward = cb.effects.item_reward.as_ref().ok_or("shark teeth")?;
    assert_eq!(reward.item, "oteryn:item.tibia.i22649");
    let [clock] = cb.state_operations.as_slice() else {
        return Err("daily clock".into());
    };
    let carried = async |key: &str| -> TestResult<i64> {
        Ok(sqlx::query_scalar("SELECT coalesce(sum(i.quantity),0)::bigint FROM game_quest_callback_carried(encode($1,'hex')::uuid,encode($2,'hex')::uuid) c JOIN game_item_instances i ON i.item_instance_id=c.item WHERE i.lifecycle=1 AND i.definition_production_key=$3")
        .bind(id(41).as_slice()).bind(id(42).as_slice()).bind(key).fetch_one(&h.pool).await?)
    };
    // Asking for a mission only opens an offer. Acceptance commits the first stage.
    let [larek, ghorza, grubokk, nibble, vuzrog] = install_with_offsets(
        o,
        a,
        [
            "oteryn:npc.larek",
            "oteryn:npc.ghorza",
            "oteryn:npc.grubokk",
            "oteryn:npc.nibble",
            "oteryn:npc.vuzrog",
        ],
        Some([(-1, 0), (0, 1), (-1, 1), (1, 1), (0, -1)]),
    )
    .await?;
    let before = tracks(h).await?;
    for (npc, n) in [(larek, 100), (grubokk, 110), (nibble, 120), (vuzrog, 130)] {
        assert!(!talk(o, a, npc, n, "hi").await?.is_empty());
        assert!(!talk(o, a, npc, n + 1, "quest").await?.is_empty());
        talk(o, a, npc, n + 2, "bye").await?;
        assert_eq!(tracks(h).await?, before);
    }
    // No acceptance before greeting or offer.
    assert!(
        talk_expecting(
            o,
            a,
            ghorza,
            140,
            "yes",
            NpcIntentDisposition::NoConversation
        )
        .await?
        .is_empty()
    );
    assert!(!talk(o, a, ghorza, 141, "hi").await?.is_empty());
    assert!(talk(o, a, ghorza, 142, "water").await?.is_empty());
    assert!(!talk(o, a, ghorza, 143, "quest").await?.is_empty());
    assert_eq!(tracks(h).await?, before);
    assert!(!talk(o, a, ghorza, 144, "yes").await?.is_empty());
    talk(o, a, ghorza, 145, "bye").await?;
    assert_eq!(track(h, "oteryn:quest-progress/krailos/hunger").await?, 1);
    assert_eq!(track(h, "oteryn:quest-progress/krailos/started").await?, 1);
    for (id, word) in [(150, "hi"), (151, "quest"), (152, "yes")] {
        assert!(!talk(o, a, larek, id, word).await?.is_empty());
    }
    talk(o, a, larek, 153, "bye").await?;
    assert_eq!(track(h, "oteryn:quest-progress/krailos/hungry").await?, 1);
    for key in ["oteryn:item.tibia.i4867", "oteryn:item.tibia.i22651"] {
        assert_eq!(carried(key).await?, 1);
    }
    assert_eq!(carried(&reward.item).await?, 0);
    assert_eq!(track(h, &clock.track).await?, 0);
    assert_eq!(
        use_object(o, a, flask.position, flask.ordinal).await?,
        UseDisposition::Committed
    );
    let used = track(h, &clock.track).await?;
    assert!(used > 0);
    assert_eq!(carried(&reward.item).await?, i64::from(reward.count));
    assert_eq!(
        use_object(o, a, flask.position, flask.ordinal).await?,
        UseDisposition::Rejected
    );
    assert_eq!(track(h, &clock.track).await?, used);
    assert_eq!(carried(&reward.item).await?, i64::from(reward.count));
    assert_eq!(receipts(h, &cb.key, None).await?, 1);
    Ok(())
}
