fn warehouse_capabilities(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult {
    use crate::gameplay_transport::capabilities::SelectedCapabilities;
    use crate::gameplay_transport::connection::FreshAdmissionAuthority;

    let mut capabilities = admitted
        .continuity
        .selected_capabilities
        .as_slice()
        .to_vec();
    capabilities.extend([
        oteryn_protocol_oteryn::quest_log::CAPABILITY_QUEST_LOG_V1,
        oteryn_protocol_oteryn::world_interaction::CAPABILITY_WORLD_INTERACTION_V1,
        oteryn_protocol_oteryn::world_object::CAPABILITY_ITEM_USE_V1,
        oteryn_protocol_oteryn::world_map::CAPABILITY_WORLD_MAP_VIEW_V1,
        oteryn_protocol_oteryn::world_spatial_entities::CAPABILITY_WORLD_SPATIAL_ENTITIES,
    ]);
    capabilities.sort_unstable();
    capabilities.dedup();
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &capabilities)
            .ok_or("Make Believe warehouse capabilities")?;
    Ok(())
}

async fn use_cargo_crate(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult<oteryn_protocol_oteryn::world_object::UseDisposition> {
    use super::questpc8_authored_programmes_fixtures::{object_target, use_target};
    use crate::map::overlay::TilePos;

    let position = TilePos {
        x: CARGO_CRATE.x,
        y: CARGO_CRATE.y,
        floor: CARGO_CRATE.floor,
    };
    let target = object_target(owner, position, 1)?;
    let command = admitted.continuity.next_command_id;
    use_target(owner, admitted, command, &target).await
}

async fn verify_crate_disguise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    actor: crate::foundation::ExactActorRef,
) -> TestResult {
    use super::classic_quests_fixtures::travel;
    use super::quest_world_callbacks_fixtures::{
        local, native_journal_description_and_resume, pin_scenario_future,
    };
    use super::questpc8_authored_programmes_fixtures::step;
    use crate::gameplay_transport::actor_spell::{
        SpellCastIntent, SpellTarget, condition_gated_cast,
    };
    use crate::gameplay_transport::connection::FreshAdmissionAuthority;
    use oteryn_gameplay_domain::domain::condition::ConditionGate;
    use oteryn_gameplay_foundation::foundation::condition::TemporaryDisplayedAppearance;
    use oteryn_protocol_oteryn::world_object::UseDisposition;
    use oteryn_protocol_oteryn::world_spatial::StepDirection;

    warehouse_capabilities(owner, admitted)?;
    let healing = SpellCastIntent {
        spell: std::num::NonZeroU32::new(3).ok_or("light healing index")?,
        target: SpellTarget::None,
        aim_at_target: false,
    };
    assert!(
        owner
            .spells
            .source_indexed(healing.spell)
            .is_some_and(|(spell, _)| !spell.aggressive)
    );

    travel(owner, admitted, BOARDING_APPROACH).await?;
    let command = admitted.continuity.next_command_id;
    step(owner, admitted, command, StepDirection::East).await?;
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .read_actor_position(actor)
            .map_err(debug)?
            .position(),
        local(BOARDING_APPROACH),
        "boarding refuses the player without the live crate disguise"
    );
    travel(owner, admitted, STOREHOUSE).await?;

    assert_eq!(
        use_cargo_crate(owner, admitted).await?,
        UseDisposition::Committed
    );
    {
        let (runtime, spell) = owner.quest_turn_with(&owner.states.spell_states).await;
        let player = spell
            .get(&runtime, actor, admitted.game_session_id)
            .ok_or("disguised player")?;
        let conditions = player.owned_conditions();
        let now = owner.owner_now().get();
        assert_eq!(
            conditions.spell_cast_gate(true, now),
            Err(ConditionGate::Powerless)
        );
        assert_eq!(
            condition_gated_cast(
                &runtime,
                &spell,
                owner.spells,
                actor,
                admitted.game_session_id,
                &healing,
                owner.owner_now(),
            ),
            Some(ConditionGate::Powerless)
        );
        assert!(conditions.speed_delta_at(now) < 0);
        let Some(TemporaryDisplayedAppearance::Item(crate_outfit)) =
            conditions.displayed_temporary_appearance_at(now)
        else {
            return Err("published cargo crate appearance was not applied".into());
        };
        assert_eq!(crate_outfit.definition_key(), "oteryn:item.tibia.i2471");
    }
    let journal = native_journal_description_and_resume(
        owner,
        admitted,
        "Make Believe",
        "Venore Storehouse",
        false,
    )
    .await?;
    assert!(journal.contains("disguised as a cargo crate"), "{journal}");

    travel(owner, admitted, BOARDING_APPROACH).await?;
    let command = admitted.continuity.next_command_id;
    step(owner, admitted, command, StepDirection::East).await?;
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .read_actor_position(actor)
            .map_err(debug)?
            .position(),
        local(SHIP_HOLD)
    );
    let session = admitted.game_session_id;
    let (held, _) = owner.paced_step(actor, session, StepDirection::West).await;
    assert_eq!(
        held.disposition,
        oteryn_protocol_oteryn::world_spatial::StepDisposition::Rejected
    );
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .read_actor_position(actor)
            .map_err(debug)?
            .position(),
        local(SHIP_HOLD)
    );

    let shutdown = oteryn_foundation::CancellationToken::new();
    let wait = async {
        let result = tokio::time::timeout(std::time::Duration::from_secs(12), async {
            let mut poll = tokio::time::interval(std::time::Duration::from_millis(100));
            loop {
                let at = owner
                    .runtime
                    .lock()
                    .await
                    .read_actor_position(actor)
                    .map_err(debug)?
                    .position();
                if at == local(SALGADORA_DOCK) {
                    return Ok::<(), Box<dyn std::error::Error>>(());
                }
                poll.tick().await;
            }
        })
        .await;
        shutdown.cancel();
        result?
    };
    let ((), arrived) = tokio::join!(
        pin_scenario_future(|| owner.run_source_owner_cycles(&shutdown)),
        wait
    );
    arrived?;
    let command = admitted.continuity.next_command_id;
    step(owner, admitted, command, StepDirection::West).await?;
    {
        let (runtime, spell) = owner.quest_turn_with(&owner.states.spell_states).await;
        assert_eq!(
            runtime
                .read_actor_position(actor)
                .map_err(debug)?
                .position(),
            local(SALGADORA_PLANK)
        );
        let player = spell
            .get(&runtime, actor, admitted.game_session_id)
            .ok_or("arrived player")?;
        let conditions = player.owned_conditions();
        let now = owner.owner_now().get();
        assert_eq!(conditions.spell_cast_gate(true, now), Ok(()));
        assert_eq!(
            condition_gated_cast(
                &runtime,
                &spell,
                owner.spells,
                actor,
                admitted.game_session_id,
                &healing,
                owner.owner_now(),
            ),
            None
        );
        assert_eq!(conditions.speed_delta_at(now), 0);
        assert_eq!(conditions.displayed_temporary_appearance_at(now), None);
    }
    let journal = native_journal_description_and_resume(
        owner,
        admitted,
        "Make Believe",
        "Venore Storehouse",
        true,
    )
    .await?;
    assert!(journal.contains("You boarded the supply ship"), "{journal}");
    assert_passage_journal(
        owner,
        actor,
        admitted.game_session_id,
        "You reached Salgadora. Speak to Mayor Pocaro.",
        true,
    )
    .await
}

