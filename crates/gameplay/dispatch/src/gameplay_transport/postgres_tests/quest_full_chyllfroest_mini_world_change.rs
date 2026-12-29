//! Chyllfroest is a World event. Its personal rewards use the Tinder Box tracks.
use super::{
    AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult,
    annihilator_route_fixtures::step,
    explorer_society_journey_fixtures::relocate,
    fixture::{Harness, debug, id},
    full_world_support::position,
    kill_reward_e2e_fixtures::scenario_thread,
    m39_bone_journey_fixtures::stage,
    qengine_outfit_stories_fixtures::quantity,
    quest_world_callbacks_fixtures::{input_item, local},
    questpc8_authored_programmes_fixtures::{object_target, use_target},
};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::gameplay_transport::{
    capabilities::SelectedCapabilities,
    connection::{FirstEntryOutcome, FreshAdmissionAuthority},
};
use crate::map::{overlay::TilePos, view::MapFacts};
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_quests::quest::{
    loader::load_embedded_quest_state,
    world_callbacks::{self, Callback, Offering, Position},
};
use oteryn_protocol_oteryn::{
    world_object::{MapUseTarget, UseDisposition, UseIntent, UseTarget, encode_item_use_intent},
    world_spatial::StepDirection::{East, North},
};
use std::{sync::Arc, time::Instant};

