//! The crypt journey stops before the missing Diremaw discovery.
//! Journal sources for Cursed Crypt and Ruined Columns:
//! https://tibia.fandom.com/wiki/Too_Hot_to_Handle_Quest/Spoiler#Cursed_Crypt
//! Crystal Shield and The Brainstealer follow the live too-hot-finale.json callbacks
//! and https://tibia.fandom.com/wiki/Too_Hot_to_Handle_Quest/Spoiler#Shield_Level_6.
use super::classic_quests_fixtures::{install_positions, progress, talk, travel};
use super::fixture::{Harness, debug, id};
use super::m39_bone_journey_fixtures::carried;
use super::too_hot_research_fixtures::use_object;
use super::{Dependencies, TestResult};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::quest_state::{QuestCause, QuestTransitionOutcome, QuestTransitionRequest};
use crate::durability::starter_grant::StarterTemplate;
use crate::foundation::ChannelContentPin;
use crate::foundation::{CommandId, CommandRef};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    ControllerBinding, FirstEntryOutcome, FreshAdmissionAuthority,
};
use crate::gameplay_transport::item_ref_admission::NativeItemWeights;
use crate::gameplay_transport::last_position::AdmissionPosition;
use crate::gameplay_transport::quest_log::{QuestLogLines, QuestLogObservation};
use crate::gameplay_transport::spell_premium_coordinator::{
    SpellPremiumCoordinator, purchase_fixture,
};
use oteryn_gameplay_quests::quest::{
    loader::load_embedded_quest_state,
    log::loader::load_embedded_quest_log,
    world_callbacks::{self, Position},
};
use oteryn_protocol_oteryn::world_object::UseDisposition::{Committed, Rejected};
use std::sync::Arc;
const NAME: &str = "too_hot_crypt";
const STAGE: &str = "oteryn:quest-progress/too-hot/stage";
const RECRUITMENT: &str =
    "oteryn:quest-transition/quest/u9_60/bigfoots_burden/quest_line_complete/npc_1";

#[test]
fn cursed_crypt_through_white_gem() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let started = std::time::Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_async_with_stack(
        256 << 20,
        async |admin| {
            super::reset();
            let h = Harness::create_with_admission_seed(admin, NAME, false, false).await?;
            eprintln!("POSTGRES_CASE_STARTED {NAME}");
            super::kill_reward_e2e_fixtures::scenario_thread::with_fixture(h, play).await
        },
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED {NAME} duration={:?} success={}",
        started.elapsed(),
        result.is_ok()
    );
    result
}

