use super::appearance_change_postgres_fixtures::observer_visibility_tests as observer;
use super::death_ml_loss_composed_fixtures::{
    current_fence, production_generation_with_pin, production_generation_with_source,
};
use super::fixture::{Harness, debug, id, join_two, run};
use super::house_transfer_fixtures::{RecoverySource, prepare_owned_session_request};
use super::parameter_spell_fixtures::{exchange, exchange_from};
use super::party_buffs_fixtures::initialize_build;
use super::srx3_native_source_cast_fixtures::NativeOwnerClock;
use super::{Dependencies, TestResult, prepare_current_session, reset, tutorial_vitals_fixture};
use crate::foundation::{AuthenticatedTransportRefV1, ChannelContentPin, CharacterLease, WorldId};
use crate::gameplay_transport::connection::{
    AdmittedSession, ControlLossResult, FirstEntryOutcome, FreshAdmissionAuthority, ResumeAttempt,
};
use crate::gameplay_transport::spell_premium_coordinator::{
    SpellPremiumCoordinator, purchase_fixture,
};
use crate::gameplay_transport::{ComposedFreshAdmission, capabilities::SelectedCapabilities};
use oteryn_gameplay_spell_rules::native_actor_states::StandardStance;
use oteryn_protocol_oteryn::{
    CommandStatus, actor_spell::*, world_spatial_entities::CAPABILITY_WORLD_SPATIAL_ENTITIES,
};
use std::{num::NonZeroU32, sync::Arc, time::Duration};
use tokio::sync::Notify;

#[test]
fn framed_harmony_stance_persists_and_duplicate_pays_once() -> TestResult {
    scenario(
        "framed_harmony_stance_persists_and_duplicate_pays_once",
        "monk",
        SpellTarget::None,
        (CommandStatus::Accepted, SpellCastDisposition::Cast),
        FollowUp::None,
    )
}

#[test]
fn framed_harmony_stance_rejects_attack_target_without_payment() -> TestResult {
    scenario(
        "framed_harmony_stance_rejects_attack_target_without_payment",
        "monk",
        SpellTarget::AttackTarget,
        (CommandStatus::Rejected, SpellCastDisposition::Rejected),
        FollowUp::None,
    )
}

#[test]
fn framed_harmony_stance_refuses_knight_without_payment() -> TestResult {
    scenario(
        "framed_harmony_stance_refuses_knight_without_payment",
        "knight",
        SpellTarget::None,
        (CommandStatus::Accepted, SpellCastDisposition::NotAvailable),
        FollowUp::None,
    )
}

#[test]
fn harmony_stance_interrupted_after_commit_recovers_and_pays_once() -> TestResult {
    scenario(
        "harmony_stance_interrupted_after_commit_recovers_and_pays_once",
        "monk",
        SpellTarget::None,
        (CommandStatus::Accepted, SpellCastDisposition::Cast),
        FollowUp::Interrupt,
    )
}

#[test]
fn framed_swift_jab_fills_harmony_and_tiger_clash_refunds_one_charge_on_replay() -> TestResult {
    scenario(
        "framed_swift_jab_fills_harmony_and_tiger_clash_refunds_one_charge_on_replay",
        "monk",
        SpellTarget::None,
        (CommandStatus::Accepted, SpellCastDisposition::Cast),
        FollowUp::Spender,
    )
}

#[test]
fn tiger_clash_refreshes_serene_when_eighth_adjacent_foe_arrives() -> TestResult {
    scenario(
        "tiger_clash_refreshes_serene_when_eighth_adjacent_foe_arrives",
        "monk",
        SpellTarget::None,
        (CommandStatus::Accepted, SpellCastDisposition::Cast),
        FollowUp::Serene,
    )
}

#[test]
fn tiger_clash_reconnect_after_lost_reply_spends_and_refunds_once() -> TestResult {
    scenario(
        "tiger_clash_reconnect_after_lost_reply_spends_and_refunds_once",
        "monk",
        SpellTarget::None,
        (CommandStatus::Accepted, SpellCastDisposition::Cast),
        FollowUp::LostSpenderReply,
    )
}

#[test]
fn tiger_clash_at_zero_harmony_uses_the_exact_base_roll_and_refunds_once() -> TestResult {
    scenario(
        "tiger_clash_at_zero_harmony_uses_the_exact_base_roll_and_refunds_once",
        "monk",
        SpellTarget::None,
        (CommandStatus::Accepted, SpellCastDisposition::Cast),
        FollowUp::EmptyHarmony,
    )
}

#[test]
fn tiger_clash_with_stale_equipment_policy_publishes_no_outcome_and_spends_nothing() -> TestResult {
    scenario(
        "tiger_clash_with_stale_equipment_policy_publishes_no_outcome_and_spends_nothing",
        "monk",
        SpellTarget::None,
        (CommandStatus::Accepted, SpellCastDisposition::Cast),
        FollowUp::StaleEquipment,
    )
}

