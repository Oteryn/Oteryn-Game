use super::fixture::{Harness, debug};
use super::quest_world_callbacks_fixtures::{local, native_journal_description_and_resume, wire};
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use crate::gameplay_transport::connection::{ConnectionEnd, IDLE_LIVENESS, serve_admitted};
use crate::gameplay_transport::tcp_tls::{read_frame, write_frame};
use oteryn_gameplay_quests::quest::{
    make_believe::{CULT_INITIATE, QUEST, THALASSARA},
    world_callbacks::Position,
};
use oteryn_protocol_oteryn::{
    self as protocol, ClientCommandValue, MessageType, world_object,
    world_spatial::{self, StepDirection, StepDisposition},
};

pub(super) const NAME: &str = "make-believe-recifar-disguise";
pub(super) const GONG_VARIANT: &str = "gong";
pub(super) const STORY: &str = "oteryn:quest-progress/make-believe/story";
const CUSTODIAN: &str = "oteryn:creature.moonsilver_custodian";
const INITIATE: Position = at(34108, 32589, -7);
const WRONG_CORPSE: Position = at(34107, 32589, -7);
const CORPSE_APPROACH: Position = at(34107, 32590, -7);
pub(super) const START: Position = at(34106, 32621, -7);
const DIG_SITE: Position = at(34093, 32372, -8);
pub(super) const GONG_APPROACH: Position = at(34091, 32366, -8);
const EXCAVATION_APPROACH: Position = at(34138, 32633, -7);
const EXCAVATION: Position = at(34138, 32647, -7);
pub(super) const MARROW_VARIANT: &str = "marrow";
pub(super) const MARROW_APPROACH: Position = at(34054, 32656, -6);
const CASTLE_LANDING: Position = at(33988, 32640, -6);
const PRISON_APPROACH: Position = at(33992, 32662, -6);
const PRISON_LANDING: Position = at(34006, 32640, -6);

const fn at(x: u16, y: u16, floor: i8) -> Position {
    Position { x, y, floor }
}

pub(super) fn world(
    native: &crate::content::native_gameplay::NativeGameplayState,
    start: Position,
) -> TestResult<crate::map::boot::BundleWorld> {
    if start == MARROW_APPROACH {
        return super::qc_pinned_world::crop(
            native,
            start,
            &[CASTLE_LANDING, PRISON_APPROACH, PRISON_LANDING],
        );
    }
    super::qc_pinned_world::crop(
        native,
        start,
        &[START, INITIATE, DIG_SITE, EXCAVATION_APPROACH, EXCAVATION],
    )
}

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    prepare_quest_stage(owner, admitted, h, 3).await?;
    exercise_disguise(owner, admitted, h).await
}

pub(super) async fn exercise_gong(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    prepare_quest_stage(owner, admitted, h, 5).await?;
    solve_gong(owner, admitted).await
}

async fn prepare_quest_stage(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    stage: i64,
) -> TestResult {
    super::fresh_session_fixtures::publish_open_world_policy(h).await?;
    super::shards_research_fixtures::enable_native_views(owner, admitted)?;
    super::qengine_outfit_stories_fixtures::earn_level(owner, admitted, owner.character, 300)
        .await?;
    let hash = owner
        .quest_catalogue
        .as_ref()
        .and_then(|catalogue| catalogue.definition_hash(QUEST))
        .ok_or("saved Make Believe pin")?;
    super::qengine_outfit_stories_fixtures::seed_quest_prerequisites(
        h,
        owner,
        admitted,
        &[(STORY.into(), 3), (THALASSARA.into(), stage)],
        119,
    )
    .await?;
    super::qc_pinned_world::seed_unfinished_state(h, QUEST, &oteryn_world_bundle::npc::hex(&hash))
        .await?;
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
    Ok(())
}

