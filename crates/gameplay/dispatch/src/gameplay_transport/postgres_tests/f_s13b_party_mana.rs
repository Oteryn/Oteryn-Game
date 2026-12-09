use crate::bestiary_postgres_harness::{
    self as fixture, CHANNEL, Harness, TestResult, WORLD, debug, id,
};

use crate::foundation::{
    ChannelId, ChannelRuntimeV1, CommandId, CommandRef, MovementLocalPosition, PartyAction, WorldId,
};

use crate::gameplay_transport::connection::{
    AdmittedSession, FirstEntryOutcome, SessionContinuity,
};

use oteryn_gameplay_content::content::channel_content_pin::ChannelContentPin;

use oteryn_protocol_oteryn::actor_spell::{MAX_VITAL_POOL, SpellCastDisposition, SpellTarget};
use std::{num::NonZeroU32, time::Duration};
use tokio::sync::Mutex;

#[test]
fn f_s13b_fixed_party_cost_debits_only_the_caster_and_replays_once() -> TestResult {
    // Crystal 201189f8 data/scripts/spells/party/enlighten_party.lua:57.
    // https://tibia.fandom.com/wiki/Enlighten_Party also lists 75 mana.
    run_case(
        "f_s13b_fixed_party_cost_debits_only_the_caster_and_replays_once",
        &[("enlighten_party", "monk", Cost::Fixed(75))],
        false,
    )
}

#[test]
fn f_s13b_scaled_party_cost_refuses_one_short_and_accepts_exact_mana() -> TestResult {
    // Crystal 201189f8 data/scripts/spells/party/heal_party.lua:13,49
    // gives base 120 and rounds 120 * 0.9² * 3 up to 292.
    // The other bases come from protect_party.lua:12, enchant_party.lua:12
    // and train_party.lua:13 in that same donor directory.
    run_case(
        "f_s13b_scaled_party_cost_refuses_one_short_and_accepts_exact_mana",
        &[
            ("heal_party", "druid", Cost::Scaled(120)),
            ("protect_party", "paladin", Cost::Scaled(90)),
            ("enchant_party", "sorcerer", Cost::Scaled(120)),
            ("train_party", "knight", Cost::Scaled(60)),
        ],
        false,
    )
}

#[test]
fn f_s13b_overflowing_party_cost_refuses_without_spending() -> TestResult {
    run_case(
        "f_s13b_overflowing_party_cost_refuses_without_spending",
        &[("heal_party", "druid", Cost::Overflow)],
        false,
    )
}

#[test]
fn f_s13b_lost_cast_reply_replays_after_reconnect_and_stale_generation_cannot_spend() -> TestResult
{
    run_case(
        "f_s13b_lost_cast_reply_replays_after_reconnect_and_stale_generation_cannot_spend",
        &[("enlighten_party", "monk", Cost::Fixed(75))],
        true,
    )
}

#[derive(Clone, Copy)]
enum Cost {
    Fixed(u32),
    Scaled(u32),
    Overflow,
}

impl Cost {
    fn for_members(self, members: u32) -> Option<u32> {
        match self {
            Self::Fixed(mana) => Some(mana),
            Self::Scaled(base) => {
                let exponent = members - 1;
                Some((base * members * 9_u32.pow(exponent)).div_ceil(10_u32.pow(exponent)))
            }
            Self::Overflow => None,
        }
    }
}

fn run_case(
    name: &'static str,
    spells: &'static [(&'static str, &'static str, Cost)],
    reconnect: bool,
) -> TestResult {
    let Some(admin) = fixture::configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            fixture::runtime().map_err(debug)?.block_on(async move {
                for &(key, vocation, cost) in spells {
                    let roster_sizes: &[u32] = if matches!(cost, Cost::Overflow) {
                        // With no falloff, 17 full pools exceed u32::MAX.
                        &[u32::MAX / MAX_VITAL_POOL + 1]
                    } else if reconnect {
                        &[2]
                    } else {
                        &[2, 3]
                    };
                    for &members in roster_sizes {
                        let h = Harness::create(admin.clone(), key, false)
                            .await
                            .map_err(debug)?;
                        let result = scenario(
                            &h,
                            members,
                            key,
                            vocation,
                            cost.for_members(members),
                            reconnect,
                        )
                        .await;
                        h.cleanup().await.map_err(debug)?;
                        result.map_err(|error| error.to_string())?;
                    }
                }
                eprintln!("POSTGRES_CASE_COMPLETED {name}");
                Ok::<_, String>(())
            })
        })?
        .join()
        .map_err(|_| "party mana thread panicked")??;
    Ok(())
}