#[test]
fn tiger_clash_applies_stage_three_ascetic_before_defense_and_mantra_after_defense() -> TestResult {
    scenario(
        "tiger_clash_applies_stage_three_ascetic_before_defense_and_mantra_after_defense",
        "monk",
        SpellTarget::None,
        (CommandStatus::Accepted, SpellCastDisposition::Cast),
        FollowUp::Ascetic,
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FollowUp {
    None,
    Interrupt,
    Spender,
    Serene,
    LostSpenderReply,
    EmptyHarmony,
    StaleEquipment,
    Ascetic,
}

fn scenario(
    name: &'static str,
    vocation: &'static str,
    target: SpellTarget,
    expected: (CommandStatus, SpellCastDisposition),
    follow_up: FollowUp,
) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            run(async move |admin| {
                Box::pin(exercise(admin, name, vocation, target, expected, follow_up)).await
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| format!("{name} worker panicked"))??;
    Ok(())
}

async fn exercise(
    admin: String,
    name: &str,
    vocation: &str,
    target: SpellTarget,
    expected: (CommandStatus, SpellCastDisposition),
    follow_up: FollowUp,
) -> TestResult {
    reset();
    let h = Harness::create_with_admission_seed(admin, "f_c11_stance", false, false).await?;
    let recovery = if follow_up == FollowUp::LostSpenderReply {
        Some(RecoverySource::start(&h).await?)
    } else {
        None
    };
    let admission = if recovery.is_some() {
        prepare_owned_session_request(&h).await?
    } else {
        prepare_current_session(&h).await?
    };
    if follow_up == FollowUp::Serene {
        h.seed_pvp_target().await?;
        observer::admit(&h).await?;
    }
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = WorldId::decode(&id(42)).map_err(debug)?;
    let combat = matches!(
        follow_up,
        FollowUp::Spender
            | FollowUp::Serene
            | FollowUp::LostSpenderReply
            | FollowUp::EmptyHarmony
            | FollowUp::StaleEquipment
            | FollowUp::Ascetic
    );
    let (generation, pin) = if combat {
        production_generation_with_source(
            world,
            "content-1",
            Some(include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../../tools/content-schema/native-gameplay/canary-thalom-world.json"
            ))),
        )?
    } else {
        production_generation_with_pin(world, "content-1")?
    };
    let active = generation.active().ok_or("active generation")?;
    let native = active.native_gameplay().ok_or("native gameplay")?;
    tutorial_vitals_fixture::publish_native_activation(&h, &pin).await?;
    let room = pin.qualified_room().clone();
    let mut deps = if combat {
        let content_pin = ChannelContentPin::from_activation(
            world,
            1,
            pin.identity().server_artifact_digest(),
            pin.identity().client_artifact_digest(),
            room.frame_binding().digest(),
            room.map_revision_digest(),
            (2, 11, -7),
        );
        Dependencies::with_content_and_capacity(content_pin, room, native.spell_book().clone(), 24)?
    } else {
        Dependencies::with_content(pin.into_channel_pin(), room, native.spell_book().clone())?
    };
    if combat {
        deps.combat_room = Some(deps.room.clone());
    }
    let mut owner = deps.owner(&h, &authority);
    owner.active_generation = Some(active);
    if let Some(recovery) = &recovery {
        owner.evidence = &recovery.evidence;
    }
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
    owner.premium_coordinator = Some(&premium);
    let mut admitted = deps.admitted;
    let session = admitted.game_session_id;
    let actor = deps.actor;
    owner.admit_progression_session(&mut admitted).await;
    let (mut facts, build) = initialize_build(&owner, session, vocation, 90).await?;
    let fence = current_fence(&owner, session).await?;
    admitted.item_fence = Some(fence.item_fence());
    h.root
        .initialize_admission_equipment(
            &authority,
            &h.node,
            &fence.item_fence(),
            active.identity().server_artifact_digest(),
            admission.operation(),
        )
        .await
        .map_err(debug)?;
    if follow_up == FollowUp::Ascetic {
        Box::pin(qualify_ascetic(&h, &mut owner, session, &premium)).await?;
        let crate::gameplay_transport::CastFactsLoad::Ready { facts: current, .. } =
            crate::gameplay_transport::load_character_cast_facts(
                &h.root,
                &authority,
                fence.character_id,
            )
            .await
        else {
            return Err("Ascetic Monk build facts".into());
        };
        facts = current;
    }
    {
        let mut runtime = deps.runtime.lock().await;
        runtime
            .initialize_first_entry_position(actor)
            .map_err(debug)?;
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
        if combat {
            states
                .get_mut(&runtime, actor, session)
                .ok_or("Monk training state")?
                .enable_owned_training(&build, native.training_formula().ok_or("training formula")?)
                .map_err(debug)?;
        }
    }
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
        owner.offered_capabilities(),
        &[CAPABILITY_WORLD_SPATIAL_ENTITIES],
    )
    .ok_or("framed world-spatial capability")?;
    let spell = spell_slot(&owner, "candidate:spell/virtue_of_harmony")?;
    let (_, before) = owner
        .observe_vitals(actor, session)
        .await
        .ok_or("vitals before cast")?;
    let intent = SpellCastIntent {
        spell,
        target,
        aim_at_target: false,
    };
    if follow_up == FollowUp::Interrupt {
        owner.refresh_and_apply_spell_access(actor, session).await;
        let pause = Arc::new((Notify::new(), Notify::new()));
        let mut cast = Box::pin(owner.cast_stance_with_readback_pause(
            actor,
            session,
            admitted.continuity.next_command_id,
            intent,
            Arc::clone(&pause),
        ));
        tokio::time::timeout(Duration::from_secs(20), async {
            tokio::select! {
                () = pause.0.notified() => Ok(()),
                outcome = &mut cast => Err(format!("stance ended before its durable receipt: {outcome:?}")),
            }
        }).await??;
        drop(cast);
        let stored = h
            .root
            .read_character_stance(&authority, fence.character_id)
            .await
            .map_err(debug)?;
        assert_eq!(stored.key(), Some("virtue_of_harmony"));
        let runtime = deps.runtime.lock().await;
        let states = owner.states.spell_states.lock().await;
        let retained = states
            .get(&runtime, actor, session)
            .ok_or("interrupted player")?;
        assert!(retained.pending_stance().is_some());
        assert_eq!(retained.vitals(), before);
    }
    let command = (
        COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT,
        encode_spell_cast_intent(&intent),
    );
    let (replies, _) = exchange(
        &owner,
        &mut admitted,
        &[command.clone(), command],
        true,
        false,
    )
    .await?;
    let [(status, payload), (replay_status, _)] = replies.as_slice() else {
        return Err("expected terminal cast and duplicate replies".into());
    };
    assert_eq!(
        (*status, decode_spell_cast_result(payload).map_err(debug)?),
        expected
    );
    assert_eq!(*replay_status, CommandStatus::DuplicateReplay);

    let committed = expected.1 == SpellCastDisposition::Cast;
    let (_, after) = owner
        .observe_vitals(actor, session)
        .await
        .ok_or("vitals after cast")?;
    // https://www.tibiawiki.com.br/wiki/Virtue_of_Harmony lists the 210 mana cost.
    assert_eq!(
        after,
        ActorVitals {
            mana: before.mana - if committed { 210 } else { 0 },
            ..before
        }
    );
    let stored = h
        .root
        .read_character_stance(&authority, fence.character_id)
        .await
        .map_err(debug)?;
    assert_eq!(stored.key(), committed.then_some("virtue_of_harmony"));
    let mut reloaded =
        crate::spell::cast::PlayerSpellState::new(facts, 0, 0).ok_or("reloaded state")?;
    reloaded
        .load_owned_stance(&stored, &deps.spells)
        .map_err(debug)?;
    assert_eq!(
        reloaded.standard_stance(),
        committed.then_some(StandardStance::Harmony)
    );
    assert_eq!(
        h.root
            .read_character_build_state(&authority, fence.character_id)
            .await
            .map_err(debug)?,
        build
    );
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM game_character_stance_receipts WHERE character_id=encode($1,'hex')::uuid")
        .bind(fence.character_id.as_bytes().as_slice()).fetch_one(&h.pool).await?;
    assert_eq!(count, i64::from(committed));
    if combat {
        h.root
            .initialize_familiar_group(&authority, &h.node, current_fence(&owner, session).await?)
            .await
            .map_err(debug)?;
        let party_member = if follow_up == FollowUp::Serene {
            Some(join_visible_party(&deps, &owner, admitted).await?)
        } else {
            None
        };
        Box::pin(spend_harmony(
            &h,
            &owner,
            &mut admitted,
            party_member,
            follow_up,
        ))
        .await?;
    }
    drop(owner);
    drop(authority);
    drop(seal);
    drop(recovery);
    h.cleanup().await?;
    eprintln!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}