#[test]
fn seasonal_bridge_to_ursagrodon() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result = scenario_thread::run_async_with_stack(256 << 20, async |admin| {
        for open in [false, true] {
            super::reset();
            let h = Harness::create_with_admission_seed(admin.clone(), "chyllfroest", false, false)
                .await?;
            eprintln!("POSTGRES_DATABASE_STARTED chyllfroest open={open}");
            scenario_thread::with_fixture(h, async |h| play(h, open).await).await?;
        }
        Ok(())
    });
    eprintln!(
        "POSTGRES_CASE_COMPLETED seasonal_bridge_to_ursagrodon duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

fn tile(Position { x, y, floor }: Position) -> TilePos {
    TilePos { x, y, floor }
}

async fn play(h: &Harness, open: bool) -> TestResult {
    // May 1 (inclusive) and June 1, matching the two Berlin save fixtures.
    // The fixture clock installs once, so the closed season holds a scoped one until it moves.
    let closed_season = if open {
        h.root.set_test_quest_clock(1_777_593_600)?;
        None
    } else {
        Some(h.root.scoped_test_quest_clock(1_780_315_200)?)
    };
    let lowered = load_embedded_quest_state("content-1").map_err(debug)?;
    let callbacks = world_callbacks::load_for(lowered.catalogue())?;
    let row = |key: &str| {
        callbacks
            .iter()
            .find(|c| c.key.strip_prefix("oteryn:quest-callback/") == Some(key))
            .ok_or("Chyllfroest callback")
    };
    let bridge = row("tinder-box/closed-bridge-1")?;
    let gate = *bridge
        .selector
        .position_aliases
        .get(bridge.selector.position_aliases.len() / 2)
        .ok_or("middle of bridge")?;
    let approach = Position {
        y: gate.y + 1,
        ..gate
    };
    let landing = bridge.teleport.ok_or("closed bridge return")?;
    let start = tile(landing);
    let ascent = row("authored-tinder-box")?;
    let (event, _) =
        world_callbacks::world_change_requirement(&ascent.key).ok_or("summit World gate")?;
    let summit = ascent.selector.position.ok_or("summit")?;
    let bones = row("authored-tinder-box-bones")?;
    let ice = row("tinder-box/ice-3-20358-melt")?;
    let frozen = ice.selector.position.ok_or("frozen creature")?;
    let request = super::prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world_id = super::fence(1)?.runtime_scope.world_id();
    let (controller, activation) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            world_id,
            "content-1",
        )?;
    super::tutorial_vitals_fixture::publish_native_activation(h, &activation).await?;
    let generation = controller.active().ok_or("active content")?;
    let native = generation.native_gameplay().ok_or("native gameplay")?;
    let world = super::source_world_crop::compile_regions(
        tile(Position {
            y: frozen.y,
            floor: frozen.floor,
            ..gate
        }),
        TilePos {
            x: summit.x + 1,
            y: landing.y,
            floor: summit.floor,
        },
        start,
        native,
        |diag| {
            [gate, landing, summit, frozen]
                .iter()
                .any(|p| (p.x, p.y, p.floor) == (diag.x, diag.y, diag.floor))
        },
    )?;
    let cells = world
        .movement_cells(activation.qualified_room().movement_cells())
        .map_err(debug)?;
    let pin = ChannelContentPin::from_activation(
        world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        activation.frame_binding().digest(),
        world.map_revision_digest(),
        (
            i32::from(start.x),
            i32::from(start.y),
            -i16::from(start.floor),
        ),
    );
    let deps = Dependencies::with_content(
        pin,
        activation.qualified_room().clone(),
        native.spell_book().clone(),
    )?;
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    owner.quest_catalogue = Some(Arc::new(lowered.catalogue().clone()));
    let premium = super::qengine_endgame_stories_fixtures::current_premium(h).await?;
    owner.premium_coordinator = Some(&premium);
    super::seasonal_callbacks_fixtures::seed(&mut owner, h, event, open).await?;
    let mut admitted = deps.admitted;
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[4, 6, 13, 15, 16])
            .ok_or("journey capabilities")?;
    let actor = admitted.runtime_actor.ok_or("admitted actor")?;
    let session = admitted.game_session_id;
    let transport = admitted.controller.ok_or("admitted controller")?.transport;
    let (outcome, item_fence, decided) =
        Box::pin(owner.initialize_first_entry(&request, session, transport, actor)).await;
    assert_eq!(outcome, FirstEntryOutcome::Positioned);
    let decided = decided.ok_or("admission position")?;
    admitted.first_entry = outcome;
    admitted.item_fence = Some(item_fence.ok_or("admission item fence")?);
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(|()| "admission fence")?
        .ok_or("current character")?;
    assert!(owner.track_restored(session, actor, &decided, fence));
    owner.admit_premium(id(40), session);
    owner.admit_progression_session(&mut admitted).await;
    owner.admit_quest_session(&admitted).await;
    assert!(owner.session_premium_gate(session).await.premium_current());
    let track = &ascent.storage[0].track;
    assert_eq!(stage(h, track).await?, None);
    assert_eq!(position(&owner, actor).await?, local(landing));
    super::desert_earned_route_fixtures::walk_to(&mut owner, &mut admitted, approach).await?;
    step(&mut owner, &mut admitted, North).await?;
    if open {
        assert_eq!(position(&owner, actor).await?, local(gate));
        // Cross both diagonal lines of selectors and reach the island side.
        let second = Position {
            y: gate.y - 1,
            ..gate
        };
        assert!(
            row("tinder-box/closed-bridge-2")?
                .selector
                .matches_position(second)
        );
        for cell in [
            second,
            Position {
                y: second.y - 1,
                ..second
            },
        ] {
            step(&mut owner, &mut admitted, North).await?;
            assert_eq!(position(&owner, actor).await?, local(cell));
        }
    } else {
        assert_eq!(position(&owner, actor).await?, local(landing));
        // Isolate the save predicate from the UTC use window for a stranded player.
        drop(closed_season);
        h.root.set_test_quest_clock(1_777_593_600)?;
    }
    assert_eq!(stage(h, track).await?, None);
    relocate(
        &owner,
        &admitted,
        Position {
            x: summit.x - 1,
            ..summit
        },
    )
    .await?;
    step(&mut owner, &mut admitted, East).await?;
    assert_eq!(position(&owner, actor).await?, local(summit));
    if !open {
        assert_eq!(stage(h, track).await?, None);
        claim(&mut owner, &mut admitted, bones, UseDisposition::Rejected).await?;
        assert_eq!(stage(h, track).await?, None);
        return Ok(());
    }
    assert_eq!(stage(h, track).await?, Some(ascent.storage[0].set));
    let tinder = &bones
        .effects
        .item_reward
        .as_ref()
        .ok_or("tinder box reward")?
        .item;
    let horn = &ice.item_on_target.as_ref().ok_or("melting horn")?.item;
    let melts = [
        ice,
        row("tinder-box/ice-3-20359-melt")?,
        row("tinder-box/ice-3-20360-melt")?,
    ];
    let grant = melts[2]
        .effects
        .mount_reward
        .as_ref()
        .ok_or("Ursagrodon")?
        .grant_key();
    let unlocks = || {
        sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM game_account_appearance_unlocks WHERE unlock_key=$1",
        )
        .bind(&grant)
        .fetch_one(&h.pool)
    };
    let account = id(40);
    let icy_glare = || {
        sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM game_account_achievements
             WHERE account_id=encode($1,'hex')::uuid AND achievement_key=$2",
        )
        .bind(account.as_slice())
        .bind("oteryn:achievement/icy_glare")
        .fetch_one(&h.pool)
    };
    assert_eq!(unlocks().await?, 0);
    assert_eq!(icy_glare().await?, 0);
    assert_eq!(quantity(h, tinder).await?, 0);
    claim(&mut owner, &mut admitted, bones, UseDisposition::Committed).await?;
    assert_eq!(stage(h, track).await?, Some(bones.storage[0].set));
    // Earn another box for the replay. Crystal checks the deadline inclusively.
    h.root.advance_test_quest_clock(72_000)?;
    claim(&mut owner, &mut admitted, bones, UseDisposition::Rejected).await?;
    assert_eq!(quantity(h, tinder).await?, 1);
    h.root.advance_test_quest_clock(1)?;
    claim(&mut owner, &mut admitted, bones, UseDisposition::Committed).await?;
    assert_eq!(quantity(h, tinder).await?, 2);
    let stand = Position {
        x: frozen.x + 1,
        ..frozen
    };
    relocate(&owner, &admitted, stand).await?;
    super::qd_world_fixtures::select_talk_capabilities(&owner, &mut admitted, &[11, 18])?;
    let target = tile(frozen);
    let ordinal = u8::try_from(ice.selector.ordinal.ok_or("ice ordinal")?)?;
    let original = owner
        .bundle_map()
        .ok_or("map")?
        .overlay
        .base()
        .tile(frozen.x, frozen.y, frozen.floor)
        .ok_or("ice tile")?
        .ids()[usize::from(ordinal)];
    let appearance = |owner: &ComposedFreshAdmission<'_, '_, '_>| -> TestResult<u16> {
        Ok(owner
            .bundle_map()
            .ok_or("map")?
            .facts
            .base_entry(target, ordinal, original)
            .ok_or("live ice")?
            .appearance_id)
    };
    let index = native.item_index().ok_or("item definitions")?;
    let tool = index
        .definition_ref("Item", horn, "definition-r1")
        .ok_or("melting horn")?;
    for replay in [false, true] {
        assert_eq!(quantity(h, horn).await?, 0);
        craft(
            &owner,
            &mut admitted,
            stand,
            tinder,
            401 + u64::from(replay),
        )
        .await?;
        assert_eq!(quantity(h, tinder).await?, i64::from(!replay));
        assert_eq!(quantity(h, horn).await?, 1);
        for melt in melts {
            assert_eq!(Some(appearance(&owner)?), melt.selector.appearance);
            owner.clock_origin = owner
                .clock_origin
                .checked_sub(std::time::Duration::from_secs(2))
                .ok_or("use clock")?;
            owner
                .states
                .quest_callbacks
                .fixture_outcome_roll
                .store(100, std::sync::atomic::Ordering::Relaxed);
            let payload = encode_item_use_intent(&UseIntent {
                target: UseTarget::ItemByDefinition(tool),
                use_with: None,
                use_with_position: None,
                use_with_map_item: Some(MapUseTarget::Object(object_target(
                    &owner, target, ordinal,
                )?)),
            })
            .map_err(debug)?;
            let _clock = owner.freeze_owner_clock_for_test();
            let (next, result, _) = super::item_craft_fixtures::exchange(
                &owner,
                admitted,
                admitted.continuity.next_command_id,
                &payload,
                Some(tool),
            )
            .await?;
            admitted = next;
            if replay {
                assert_eq!(result, UseDisposition::Rejected);
                assert_eq!(quantity(h, horn).await?, 1);
                assert_eq!(Some(appearance(&owner)?), ice.selector.appearance);
                break;
            }
            assert_eq!(result, UseDisposition::Committed);
            assert_eq!(Some(appearance(&owner)?), melt.effects.transform);
            let final_melt = melt.effects.mount_reward.is_some();
            assert_eq!(quantity(h, horn).await?, i64::from(!final_melt));
            assert_eq!(
                stage(h, &melt.storage[0].track).await?,
                Some(melt.storage[0].set)
            );
            assert_eq!(unlocks().await?, i64::from(final_melt));
            assert_eq!(icy_glare().await?, i64::from(final_melt));
            if final_melt {
                // The full crop has other decays. Crystal resets the ice after ten minutes.
                let map = owner.bundle_map().ok_or("map")?;
                assert_eq!(melt.effects.reset_after_ms, Some(600_000));
                let due = owner.owner_now().get() + 600_000_000;
                map.facts.expire_movement_items(due - 2);
                assert_eq!(map.facts.next_movement_decay_time(), Some(due));
                assert_eq!(map.facts.expire_movement_items(due - 1), 0);
                assert_eq!(Some(appearance(&owner)?), melt.effects.transform);
                assert_eq!(map.facts.expire_movement_items(due), 1);
                assert_eq!(Some(appearance(&owner)?), ice.selector.appearance);
            }
        }
        assert_eq!(unlocks().await?, 1);
        assert_eq!(icy_glare().await?, 1);
        assert_eq!(stage(h, &ice.storage[0].track).await?, Some(1));
    }
    Ok(())
}