fn open_party_world(
    world: WorldId,
    channel: ChannelId,
) -> TestResult<crate::map::boot::BundleWorld> {
    use crate::map::boot;
    use oteryn_world_bundle::{bundle, writer};

    // Give every admitted actor a walkable starting tile in the local bundle.
    let (bytes, mut pins) = boot::tests::bundle();
    let mut data = bundle::read(&bytes).map_err(debug)?;
    data.manifest.world.max_x = 64;
    data.manifest.palette.truncate(1);
    data.manifest.palette[0].key = "oteryn:item.tibia.i100".into();
    let sector = data.sectors.first().ok_or("party ground sector")?;
    let ground = sector.tiles.first().ok_or("party ground tile")?.clone();
    data.sectors = (0..=1)
        .map(|sx| writer::Sector {
            floor: -7,
            sx,
            sy: 0,
            tiles: (0..=2)
                .flat_map(|y| {
                    let ground = ground.clone();
                    (1..=40)
                        .filter(move |x| x / oteryn_world_bundle::sector::SECTOR_SIZE == sx)
                        .map(move |x| {
                            let mut tile = ground.clone();
                            tile.x = x;
                            tile.y = y;
                            tile
                        })
                })
                .collect(),
        })
        .collect();
    let bytes = writer::write(&data.manifest, &data.sectors, &data.spawns).map_err(debug)?;
    pins.digest = bundle::read(&bytes).map_err(debug)?.digest;
    let base = crate::map::load(&bytes, &pins).map_err(debug)?;
    Ok(boot::boot(
        &bytes,
        &boot::BootPins {
            bundle: pins,
            map_revision: crate::map::overlay::map_revision(&base),
            start: crate::map::overlay::TilePos {
                x: 1,
                y: 0,
                floor: -7,
            },
        },
        world,
        channel,
        |_| None,
    )
    .map_err(debug)?)
}