async fn exercise_disguise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    let actor = admitted.runtime_actor.ok_or("Recifar player")?;
    step_to_gate(owner, admitted, StepDirection::East).await?;
    assert_eq!(stage(owner, admitted).await?, 3);
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .read_actor_position(actor)
            .map_err(debug)?
            .position(),
        local(START),
        "the native portal must refuse a player without the robe"
    );
    super::classic_quests_fixtures::travel(owner, admitted, CORPSE_APPROACH)
        .await
        .map_err(|error| format!("approach the Recifar initiation court: {error}"))?;
    super::questpc7_native_deaths_fixtures::prepare_native_hunter(owner, admitted).await?;
    let (wrong, right) = {
        let mut runtime = owner.runtime.lock().await;
        let pin = runtime.content_pin().clone();
        let wrong = runtime
            .realize_native_qualification_spawn_for_source(
                WRONG_CORPSE.x,
                pin.clone(),
                CUSTODIAN,
                local(WRONG_CORPSE),
            )
            .map_err(debug)?
            .actor;
        let right = runtime
            .realize_native_qualification_spawn_for_source(
                INITIATE.x,
                pin,
                CULT_INITIATE,
                local(INITIATE),
            )
            .map_err(debug)?
            .actor;
        (wrong, right)
    };
    super::questpc7_native_deaths_fixtures::lethal_creature(
        owner, admitted, wrong, 9010, CUSTODIAN,
    )
    .await?;
    super::questpc7_native_deaths_fixtures::lethal_creature(
        owner,
        admitted,
        right,
        9011,
        CULT_INITIATE,
    )
    .await?;
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .visible_corpses()
            .iter()
            .filter(|corpse| corpse.item.production_key == "oteryn:item.tibia.i54568")
            .count(),
        2
    );

    assert_eq!(
        corpse_use(owner, admitted, wrong.corpse_identity()).await?,
        world_object::UseDisposition::Rejected
    );
    assert_eq!(
        stage(owner, admitted).await?,
        3,
        "the corpse appearance alone can never earn entry"
    );
    let live_guard = {
        let mut runtime = owner.runtime.lock().await;
        let pin = runtime.content_pin().clone();
        runtime
            .realize_native_qualification_spawn_for_source(
                INITIATE.y,
                pin,
                CULT_INITIATE,
                local(INITIATE),
            )
            .map_err(debug)?
            .actor
    };
    assert_native_guard_target(owner, live_guard, Some(actor)).await?;
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(std::time::Duration::from_secs(2))
        .ok_or("Recifar USE clock")?;
    assert_eq!(
        corpse_use(owner, admitted, right.corpse_identity()).await?,
        world_object::UseDisposition::Committed
    );
    assert_eq!(stage(owner, admitted).await?, 4);
    assert_native_guard_target(owner, live_guard, None).await?;
    {
        let runtime = owner.runtime.lock().await;
        let states = owner.states.spell_states.lock().await;
        let conditions = states
            .get(&runtime, actor, admitted.game_session_id)
            .ok_or("Recifar player conditions")?
            .owned_conditions();
        assert!(
            crate::durability::reward_claim_mint::QuestActorConditionProof::wears_cult_look(
                conditions,
                owner.owner_now().get()
            )
        );
    }
    let journal = native_journal_description_and_resume(
        owner,
        admitted,
        "Make Believe",
        "Infiltrate the Cult",
        false,
    )
    .await?;
    assert!(journal.contains("wearing the cult robes"), "{journal}");
    super::classic_quests_fixtures::travel(owner, admitted, START).await?;
    assert_eq!(
        step_to_gate(owner, admitted, StepDirection::East).await?,
        StepDisposition::Moved
    );
    assert_eq!(stage(owner, admitted).await?, 5);
    {
        let runtime = owner.runtime.lock().await;
        assert_eq!(
            runtime
                .read_actor_position(actor)
                .map_err(debug)?
                .position(),
            local(DIG_SITE)
        );
        let states = owner.states.spell_states.lock().await;
        let conditions = states
            .get(&runtime, actor, admitted.game_session_id)
            .ok_or("dig site player conditions")?
            .owned_conditions();
        assert!(
            !crate::durability::reward_claim_mint::QuestActorConditionProof::wears_cult_look(
                conditions,
                owner.owner_now().get()
            )
        );
    }
    let receipts: Vec<String> = sqlx::query_scalar(
        "SELECT transition_key FROM game_character_quest_receipts
         WHERE transition_key IN ($1,$2) ORDER BY original_character_revision",
    )
    .bind(oteryn_gameplay_quests::quest::make_believe::CULT_CORPSE_USE)
    .bind(oteryn_gameplay_quests::quest::make_believe::CULT_PORTAL)
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(
        receipts,
        [
            oteryn_gameplay_quests::quest::make_believe::CULT_CORPSE_USE,
            oteryn_gameplay_quests::quest::make_believe::CULT_PORTAL
        ]
    );
    let journal = native_journal_description_and_resume(
        owner,
        admitted,
        "Make Believe",
        "Infiltrate the Cult",
        false,
    )
    .await?;
    assert!(journal.contains("Strike the gong"), "{journal}");
    Ok(())
}