fn contact(npc: &str) -> TestResult<Position> {
    let placement = super::npc_placement_fixtures::published(npc)?.ok_or("crypt contact")?;
    let part = |key: &str| placement["cell"][key].as_u64().ok_or("contact coordinate");
    Ok(Position {
        x: part("x")?.try_into()?,
        y: part("y")?.try_into()?,
        floor: -i8::try_from(part("floor")?)?,
    })
}
async fn play(h: &Harness) -> TestResult {
    let request = super::prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let lowered = load_embedded_quest_state("content-1").map_err(debug)?;
    let world_id = super::fence(1)?.runtime_scope.world_id();
    let (controller, activation) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            world_id,
            "content-1",
        )?;
    let generation = controller.active().ok_or("active generation")?;
    let native = generation.native_gameplay().ok_or("native gameplay")?;
    let callbacks = world_callbacks::load()?;
    let find = |key: &str| {
        let key = format!("oteryn:quest-callback/{key}");
        callbacks
            .iter()
            .find(|row| row.key == key)
            .ok_or("crypt callback")
    };
    let coffin = find("too-hot/research-coffin")?;
    let level = find("m07/too-hot-column-01")?
        .minimum_level
        .ok_or("column level")?;
    let gnome = "oteryn:npc.gnomystery";
    let keeper = "oteryn:npc.brodraem_orcbeard";
    let entrance = contact(gnome)?;
    let start = Position {
        y: entrance.y + 1,
        ..entrance
    };
    let world = super::too_hot_research_fixtures::world(native)?;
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
    let deps = Dependencies::with_content_and_capacity(
        pin,
        activation.qualified_room().clone(),
        native.spell_book().clone(),
        4,
    )?;
    super::tutorial_vitals_fixture::publish_native_activation(h, &activation).await?;
    let (consumer, clock, activation, _) = purchase_fixture::current(id(40));
    h.root
        .latch_premium_activation(
            &activation.activation_id,
            activation.switch_over_us,
            activation.switch_over_us + 60_000_000,
        )
        .await
        .map_err(debug)?;
    let premium = SpellPremiumCoordinator::new(
        consumer,
        Some(clock),
        Some(activation),
        Some(h.root.clone()),
    );
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    let journal = load_embedded_quest_log(&lowered)?.content;
    let journal_index = u32::try_from(
        journal
            .active()
            .quests()
            .iter()
            .position(|entry| entry.key == coffin.quest && entry.shown_in_quest_log)
            .ok_or("missing crypt journal")?,
    )?;
    owner.quest_log_content = Some(QuestLogLines::new(journal.clone()).ok_or("journal bounds")?);
    owner.quest_catalogue = Some(Arc::new(lowered.catalogue().clone()));

    let mut admitted = deps.admitted;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "admission fence")?
        .ok_or("admission fence")?;
    let store = FreshAdmissionStore::from_root(h.root.clone());
    let current = store.current_session(admitted.game_session_id).await?;
    admitted.item_fence = Some(fence.item_fence());
    admitted.controller = Some(ControllerBinding {
        transport: current.current_transport().ok_or("controller")?,
        account_id: id(40),
    });
    let offered = crate::gameplay_transport::appearance_change::offer::offered(
        owner.offered_capabilities(),
        owner.appearance_available(),
    );
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(&offered, &[3, 4, 6, 11, 15, 16, 18, 25])
            .ok_or("journey capabilities")?;
    {
        let mut runtime = owner.runtime.lock().await;
        runtime
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        runtime
            .bind_attacker_lease(
                deps.actor,
                admitted.game_session_id,
                current.current_character_lease(),
            )
            .map_err(debug)?;
    }
    admitted.first_entry = FirstEntryOutcome::Positioned;
    assert!(owner.track_restored(
        admitted.game_session_id,
        deps.actor,
        &AdmissionPosition::FirstLogin,
        fence
    ));
    h.root
        .initialize_admission_equipment(
            &authority,
            &h.node,
            &fence.item_fence(),
            generation.identity().server_artifact_digest(),
            request.operation(),
        )
        .await
        .map_err(debug)?;
    h.root
        .grant_starter_items(
            &authority,
            &h.node,
            &fence.item_fence(),
            &NativeItemWeights(native),
            &StarterTemplate {
                definition: TypedDefinitionRef {
                    family: "Item".into(),
                    production_key: "oteryn:item.tibia.i2854".into(),
                    revision_ref: "definition-r1".into(),
                },
                ..StarterTemplate::main()
            },
        )
        .await
        .map_err(debug)?;
    owner.admit_progression_session(&mut admitted).await;
    let (facts, build) = super::character_build_fixtures::initialize_build(
        &owner,
        admitted.game_session_id,
        "monk",
        90,
    )
    .await?;
    assert!(facts.level < level);
    {
        let runtime = owner.runtime.lock().await;
        let mut spells = owner.states.spell_states.lock().await;
        assert!(
            spells
                .initialize(
                    &runtime,
                    deps.actor,
                    admitted.game_session_id,
                    facts,
                    (0, 0),
                    owner.owner_now(),
                )
                .is_some()
        );
        assert!(spells.load_owned_build(&runtime, deps.actor, admitted.game_session_id, &build));
    }
    owner.admit_quest_session(&admitted).await;
    owner.premium_coordinator = Some(&premium);
    let session = admitted.game_session_id;
    owner.admit_premium(id(40), session);
    let [investigator, brodraem] = install_positions(
        &owner,
        &admitted,
        [gnome, keeper],
        [entrance, contact(keeper)?],
    )
    .await?;
    talk(&mut owner, &admitted, investigator, 501, "hi").await?;
    talk(&mut owner, &admitted, investigator, 502, "favour").await?;
    let _ =
        super::qengine_rewards_fixtures::talk(&mut owner, &mut admitted, investigator, 503, "yes")
            .await?;
    assert_eq!(progress(&owner, &admitted, &authority, STAGE).await?, 0);

    // Prepare only the earlier quest through its published Recruitment transition.
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(|_| "quest fence")?
        .ok_or("quest fence")?;
    let mut slot = owner.revision_sequencer.acquire(fence.character_id).await;
    let outcome = slot
        .commit_quest_transition(
            owner.root,
            owner.character,
            owner.holder,
            fence,
            QuestTransitionRequest {
                transition_key: RECRUITMENT.into(),
                cause: QuestCause::Command(CommandRef::new(
                    session,
                    CommandId::new(504).map_err(debug)?,
                )),
            },
            Arc::clone(owner.quest_catalogue.as_ref().ok_or("catalogue")?),
        )
        .await
        .map_err(debug)?;
    assert!(
        matches!(outcome, QuestTransitionOutcome::Committed(_)),
        "{outcome:?}"
    );
    drop(slot);
    owner.refresh_quest_session(session, false).await;
    // Completed Recruitment alone must not bypass the level or Premium checks.
    for (attempt, expected) in [(0, 0), (1, 0), (2, 1)] {
        if attempt == 1 {
            super::qengine_outfit_stories_fixtures::earn_level(
                &owner, &admitted, &authority, level,
            )
            .await?;
            owner.states.level_refresh.mark([fence.character_id]);
            Box::pin(owner.refresh_level_up_vitals(deps.actor, session)).await;

            owner.premium_coordinator = None;
        } else if attempt == 2 {
            owner.premium_coordinator = Some(&premium);
            owner.admit_premium(id(40), session);
        }
        let id = 600 + attempt * 4;
        for (offset, word) in [(0, "hi"), (1, "talk"), (2, "favour")] {
            talk(&mut owner, &admitted, investigator, id + offset, word).await?;
        }
        let _ = super::qengine_rewards_fixtures::talk(
            &mut owner,
            &mut admitted,
            investigator,
            id + 3,
            "yes",
        )
        .await?;
        assert_eq!(
            progress(&owner, &admitted, &authority, STAGE).await?,
            expected,
            "intake attempt {attempt}"
        );
    }
    let at = coffin.selector.position.ok_or("coffin")?;
    let stand = Position { y: at.y + 1, ..at };
    travel(&owner, &admitted, stand).await?;
    assert_eq!(
        use_object(&mut owner, &mut admitted, coffin, 0).await?,
        Rejected
    );
    for (id, word) in [
        (508, "hi"),
        (509, "business"),
        (510, "incidents"),
        (511, "yes"),
    ] {
        talk(&mut owner, &admitted, brodraem, id, word).await?;
    }
    assert_eq!(progress(&owner, &admitted, &authority, STAGE).await?, 2);
    assert_eq!(
        use_object(&mut owner, &mut admitted, coffin, 0).await?,
        Committed
    );
    assert_eq!(
        use_object(&mut owner, &mut admitted, coffin, 1).await?,
        Rejected
    );
    for (item, count) in [(36543, 1), (36544, 1), (36545, 5)] {
        assert_eq!(carried(h, item).await?, count);
    }
    for (family, total, count) in [
        (
            "too-hot/sarcophagus",
            "oteryn:quest-progress/too-hot/sarcophagus-total",
            5,
        ),
        (
            "m07/too-hot-column",
            "oteryn:quest-progress/m07/too_hot/columns_repaired",
            3,
        ),
        (
            "too-hot/marble",
            "oteryn:quest-progress/too-hot/marble-total",
            4,
        ),
    ] {
        for i in 1..=count {
            let row = find(&format!("{family}-{i:02}"))?;
            assert_eq!(row.quest, coffin.quest);
            let at = row.selector.position.ok_or("repair cell")?;
            // Approach the two obstructed tiles from the side.
            let beside = match (family, i) {
                ("m07/too-hot-column", 2) => Position { x: at.x - 1, ..at },
                ("too-hot/marble", 3) => Position { x: at.x + 1, ..at },
                _ => Position { y: at.y + 1, ..at },
            };
            travel(&owner, &admitted, beside).await?;
            assert_eq!(
                use_object(&mut owner, &mut admitted, row, 0).await?,
                Committed,
                "{}",
                row.key
            );
            assert_eq!(progress(&owner, &admitted, &authority, total).await?, i);
        }
    }
    for item in [36543, 36544, 36545] {
        assert_eq!(carried(h, item).await?, 1);
    }
    travel(&owner, &admitted, stand).await?;
    assert_eq!(carried(h, 32769).await?, 0);
    // A second greeting may return dialogue but cannot pay again.
    for id in [515, 516] {
        talk(&mut owner, &admitted, brodraem, id, "hi").await?;
        assert_eq!(progress(&owner, &admitted, &authority, STAGE).await?, 3);
        assert_eq!(carried(h, 32769).await?, 1);
    }
    assert_eq!(
        use_object(&mut owner, &mut admitted, coffin, 1).await?,
        Rejected
    );
    let QuestLogObservation::Changed(source) =
        owner.quest_log_observation(deps.actor, session, None).await
    else {
        return Err("crypt journal unavailable".into());
    };
    let line = journal
        .line(&*source.copy, journal_index)
        .ok_or("crypt entry after repairs")?;
    assert!(!line.completed);
    assert_eq!(line.missions.len(), 2);
    assert!(line.missions.iter().all(|mission| mission.done));
    assert!(line.missions[0].text.contains("white gem"));
    assert!(line.missions[1].text.contains("3/3"));
    Ok(())
}