async fn verify_warehouse_hazards(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    wayland: oteryn_protocol_oteryn::world_spatial_entities::EntityRef,
) -> TestResult {
    use super::classic_quests_fixtures::{talk, travel};
    use super::quest_world_callbacks_fixtures::{
        input_item, local, native_journal_description_and_resume,
    };
    use super::questpc8_authored_programmes_fixtures::step;
    use oteryn_gameplay_quests::quest::world_callbacks::Offering;
    use oteryn_protocol_oteryn::world_object::UseDisposition;
    use oteryn_protocol_oteryn::world_spatial::StepDirection;

    warehouse_capabilities(owner, admitted)?;
    let actor = admitted.runtime_actor.ok_or("warehouse player")?;
    for (index, x) in [32953, 32954].into_iter().enumerate() {
        assert_eq!(
            use_cargo_crate(owner, admitted).await?,
            UseDisposition::Committed
        );
        travel(owner, admitted, Position { x, ..STOREHOUSE }).await?;
        let command = admitted.continuity.next_command_id;
        step(owner, admitted, command, StepDirection::South).await?;
        {
            let (runtime, spell) = owner.quest_turn_with(&owner.states.spell_states).await;
            assert_eq!(
                runtime
                    .read_actor_position(actor)
                    .map_err(debug)?
                    .position(),
                local(Position {
                    x: WAYLAND.x - 1,
                    ..WAYLAND
                })
            );
            assert_eq!(
                spell
                    .get(&runtime, actor, admitted.game_session_id)
                    .ok_or("caught player")?
                    .owned_conditions()
                    .displayed_temporary_appearance_at(owner.owner_now().get()),
                None
            );
        }
        let journal = native_journal_description_and_resume(
            owner,
            admitted,
            "Make Believe",
            "Return to the Storehouse",
            false,
        )
        .await?;
        assert!(journal.contains("pay 500 gold"), "{journal}");
        let first = 3450 + u64::try_from(index)? * 4;
        talk(owner, admitted, wayland, first, "hi").await?;
        let offer = talk(owner, admitted, wayland, first + 1, "infiltration").await?;
        assert!(
            offer.iter().any(|line| line.contains("You have returned")),
            "{offer:?}"
        );
        let quote = talk(owner, admitted, wayland, first + 2, "yes").await?;
        assert!(
            quote.iter().any(|line| line.contains("500 gold")),
            "{quote:?}"
        );
        let fence = owner
            .current_quest_fence(admitted.game_session_id)
            .await
            .map_err(|()| "retry fence")?
            .ok_or("retry player")?;
        input_item(
            owner,
            fence.item_fence(),
            &Offering {
                position: WAYLAND,
                item: "oteryn:item.tibia.i3035".into(),
                count: 5,
            },
            840 + u64::try_from(index)?,
            true,
        )
        .await?;
        let paid = talk(owner, admitted, wayland, first + 3, "yes").await?;
        assert!(
            paid.iter()
                .any(|line| line.contains("arrangements are made")),
            "{paid:?}"
        );
        let fees: Vec<i64> = sqlx::query_scalar(
            "SELECT fee_gold_units FROM game_quest_reward_fees ORDER BY fee_gold_units",
        )
        .fetch_all(&h.pool)
        .await?;
        assert_eq!(fees, vec![500; index + 1]);
        let command = admitted.continuity.next_command_id;
        step(owner, admitted, command, StepDirection::North).await?;
        assert_eq!(
            owner
                .runtime
                .lock()
                .await
                .read_actor_position(actor)
                .map_err(debug)?
                .position(),
            local(STOREHOUSE)
        );
    }
    assert_eq!(
        use_cargo_crate(owner, admitted).await?,
        UseDisposition::Committed
    );
    Ok(())
}