async fn stage(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
) -> TestResult<i64> {
    let fence =
        super::death_ml_loss_composed_fixtures::current_fence(owner, admitted.game_session_id)
            .await?;
    let copy = owner
        .root
        .read_character_quest_state(owner.character, fence.character_id)
        .await
        .map_err(debug)?;
    copy.tracks()
        .get(THALASSARA)
        .copied()
        .ok_or_else(|| "Pocaro's saved clearance is missing".into())
}

async fn step_to_gate(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    direction: StepDirection,
) -> TestResult<StepDisposition> {
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(std::time::Duration::from_secs(2))
        .ok_or("Recifar STEP clock")?;
    let command = admitted.continuity.next_command_id;
    let reply = wire(
        owner,
        admitted,
        command,
        world_spatial::COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
        world_spatial::encode_step_intent(direction),
    )
    .await?;
    world_spatial::decode_step_result(&reply).map_err(debug)
}

async fn corpse_use(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    identity: [u8; 16],
) -> TestResult<world_object::UseDisposition> {
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let current = *admitted;
    let play = async move {
        use protocol::world_spatial_entities::{
            EntityDetail, EntityFields, decode_world_spatial_entities_snapshot_with_fields,
        };
        use tokio::io::AsyncWriteExt;
        let capabilities = current.continuity.selected_capabilities.as_slice();
        let mut selected = None;
        loop {
            let raw = read_frame(&mut client).await?;
            let frame = protocol::decode_wire_envelope(&raw).map_err(debug)?;
            match frame.message_type() {
                MessageType::SnapshotChunk => {
                    let (_, domains) =
                        protocol::decode_snapshot_chunk(frame.payload()).map_err(debug)?;
                    for domain in domains.into_iter().filter(|d| {
                        d.domain_id == world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY
                    }) {
                        let (snapshot, _) = decode_world_spatial_entities_snapshot_with_fields(
                            domain.payload,
                            EntityFields::selected(capabilities),
                        )
                        .map_err(debug)?;
                        selected = selected.or_else(|| {
                            snapshot.entities.iter().find_map(|payload| {
                                if payload.entity.identity != identity {
                                    return None;
                                }
                                match payload.detail {
                                    EntityDetail::Object { item_handle, .. }
                                    | EntityDetail::ObjectWithAppearance { item_handle, .. } => {
                                        item_handle
                                    }
                                    _ => None,
                                }
                            })
                        });
                    }
                }
                MessageType::SnapshotCommit => break,
                _ => {}
            }
        }
        let payload =
            world_object::encode_use_item_intent(selected.ok_or("native spatial corpse handle")?);
        let command = protocol::encode_client_command(
            current.continuity.connection_generation,
            &ClientCommandValue {
                command_id: current.continuity.next_command_id,
                command_type: world_object::COMMAND_TYPE_USE_INTENT,
                payload: &payload,
            },
        )
        .map_err(debug)?;
        write_frame(&mut client, &command).await?;
        loop {
            let raw = read_frame(&mut client).await?;
            let frame = protocol::decode_wire_envelope(&raw).map_err(debug)?;
            if frame.message_type() == MessageType::CommandResult {
                let result = protocol::decode_command_result(frame.payload()).map_err(debug)?;
                assert_eq!(result.command_id, current.continuity.next_command_id);
                client.shutdown().await?;
                return world_object::decode_use_result(result.payload).map_err(debug);
            }
        }
    };
    let (end, result) = tokio::join!(
        serve_admitted(&mut server, current, owner, IDLE_LIVENESS),
        play,
    );
    let ConnectionEnd::AdmittedThenDisconnected(next) = end else {
        return Err(format!("Recifar use connection ended: {end:?}").into());
    };
    *admitted = next;
    result
}