async fn scenario(
    h: &Harness,
    members: u32,
    key: &str,
    vocation: &str,
    cost: Option<u32>,
    reconnect: bool,
) -> TestResult {
    let now: i64 =
        sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
            .fetch_one(&h.pool)
            .await?;
    use crate::world_party_runtime_postgres_cases::{
        FreshPlayerOwners, committed_fresh_player_from_source_owned,
    };
    let recovery_source = if reconnect {
        Some(
            super::house_transfer_fixtures::RecoverySource::start_on(&h.root, &h.node, None)
                .await
                .map_err(|error| format!("recovery source: {error}"))?,
        )
    } else {
        None
    };
    let player_owners = FreshPlayerOwners {
        root: h.root.clone(),
        node: h.node.clone(),
        recovery: &h.recovery,
    };
    let source = reconnect.then_some("platform-test");
    let mut currents = Vec::new();
    for offset in 0..u8::try_from(members.max(3))? {
        let (current, _) = committed_fresh_player_from_source_owned(
            &player_owners,
            60 + offset,
            62 + offset,
            70 + offset,
            now,
            source,
        )
        .await
        .map_err(|error| format!("party admission {offset}: {error}"))?;
        currents.push(current);
    }
    let first = currents[0];
    let seal = h.recovery.seal_current().map_err(debug)?;
    let recovery = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = WorldId::decode(&id(WORLD)).map_err(debug)?;
    let channel = ChannelId::decode(&id(CHANNEL)).map_err(debug)?;
    let (controller, pin) = if cost.is_none() {
        use sha2::{Digest, Sha256};
        // Activate the oversized authored base through the normal content reader.
        // Dispatch checks that the supplied spell matches the active generation.
        let mut input = super::death_ml_loss_composed_fixtures::production_input_with_source(
            "content-1",
            None,
        )?;
        let mut catalog: serde_json::Value = serde_json::from_slice(&input.catalog.bytes)?;
        let entries = catalog["bundles"]
            .as_array_mut()
            .ok_or("spell catalog entries")?;
        let entry = entries
            .iter_mut()
            .find(|entry| {
                entry["bundle"]["spell"]["identity"]["key"] == "candidate:spell/heal_party"
            })
            .ok_or("authored Heal Party")?;
        let mana =
            &mut entry["bundle"]["spell"]["execution"]["native_behavior"]["parameters"]["mana"];
        mana["base"] = serde_json::json!(MAX_VITAL_POOL);
        mana["falloff"] = serde_json::json!(1.0);
        input.catalog.bytes = serde_json::to_vec(&catalog)?;
        let sha256 = |bytes: &[u8]| {
            Sha256::digest(bytes)
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>()
        };
        input.catalog.sha256 = sha256(&input.catalog.bytes);
        let mut selection: serde_json::Value =
            serde_json::from_slice(&input.source_selection.bytes)?;
        selection["catalog_sha256"] = serde_json::json!(input.catalog.sha256);
        input.source_selection.bytes = serde_json::to_vec(&selection)?;
        input.source_selection.sha256 = sha256(&input.source_selection.bytes);
        crate::content::native_gameplay::test_support::try_activate_input(world, &input)
            .map_err(debug)?
    } else {
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(world, "content-1")?
    };
    let active = controller.active().ok_or("active")?;
    let native = active.native_gameplay().ok_or("native")?;
    let bundle = open_party_world(world, channel)?;
    let cells = bundle
        .movement_cells(pin.qualified_room().movement_cells())
        .map_err(debug)?;
    let position = MovementLocalPosition {
        x: 1,
        y: 0,
        floor: 7,
    };
    let room = pin
        .qualified_room()
        .bundle_view(
            cells,
            bundle.frame_binding_digest(world),
            bundle.map_revision_digest(),
            crate::content::NativeEntryStart {
                x: position.x,
                y: position.y,
                floor: position.floor,
            },
        )
        .ok_or("party ground room")?;
    let pin = ChannelContentPin::from_activation(
        world,
        pin.activation_sequence(),
        pin.identity().server_artifact_digest(),
        pin.identity().client_artifact_digest(),
        room.frame_binding().digest(),
        room.map_revision_digest(),
        (position.x, position.y, position.floor),
    );
    sqlx::query("INSERT INTO game_control_scope_grants(control_role,world_id,channel_id,operation) VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(world.as_bytes().as_slice()).bind(channel.as_bytes().as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3::text::numeric,NULL,$4,$5,$6)")
        .bind(world.as_bytes().as_slice()).bind(channel.as_bytes().as_slice()).bind(pin.activation_sequence().to_string())
        .bind(pin.server_artifact_digest().as_slice()).bind(pin.client_artifact_digest().as_slice()).bind(pin.frame_binding_digest().as_slice())
        .execute(&h.pool).await?;
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        world,
        channel,
        h.node.fact().node_id(),
        h.node.fact().registration_revision(),
        1,
        1,
        "runtime-scope-assignment:1",
        members.max(5).try_into()?,
        pin.clone(),
    )
    .map_err(debug)?;
    let mut players = Vec::new();
    for current in &currents {
        let session = current.current_game_session_id();
        let reservation = runtime.reserve_fresh_session(session).map_err(debug)?;
        let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .bind_attacker_lease(actor, session, current.current_character_lease())
            .map_err(debug)?;
        runtime
            .initialize_first_entry_position(actor)
            .map_err(debug)?;
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
            .bind(current.current_character_lease().character_id().as_bytes().as_slice()).execute(&h.pool).await?;
        players.push((actor, session));
    }
    // Establish membership through the durable party command owner.
    let lane = crate::durability::spell_owner_commit::SpellLane::new(world, channel);
    let permit = lane.acquire().await.map_err(|_| "lane")?;
    let mut party = None;
    let mut commands = Vec::new();
    let mut leader = 0;
    for member in 1..usize::try_from(members)? {
        let number = u64::try_from(member)?;
        if member == 11 {
            // Each leader may issue ten invitations per minute.
            commands.push((leader, number, None, true));
            leader = 1;
        }
        commands.push((leader, number, Some(member), false));
        commands.push((member, 1, None, false));
    }
    for (index, number, invitee, transfer) in commands {
        let current = currents[index];
        let item_fence = crate::durability::item_transfer::CurrentCharacterItemFence {
            character_id: crate::domain::CharacterId::from_bytes(
                *current.current_character_lease().character_id().as_bytes(),
            )
            .map_err(debug)?,
            game_session_id: current.current_game_session_id(),
            connection_generation: current.current_connection_generation(),
            character_lease_generation: current.current_character_lease().generation(),
            runtime_scope: current.current_runtime_scope(),
            scope_ownership_generation: current.current_scope_generation(),
        };
        let mut tx = h.pool.begin().await?;
        let authority =
            crate::durability::spell_item_transaction::assert_spell_item_authority_in_transaction(
                &mut tx,
                &permit,
                &h.root,
                &recovery,
                &h.node,
                &item_fence,
                CommandRef::new(
                    current.current_game_session_id(),
                    CommandId::new(number).map_err(debug)?,
                ),
                [1; 32],
            )
            .await
            .map_err(debug)?;
        let (action, visible) = if let Some(member) = invitee {
            let (target, target_session) = players[member];
            let visible = crate::durability::admission_journal::party_target_binding::prove_visible_party_target_in_transaction(
                &mut tx, &h.root, &authority, &runtime, players[index].0, target, target_session,
            ).await.map_err(debug)?;
            (
                PartyAction::Invite {
                    target: *currents[member]
                        .current_character_lease()
                        .character_id()
                        .as_bytes(),
                },
                visible,
            )
        } else if transfer {
            (
                PartyAction::TransferLeader {
                    target: *currents[1]
                        .current_character_lease()
                        .character_id()
                        .as_bytes(),
                },
                None,
            )
        } else {
            (
                PartyAction::Accept {
                    party: party.ok_or("party")?,
                },
                None,
            )
        };
        let receipt = crate::durability::world_party::apply_world_party_command_in_transaction(
            &mut tx,
            &authority,
            action,
            visible.as_ref(),
        )
        .await
        .map_err(debug)?;
        assert_eq!(
            receipt.disposition, "APPLIED",
            "roster setup actor {index}, command {number}"
        );
        party = receipt.party_id;
        tx.commit().await?;
    }
    drop(permit);
    assert_eq!(h.count("game_party_members").await?, i64::from(members));
    let door_content = crate::world_runtime::ReferenceContentGeneration::from_content(room.door())
        .map_err(debug)?;
    let door_fence = crate::world_runtime::ScopeContentGenerationFence::for_test(
        first.current_runtime_scope(),
        first.current_scope_generation(),
        door_content,
    );
    let door = Mutex::new(
        crate::world_runtime::bind_native_entry_door(
            room.door(),
            &door_fence,
            first.current_runtime_scope(),
            first.current_scope_generation(),
        )
        .map_err(debug)?,
    );
    let descriptor=crate::native_admission_source::descriptor::ProducerDescriptor::new("platform-test".into(),("127.0.0.1".into(),1),"source.test".into(),"source.test".into(),
        vec![rustls::pki_types::CertificateDer::from(include_bytes!("../../../../../../apps/game-server/tests/support/spell-save-tls-fixture/ca.der").to_vec())],
        vec![rustls::pki_types::CertificateDer::from(include_bytes!("../../../../../../apps/game-server/tests/support/spell-save-tls-fixture/client.der").to_vec())],
        rustls::pki_types::PrivateKeyDer::try_from(include_bytes!("../../../../../../apps/game-server/tests/support/spell-save-tls-fixture/client-key.der").to_vec())?).map_err(debug)?;
    let evidence = crate::gameplay_transport::fresh_evidence::FreshEvidenceSource::new(descriptor);
    let spells = native.spell_book();
    let achievements =
        crate::achievement_catalogue::AchievementCatalogue::embedded().map_err(debug)?;
    let charms =
        crate::content::charm_source::CanonicalCharmCatalogue::embedded().map_err(debug)?;
    let runtime = Mutex::new(runtime);
    let mut owner = crate::gameplay_transport::composed_test_owner::ComposedTestOwner {
        root: &h.root,
        character: &recovery,
        holder: &h.node,
        evidence: recovery_source.as_ref().map_or(&evidence, |source| &source.evidence),
        world_id: world,
        channel_id: channel,
        required_capabilities:
            crate::gameplay_transport::world_required_capabilities::BoundRequiredCapabilities::for_channel_boot(
                &[],
                first.current_runtime_scope(),
                1,
                "policy-1",
                crate::gameplay_transport::world_required_capabilities::offered_for_scope(false, None),
            )
            .map_err(debug)?,
        runtime: &runtime,
        door: &door,
        spells,
        achievements: &achievements,
        imported_charms: &charms,
        room: &room,
    }
    .build();
    owner.active_generation = Some(active);
    let (consumer, clock, activation, _) =
        crate::gameplay_transport::spell_premium_coordinator::purchase_fixture::current(id(62));
    let (_, _, _, member_premium) =
        crate::gameplay_transport::spell_premium_coordinator::purchase_fixture::current(id(63));
    consumer.prove_for_test(member_premium);
    h.root
        .latch_premium_activation(
            &activation.activation_id,
            activation.switch_over_us,
            activation.switch_over_us + 60_000_000,
        )
        .await
        .map_err(debug)?;
    let premium =
        crate::gameplay_transport::spell_premium_coordinator::SpellPremiumCoordinator::new(
            consumer,
            Some(clock),
            Some(activation),
            Some(h.root.clone()),
        );
    owner.premium_coordinator = Some(&premium);
    owner.rooms = crate::gameplay_transport::SeamRooms::new(Some(&room), Some(&room));
    assert!(owner.ensure_source_map_initialized().await);
    owner.clock_origin = std::time::Instant::now()
        .checked_sub(Duration::from_secs(60))
        .ok_or("clock")?;
    for (index, (actor, session)) in players.iter().copied().enumerate() {
        let (observed, _) =
            crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
                .current_session_at(session)
                .await
                .map_err(|e| format!("party buff current session: {e:?}"))?;
        let character = crate::domain::CharacterId::from_bytes(
            *observed.current_character_lease().character_id().as_bytes(),
        )
        .map_err(debug)?;
        h.root
            .read_current_character(&recovery, character)
            .await
            .map_err(|e| format!("party buff current root: {e:?}"))?;
        owner
            .admit_progression_session(&mut AdmittedSession {
                game_session_id: session,
                world_id: world,
                channel_id: channel,
                runtime_actor: Some(actor),
                first_entry: FirstEntryOutcome::NotApplicable,
                controller: None,
                continuity: SessionContinuity::FRESH,
                item_fence: None,
            })
            .await;
        let (mut facts, build) = super::party_buffs_fixtures::initialize_build(
            &owner,
            session,
            if index == 0 { vocation } else { "monk" },
            90 + u8::try_from(index)?,
        )
        .await?;
        if index == 0 && cost.is_none() {
            // Pass the donor's registered-base gate before testing scaled overflow.
            facts.max_mana = MAX_VITAL_POOL;
        }
        let runtime = owner.runtime.lock().await;
        let mut states = owner.states.spell_states.lock().await;
        assert!(
            states
                .initialize(&runtime, actor, session, facts, (0, 0), owner.owner_now())
                .is_some()
        );
        assert!(states.load_owned_build(&runtime, actor, session, &build));
        states
            .get_mut(&runtime, actor, session)
            .ok_or("party state")?
            .enable_owned_training(&build, native.training_formula().ok_or("training formula")?)
            .map_err(debug)?;
    }
    for (actor, session) in &players {
        assert!(owner.refresh_source_party_presence(*actor, *session).await);
    }

    let spell_key = format!("candidate:spell/{key}");
    let spell = (1..=u32::try_from(spells.source_len())?)
        .filter_map(NonZeroU32::new)
        .find(|index| {
            spells
                .indexed(*index)
                .is_some_and(|spell| spell.key == spell_key)
        })
        .ok_or("party spell index")?;
    let clock = super::srx3_native_source_cast_fixtures::NativeOwnerClock::new(&owner);
    clock.set(owner.owner_now().get());
    let intent = crate::gameplay_transport::actor_spell::SpellCastIntent {
        spell,
        target: SpellTarget::None,
        aim_at_target: false,
    };
    let (actor, session) = players[0];
    let lease = first.current_character_lease();
    let command = |number| CommandId::new(number).map(|id| CommandRef::new(session, id));

    let (before_refusal, cooldowns_before, peer_vitals) = {
        let runtime = owner.runtime.lock().await;
        let mut states = owner.states.spell_states.lock().await;
        let state = states.get_mut(&runtime, actor, session).ok_or("caster")?;
        let mana = cost.map_or(state.vitals().max_mana, |cost| cost - 1);
        state.restore_saved_vitals(state.vitals().health, mana);
        let before = state.vitals();
        assert_eq!(before.mana, mana);
        let cooldowns = state.source_cooldown_deadlines();
        let peers = players[1..]
            .iter()
            .map(|&(actor, session)| {
                states
                    .get(&runtime, actor, session)
                    .map(|state| state.vitals())
                    .ok_or("peer")
            })
            .collect::<Result<Vec<_>, _>>()?;
        (before, cooldowns, peers)
    };
    let refused = owner
        .cast_spell_dispatch(actor, session, 20, intent)
        .await
        .ok_or("refusal")?;
    assert_eq!(
        refused.disposition,
        cost.map_or(SpellCastDisposition::Rejected, |_| {
            SpellCastDisposition::NotEnoughMana
        }),
        "{key}, {members} affected"
    );
    assert_eq!(
        refused.vitals.ok_or("refusal vitals")?.1.mana,
        before_refusal.mana
    );
    {
        let runtime = owner.runtime.lock().await;
        let mut states = owner.states.spell_states.lock().await;
        for (index, &(actor, session)) in players.iter().enumerate() {
            let state = states.get(&runtime, actor, session).ok_or("party actor")?;
            if index != 0 {
                assert_eq!(state.vitals(), peer_vitals[index - 1]);
            }
            assert!(
                state
                    .owned_conditions()
                    .instances()
                    .iter()
                    .all(|condition| { !condition.definition().key().contains(key) })
            );
        }
        assert!(
            runtime
                .retained_spell_batch(
                    actor,
                    lease.character_id(),
                    lease.generation(),
                    command(20).map_err(debug)?,
                )
                .map_err(debug)?
                .is_none()
        );
        let state = states.get_mut(&runtime, actor, session).ok_or("caster")?;
        assert_eq!(state.vitals().mana, before_refusal.mana);
        assert_eq!(state.source_cooldown_deadlines(), cooldowns_before);
        let Some(cost) = cost else {
            return Ok(());
        };
        let mana = if reconnect { 2 * cost } else { cost };
        state.restore_saved_vitals(before_refusal.health, mana);
        assert_eq!(state.vitals().mana, mana);
    }
    let (revision, reply_vitals) = if reconnect {
        let admitted = AdmittedSession {
            game_session_id: session,
            world_id: world,
            channel_id: channel,
            runtime_actor: Some(actor),
            first_entry: FirstEntryOutcome::Positioned,
            controller: Some(crate::gameplay_transport::connection::ControllerBinding {
                transport: first.current_transport().ok_or("caster transport")?,
                account_id: id(62),
            }),
            continuity: SessionContinuity::FRESH,
            item_fence: crate::gameplay_transport::item_fence_of(first),
        };
        reconnect_after_lost_cast(&owner, admitted, intent, lease.character_id()).await?
    } else {
        let first = owner
            .cast_spell_dispatch(actor, session, 21, intent)
            .await
            .ok_or("cast")?;
        assert_eq!(
            first.disposition,
            SpellCastDisposition::Cast,
            "{key}, {members} affected"
        );
        let retry = owner
            .cast_spell_dispatch(actor, session, 21, intent)
            .await
            .ok_or("retry")?;
        assert_eq!(retry, first);
        first.vitals.ok_or("cast vitals")?
    };
    assert_eq!(reply_vitals.mana, if reconnect { 75 } else { 0 });
    let runtime = owner.runtime.lock().await;
    let retained = runtime
        .retained_spell_batch(
            actor,
            lease.character_id(),
            lease.generation(),
            command(if reconnect { 1 } else { 21 }).map_err(debug)?,
        )
        .map_err(debug)?
        .ok_or("original party spell batch")?;
    let anchor = retained.anchor.ok_or("original mana payment")?;
    assert_eq!(Some(anchor.paid_mana), cost);
    assert_eq!(anchor.next_revision, revision);
    let states = owner.states.spell_states.lock().await;
    for (index, &(actor, session)) in players.iter().enumerate() {
        let state = states.get(&runtime, actor, session).ok_or("party actor")?;
        assert_eq!(
            state
                .owned_conditions()
                .instances()
                .iter()
                .filter(|condition| condition.definition().key().contains(key))
                .count(),
            usize::from(index < usize::try_from(members)?),
        );
        if index == 0 {
            assert_eq!(state.vitals(), reply_vitals);
            assert_eq!(state.revision(), revision);
        } else {
            assert_eq!(state.vitals(), peer_vitals[index - 1]);
        }
    }
    Ok(())
}