fn spell_slot(owner: &ComposedFreshAdmission<'_, '_, '_>, key: &str) -> TestResult<NonZeroU32> {
    (1..=u32::try_from(owner.spells.source_len())?)
        .filter_map(NonZeroU32::new)
        .find(|index| {
            owner
                .spells
                .source_indexed(*index)
                .is_some_and(|(spell, active)| active && spell.key == key)
        })
        .ok_or_else(|| format!("active native spell {key} missing").into())
}

async fn spend_harmony(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    party_member: Option<crate::foundation::ExactActorRef>,
    follow_up: FollowUp,
) -> TestResult {
    use oteryn_protocol_oteryn::{
        attack::AttackIntentDisposition, world_spatial_entities::EntityRef,
    };
    let actor = admitted.runtime_actor.ok_or("Monk's actor")?;
    let session = admitted.game_session_id;
    let native = owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
        .ok_or("native gameplay")?;
    let (foe, entity) = {
        let mut runtime = owner.runtime.lock().await;
        let mut position = runtime
            .read_actor_position(actor)
            .map_err(debug)?
            .position();
        position.x += 1;
        runtime
            .install_companion_policies(native.policies().clone())
            .map_err(debug)?;
        let definition = "oteryn:creature.demon";
        let health = runtime
            .companion_policy(definition)
            .map_err(debug)?
            .maximum_health;
        let foe = runtime
            .admit_pinned_monster_lab_creature(position, definition, health)
            .map_err(debug)?;
        runtime
            .install_creature_policy(foe, definition)
            .map_err(debug)?;
        let entity = runtime
            .visible_entities()
            .creatures
            .into_iter()
            .find(|row| row.actor == foe)
            .map(|row| EntityRef {
                identity: foe.placement_identity(),
                generation: row.generation,
            })
            .ok_or("adjacent foe")?;
        (foe, entity)
    };
    assert_eq!(
        owner
            .select_attack_target(actor, session, 1000, Some(entity))
            .await,
        AttackIntentDisposition::Ok
    );
    let clock = NativeOwnerClock::new(owner);
    let start = owner.owner_now().get();
    let cast = |key| -> TestResult<_> {
        Ok((
            COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT,
            encode_spell_cast_intent(&SpellCastIntent {
                spell: spell_slot(owner, key)?,
                target: SpellTarget::AttackTarget,
                aim_at_target: false,
            }),
        ))
    };
    if follow_up == FollowUp::EmptyHarmony {
        return Box::pin(check_tiger_roll(owner, *admitted, foe, false)).await;
    }
    let jab = cast("candidate:spell/swift_jab")?;
    for charge in 1..=5 {
        clock.set(start + u64::from(charge) * 2_000_000);
        let vitals = exchange_cast_vitals(owner, admitted, &jab).await?;
        assert_eq!(
            owner
                .observe_vitals(actor, session)
                .await
                .ok_or("builder vitals")?
                .1,
            vitals
        );
        assert_eq!((vitals.harmony, vitals.serene), (charge, true));
    }

    let expected_serene = if let Some(member) = party_member {
        clock.set(start + 11_000_000);
        Box::pin(reach_serene_boundary(owner, actor, session, member)).await?;
        false
    } else {
        true
    };
    clock.set(start + 12_000_000);
    if follow_up == FollowUp::Ascetic {
        return Box::pin(check_tiger_roll(owner, *admitted, foe, true)).await;
    }
    let (_, before) = owner
        .observe_vitals(actor, session)
        .await
        .ok_or("pre-spend vitals")?;
    let before_hp = owner
        .runtime
        .lock()
        .await
        .companion_snapshot(foe)
        .map_err(debug)?
        .health;
    let spender = [cast("candidate:spell/tiger_clash")?];
    let occurrence = admitted.continuity.next_command_id;
    if follow_up == FollowUp::StaleEquipment {
        Box::pin(check_stale_equipment(
            h, owner, *admitted, foe, before, before_hp,
        ))
        .await?;
    }
    let framed_vitals = if follow_up == FollowUp::LostSpenderReply {
        drop_spender_reply(owner, admitted, &spender[0], before.harmony).await?;
        let predecessor = *admitted;
        assert_eq!(
            owner.lose_control(predecessor, Duration::ZERO, None).await,
            ControlLossResult::Recorded
        );
        let token = RecoverySource::token(2)?;
        *admitted = owner
            .resume(ResumeAttempt {
                game_session_id: session,
                recovery_material: token.as_bytes(),
                transport: AuthenticatedTransportRefV1::decode(&[2; 16]).map_err(debug)?,
                last_applied_server_sequence: predecessor.continuity.server_sequence,
                supported_capabilities: &[CAPABILITY_WORLD_SPATIAL_ENTITIES],
            })
            .await
            .map_err(debug)?;
        assert_eq!(admitted.runtime_actor, Some(actor));
        assert_eq!(admitted.continuity.connection_generation, 2);
        let (stale_vitals, _) = owner.observe_join_vitals(actor, predecessor, false).await;
        assert_eq!(stale_vitals, None);
        None
    } else {
        Some(exchange_cast_vitals(owner, admitted, &spender[0]).await?)
    };
    let (_, paid) = owner
        .observe_vitals(actor, session)
        .await
        .ok_or("paid vitals")?;
    if let Some(framed) = framed_vitals {
        assert_eq!(framed, paid);
    }
    // Crystal 201189f8 data/scripts/spells/attack/tiger_clash.lua:59 costs 18 mana.
    // https://www.tibiawiki.com.br/wiki/Virtue_of_Harmony describes the one-charge refund.
    assert_eq!(
        (paid.mana, paid.harmony, paid.serene),
        (before.mana - 18, 1, expected_serene)
    );
    let after_hp = owner
        .runtime
        .lock()
        .await
        .companion_snapshot(foe)
        .map_err(debug)?
        .health;
    assert!(after_hp < before_hp);

    let (replies, _) = exchange_from(owner, admitted, &spender, true, false, occurrence).await?;
    let [(status, _)] = replies.as_slice() else {
        return Err("one replay reply".into());
    };
    assert_eq!(*status, CommandStatus::DuplicateReplay);
    assert_eq!(
        owner
            .observe_vitals(actor, session)
            .await
            .ok_or("replayed vitals")?
            .1,
        paid
    );
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .companion_snapshot(foe)
            .map_err(debug)?
            .health,
        after_hp
    );
    if let Some(member) = party_member {
        {
            let mut runtime = owner.runtime.lock().await;
            let member_position = runtime.read_actor_position(member).map_err(debug)?;
            let mut beyond_screen = member_position.position();
            beyond_screen.x += 1;
            runtime
                .borrow_movement_position()
                .commit_cardinal(member_position, beyond_screen)
                .map_err(debug)?;
        }
        clock.set(start + 13_000_000);
        let (_, outside) = owner
            .refresh_source_party_serene(actor, session)
            .await
            .ok_or("Serene at dx=10")?;
        assert!(
            outside.serene,
            "eight adjacent foes with the party member beyond dx=9"
        );
        assert_eq!((outside.harmony, outside.mana), (1, paid.mana));
    }
    Ok(())
}