async fn solve_gong(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult {
    use super::classic_quests_fixtures::travel;
    use crate::gameplay_transport::connection::FreshAdmissionAuthority as _;
    use protocol::presentation::{PresentationEventKind, PresentationSource};
    use std::time::Duration;

    const GONG: Position = at(34091, 32367, -8);
    const COLORS: [(Position, Position, u32); 3] = [
        (at(34091, 32365, -8), at(34091, 32366, -8), 14),
        (at(34094, 32365, -8), at(34094, 32366, -8), 13),
        (at(34088, 32365, -8), at(34088, 32366, -8), 15),
    ];

    let actor = admitted.runtime_actor.ok_or("gong player")?;
    let session = admitted.game_session_id;
    travel(owner, admitted, EXCAVATION_APPROACH).await?;
    step_to_gate(owner, admitted, StepDirection::South).await?;
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .read_actor_position(actor)
            .map_err(debug)?
            .position(),
        local(EXCAVATION_APPROACH),
        "the dig-site portal requires a solved sequence"
    );
    travel(owner, admitted, GONG_APPROACH).await?;
    assert_eq!(
        use_world(owner, admitted, COLORS[0].0).await?,
        world_object::UseDisposition::Rejected
    );

    for attempt in 0..2 {
        travel(owner, admitted, GONG_APPROACH).await?;
        let (cursor, _) = owner
            .observe_sounds(actor, session, u64::MAX)
            .await
            .ok_or("exact live presentation cursor")?;
        assert_eq!(
            use_world(owner, admitted, GONG).await?,
            world_object::UseDisposition::Committed
        );
        // The durable writer accepts input after five whole seconds on its clock.
        let input_opens = tokio::time::Instant::now() + Duration::from_secs(6);
        assert_eq!(
            use_world(owner, admitted, COLORS[0].0).await?,
            world_object::UseDisposition::Rejected,
            "a button cannot interrupt the demonstration"
        );
        let stop = oteryn_foundation::CancellationToken::new();
        let swept = std::sync::Arc::new(tokio::sync::Notify::new());
        let run_owner = Box::pin(crate::durability::DurabilityRoot::with_background_holder(
            crate::gameplay_transport::source_item_cycle::SOURCE_OWNER_SWEEP_COMPLETE.scope(
                std::sync::Arc::clone(&swept),
                owner.run_source_owner_cycles(&stop),
            ),
        ));
        let lights = Box::pin(async {
            let result: TestResult<Vec<usize>> = async {
                loop {
                    swept.notified().await;
                    let (_, pulses) = owner
                        .observe_sounds(actor, session, cursor)
                        .await
                        .ok_or("private gong presentation")?;
                    let colors: Vec<_> = pulses
                        .into_iter()
                        .filter_map(|event| match event.kind {
                            PresentationEventKind::MagicEffect {
                                position,
                                effect_id,
                                source: PresentationSource::Own,
                            } => COLORS.iter().position(|(target, _, id)| {
                                let at = local(*target);
                                *id == effect_id
                                    && (position.x, position.y, position.floor)
                                        == (at.x, at.y, at.floor)
                            }),
                            _ => None,
                        })
                        .collect();
                    if colors.len() >= 5 {
                        return Ok(colors);
                    }
                }
            }
            .await;
            stop.cancel();
            result
        });
        let (_, colors) = tokio::time::timeout(Duration::from_secs(15), async {
            tokio::join!(run_owner, lights)
        })
        .await?;
        let colors = colors?;
        assert_eq!(
            colors.len(),
            5,
            "the client can see every cue, including recurrent colours"
        );
        tokio::time::sleep_until(input_opens).await;
        if attempt == 0 {
            let (wrong, approach, _) = COLORS[(colors[0] + 1) % COLORS.len()];
            travel(owner, admitted, approach).await?;
            assert_eq!(
                use_world(owner, admitted, wrong).await?,
                world_object::UseDisposition::Committed
            );
            assert_eq!(
                use_world(owner, admitted, wrong).await?,
                world_object::UseDisposition::Rejected,
                "a wrong key retires the attempt"
            );
            assert_eq!(stage(owner, admitted).await?, 5);
            continue;
        }
        for (index, color) in colors.into_iter().enumerate() {
            let (target, approach, _) = COLORS[color];
            travel(owner, admitted, approach).await?;
            assert_eq!(
                use_world(owner, admitted, target).await?,
                world_object::UseDisposition::Committed
            );
            assert_eq!(
                stage(owner, admitted).await?,
                if index == 4 { 6 } else { 5 }
            );
        }
    }

    travel(owner, admitted, EXCAVATION_APPROACH).await?;
    let disposition = step_to_gate(owner, admitted, StepDirection::South).await?;
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .read_actor_position(actor)
            .map_err(debug)?
            .position(),
        local(EXCAVATION),
        "the solved native portal must reach its published landing ({disposition:?})"
    );
    assert_eq!(disposition, StepDisposition::Moved);
    let journal = native_journal_description_and_resume(
        owner,
        admitted,
        "Make Believe",
        "Infiltrate the Cult",
        true,
    )
    .await?;
    assert!(
        journal.contains("admits you to the eastern excavation"),
        "{journal}"
    );
    Ok(())
}