async fn assert_passage_journal(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: crate::foundation::ExactActorRef,
    session: crate::foundation::GameSessionId,
    expected: &str,
    done: bool,
) -> TestResult {
    use crate::gameplay_transport::quest_log::{
        QuestLogContinuity, QuestLogObservation, QuestLogState,
    };
    use oteryn_protocol_oteryn::quest_log::{QuestLogQuery, QuestLogView, decode_quest_log};

    let observation = owner.quest_log_observation(actor, session, None).await;
    let QuestLogObservation::Changed(source) = &observation else {
        return Err("Make Believe journal unavailable".into());
    };
    let (quest_index, _) = source
        .titles()
        .into_iter()
        .find(|(_, title)| title == "Make Believe")
        .ok_or("Make Believe journal title")?;
    let mut continuity = QuestLogContinuity::FRESH;
    let detail = QuestLogState::default()
        .query(
            &mut continuity,
            &QuestLogQuery::Quest { quest_index },
            observation,
        )
        .ok_or("Make Believe journal query refused")?
        .map_err(debug)?;
    let Some(QuestLogView::Line(line)) = decode_quest_log(&detail.payload).map_err(debug)?.view
    else {
        return Err("Make Believe journal detail missing".into());
    };
    assert!(!line.completed);
    let mission = line
        .missions
        .iter()
        .find(|mission| mission.name == "Passage to Thalassara")
        .ok_or("Make Believe passage mission missing")?;
    assert_eq!(mission.done, done);
    assert_eq!(mission.text, expected);
    Ok(())
}