async fn join_visible_party(
    deps: &Dependencies,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    mut leader: AdmittedSession,
) -> TestResult<crate::foundation::ExactActorRef> {
    use crate::foundation::GameSessionId;
    use crate::gameplay_transport::{
        capabilities::{OfferedCapability, SelectedCapabilities},
        party_command::SessionPartyView,
    };
    use oteryn_protocol_oteryn::{party::*, world_spatial_entities::EntityRef};
    let member = observer::initialize(deps, owner).await?;
    let member_session = GameSessionId::decode(&id(110)).map_err(debug)?;
    let mut invited = AdmittedSession {
        game_session_id: member_session,
        runtime_actor: Some(member),
        item_fence: Some(current_fence(owner, member_session).await?.item_fence()),
        controller: None,
        ..leader
    };
    let capability = SelectedCapabilities::select(
        &[OfferedCapability {
            id: CAPABILITY_PARTY_V1,
            requires: &[],
        }],
        &[CAPABILITY_PARTY_V1],
    )
    .ok_or("party capability")?;
    leader.continuity.selected_capabilities = capability;
    invited.continuity.selected_capabilities = capability;
    let entity = owner
        .observe_visible_entities(deps.actor)
        .await
        .ok_or("visible players")?
        .entities
        .into_iter()
        .find(|entry| entry.identity == member.placement_identity())
        .map(|entry| EntityRef {
            identity: entry.identity,
            generation: entry.generation,
        })
        .ok_or("visible party member")?;
    let invite = encode_party_intent(PartyIntent::Invite(entity)).map_err(debug)?;
    let mut leader_view = SessionPartyView::default();
    let reply = owner
        .party_command(
            leader,
            2000,
            COMMAND_TYPE_PARTY_INTENT,
            &invite,
            &mut leader_view,
        )
        .await
        .ok_or("party invite reply")?;
    assert_eq!(
        decode_party_result(&reply).map_err(debug)?.disposition,
        PartyDisposition::Ok
    );
    let mut member_view = SessionPartyView::default();
    let reply = owner
        .party_command(
            invited,
            2001,
            COMMAND_TYPE_PARTY_QUERY,
            &[],
            &mut member_view,
        )
        .await
        .ok_or("party invitations")?;
    let snapshot = decode_party_result(&reply).map_err(debug)?;
    let [invitation] = snapshot.invitations.as_slice() else {
        return Err("one current invitation".into());
    };
    let accept = encode_party_intent(PartyIntent::Accept(invitation.handle)).map_err(debug)?;
    let reply = owner
        .party_command(
            invited,
            2002,
            COMMAND_TYPE_PARTY_INTENT,
            &accept,
            &mut member_view,
        )
        .await
        .ok_or("party accept reply")?;
    let accepted = decode_party_result(&reply).map_err(debug)?;
    assert_eq!(accepted.disposition, PartyDisposition::Ok);
    let roster = owner
        .party_command(
            leader,
            2003,
            COMMAND_TYPE_PARTY_QUERY,
            &[],
            &mut leader_view,
        )
        .await
        .ok_or("joined party roster")?;
    let roster = decode_party_result(&roster).map_err(debug)?;
    assert_eq!(roster.disposition, PartyDisposition::Ok);
    assert_eq!(roster.members.len(), 2);
    Ok(member)
}

