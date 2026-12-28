//! Short path. Prepare the five level-20 builds and a shovel, then move the
//! same Paladin from the dungeon landing to the distant gate approach.
//! The gate, rite, both independent claims and exit use the live map.
use super::fixture::{Harness, debug, id, run};
use crate::gameplay_transport::connection::FreshAdmissionAuthority;

use super::{Dependencies, TestResult, prepare_current_session};

use crate::content::channel_content_pin::ChannelContentPin;
use crate::durability::character_build::{
    BuildCause, BuildChangeRequest, BuildCommitOutcome, BuildOccurrence, convert_vocation,
};
use crate::durability::character_progression::{
    ExperienceAwardRequest, ExperienceCommitOutcome, ExperienceRewardOccurrence,
};

use crate::foundation::{
    ChannelRuntimeV1, CharacterLease, ExactActorRef, GameSessionId, MovementLocalPosition,
};

use crate::gameplay_transport::{
    ComposedFreshAdmission,
    connection::{AdmittedSession, FirstEntryOutcome},
};

use crate::map::overlay::TilePos;

use oteryn_gameplay_quests::quest::world_callbacks::{Offering, Position};

use oteryn_protocol_oteryn::world_object::UseDisposition;

use oteryn_simulation_determinism::ExactI64;

const KEY: &str = "oteryn:quest-callback/desert-dungeon-party-rite";

use super::desert_earned_route_fixtures::{enter, step, use_id, walk_to};
use super::quest_world_callbacks_fixtures::input_item;
use super::reward_journey_fixtures::object;
use oteryn_protocol_oteryn::world_object::{
    MapUseTarget, UseIntent, UseTarget, encode_item_use_intent,
};
use oteryn_protocol_oteryn::world_spatial::StepDirection;
const NAME: &str = "desert_dungeon_short_path";
const SHOVEL: &str = "oteryn:item.tibia.i3457";
// Fandom short path, Mapper 127.137 / 125.93 / 7, verified in region-z07-x127-y125.b3.
const PILE: TilePos = TilePos {
    x: 32649,
    y: 32093,
    floor: -7,
};

#[test]
fn desert_dungeon_short_path() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = std::time::Instant::now();
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(NAME, 256 << 20, journey)?;
    eprintln!(
        "POSTGRES_CASE_COMPLETED {NAME} duration={:?}",
        start.elapsed()
    );
    Ok(())
}