async fn reconnect_after_lost_cast(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: AdmittedSession,
    intent: oteryn_protocol_oteryn::actor_spell::SpellCastIntent,
    character: crate::foundation::CharacterId,
) -> TestResult<(u64, oteryn_protocol_oteryn::actor_spell::ActorVitals)> {
    use crate::foundation::{AuthenticatedTransportRefV1, FoundationProtocolError};
    use crate::gameplay_transport::capabilities::SelectedCapabilities;
    use crate::gameplay_transport::connection::{
        ConnectionEnd, ControlLossResult, FreshAdmissionAuthority, ResumeAttempt,
    };
    use oteryn_protocol_oteryn::{
        CommandStatus, MessageType, actor_spell, decode_command_result, decode_snapshot_chunk,
        decode_wire_envelope,
    };

    let supported = [6];
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &supported)
            .ok_or("cast capability")?;
    let session = admitted.game_session_id;
    let actor = admitted.runtime_actor.ok_or("caster")?;
    owner.states.command_ingress.admit(session);
    let generation = admitted.continuity.connection_generation;

    // Record the server frames without acknowledging them as applied. The
    // second input retries the same command after the first result was emitted.
    let (end, original) =
        cast_connection(owner, admitted, generation, &[1, 1], intent, true).await?;
    let mut original_results = Vec::new();
    let mut paid_delta = None;
    for frame in &original {
        let envelope = decode_wire_envelope(frame)?;
        match envelope.message_type() {
            MessageType::CommandResult => {
                let result = decode_command_result(envelope.payload())?;
                original_results.push((result.command_id, result.status, result.payload.to_vec()));
            }
            MessageType::StateDelta => {
                let delta = oteryn_protocol_oteryn::decode_state_delta(envelope.payload())?;
                if delta.domain_id == actor_spell::STATE_DOMAIN_ACTOR_VITALS {
                    assert!(
                        paid_delta
                            .replace((
                                delta.new_revision,
                                actor_spell::decode_actor_vitals(delta.payload).map_err(debug)?,
                            ))
                            .is_none()
                    );
                }
            }
            _ => {}
        }
    }
    if let Some(path) = std::env::var_os("F_S13B_CAPTURE") {
        use std::io::Write;
        let mut capture = std::fs::File::create(path)?;
        for frame in original {
            capture.write_all(&u32::try_from(frame.len())?.to_be_bytes())?;
            capture.write_all(&frame)?;
        }
    }
    let ConnectionEnd::AdmittedThenDisconnected(ended) = end else {
        return Err(format!("lost reply connection ended: {end:?}").into());
    };
    assert_eq!(ended.continuity.next_command_id, 2);
    let paid = owner
        .observe_vitals(actor, session)
        .await
        .ok_or("paid vitals")?;
    assert_eq!(paid.1.mana, 75);
    assert_eq!(paid_delta, Some(paid));
    let cast_result = actor_spell::encode_spell_cast_result(SpellCastDisposition::Cast).to_vec();
    assert_eq!(
        original_results,
        [
            (1, CommandStatus::Accepted, cast_result.clone()),
            (1, CommandStatus::DuplicateReplay, cast_result.clone()),
        ]
    );
    assert_eq!(
        owner.lose_control(ended, Duration::ZERO, None).await,
        ControlLossResult::Recorded,
    );
    let token = recovery_token(
        admitted.controller.ok_or("caster controller")?.account_id,
        *character.as_bytes(),
    )?;
    let resumed = owner
        .resume(ResumeAttempt {
            game_session_id: session,
            recovery_material: token.as_bytes(),
            transport: AuthenticatedTransportRefV1::decode(&[71; 16]).map_err(debug)?,
            last_applied_server_sequence: admitted.continuity.server_sequence,
            supported_capabilities: &supported,
        })
        .await
        .map_err(debug)?;
    assert_eq!(resumed.continuity.connection_generation, generation + 1);
    assert_eq!(resumed.continuity.next_command_id, 2);
    let (end, frames) = cast_connection(
        owner,
        resumed,
        resumed.continuity.connection_generation,
        &[1],
        intent,
        true,
    )
    .await?;
    let ConnectionEnd::AdmittedThenDisconnected(resumed) = end else {
        return Err(format!("resumed connection ended: {end:?}").into());
    };
    let mut snapshot = None;
    let mut results = Vec::new();
    for frame in &frames {
        let envelope = decode_wire_envelope(frame)?;
        match envelope.message_type() {
            MessageType::SnapshotChunk => {
                for domain in decode_snapshot_chunk(envelope.payload())?.1 {
                    if domain.domain_id == actor_spell::STATE_DOMAIN_ACTOR_VITALS {
                        snapshot = Some((
                            domain.revision,
                            actor_spell::decode_actor_vitals(domain.payload).map_err(debug)?,
                        ));
                    }
                }
            }
            MessageType::CommandResult => {
                let result = decode_command_result(envelope.payload())?;
                results.push((result.command_id, result.status, result.payload.to_vec()));
            }
            _ => {}
        }
    }
    assert_eq!(snapshot, Some(paid));
    assert_eq!(results, [(1, CommandStatus::DuplicateReplay, cast_result)]);

    // The restored actor has enough mana for another cast. The stale envelope
    // must be rejected at the generation fence before evaluating spell gates.
    let (end, _) = cast_connection(owner, resumed, generation, &[2], intent, false).await?;
    assert!(
        matches!(
            end,
            ConnectionEnd::AdmittedThenClosed(
                _,
                FoundationProtocolError::StaleConnectionGeneration
            )
        ),
        "{end:?}"
    );
    assert_eq!(owner.observe_vitals(actor, session).await, Some(paid));
    Ok(paid)
}