async fn reach_serene_boundary(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    actor: crate::foundation::ExactActorRef,
    session: crate::foundation::GameSessionId,
    member: crate::foundation::ExactActorRef,
) -> TestResult {
    use crate::foundation::MovementLocalPosition;
    let eighth = {
        let mut runtime = owner.runtime.lock().await;
        let center = runtime
            .read_actor_position(actor)
            .map_err(debug)?
            .position();
        let mut member_position = runtime.read_actor_position(member).map_err(debug)?;
        // The eastern screen edge includes dx=9. The selected foe already occupies (1, 0).
        // https://www.tibia.com/news/?subtopic=newsarchive&id=8944 gives the crowd threshold of 8.
        for (dx, dy) in [(0, 1)].into_iter().chain([(1, 0); 9]).chain([(0, -1)]) {
            let mut next = member_position.position();
            next.x += dx;
            next.y += dy;
            member_position = runtime
                .borrow_movement_position()
                .commit_cardinal(member_position, next)
                .map_err(debug)?;
        }
        assert_eq!(member_position.position().x - center.x, 9);
        let mut neighbors = (-1..=1)
            .flat_map(|dx| (-1..=1).map(move |dy| (dx, dy)))
            .filter(|offset| !matches!(*offset, (0, 0) | (1, 0)))
            .map(|(dx, dy)| MovementLocalPosition {
                x: center.x + dx,
                y: center.y + dy,
                ..center
            });
        let eighth = neighbors.next().ok_or("eighth adjacent square")?;
        for at in neighbors {
            let creature = runtime
                .admit_pinned_monster_lab_creature(at, "oteryn:creature.rat", 20)
                .map_err(debug)?;
            runtime
                .install_creature_policy(creature, "oteryn:creature.rat")
                .map_err(debug)?;
        }
        eighth
    };
    owner.refresh_source_party_serene(actor, session).await;
    let (_, vitals) = owner
        .observe_vitals(actor, session)
        .await
        .ok_or("seven-foe vitals")?;
    assert!(
        vitals.serene,
        "seven adjacent foes and a visible party member"
    );
    let mut runtime = owner.runtime.lock().await;
    let creature = runtime
        .admit_pinned_monster_lab_creature(eighth, "oteryn:creature.rat", 20)
        .map_err(debug)?;
    runtime
        .install_creature_policy(creature, "oteryn:creature.rat")
        .map_err(debug)?;
    Ok(())
}

