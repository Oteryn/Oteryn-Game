use super::death_ml_loss_composed_fixtures::{current_fence, production_generation_with_source};
use super::fixture::{Harness, debug, id, run};
use super::item_look_fixtures::large_stack;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::character_build::{
    BuildCause, BuildChangeRequest, BuildOccurrence, DurableBuildState, convert_vocation,
};
use crate::foundation::{ChannelContentPin, CharacterId, CharacterLease, MessageType, WorldId};
use crate::gameplay_transport::capabilities::{
    BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
};
use crate::gameplay_transport::connection::{
    ConnectionEnd, FirstEntryOutcome, FreshAdmissionAuthority, IDLE_LIVENESS, serve_admitted,
};
use crate::gameplay_transport::spell_character_facts::{CastFactsLoad, load_character_cast_facts};
use crate::gameplay_transport::spell_premium_coordinator::{
    SpellPremiumCoordinator, purchase_fixture,
};
use oteryn_protocol_oteryn::actor_spell::{self as wire, SpellCastDisposition};
use oteryn_protocol_oteryn::{CommandStatus, decode_command_result, decode_wire_envelope};
use tokio::io::{AsyncWriteExt, DuplexStream};

#[test]
fn spell_outcome_unavailable_returns_typed_outcome_and_keeps_session() -> TestResult {
    large_stack(|| invisibility(true))
}

#[test]
fn c17b_invisibility_completes_through_spell_route() -> TestResult {
    large_stack(|| invisibility(false))
}

fn invisibility(hold_holder: bool) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    run(async move |admin| {
        let h = Harness::create_with_admission_seed(admin, "spell_outcome", true, false).await?;
        let result = exercise(&h, hold_holder).await;
        h.cleanup().await?;
        result
    })
}