fn journey() -> TestResult {
    run(async |admin| {
        let h = Harness::create_with_admission_seed(admin, NAME, false, false).await?;
        let version: String = sqlx::query_scalar("SHOW server_version_num")
            .fetch_one(&h.pool)
            .await?;
        println!("DESERT_SHORT_PATH POSTGRES_CASE_OBSERVED server_version_num={version}");
        let callback = oteryn_gameplay_quests::quest::world_callbacks::load()?
            .into_iter()
            .find(|row| row.key == KEY)
            .ok_or("source five-vocation party/offering callback missing")?;
        let party = callback
            .effects
            .party_transfer
            .as_ref()
            .ok_or("party transfer")?;
        assert_eq!(party.stations.len(), 5);
        assert_eq!(party.stations[4].vocation, "monk");
        assert_eq!(callback.offerings[4].item, "oteryn:item.tibia.i50181");
        let fresh = prepare_current_session(&h).await?;
        let evidence = super::house_transfer_fixtures::RecoverySource::start(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let mut deps = Dependencies::new()?;
        let (controller, activated) =
            super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                deps.admitted.world_id,
                "content-1",
            )?;
        let generation = controller.active().ok_or("generation")?;
        let native = generation.native_gameplay().ok_or("native")?;

        let start = TilePos {
            x: PILE.x + 1,
            ..PILE
        };
        let world = super::source_world_crop::compiled_region(
            TilePos {
                x: PILE.x - 1,
                y: 32059,
                floor: -8,
            },
            TilePos {
                x: 32681,
                y: 32102,
                floor: PILE.floor,
            },
            start,
            native,
        )?;
        let pile = object(&world, PILE, 606, None)?;
        let selector = &callback.selector;
        let pos = selector.position.ok_or("lever tile")?;
        let mut lever = object(
            &world,
            TilePos {
                x: pos.x,
                y: pos.y,
                floor: pos.floor,
            },
            selector.appearance.ok_or("lever appearance")?,
            selector.unique,
        )?;
        super::desert_earned_route_fixtures::assert_source_bindings(&world)?;
        let cells = world
            .movement_cells(activated.qualified_room().movement_cells())
            .map_err(debug)?;
        let pin = ChannelContentPin::from_activation(
            deps.admitted.world_id,
            1,
            generation.identity().server_artifact_digest(),
            generation.identity().client_artifact_digest(),
            activated.frame_binding().digest(),
            world.map_revision_digest(),
            (
                i32::from(start.x),
                i32::from(start.y),
                -i16::from(start.floor),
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
            8,
            pin,
        )
        .map_err(debug)?;
        let reservation = runtime
            .reserve_fresh_session(deps.admitted.game_session_id)
            .map_err(debug)?;
        deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        deps.runtime = tokio::sync::Mutex::new(runtime);
        super::tutorial_vitals_fixture::publish_native_activation(&h, &activated).await?;
        super::maintain_ready(&h.root).await?;
        let mut sessions = Vec::new();
        for (n, starting_vocation) in [(0, "Monk"), (1, "Monk"), (2, "Monk"), (3, "Knight")] {
            let character =
                create_peer(&h, &authority, &evidence.evidence, n, starting_vocation).await?;
            sessions.push(
                super::activity_deadline_paging_fixtures::admit_created_member(
                    &h,
                    &evidence.evidence,
                    n,
                    character,
                )
                .await?,
            );
        }
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = Some(generation);
        owner.test_step_wait_receipts = Some(true);
        owner.evidence = &evidence.evidence;
        owner.movement_cells = (&cells).into();
        let state = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
            .map_err(debug)?;
        let journal =
            oteryn_gameplay_quests::quest::log::loader::load_embedded_quest_log(&state)?.content;
        owner.quest_catalogue = Some(std::sync::Arc::new(state.catalogue().clone()));
        owner.quest_log_content = Some(
            crate::gameplay_transport::quest_log::QuestLogLines::new(journal).ok_or("quest log")?,
        );
        let mut admitted = deps.admitted;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        select_capabilities(&owner, &mut admitted)?;
        let equipment_fence = current(&owner, admitted.game_session_id)
            .await?
            .item_fence();
        h.root
            .initialize_admission_equipment(
                &authority,
                &h.node,
                &equipment_fence,
                generation.identity().server_artifact_digest(),
                fresh.operation(),
            )
            .await
            .map_err(debug)?;
        h.root
            .grant_starter_items(
                &authority,
                &h.node,
                &equipment_fence,
                &crate::gameplay_transport::item_ref_admission::NativeItemWeights(native),
                &crate::durability::starter_grant::StarterTemplate {
                    definition: crate::durability::item_mint::TypedDefinitionRef {
                        family: "Item".into(),
                        production_key: "oteryn:item.tibia.i2854".into(),
                        revision_ref: "definition-r1".into(),
                    },
                    ..crate::durability::starter_grant::StarterTemplate::main()
                },
            )
            .await
            .map_err(debug)?;

        owner.admit_progression_session(&mut admitted).await;
        let mut members = Vec::new();
        for (station, session) in [
            sessions[0],
            sessions[1],
            admitted.game_session_id,
            sessions[2],
            sessions[3],
        ]
        .into_iter()
        .enumerate()
        {
            let actor = if session == admitted.game_session_id {
                deps.actor
            } else {
                let mut runtime = owner.runtime.lock().await;
                let reservation = runtime.reserve_fresh_session(session).map_err(debug)?;
                let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
                runtime
                    .initialize_pinned_test_position(
                        actor,
                        super::quest_world_callbacks_fixtures::local(party.stations[station].from),
                    )
                    .map_err(debug)?;
                actor
            };
            let mut peer = admitted;
            peer.game_session_id = session;
            peer.runtime_actor = Some(actor);
            owner.admit_progression_session(&mut peer).await;
            let progression = owner
                .progression_binding(session)
                .ok_or_else(|| format!("progression binding station {station}"))?;
            let fence = current(&owner, session).await?;
            assert!(matches!(
                h.root
                    .commit_character_experience(
                        &authority,
                        &h.node,
                        fence,
                        ExperienceAwardRequest {
                            occurrence: ExperienceRewardOccurrence::from_bytes(id(
                                180 + u8::try_from(station)?
                            ))
                            .map_err(debug)?,
                            amount: ExactI64::new(98800),
                            context: progression.context.clone(),
                            policy_revision: progression.policy_revision.clone(),
                            reward_revision: progression.reward_revision.clone(),
                            policy: progression.policy.clone(),
                        }
                    )
                    .await
                    .map_err(debug)?,
                ExperienceCommitOutcome::Committed(_)
            ));
            let formula = native.training_formula().ok_or("formula")?;
            let before = h
                .root
                .read_character_build_state(&authority, fence.character_id)
                .await
                .map_err(debug)?;
            let build = convert_vocation(formula, &before, &party.stations[station].vocation)
                .map_err(|error| format!("vocation conversion at station {station}: {error:?}"))?;
            assert!(matches!(
                h.root
                    .commit_character_build(
                        &authority,
                        &h.node,
                        current(&owner, session).await?,
                        BuildChangeRequest {
                            occurrence: BuildOccurrence::from_bytes(id(
                                190 + u8::try_from(station)?
                            ))
                            .map_err(debug)?,
                            cause: if before.vocation() == "none" {
                                BuildCause::VocationChoice
                            } else {
                                BuildCause::VocationTrial
                            },
                            before,
                            after: build.clone(),
                            pruned_stance: None,
                        },
                        formula
                    )
                    .await
                    .map_err(|error| format!("vocation commit at station {station}: {error:?}"))?,
                BuildCommitOutcome::Committed(_)
            ));
            let fence = current(&owner, session).await?;
            let facts =
                match crate::gameplay_transport::spell_character_facts::load_character_cast_facts(
                    &h.root,
                    &authority,
                    fence.character_id,
                )
                .await
                {
                    crate::gameplay_transport::spell_character_facts::CastFactsLoad::Ready {
                        facts,
                        ..
                    } => facts,
                    _ => return Err("owned Character facts unavailable".into()),
                };
            assert_eq!(facts.level, 20);
            {
                let mut runtime = owner.runtime.lock().await;
                runtime
                    .bind_attacker_lease(
                        actor,
                        session,
                        CharacterLease::new(
                            crate::foundation::CharacterId::decode(fence.character_id.as_bytes())
                                .map_err(debug)?,
                            fence.character_lease_generation,
                        )
                        .map_err(debug)?,
                    )
                    .map_err(debug)?;
                let mut states = owner.states.spell_states.lock().await;
                assert!(
                    states
                        .initialize(&runtime, actor, session, facts, (0, 0), owner.owner_now())
                        .is_some()
                );
                assert!(states.load_owned_build(&runtime, actor, session, &build));
            }
            owner.refresh_quest_session(session, false).await;
            members.push((actor, session));
        }

        let shovel = Offering {
            position: Position {
                x: start.x,
                y: start.y,
                floor: start.floor,
            },
            item: SHOVEL.into(),
            count: 1,
        };
        let fence = current(&owner, admitted.game_session_id).await?;
        input_item(&owner, fence.item_fence(), &shovel, 290, true).await?;
        admitted.item_fence = Some(fence.item_fence());
        let reference = native
            .item_index()
            .and_then(|index| index.definition_ref("Item", SHOVEL, "definition-r1"))
            .ok_or("native shovel")?;
        let dig = encode_item_use_intent(&UseIntent {
            target: UseTarget::Item(std::num::NonZeroU64::MIN),
            use_with_map_item: Some(MapUseTarget::Object(pile)),
            use_with: None,
            use_with_position: None,
        })
        .map_err(debug)?;
        let (next, outcome, _) = super::rust_lottery_fixtures::exchange(
            &owner,
            admitted,
            admitted.continuity.next_command_id,
            &dig,
            Some(reference),
            None,
        )
        .await?;
        admitted = next;
        assert_eq!(outcome, UseDisposition::Committed, "open Jakundaf pile");
        step(&mut owner, &mut admitted, StepDirection::West).await?;
        assert_eq!(
            super::full_world_support::position(&owner, deps.actor).await?,
            MovementLocalPosition {
                x: i32::from(PILE.x),
                y: i32::from(PILE.y),
                floor: 1 - i16::from(PILE.floor)
            }
        );

        relocate(
            &owner,
            deps.actor,
            admitted.game_session_id,
            Position {
                x: 32673,
                y: 32101,
                floor: -8,
            },
        )
        .await?;
        enter(&mut owner, &mut admitted).await?;
        let (last, others) = callback.offerings.split_last().ok_or("offerings")?;
        for (index, item) in others.iter().enumerate() {
            input_item(
                &owner,
                current(&owner, admitted.game_session_id)
                    .await?
                    .item_fence(),
                item,
                300 + u64::try_from(index)?,
                false,
            )
            .await?;
        }
        walk_to(&mut owner, &mut admitted, party.stations[2].from).await?;
        assert!(
            super::full_world_support::journey_quest_line(&owner, &admitted, &callback.quest)
                .await?
                .1
                .is_none()
        );
        let before = positions(&owner, &members).await?;
        // Crystal checks the altars on the return stroke. No Monk offering yet.
        for expected in [UseDisposition::Committed, UseDisposition::Rejected] {
            let command = admitted.continuity.next_command_id;
            assert_eq!(
                use_id(&mut owner, &mut admitted, command, &lever).await?,
                expected
            );
            lever.expected_revision += 1;
        }
        assert_eq!(burns(&h).await?, 0);
        assert_eq!(positions(&owner, &members).await?, before);
        input_item(
            &owner,
            current(&owner, admitted.game_session_id)
                .await?
                .item_fence(),
            last,
            304,
            false,
        )
        .await?;
        for _ in 0..2 {
            let command = admitted.continuity.next_command_id;
            assert_eq!(
                use_id(&mut owner, &mut admitted, command, &lever).await?,
                UseDisposition::Committed
            );
            lever.expected_revision += 1;
        }
        assert_eq!(burns(&h).await?, i64::try_from(callback.offerings.len())?);
        for (landing, station) in positions(&owner, &members)
            .await?
            .iter()
            .zip(&party.stations)
        {
            assert_eq!(
                *landing,
                super::quest_world_callbacks_fixtures::local(station.to)
            );
        }
        assert!(
            super::full_world_support::journey_quest_line(&owner, &admitted, &callback.quest)
                .await?
                .1
                .is_some()
        );
        let chests = super::quest_catalogue_chests_fixtures::cases_including(|key| {
            key == "oteryn:reward-claim.kv.desert2"
        })?;
        for (index, claim) in [
            "oteryn:reward-claim.kv.desert1",
            "oteryn:reward-claim.kv.desert2",
        ]
        .into_iter()
        .enumerate()
        {
            let chest = chests
                .iter()
                .find(|c| c.claim == claim)
                .ok_or_else(|| format!("missing {claim}"))?;
            let (x, y, floor) = chest.position;
            walk_to(&mut owner, &mut admitted, Position { x, y: y + 1, floor }).await?;
            let target = object(
                &world,
                TilePos { x, y, floor },
                chest.appearance,
                Some(chest.unique),
            )?;
            for expected in [UseDisposition::Committed, UseDisposition::NothingToUse] {
                let command = admitted.continuity.next_command_id;
                assert_eq!(
                    use_id(&mut owner, &mut admitted, command, &target).await?,
                    expected,
                    "{claim}"
                );
            }
            let pack = h
                .root
                .read_character_backpack(&authority, fence.character_id)
                .await
                .map_err(debug)?
                .ok_or("backpack")?;
            assert_eq!(
                pack.entries.len(),
                index + 2,
                "shovel plus one root per chest"
            );
            let reward = &pack
                .entries
                .iter()
                .find(|e| e.item.definition.production_key == chest.root)
                .ok_or("claimed root")?
                .item;
            assert_eq!(reward.quantity, chest.quantity);
            let children:Vec<(String,i64)>=sqlx::query_as("SELECT i.definition_production_key,i.quantity FROM game_item_nested_entries e JOIN game_item_instances i USING(item_instance_id) WHERE e.parent_item_instance_id=encode($1,'hex')::uuid ORDER BY e.placement_ordinal LIMIT 10")
                .bind(reward.item_instance_id.as_slice()).fetch_all(&h.pool).await?;
            assert_eq!(
                children,
                chest
                    .contents
                    .iter()
                    .map(|(key, count, _)| (key.clone(), *count))
                    .collect::<Vec<_>>()
            );
            let claims: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM game_reward_claims WHERE claim_production_key=$1",
            )
            .bind(claim)
            .fetch_one(&h.pool)
            .await?;
            assert_eq!(claims, 1);
        }
        walk_to(
            &mut owner,
            &mut admitted,
            Position {
                x: 32671,
                y: 32061,
                floor: -8,
            },
        )
        .await?;
        step(&mut owner, &mut admitted, StepDirection::North).await?;
        assert_eq!(
            super::full_world_support::position(&owner, deps.actor).await?,
            MovementLocalPosition {
                x: 32671,
                y: 32059,
                floor: 7
            }
        );
        drop(owner);
        drop(evidence);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}

async fn current(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    session: GameSessionId,
) -> TestResult<crate::durability::character_progression::CurrentCharacterGameplayFence> {
    owner
        .current_quest_fence(session)
        .await
        .map_err(|_| "fence")?
        .ok_or_else(|| "current session".into())
}

fn select_capabilities(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult {
    let offered = owner.offered_capabilities();
    let mut selected = std::collections::BTreeSet::new();

    let mut pending = vec![
        4,
        6,
        11,
        13,
        15,
        16,
        18,
        oteryn_protocol_oteryn::world_spatial::CAPABILITY_DIAGONAL_MOVEMENT_V1,
    ];
    while let Some(key) = pending.pop() {
        if selected.insert(key) {
            pending.extend(
                offered
                    .iter()
                    .find(|row| row.id == key)
                    .ok_or("capability")?
                    .requires
                    .iter()
                    .copied(),
            );
        }
    }
    admitted.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(
            offered,
            &selected.into_iter().collect::<Vec<_>>(),
        )
        .ok_or("selected")?;
    Ok(())
}

async fn burns(h: &Harness) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT count(*) FROM game_quest_callback_consumptions WHERE transition_key=$1",
    )
    .bind(KEY)
    .fetch_one(&h.pool)
    .await?)
}