async fn use_world(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    at: Position,
) -> TestResult<world_object::UseDisposition> {
    let target = super::questpc8_authored_programmes_fixtures::object_target(
        owner,
        crate::map::overlay::TilePos {
            x: at.x,
            y: at.y,
            floor: at.floor,
        },
        1,
    )?;
    let command = admitted.continuity.next_command_id;
    super::questpc8_authored_programmes_fixtures::use_target(owner, admitted, command, &target)
        .await
}

async fn assert_native_guard_target(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    guard: crate::foundation::ExactActorRef,
    expected: Option<crate::foundation::ExactActorRef>,
) -> TestResult {
    for _ in 0..4 {
        owner.clock_origin = owner
            .clock_origin
            .checked_sub(std::time::Duration::from_secs(1))
            .ok_or("Recifar guard think clock")?;
        Box::pin(owner.drain_monster_melee_at(owner.owner_now())).await;
        let states = owner.states.spell_states.lock().await;
        if states
            .monster_melee
            .creature_ai
            .state(guard)
            .is_some_and(|ai| ai.target() == expected)
        {
            return Ok(());
        }
    }
    let states = owner.states.spell_states.lock().await;
    let actual = states
        .monster_melee
        .creature_ai
        .state(guard)
        .ok_or("the native dispatcher admitted the Recifar guard's AI")?
        .target();
    assert_eq!(
        actual, expected,
        "the guard uses the live Recifar disguise when choosing its target"
    );
    Ok(())
}

pub(super) async fn exercise_marrow(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    use super::classic_quests_fixtures::{install_published, talk, travel};

    const TOPICS: [&str; 16] = [
        "capable",
        "prison",
        "explain",
        "samples",
        "interaction",
        "believers",
        "purpose",
        "creation",
        "failure",
        "god",
        "unpleasant",
        "stopped",
        "traitor",
        "abomination",
        "hesitate",
        "helping",
    ];
    prepare_quest_stage(owner, admitted, h, 6).await?;
    let actor = admitted.runtime_actor.ok_or("castle explorer")?;
    async fn read_position(
        owner: &ComposedFreshAdmission<'_, '_, '_>,
        actor: crate::foundation::ExactActorRef,
    ) -> TestResult<crate::foundation::MovementPositionSnapshot> {
        owner
            .runtime
            .lock()
            .await
            .read_actor_position(actor)
            .map_err(debug)
    }

    step_to_gate(owner, admitted, StepDirection::North).await?;
    assert_eq!(
        read_position(owner, actor).await?.position(),
        local(MARROW_APPROACH)
    );
    assert_eq!(stage(owner, admitted).await?, 6);

    super::qengine_outfit_stories_fixtures::seed_quest_prerequisites(
        h,
        owner,
        admitted,
        &[(THALASSARA.into(), 7)],
        120,
    )
    .await?;
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
    step_to_gate(owner, admitted, StepDirection::North).await?;
    assert_eq!(
        read_position(owner, actor).await?.position(),
        local(CASTLE_LANDING)
    );
    travel(owner, admitted, PRISON_APPROACH).await?;
    step_to_gate(owner, admitted, StepDirection::East).await?;
    assert_eq!(
        read_position(owner, actor).await?.position(),
        local(PRISON_LANDING)
    );

    let (bytes, _) = super::qc_pinned_world::artifact()?;
    let native_npcs = oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?.npcs;
    let [marrow] =
        install_published(owner, admitted, ["oteryn:npc.doctor_marrow"], &native_npcs).await?;
    let command = admitted.continuity.next_command_id;
    talk(owner, admitted, marrow, command, "hi").await?;
    let command = admitted.continuity.next_command_id;
    talk(owner, admitted, marrow, command, "helping").await?;
    assert_eq!(
        stage(owner, admitted).await?,
        7,
        "the last word cannot skip his explanation"
    );

    for topic in TOPICS {
        let command = admitted.continuity.next_command_id;
        talk(owner, admitted, marrow, command, topic).await?;
        assert_eq!(
            stage(owner, admitted).await?,
            if topic == "helping" { 8 } else { 7 }
        );
    }
    let journal = native_journal_description_and_resume(
        owner,
        admitted,
        "Make Believe",
        "Find Doctor Marrow",
        true,
    )
    .await?;
    assert!(journal.contains("Maior Domus"), "{journal}");
    Ok(())
}