async fn exercise(h: &Harness, hold_holder: bool) -> TestResult {
    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, pin) = production_generation_with_source(
        world,
        "content-1",
        Some(include_bytes!(
            "../../../../../../tools/content-schema/native-gameplay/canary-thalom-world.json"
        )),
    )?;
    let active = controller.active().ok_or("active content")?;
    let native = active.native_gameplay().ok_or("native gameplay")?;
    let room = pin.qualified_room();
    let cp = ChannelContentPin::from_activation(
        world,
        1,
        pin.identity().server_artifact_digest(),
        pin.identity().client_artifact_digest(),
        room.frame_binding().digest(),
        room.map_revision_digest(),
        (2, 11, -7),
    );
    let mut deps = Dependencies::with_content(cp, room.clone(), native.spell_book().clone())?;
    deps.combat_room = Some(room.clone());
    let mut admitted = deps.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, &[4, 6])
            .ok_or("spell capability")?;
    let (actor, session) = (deps.actor, admitted.game_session_id);
    let (consumer, clock, _activation, _) = purchase_fixture::current(id(40));
    let premium = SpellPremiumCoordinator::new(consumer, Some(clock), None, Some(h.root.clone()));
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(active);
    owner.premium_coordinator = Some(&premium);
    owner.admit_premium(id(40), session);

    let formula = native.training_formula().ok_or("training formula")?;
    let build =
        convert_vocation(formula, &DurableBuildState::default(), "sorcerer").map_err(debug)?;
    let fence = current_fence(&owner, session).await?;
    h.root
        .commit_character_build(
            &authority,
            &h.node,
            fence,
            BuildChangeRequest {
                occurrence: BuildOccurrence::from_bytes(id(90)).map_err(debug)?,
                cause: BuildCause::VocationChoice,
                before: DurableBuildState::default(),
                after: build.clone(),
                pruned_stance: None,
            },
            formula,
        )
        .await
        .map_err(debug)?;
    let CastFactsLoad::Ready { facts, .. } =
        load_character_cast_facts(&h.root, &authority, fence.character_id).await
    else {
        return Err("durable caster facts unavailable".into());
    };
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
                    CharacterId::decode(fence.character_id.as_bytes()).map_err(debug)?,
                    fence.character_lease_generation,
                )
                .map_err(debug)?,
            )
            .map_err(debug)?;
        let mut states = owner.states.spell_states.lock().await;
        states
            .initialize(&runtime, actor, session, facts, (0, 0), owner.owner_now())
            .ok_or("caster")?;
        assert!(states.load_owned_build(&runtime, actor, session, &build));
        states
            .get_mut(&runtime, actor, session)
            .ok_or("caster")?
            .enable_owned_training(&build, formula)
            .map_err(debug)?;
    }
    sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
        .bind(id(41).as_slice()).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice())
        .bind(pin.identity().server_artifact_digest().as_slice())
        .bind(pin.identity().client_artifact_digest().as_slice())
        .bind(pin.frame_binding().digest().as_slice()).execute(&h.pool).await?;
    assert!(owner.ensure_source_map_initialized().await);
    let book = native.spell_book();
    let spell = book.spoken("utana vid").ok_or("Invisibility")?.spell;
    let index = (1..=u32::try_from(book.source_len())?)
        .filter_map(std::num::NonZeroU32::new)
        .find(|index| {
            book.indexed(*index)
                .is_some_and(|entry| entry.key == spell.key)
        })
        .ok_or("Invisibility index")?;
    let crate::spell::ManaCost::Fixed(cost) = spell.mana else {
        return Err("Invisibility has no fixed mana cost".into());
    };
    let payload = wire::encode_spell_cast_intent(&wire::SpellCastIntent {
        spell: index,
        target: wire::SpellTarget::None,
        aim_at_target: false,
    });
    let before = owner
        .observe_vitals(actor, session)
        .await
        .ok_or("caster vitals")?
        .1;

    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let authority = &owner;
    let serving =
        async move { serve_admitted(&mut server, admitted, authority, IDLE_LIVENESS).await };
    let driving = async {
        while decode_wire_envelope(&super::autowalk_fixtures::read(&mut client).await?)?
            .message_type()
            != MessageType::SnapshotCommit
        {}
        // Reach the C17b command ID through the real ingress ledger.
        let mut command = 24;
        for id in admitted.continuity.next_command_id..command {
            assert_eq!(
                cast(&mut client, id, &[]).await?,
                (CommandStatus::Rejected, SpellCastDisposition::Rejected),
            );
        }
        if hold_holder {
            let crate::durability::CheckoutOutcome::Acquired(held) =
                h.root.checkout_semantic_pass().checkout_outcome()
            else {
                return Err("could not hold the PostgreSQL pass".into());
            };
            assert!(matches!(
                h.root.checkout_semantic_pass().checkout_outcome(),
                crate::durability::CheckoutOutcome::Busy(_)
            ));
            // Release the test holder even when the command closes the connection.
            // The serve fixture itself needs the holder during disconnect cleanup.
            // The cast waits one holder window for its access and one for its fence, so the
            // pass is held until the refusal arrives.
            let reply = tokio::time::timeout(
                std::time::Duration::from_secs(5),
                cast(&mut client, command, &payload),
            )
            .await;
            held.run(|_, _| Box::pin(async { Ok(()) })).await?;
            assert_eq!(
                reply??,
                (CommandStatus::Rejected, SpellCastDisposition::Rejected)
            );
            assert_eq!(
                owner
                    .observe_vitals(actor, session)
                    .await
                    .ok_or("busy vitals")?
                    .1,
                before
            );
            command += 1;
        }
        assert_eq!(
            cast(&mut client, command, &payload).await?,
            (CommandStatus::Accepted, SpellCastDisposition::Cast)
        );
        assert_eq!(
            cast(&mut client, command + 1, &payload).await?,
            (CommandStatus::Accepted, SpellCastDisposition::CoolingDown)
        );
        client.shutdown().await?;
        Ok::<_, Box<dyn std::error::Error>>(command + 2)
    };
    let (end, next) = tokio::join!(serving, driving);
    let next = next.map_err(|error| format!("spell route ended {end:?}: {error}"))?;
    let ConnectionEnd::AdmittedThenDisconnected(retained) = end else {
        return Err(format!("unexpected connection end {end:?}").into());
    };
    assert_eq!(retained.continuity.next_command_id, next);
    let after = owner
        .observe_vitals(actor, session)
        .await
        .ok_or("cast vitals")?
        .1;
    assert_eq!(before.mana.checked_sub(cost), Some(after.mana));
    assert_eq!(before.soul, after.soul);
    let runtime = deps.runtime.lock().await;
    let states = owner.states.spell_states.lock().await;
    let conditions = &states
        .get(&runtime, actor, session)
        .ok_or("caster")?
        .conditions;
    assert!(conditions.invisible_at(owner.owner_now().get()));
    eprintln!("SPELL_OUTCOME_POSTGRES_COMPLETED holder_busy={hold_holder}");
    Ok(())
}

async fn cast(
    client: &mut DuplexStream,
    command: u64,
    payload: &[u8],
) -> TestResult<(CommandStatus, SpellCastDisposition)> {
    super::autowalk_fixtures::send(
        client,
        command,
        wire::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT,
        payload,
    )
    .await?;
    loop {
        let frame = super::autowalk_fixtures::read(client).await?;
        let envelope = decode_wire_envelope(&frame)?;
        if envelope.message_type() == MessageType::CommandResult {
            let result = decode_command_result(envelope.payload())?;
            assert_eq!(result.command_id, command);
            return Ok((
                result.status,
                wire::decode_spell_cast_result(result.payload).map_err(debug)?,
            ));
        }
    }
}