async fn claim(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    bones: &Callback,
    expected: UseDisposition,
) -> TestResult {
    let at = tile(bones.selector.position.ok_or("bones")?);
    let ordinal = u8::try_from(bones.selector.ordinal.ok_or("bones ordinal")?)?;
    let target = object_target(owner, at, ordinal)?;
    let cmd = admitted.continuity.next_command_id;
    assert_eq!(use_target(owner, admitted, cmd, &target).await?, expected);
    Ok(())
}

async fn craft(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    stand: Position,
    tinder: &str,
    n: u64,
) -> TestResult {
    // Only the tradable Chakoya drop is supplied externally.
    let fireproof = "oteryn:item.tibia.i20356";
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "quest fence")?
        .ok_or("quest fence")?;
    input_item(
        owner,
        fence.item_fence(),
        &Offering {
            position: stand,
            item: fireproof.into(),
            count: 1,
        },
        n,
        true,
    )
    .await?;
    let items = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .and_then(|native| native.item_index())
        .ok_or("craft definitions")?;
    let source = items
        .definition_ref("Item", tinder, "definition-r1")
        .ok_or("tinder box")?;
    let target = items
        .definition_ref("Item", fireproof, "definition-r1")
        .ok_or("fireproof horn")?;
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::ItemByDefinition(source),
        use_with: None,
        use_with_map_item: None,
        use_with_position: None,
    })
    .map_err(debug)?;
    let (next, result, _) = super::item_craft_fixtures::exchange_carried(
        owner,
        *admitted,
        admitted.continuity.next_command_id,
        &payload,
        Some(source),
        Some(target),
    )
    .await?;
    *admitted = next;
    assert_eq!(result, UseDisposition::Committed);
    Ok(())
}