fn recovery_token(account: [u8; 16], character: [u8; 16]) -> TestResult<String> {
    use crate::gameplay_transport::canonical_uuid;
    use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
    use ed25519_dalek::{Signer, SigningKey};

    let template = super::house_transfer_fixtures::RecoverySource::token(71)?;
    let mut fields = template.split('.');
    let header = fields.next().ok_or("recovery header")?;
    let mut claims: serde_json::Value =
        serde_json::from_slice(&URL_SAFE_NO_PAD.decode(fields.next().ok_or("recovery claims")?)?)?;
    claims["account_id"] = canonical_uuid(&account).into();
    claims["character_id"] = canonical_uuid(&character).into();
    let signed = format!(
        "{header}.{}",
        URL_SAFE_NO_PAD.encode(serde_json::to_vec(&claims)?)
    );
    // This is the recovery key used by the existing independent TLS fixture.
    let signature = SigningKey::from_bytes(&[23; 32]).sign(signed.as_bytes());
    Ok(format!(
        "{signed}.{}",
        URL_SAFE_NO_PAD.encode(signature.to_bytes())
    ))
}

async fn cast_connection(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    generation: u64,
    command_ids: &[u64],
    intent: oteryn_protocol_oteryn::actor_spell::SpellCastIntent,
    read_replies: bool,
) -> TestResult<(
    crate::gameplay_transport::connection::ConnectionEnd,
    Vec<Vec<u8>>,
)> {
    use crate::gameplay_transport::connection::{IDLE_LIVENESS, serve_admitted};
    use crate::gameplay_transport::tcp_tls::{read_frame, write_frame};
    use oteryn_protocol_oteryn::{
        ClientCommandValue, MessageType, actor_spell, decode_wire_envelope, encode_client_command,
    };
    use tokio::io::AsyncWriteExt;

    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async move { serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await };
    let driving = async move {
        let mut frames = Vec::new();
        for (index, &command_id) in command_ids.iter().enumerate() {
            let frame = encode_client_command(
                generation,
                &ClientCommandValue {
                    command_id,
                    command_type: actor_spell::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT,
                    payload: &actor_spell::encode_spell_cast_intent(&intent),
                },
            )?;
            if read_replies
                && generation == 1
                && index == 0
                && let Some(path) = std::env::var_os("F_S13B_CAPTURE")
            {
                let mut path = std::path::PathBuf::from(path);
                path.set_extension("intent");
                std::fs::write(path, &frame)?;
            }
            write_frame(&mut client, &frame).await?;
            if read_replies {
                loop {
                    let frame = read_frame(&mut client).await?;
                    let result =
                        decode_wire_envelope(&frame)?.message_type() == MessageType::CommandResult;
                    frames.push(frame);
                    if result {
                        break;
                    }
                }
            }
        }
        client.shutdown().await?;
        // Keep the read half alive until the server has processed the last frame.
        // Otherwise dropping the peer races the join snapshot and masks stale input.
        loop {
            match read_frame(&mut client).await {
                Ok(frame) => frames.push(frame),
                Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => break,
                Err(error) => return Err(error.into()),
            }
        }
        Ok::<_, Box<dyn std::error::Error>>(frames)
    };
    let (end, frames) = tokio::time::timeout(Duration::from_secs(30), async {
        tokio::join!(serving, driving)
    })
    .await?;
    Ok((end, frames?))
}
