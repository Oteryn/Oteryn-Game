//! One Premium character at the New Frontier wardrobe, then both of Cael's exchanges.
//! Fandom Warmaster Outfits Quest/Spoiler and Crystal 201189f8 action_outfit.lua, cael.lua.
use super::classic_quest_native_fixtures::use_object;
use super::classic_quests_fixtures::{install_positions, progress, talk};
use super::fixture::{Harness, debug, id};
use super::qengine_voucher_stories_fixtures::{mask, quantity};
use super::{AdmittedSession, ComposedFreshAdmission};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::foundation::{ChannelContentPin, WorldId};
use crate::gameplay_transport::quest_log::{QuestLogLines, QuestLogObservation};
use crate::gameplay_transport::{
    connection::FreshAdmissionAuthority,
    spell_premium_coordinator::{SpellPremiumCoordinator, purchase_fixture},
};
use crate::map::overlay::TilePos;
use oteryn_gameplay_quests::quest::{
    log, reward_callbacks,
    world_callbacks::{Callback, Position},
};
use oteryn_protocol_oteryn::world_object::UseDisposition;
use std::time::Instant;

const NAME: &str = "warmaster_outfits_full_journey";

#[test]
fn warmaster_outfits_full_journey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_async_with_stack(
        256 << 20,
        async |admin| {
            let h = Harness::create_with_admission_seed(admin, NAME, true, false).await?;
            eprintln!("POSTGRES_CASE_STARTED {NAME}");
            let result = scenario(&h).await;
            h.cleanup().await?;
            result
        },
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED {NAME} duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

fn tile(pos: Position) -> TilePos {
    TilePos {
        x: pos.x,
        y: pos.y,
        floor: pos.floor,
    }
}

async fn scenario(h: &Harness) -> TestResult {
    let wardrobe = super::quest_world_callbacks_fixtures::callback("l1-warmaster-wardrobe")?;
    let at = wardrobe.selector.position.ok_or("wardrobe position")?;
    let start = Position { y: at.y + 1, ..at };
    let lowered = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
        .map_err(debug)?;
    let rewards = reward_callbacks::offered_rows(lowered.catalogue())?;

    let serpent = rewards
        .iter()
        .find(|row| row.key.ends_with("/l1-warmaster-crest"))
        .ok_or("Nobori")?;
    let tribal = rewards
        .iter()
        .find(|row| row.key.ends_with("/l1-warmaster-tribal-complete"))
        .ok_or("Kabuto")?;
    let npc = serpent.npc.as_str();
    assert_eq!(npc, tribal.npc);
    assert_eq!(wardrobe.quest, serpent.quest);
    let log = log::loader::load_embedded_quest_log(&lowered)?;
    let placement = super::npc_placement_fixtures::published(npc)?.ok_or("Cael placement")?;
    let cell = &placement["cell"];
    let contact = Position {
        x: u16::try_from(cell["x"].as_u64().ok_or("x")?)?,
        y: u16::try_from(cell["y"].as_u64().ok_or("y")?)?,
        floor: -i8::try_from(cell["floor"].as_u64().ok_or("floor")?)?,
    };

    let beside = Position {
        y: contact.y + 1,
        ..contact
    };
    // Prepare level 80, Premium and the two marketable crests bought elsewhere.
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

    let map = super::source_world_crop::compile_regions(
        tile(Position {
            x: contact.x.min(at.x),
            y: contact.y.min(at.y),
            floor: contact.floor.min(at.floor),
        }),
        tile(Position {
            x: contact.x.max(at.x),
            y: beside.y.max(start.y),
            floor: contact.floor.max(at.floor),
        }),
        tile(start),
        generation.native_gameplay().ok_or("native")?,
        |d| {
            [at, start, contact, beside]
                .iter()
                .any(|p| (p.x, p.y, p.floor) == (d.x, d.y, d.floor))
        },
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
    owner.quest_catalogue = Some(std::sync::Arc::new(lowered.catalogue().clone()));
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

    owner.quest_log_content = Some(QuestLogLines::new(log.content).ok_or("journal bounds")?);
    let items = &[
        (serpent.take[0].item.as_str(), 1),
        (tribal.take[0].item.as_str(), 1),
    ];
    super::item_look_fixtures::seed_main_backpack(h, items).await?;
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
        .ok_or("quest capabilities")?;
    super::qengine_outfit_stories_fixtures::earn_level(&owner, &admitted, &authority, 80).await?;

    prior_mission(&owner, &admitted, &wardrobe).await?;
    let session = admitted.game_session_id;
    let line = &wardrobe.storage[0].track;
    let door = &wardrobe.storage[1].track;
    assert_eq!(progress(&owner, &admitted, &authority, line).await?, 26);
    assert_eq!(progress(&owner, &admitted, &authority, door).await?, 0);
    stage(h, &owner, &admitted, 0).await?;
    let object = map
        .base()
        .tile(at.x, at.y, at.floor)
        .ok_or("wardrobe tile")?;
    let ordinal = (0..=u8::MAX)
        .find(|&i| object.appearance(i) == wardrobe.selector.appearance)
        .ok_or("native wardrobe")?;
    admitted.item_fence = Some(
        super::soul_war_fixtures::current(&owner, session)
            .await?
            .item_fence(),
    );
    assert_eq!(
        use_object(&mut owner, &mut admitted, at, ordinal).await?,
        UseDisposition::Committed
    );
    assert_eq!(progress(&owner, &admitted, &authority, door).await?, 1);
    stage(h, &owner, &admitted, 1).await?;
    super::l6_native_signs_fixtures::relocate(&owner, deps.actor, session, beside).await?;
    let [cael] = install_positions(&owner, &admitted, [npc], [contact]).await?;
    let greet = talk(&mut owner, &admitted, cael, 100, "hi").await?;
    assert!(
        greet
            .iter()
            .any(|s| s.contains("learning new things about Zao"))
    );
    // A confirmation before the quote cannot spend either crest.
    super::qengine_rewards_fixtures::talk_outcome(&mut owner, &mut admitted, cael, 101, "yes")
        .await?;
    stage(h, &owner, &admitted, 1).await?;
    for (id, kind, step) in [(102, "serpent", 2), (104, "tribal", 3)] {
        let prompt = talk(&mut owner, &admitted, cael, id, "crest").await?;
        assert_eq!(
            prompt,
            [format!(
                "Oh, wow! Now THAT is an interesting relic! Can I have that {kind} crest?"
            )]
        );
        let answer = talk(&mut owner, &admitted, cael, id + 1, "yes").await?;
        assert_eq!(
            answer,
            [
                "Thank you! Let me reward you with something I stumbled across recently and which might fit your warmaster outfit perfectly."
            ]
        );
        stage(h, &owner, &admitted, step).await?;
    }
    for (id, word) in [(106, "crest"), (107, "yes")] {
        super::qengine_rewards_fixtures::talk_outcome(&mut owner, &mut admitted, cael, id, word)
            .await?;
    }
    stage(h, &owner, &admitted, 3).await?;
    assert_eq!(progress(&owner, &admitted, &authority, line).await?, 27);
    Ok(())
}

async fn stage(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    a: &AdmittedSession,
    step: usize,
) -> TestResult {
    owner.refresh_quest_session(a.game_session_id, false).await;
    let QuestLogObservation::Changed(source) = owner
        .observe_quest_log(a.runtime_actor.ok_or("actor")?, a.game_session_id, None)
        .await
    else {
        return Err("Warmaster log unavailable".into());
    };
    let (index, _) = source
        .titles()
        .into_iter()
        .find(|(_, name)| name == "Warmaster Outfits Quest")
        .ok_or("Warmaster journal")?;
    let line = source
        .content
        .0
        .line(&*source.copy, index)
        .ok_or("journal line")?;
    assert_eq!(line.completed, step == 3);
    assert_eq!(line.missions.len(), step.max(1));
    for (i, m) in line.missions.iter().enumerate() {
        assert_eq!(
            m.name,
            ["Warmaster Outfit", "Nobori Addon", "Kabuto Addon"][i]
        );
        assert_eq!(m.done, i < step);
    }
    assert_eq!(quantity(h, 10199).await?, i64::from(step < 2));
    assert_eq!(quantity(h, 10198).await?, i64::from(step < 3));
    let grants:Vec<String>=sqlx::query_scalar("SELECT unlock_key FROM game_account_appearance_unlock_receipts WHERE source_kind='quest' ORDER BY unlock_key").fetch_all(&h.pool).await?;
    assert_eq!(
        grants,
        (0..step)
            .map(|i| format!("oteryn:outfit.warmaster/quest-grant/{i}"))
            .collect::<Vec<_>>()
    );
    if step > 0 {
        mask(owner, a, "oteryn:outfit.warmaster", [0, 0, 1, 3][step]).await?;
    }
    let awards:i64=sqlx::query_scalar("SELECT count(*) FROM game_account_achievements WHERE achievement_key='oteryn:achievement/master_of_war'").fetch_one(&h.pool).await?;
    assert_eq!(awards, i64::from(step == 3));
    Ok(())
}

// Prepare only the parent mission's wardrobe prerequisites with a fenced
// transition. The live catalogue remains installed for every player command.
async fn prior_mission(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    callback: &Callback,
) -> TestResult {
    use crate::durability::quest_state::{
        QuestCause, QuestTransitionOutcome, QuestTransitionRequest,
    };
    use crate::foundation::{CommandId, CommandRef};
    use oteryn_gameplay_quests::quest::{
        QuestComparison, QuestEffect, QuestEffectKind, QuestStateCatalogue, QuestTransition,
    };
    let canonical = owner.quest_catalogue.as_ref().ok_or("catalogue")?;
    let seed = "oteryn:quest-transition/fixture/prior-wardrobe-mission";
    let tracks = callback
        .storage
        .iter()
        .map(|s| canonical.track(&s.track).cloned().ok_or("prior track"))
        .collect::<Result<Vec<_>, _>>()?;
    let transition = QuestTransition {
        key: seed.into(),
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
        world_change: None,
    };
    let catalogue = std::sync::Arc::new(
        QuestStateCatalogue::new(canonical.content_revision(), tracks, vec![transition])
            .map_err(debug)?,
    );
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "fence")?
        .ok_or("fence")?;
    let mut slot = owner.revision_sequencer.acquire(fence.character_id).await;
    let result = slot
        .commit_quest_transition(
            owner.root,
            owner.character,
            owner.holder,
            fence,
            QuestTransitionRequest {
                transition_key: seed.into(),
                cause: QuestCause::Command(CommandRef::new(
                    admitted.game_session_id,
                    CommandId::new(900).map_err(debug)?,
                )),
            },
            catalogue,
        )
        .await
        .map_err(debug)?;
    assert!(matches!(result, QuestTransitionOutcome::Committed(_)));
    drop(slot);
    Ok(())
}