async fn positions(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    members: &[(ExactActorRef, GameSessionId)],
) -> TestResult<Vec<MovementLocalPosition>> {
    let runtime = owner.runtime.lock().await;
    members
        .iter()
        .map(|(actor, _)| {
            runtime
                .read_actor_position(*actor)
                .map(|p| p.position())
                .map_err(debug)
        })
        .collect()
}

async fn relocate(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    session: GameSessionId,
    to: Position,
) -> TestResult {
    let map = owner.bundle_map().ok_or("map")?;
    let closed = crate::map::floor::BundleDoors(map.facts.doors());
    let mut runtime = owner.runtime.lock().await;
    let expected = runtime.read_actor_position(actor).map_err(debug)?;
    let proof = crate::map::floor::prepare_quest_callback_teleport(
        &runtime,
        &owner.movement_cells,
        actor,
        session,
        expected,
        super::quest_world_callbacks_fixtures::local(to),
        false,
        &closed,
    )
    .map_err(debug)?;
    runtime.commit_source_step(proof).map_err(debug)?;
    Ok(())
}

async fn create_peer(
    h: &Harness,
    authority: &crate::durability::character_authority::ReconciledCharacterAuthority<'_, '_>,
    evidence: &crate::gameplay_transport::fresh_evidence::FreshEvidenceSource,
    member: u8,
    starting_vocation: &str,
) -> TestResult<[u8; 16]> {
    let account = crate::gameplay_transport::canonical_uuid(&id(120 + member));
    evidence
        .refresh_account(&h.root, &h.node, &account)
        .await
        .map_err(debug)?;
    let now: i64 =
        sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
            .fetch_one(&h.pool)
            .await?;
    let operation = id(80 + member);
    let source = serde_json::json!({
        "contract_version":4,
        "variant":"OPERATOR_CONTROL_PLANE_BOOTSTRAP",
        "issuer_authority":"OTERYN_PLATFORM_CHARACTER_AUTHORITY",
        "issuer_decision_id":crate::gameplay_transport::canonical_uuid(&id(90+member)),
        "source_revision":(2+u64::from(member)).to_string(),
        "operation_id":crate::gameplay_transport::canonical_uuid(&operation),
        "operation":"INITIAL_CHARACTER_BOOTSTRAP",
        "account_id":account,
        "target_world_id":crate::gameplay_transport::canonical_uuid(&id(42)),
        "requested_name":format!("Desert A{}",char::from(b'a'+member)),
        "requested_sex":"Male","requested_vocation":starting_vocation,
        "interpretation_context":{"profile_revision":"profile-1","ruleset_revision":"ruleset-1","content_revision":"content-1","starter_template_revision":"starter-1"},
        "issued_at_source":now.to_string(),
        "expires_at_source":(now+120).to_string(),
        "audience":"OTERYN_GAME_CHARACTER_AUTHORITY",
    });
    // The strict producer fixture decoder is also used by Character authority
    // tests. Birth, creation receipt and audit are committed by the real owner.
    let intent = crate::character_bootstrap_intent::decode_producer_response(
        &serde_json::to_vec(&source)?,
        operation,
    )
    .map_err(debug)?;
    let created = h
        .root
        .bootstrap_character(authority, &h.node, &intent)
        .await
        .map_err(debug)?;
    assert_eq!(created.revision.get(), 1);
    Ok(*created.character_id.as_bytes())
}