async fn exchange_cast_vitals(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    command: &(u32, Vec<u8>),
) -> TestResult<ActorVitals> {
    use super::autowalk_fixtures::{read, send};
    use crate::gameplay_transport::connection::{ConnectionEnd, IDLE_LIVENESS, serve_admitted};
    use oteryn_protocol_oteryn::{
        MessageType, decode_command_result, decode_state_delta, decode_wire_envelope,
    };
    let session = *admitted;
    let command_id = session.continuity.next_command_id;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serve = serve_admitted(&mut server, session, owner, IDLE_LIVENESS);
    let client = async move {
        loop {
            let bytes = read(&mut client).await?;
            if decode_wire_envelope(&bytes).map_err(debug)?.message_type()
                == MessageType::SnapshotCommit
            {
                break;
            }
        }
        send(&mut client, command_id, command.0, &command.1).await?;
        let mut cast_received = false;
        loop {
            let bytes = read(&mut client).await?;
            let frame = decode_wire_envelope(&bytes).map_err(debug)?;
            match frame.message_type() {
                MessageType::CommandResult => {
                    let result = decode_command_result(frame.payload()).map_err(debug)?;
                    assert_eq!(result.command_id, command_id);
                    assert_eq!(result.status, CommandStatus::Accepted);
                    assert_eq!(
                        decode_spell_cast_result(result.payload).map_err(debug)?,
                        SpellCastDisposition::Cast
                    );
                    cast_received = true;
                }
                MessageType::StateDelta if cast_received => {
                    let delta = decode_state_delta(frame.payload()).map_err(debug)?;
                    if delta.domain_id == STATE_DOMAIN_ACTOR_VITALS {
                        assert_eq!(delta.delta_type, DELTA_TYPE_ACTOR_VITALS_V1);
                        assert_eq!(delta.new_revision, delta.base_revision + 1);
                        return Ok::<_, Box<dyn std::error::Error>>(
                            decode_actor_vitals(delta.payload).map_err(debug)?,
                        );
                    }
                }
                _ => {}
            }
        }
    };
    let (end, vitals) =
        tokio::time::timeout(Duration::from_secs(45), join_two(serve, client)).await?;
    let ConnectionEnd::AdmittedThenDisconnected(retained) = end else {
        return Err(format!("cast transport ended as {end:?}").into());
    };
    assert_eq!(retained.continuity.next_command_id, command_id + 1);
    *admitted = retained;
    vitals
}

async fn drop_spender_reply(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    command: &(u32, Vec<u8>),
    initial_harmony: u32,
) -> TestResult {
    use super::autowalk_fixtures::{read, send};
    use crate::foundation::{MessageType, decode_wire_envelope};
    use crate::gameplay_transport::connection::{ConnectionEnd, IDLE_LIVENESS, serve_admitted};

    let session = *admitted;
    let actor = session.runtime_actor.ok_or("spender actor")?;
    assert_eq!(session.continuity.connection_generation, 1);
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serve = async { serve_admitted(&mut server, session, owner, IDLE_LIVENESS).await };
    let client = async move {
        loop {
            let bytes = read(&mut client).await?;
            if decode_wire_envelope(&bytes).map_err(debug)?.message_type()
                == MessageType::SnapshotCommit
            {
                break;
            }
        }
        send(
            &mut client,
            session.continuity.next_command_id,
            command.0,
            &command.1,
        )
        .await?;
        // Observe the owner's final payment while leaving the command result unread.
        loop {
            let harmony = {
                let runtime = owner.runtime.lock().await;
                let states = owner.states.spell_states.lock().await;
                states
                    .get(&runtime, actor, session.game_session_id)
                    .ok_or("spender state")?
                    .vitals()
                    .harmony
            };
            if harmony != initial_harmony {
                assert_eq!(harmony, 1);
                break;
            }
            tokio::task::yield_now().await;
        }
        drop(client);
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (end, receipt) =
        tokio::time::timeout(Duration::from_secs(30), join_two(serve, client)).await?;
    receipt?;
    let ConnectionEnd::AdmittedThenDisconnected(retained) = end else {
        return Err(format!("lost-reply transport ended as {end:?}").into());
    };
    assert_eq!(
        retained.continuity.next_command_id,
        session.continuity.next_command_id + 1
    );
    *admitted = retained;
    Ok(())
}

async fn check_tiger_roll(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    foe: crate::foundation::ExactActorRef,
    ascetic: bool,
) -> TestResult {
    use crate::gameplay_transport::actor_spell::native_combat_cast::cast_occurrence_bytes;
    use oteryn_simulation_determinism::{
        DecisionOccurrenceId, GameplayDecisionRoot, deterministic_decision_u64,
    };
    let actor = admitted.runtime_actor.ok_or("Monk's actor")?;
    let session = admitted.game_session_id;
    let command_id = admitted.continuity.next_command_id;
    let (before, level, target) = {
        let runtime = owner.runtime.lock().await;
        let states = owner.states.spell_states.lock().await;
        let state = states.get(&runtime, actor, session).ok_or("Monk state")?;
        (
            state.vitals(),
            state.character_facts().level,
            runtime.companion_snapshot(foe).map_err(debug)?,
        )
    };
    assert_eq!(
        (before.harmony, before.serene),
        (if ascetic { 5 } else { 0 }, true)
    );
    let native = owner
        .active_generation
        .and_then(|active| active.native_gameplay())
        .ok_or("native content")?;
    let digest = native.source_digest();
    let stream = GameplayDecisionRoot::from_bytes(digest);
    let occurrence =
        DecisionOccurrenceId::from_bytes(cast_occurrence_bytes(actor, session, command_id));
    let draw = |ordinal, min, max| -> TestResult<i64> {
        let decision = deterministic_decision_u64(&stream, occurrence, "spell.cast.draw", ordinal)
            .map_err(debug)?;
        Ok(min + i64::try_from(decision % u64::try_from(max - min + 1)?)?)
    };
    // Crystal 201189f8 data/scripts/spells/attack/tiger_clash.lua:3-19, 59-66
    // and data/scripts/lib/register_spells.lua:602-619 define the unblocked
    // base roll. Unarmed inputs are attack 7 and callback skill 0.
    // src/creatures/players/player.cpp:12486-12489 sets the one-charge floor.
    // Tibia news 8944 scales the Harmony level term with Virtue and charges.
    // Crystal src/creatures/players/wheel/player_wheel.cpp:4194-4210 and
    // src/game/game.cpp:7681-7685, 7708-7721 place flat Mantra after defenses.
    let (attack, fist, element, multiplier, flat) = if ascetic {
        use crate::content::ReferenceItemField::Known;
        let claws = native
            .item_policy("oteryn:item.tibia.i50157", "definition-r1")
            .ok_or("Sanguine Claws")?;
        let Known(weapon) = &claws.record().semantics.weapon else {
            return Err("known Fist weapon".into());
        };
        let Known(attack) = weapon.attack else {
            return Err("known attack value".into());
        };
        let stages = [
            ("green".to_owned(), 0),
            ("red".to_owned(), 0),
            ("purple".to_owned(), 0),
            ("blue".to_owned(), 3),
        ]
        .into_iter()
        .collect();
        let wheel_flat = native
            .wheel_profile()
            .ok_or("Wheel policy")?
            .flat_stats(&stages)
            .map_err(debug)?
            .0;
        (
            f64::from(u32::try_from(attack.0)?),
            11.0,    // The full blue allocation grants 1 Fist over the trained 10.
            "earth", // Crystal 201189f8 data/items/items.xml:84524.
            200_000 + (10_000 + 5 * i64::from(level)) * 64,
            i64::from(wheel_flat) + 17 * 3,
        )
    } else {
        (7.0, 0.0, "physical", 200_000, 0)
    };
    let level = f64::from(level);
    let break_step = (((2.0 * level + 2025.0).sqrt() + 5.0) / 10.0).floor();
    let level_bonus = ((level + 1000.0) / break_step).floor() + 50.0 * break_step - 450.0;
    let total = (level_bonus + (attack * 1.2).floor() * ((fist + 4.0) / 28.0)) * 0.85;
    let scale = |bound: i64| bound * multiplier / 200_000;
    let raw = draw(0, scale((total * 0.9) as i64), scale((total * 1.1) as i64))?;
    let critical = draw(1, 1, 10_000)? <= 500;
    let outgoing = if critical {
        (raw as f64 * 1.1).trunc()
    } else {
        raw as f64
    };
    let policy = &target.state.policy;
    // Neither the physical nor Earth Tiger Clash enables armor or shield blocks.
    assert!(policy.armor.is_some_and(|armor| armor > 0));
    assert!(policy.defense.is_some_and(|defense| defense > 0));
    let mitigation = policy.mitigation.ok_or("target mitigation")?;
    let mitigation_percent =
        (mitigation.numerator as f64 / mitigation.denominator as f64).min(30.0);
    let after_mitigation = (outgoing - outgoing * mitigation_percent / 100.0).trunc();
    let resistance = policy
        .resistances
        .iter()
        .find(|row| row.damage_type == element)
        .map_or(0.0, |row| {
            row.percent.numerator as f64 / row.percent.denominator as f64
        });
    let expected = (after_mitigation * (100.0 - resistance) / 100.0).round() as i64 + flat;
    assert!(expected > 0);

    let outcome = owner
        .cast_spell_dispatch(
            actor,
            session,
            command_id,
            SpellCastIntent {
                spell: spell_slot(owner, "candidate:spell/tiger_clash")?,
                target: SpellTarget::AttackTarget,
                aim_at_target: false,
            },
        )
        .await
        .ok_or("exact-roll cast outcome")?;
    assert_eq!(outcome.disposition, SpellCastDisposition::Cast);
    let (_, after) = outcome.vitals.ok_or("exact-roll cast vitals")?;
    assert_eq!(
        after,
        ActorVitals {
            mana: before.mana - 18,
            harmony: 1,
            ..before
        }
    );
    let current_hp = owner
        .runtime
        .lock()
        .await
        .companion_snapshot(foe)
        .map_err(debug)?
        .health;
    assert_eq!(
        target.health - current_hp,
        expected,
        "Tiger Clash bounds, deterministic draw and defense/flat order"
    );
    Ok(())
}

async fn check_stale_equipment(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    foe: crate::foundation::ExactActorRef,
    before: ActorVitals,
    before_hp: i64,
) -> TestResult {
    use crate::durability::item_fee_burn::test_support::item;
    let actor = admitted.runtime_actor.ok_or("Monk's actor")?;
    let session = admitted.game_session_id;
    let character = current_fence(owner, session).await?.character_id;
    let mut tx = h.pool.begin().await?;
    // Fixture custody of an item from a retired definition revision. The cast
    // still reads and qualifies this row in its actual fenced equipment transaction.
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::raw_sql(sqlx::AssertSqlSafe(item(
        112,
        "oteryn:item.tibia.i50157",
        "definition-retired-r1",
        1,
    )))
    .execute(&mut *tx)
    .await?;
    sqlx::query("INSERT INTO game_character_equipment_slots(character_id,world_id,slot,item_instance_id,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,5,encode($3,'hex')::uuid,encode($3,'hex')::uuid)")
        .bind(character.as_bytes().as_slice()).bind(id(42).as_slice()).bind(id(112).as_slice())
        .execute(&mut *tx).await?;
    tx.commit().await?;

    let result = owner
        .cast_core_spell_completion(
            actor,
            &admitted,
            admitted.continuity.next_command_id,
            SpellCastIntent {
                spell: spell_slot(owner, "candidate:spell/tiger_clash")?,
                target: SpellTarget::AttackTarget,
                aim_at_target: false,
            },
        )
        .await;
    assert!(
        result.is_none(),
        "unqualified equipment must withhold a terminal result: {result:?}"
    );
    {
        let runtime = owner.runtime.lock().await;
        let states = owner.states.spell_states.lock().await;
        let state = states
            .get(&runtime, actor, session)
            .ok_or("Monk state after refusal")?;
        assert_eq!(state.vitals(), before);
        assert_eq!(
            runtime.companion_snapshot(foe).map_err(debug)?.health,
            before_hp
        );
    }

    let removed = sqlx::query("DELETE FROM game_character_equipment_slots WHERE character_id=encode($1,'hex')::uuid AND slot=5 AND item_instance_id=encode($2,'hex')::uuid")
        .bind(character.as_bytes().as_slice()).bind(id(112).as_slice()).execute(&h.pool).await?;
    assert_eq!(removed.rows_affected(), 1);
    // The exact same command now goes through normal framed dispatch in the caller.
    Ok(())
}

async fn qualify_ascetic(
    h: &Harness,
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    session: crate::foundation::GameSessionId,
    premium: &SpellPremiumCoordinator,
) -> TestResult {
    use super::atelier_fixtures::fixture as atelier;
    use crate::durability::character_progression::{
        ExperienceAwardRequest, ExperienceRewardOccurrence,
    };
    use crate::durability::character_wheel::{
        WheelChangeFacts, WheelChangeRequest, WheelCommitOutcome, WheelDomain, WheelOccurrence,
        WheelSlots,
    };
    use crate::durability::item_fee_burn::test_support::item;
    use crate::durability::npc_purchase::PurchaseOutcome;
    use oteryn_gameplay_progression::wheel_gem_data::WheelGemData;
    use oteryn_simulation_determinism::ExactI64;

    let binding = owner
        .progression_binding(session)
        .ok_or("progression binding")?;
    let fence = current_fence(owner, session).await?;
    owner
        .revision_sequencer
        .acquire(fence.character_id)
        .await
        .commit_experience(
            owner.root,
            owner.character,
            owner.holder,
            fence,
            ExperienceAwardRequest {
                occurrence: ExperienceRewardOccurrence::from_bytes(id(193)).map_err(debug)?,
                amount: ExactI64::new(40_000_000_000),
                context: binding.context.clone(),
                policy_revision: binding.policy_revision.clone(),
                reward_revision: binding.reward_revision.clone(),
                policy: binding.policy.clone(),
            },
            None,
        )
        .await
        .map_err(debug)?;
    let fence = current_fence(owner, session).await?;
    let purchase = atelier::prepare(h).await?;
    assert!(matches!(
        owner
            .revision_sequencer
            .acquire(fence.character_id)
            .await
            .commit_npc_purchase(
                owner.root,
                owner.character,
                owner.holder,
                fence,
                purchase,
                premium,
            )
            .await
            .map_err(debug)?,
        PurchaseOutcome::Committed(_)
    ));

    let data = WheelGemData::embedded().map_err(debug)?;
    let rules = Arc::new(data.wheel_ruleset()?);
    let mut points = [0; 36];
    for (points, slot) in points.iter_mut().zip(rules.slots()) {
        if slot.domain == WheelDomain::Blue {
            *points = slot.capacity;
        }
    }
    assert_eq!(points.iter().copied().sum::<u16>(), 1000);
    let fence = current_fence(owner, session).await?;
    assert!(matches!(
        owner
            .revision_sequencer
            .acquire(fence.character_id)
            .await
            .commit_wheel(
                owner.root,
                owner.character,
                owner.holder,
                fence,
                WheelChangeRequest {
                    occurrence: WheelOccurrence::from_bytes(id(194)).map_err(debug)?,
                    expected_wheel_revision: 0,
                    slots: WheelSlots::new(points).map_err(debug)?,
                    vessels: None,
                },
                Arc::clone(&rules),
                WheelChangeFacts { at_temple: true },
                premium,
            )
            .await
            .map_err(debug)?,
        WheelCommitOutcome::Committed(_)
    ));
    owner.wheel_ruleset = Some(rules);
    owner.admit_wheel_session(session).await;

    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::raw_sql(sqlx::AssertSqlSafe(item(
        112,
        "oteryn:item.tibia.i50157",
        "definition-r1",
        1,
    )))
    .execute(&mut *tx)
    .await?;
    sqlx::query("INSERT INTO game_character_equipment_slots(character_id,world_id,slot,item_instance_id,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,5,encode($3,'hex')::uuid,encode($3,'hex')::uuid)")
        .bind(fence.character_id.as_bytes().as_slice()).bind(id(42).as_slice()).bind(id(112).as_slice())
        .execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(())
}
