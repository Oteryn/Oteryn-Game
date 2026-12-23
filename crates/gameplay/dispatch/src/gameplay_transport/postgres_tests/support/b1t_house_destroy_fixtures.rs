//! Focused fixtures for resident House furniture destruction.
use super::fixture::{Harness, debug, id, run};
use super::house_transfer_fixtures::{RecoverySource, prepare_owned_session_request};
use super::{Dependencies, TestResult};
use crate::content::ReferenceItemField;
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::durability::house_scope_handoff::{HouseId, HouseScopeAssignmentCommand, HouseScopeAssignmentRequest};
use crate::durability::runtime_scope_assignment::{ControlActor, OperationKey};
use crate::foundation::{ChannelContentPin, CharacterId, CharacterLease, MovementLocalPosition};
use crate::gameplay_transport::capabilities::{OfferedCapability, SelectedCapabilities};
use crate::gameplay_transport::connection::{
    AdmittedSession, FirstEntryOutcome, FreshAdmissionAuthority,
};
use oteryn_protocol_oteryn::house_transfer::{HouseTransferRefusal, decode_house_transfer_refusal};
use oteryn_simulation_determinism::{
    DecisionOccurrenceId, GameplayDecisionRoot, deterministic_decision_u64,
};
use sha2::{Digest, Sha256};

const HOUSE: &str = "oteryn:content.house.admiral_s_avenue_1";
const POSITION: [i32; 3] = [32310, 32804, 7];
const OFFERS: &[OfferedCapability] = &[
    OfferedCapability { id: 4, requires: &[6] }, OfferedCapability { id: 6, requires: &[] },
    OfferedCapability { id: 11, requires: &[15, 18] }, OfferedCapability { id: 15, requires: &[4] },
    OfferedCapability { id: 18, requires: &[4, 6] }, OfferedCapability { id: 49, requires: &[] },
    OfferedCapability { id: 86, requires: &[] },
    OfferedCapability { id: 515, requires: &[49] },
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Case {
    GuildAclLostAck,
    ResidentLostAck(u32),
    ResidentCommitRollback,
    Resident,
    OwnerBusy,
    NonResident,
    Guest,
    WrongScope,
    ChannelIdle,
    ChannelSpellReserved,
}

pub(super) fn run_case(case: Case) -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    let started = std::time::Instant::now();
    eprintln!("B1T_PG_CASE {case:?}");
    std::thread::Builder::new()
        // The busy checkout wraps the full connection future in another polling scope.
        .stack_size(256 << 20)
        .spawn(move || {
            run(async |admin| {
                let harness =
                    Harness::create_with_admission_seed(admin, "b1t_house_destroy", true, false)
                        .await?;
                let result = scenario(&harness, case).await;
                harness.cleanup().await?;
                result
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "B1T House destroy thread panicked")??;
    eprintln!(
        "B1T POSTGRES_CASE_COMPLETED {case:?} elapsed={:?}",
        started.elapsed()
    );
    Ok(())
}

async fn scenario(h: &Harness, case: Case) -> TestResult {
    super::reset();
    let evidence = RecoverySource::start(h).await?;
    let admission = prepare_owned_session_request(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
    let base = Dependencies::new()?;
    let world = super::house_wrap_fixtures::walkable_house_bundle(base.admitted.world_id, base.admitted.channel_id)?;
    let (controller, native_pin) = crate::content::native_gameplay::test_support::activated_with_loot_tables(base.admitted.world_id, None);
    let active = controller.active().ok_or("active House content")?;
    let room = native_pin.qualified_room().clone();
    let cells = world.movement_cells(room.movement_cells()).map_err(debug)?;
    let pin = ChannelContentPin::from_activation(base.admitted.world_id, 1, active.identity().server_artifact_digest(), native_pin.identity().client_artifact_digest(), native_pin.frame_binding().digest(), native_pin.qualified_room().map_revision_digest(), (32309, 32805, 7));
    if matches!(case, Case::ResidentLostAck(_) | Case::GuildAclLostAck) {
        // House resume validates the runtime's content pin against the origin Channel's activation.
        let world = base.admitted.world_id;
        let channel = base.admitted.channel_id;
        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
            .bind(world.as_bytes().as_slice())
            .bind(channel.as_bytes().as_slice())
            .execute(&h.pool)
            .await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
            .bind(world.as_bytes().as_slice())
            .bind(channel.as_bytes().as_slice())
            .bind(pin.server_artifact_digest().as_slice())
            .bind(pin.client_artifact_digest().as_slice())
            .bind(pin.frame_binding_digest().as_slice())
            .execute(&h.pool)
            .await?;
        let (current, _) = FreshAdmissionStore::from_root(h.root.clone())
            .current_session_at(base.admitted.game_session_id)
            .await?;
        let fence = crate::gameplay_transport::item_fence_of(current).ok_or("source equipment fence")?;
        h.root
            .initialize_admission_equipment(
                &authority,
                &h.node,
                &fence,
                pin.server_artifact_digest(),
                admission.operation(),
            )
            .await
            .map_err(debug)?;
    }
    let deps = Dependencies::with_content(pin, room, base.spells)?;
    let mut owner = deps.owner(h, &authority);
    owner.movement_cells = (&cells).into(); owner.evidence = &evidence.evidence; owner.active_generation = Some(active);
    owner.required_capabilities = crate::gameplay_transport::world_required_capabilities::BoundRequiredCapabilities::for_channel_boot(&[11, 18], crate::foundation::RuntimeScopeRefV1::channel(deps.admitted.world_id, deps.admitted.channel_id), 1, "policy-1", OFFERS).map_err(debug)?;
    deps.initialize(&owner).await;
    {
        let mut runtime = owner.runtime.lock().await;
        runtime.initialize_pinned_test_position(deps.actor, MovementLocalPosition { x: 32309, y: 32805, floor: 7 }).map_err(debug)?;
        runtime.bind_attacker_lease(deps.actor, deps.admitted.game_session_id, CharacterLease::new(CharacterId::decode(&id(41)).map_err(debug)?, 2).map_err(debug)?).map_err(debug)?;
    }
    let owner_id = if matches!(case, Case::Resident | Case::NonResident | Case::Guest) {
        seed_other_character(h).await?;
        id(101)
    } else {
        id(41)
    };
    sqlx::query(include_str!(
        "../../../../../../../apps/game-server/tests/support/owned_house_fixture.sql"
    ))
    .bind(id(42).as_slice())
    .bind(HOUSE)
    .bind(owner_id.as_slice())
    .execute(&h.pool)
    .await?;
    let content_digest = active.identity().server_artifact_digest();
    let mut tx = h.pool.begin().await?;
    // These are pre-existing property facts in the scenario, as in the House
    // balloon fixture. The real admission and destroy transactions use normal guards.
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE game_house_properties SET content_digest=$3 WHERE world_id=encode($1,'hex')::uuid AND house_key=$2")
        .bind(id(42).as_slice()).bind(HOUSE).bind(content_digest.as_slice()).execute(&mut *tx).await?;
    let acl_list = match case {
        Case::Resident => Some("subowner"),
        Case::Guest => Some("guest"),
        _ => None,
    };
    if let Some(list) = acl_list {
        sqlx::query("INSERT INTO game_house_acl_entries(world_id,house_key,list_key,character_id) VALUES(encode($1,'hex')::uuid,$2,$3,encode($4,'hex')::uuid)")
            .bind(id(42).as_slice()).bind(HOUSE).bind(list).bind(id(41).as_slice()).execute(&mut *tx).await?;
        if case == Case::Guest {
            // The closed entrance door admits a guest only through its own door list.
            sqlx::query("INSERT INTO game_house_acl_entries(world_id,house_key,list_key,character_id) VALUES(encode($1,'hex')::uuid,$2,'door:32309:32804:-7',encode($3,'hex')::uuid)")
                .bind(id(42).as_slice()).bind(HOUSE).bind(id(41).as_slice()).execute(&mut *tx).await?;
        }
    }
    tx.commit().await?;
    let role: Option<String> = sqlx::query_scalar(
        "SELECT role FROM game_house_access(encode($1,'hex')::uuid,$2,encode($3,'hex')::uuid)",
    )
    .bind(id(42).as_slice())
    .bind(HOUSE)
    .bind(id(41).as_slice())
    .fetch_optional(&h.pool)
    .await?;
    assert_eq!(
        role.as_deref(),
        match case {
            Case::NonResident => None,
            Case::Guest => Some("GUEST"),
            Case::Resident => Some("SUBOWNER"),
            _ => Some("OWNER"),
        }
    );
    sqlx::query("INSERT INTO game_control_house_scope_grants SELECT session_user,encode($1,'hex')::uuid,$2,1").bind(id(42).as_slice()).bind(HOUSE).execute(&h.pool).await?;
    h.root.assign_house_scope(HouseScopeAssignmentRequest { operation_key: OperationKey::from_bytes([82; 32]), actor: ControlActor::new("oteryn_test_admin").map_err(debug)?, actor_role: "oteryn_test_admin".into(), command: HouseScopeAssignmentCommand::Assign { house: HouseId::new(deps.admitted.world_id, HOUSE).ok_or("House")?, target: h.node.fact() } }).await.map_err(debug)?;
    let (current, _) = FreshAdmissionStore::from_root(h.root.clone()).current_session_at(deps.admitted.game_session_id).await?;
    let mut admitted = deps.admitted; admitted.first_entry = FirstEntryOutcome::Positioned; admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
    let supported: &[u32] = if case == Case::GuildAclLostAck {
        &[4, 6, 11, 15, 18, 49, 86, 515]
    } else {
        &[4, 6, 11, 15, 18, 49, 86]
    };
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), supported)
            .ok_or("House capability selection")?;
    if case != Case::GuildAclLostAck {
        super::item_look_fixtures::seed_main_backpack(
            h,
            &[("oteryn:item.tibia.i3280", 1), (target_key(case), 1)],
        )
        .await?;
    }
    let house_scope = !matches!(case, Case::WrongScope | Case::ChannelIdle | Case::ChannelSpellReserved);
    if house_scope {
        let mut transfer = vec![8, 1, 18, HOUSE.len() as u8];
        transfer.extend(HOUSE.as_bytes());
        let (inside, reply) = owner
            .transfer_house(admitted, 2, &transfer)
            .await
            .ok_or("House transfer")?;
        let refusal = decode_house_transfer_refusal(&reply);
        if case == Case::NonResident {
            assert!(inside.is_none());
            assert_eq!(refusal, Some(HouseTransferRefusal::NoAccess));
        } else {
            admitted = inside.ok_or_else(|| format!("House admission refused: {refusal:?}"))?;
        }
    } else if matches!(case, Case::ChannelIdle | Case::ChannelSpellReserved) {
        let runtime = owner.runtime.lock().await;
        let mut states = owner.states.spell_states.lock().await;
        if case == Case::ChannelSpellReserved {
            states
                .enchanting_pending
                .push((deps.actor, admitted.game_session_id));
        }
        let old_expression = runtime
            .player_control_facts(deps.actor, admitted.game_session_id)
            .is_ok_and(|facts| facts.control_loss.is_none())
            && states.spell_idle(&runtime, deps.actor, admitted.game_session_id);
        assert_eq!(old_expression, case == Case::ChannelIdle);
    }
    if case == Case::GuildAclLostAck {
        return check_guild_acl_resume(h, &owner, admitted).await;
    }
    let target = if matches!(case, Case::Resident | Case::OwnerBusy | Case::ResidentLostAck(_) | Case::ResidentCommitRollback) {
        successful_target(
            admitted,
            active.native_gameplay().ok_or("active native gameplay")?,
        )?
    } else {
        id(72)
    };
    place_target(h, owner_id, target).await?;
    if case == Case::ResidentCommitRollback {
        sqlx::raw_sql(
            "CREATE SEQUENCE destroy_fault_hits;
             CREATE FUNCTION destroy_commit_timeout() RETURNS trigger LANGUAGE plpgsql SECURITY DEFINER AS $$
             BEGIN PERFORM nextval('destroy_fault_hits'); RAISE EXCEPTION 'destroy COMMIT rolled back'
             USING ERRCODE='25P04'; END $$;
             CREATE CONSTRAINT TRIGGER zz_destroy_commit_timeout AFTER INSERT ON game_house_furniture_destroy_receipts
             DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION destroy_commit_timeout();"
        ).execute(&h.pool).await?;
    }
    super::b1t_house_destroy_wire::exchange(h, &owner, admitted, case, target).await
}

fn successful_target(
    admitted: AdmittedSession,
    native: &crate::content::native_gameplay::NativeGameplayState,
) -> TestResult<[u8; 16]> {
    // House entry issues a fresh session UUID. Select fixture data for a winning
    // roll against that UUID, then let production compute and SQL verify its roll.
    let policy = native
        .item_policy("oteryn:item.tibia.i3280", "definition-r1")
        .ok_or("weapon policy")?;
    let ReferenceItemField::Known(weapon) = &policy.record().semantics.weapon else {
        return Err("fixture weapon semantics".into());
    };
    let ReferenceItemField::Known(attack) = weapon.attack else {
        return Err("fixture weapon attack".into());
    };
    let root = GameplayDecisionRoot::from_bytes(native.source_digest());
    for suffix in 0..=u16::MAX {
        let mut target = id(72);
        target[14..].copy_from_slice(&suffix.to_be_bytes());
        let digest = Sha256::new()
            .chain_update(b"oteryn.house.destroy.v1")
            .chain_update(admitted.game_session_id.as_bytes())
            .chain_update(admitted.continuity.next_command_id.to_be_bytes())
            .chain_update(target)
            .finalize();
        let occurrence = DecisionOccurrenceId::from_bytes(digest[..16].try_into()?);
        for draw_index in 0..=u64::MAX {
            let draw = deterministic_decision_u64(
                &root,
                occurrence,
                "house.furniture.destroy.roll",
                draw_index,
            )
            .map_err(debug)?;
            if draw < u64::MAX - u64::MAX % 80 {
                let roll = u8::try_from(draw % 80 + 1)?;
                if crate::gameplay_transport::house_furnishing::destroy_roll_succeeds(
                    roll, attack.0,
                ) {
                    return Ok(target);
                }
                break;
            }
        }
    }
    Err("no winning furniture instance in fixture range".into())
}

fn target_key(case: Case) -> &'static str { match case { Case::ResidentLostAck(2296) => "oteryn:item.tibia.i2296", Case::ResidentLostAck(4995) => "oteryn:item.tibia.i4995", _ => "oteryn:item.tibia.i2295" } }
async fn seed_other_character(h: &Harness) -> TestResult {
    let mut tx = h.pool.begin().await?; sqlx::query("SET LOCAL session_replication_role=replica").execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_character_roots(character_id,account_id,world_id,lifecycle,character_revision,profile_revision,ruleset_revision,content_revision,starter_template_revision,name,sex) SELECT encode($1,'hex')::uuid,r.account_id,r.world_id,r.lifecycle,r.character_revision,r.profile_revision,r.ruleset_revision,r.content_revision,r.starter_template_revision,'Bonded Other Owner',r.sex FROM game_character_roots r WHERE r.character_id=encode($2,'hex')::uuid").bind(id(101).as_slice()).bind(id(41).as_slice()).execute(&mut *tx).await?;
    tx.commit().await?; Ok(())
}
async fn place_target(h: &Harness, owner_id: [u8; 16], target: [u8; 16]) -> TestResult {
    let position = POSITION.map(i32::to_be_bytes).concat(); let mut tx = h.pool.begin().await?; sqlx::query("SET LOCAL session_replication_role=replica").execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_house_tiles VALUES(encode($1,'hex')::uuid,$2,$3) ON CONFLICT DO NOTHING").bind(id(42).as_slice()).bind(HOUSE).bind(&position).execute(&mut *tx).await?;
    sqlx::query("DELETE FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid").bind(id(72).as_slice()).execute(&mut *tx).await?;
    let renamed = sqlx::query("UPDATE game_item_instances SET item_instance_id=encode($2,'hex')::uuid WHERE item_instance_id=encode($1,'hex')::uuid")
        .bind(id(72).as_slice()).bind(target.as_slice()).execute(&mut *tx).await?;
    assert_eq!(renamed.rows_affected(), 1);
    sqlx::query("INSERT INTO game_item_house_interior_locations VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,$4,1,encode($5,'hex')::uuid)").bind(target.as_slice()).bind(id(42).as_slice()).bind(HOUSE).bind(&position).bind(id(74).as_slice()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_item_house_reclaim_provenance(item_instance_id,world_id,house_key,reclaim_subject_character_id,placement_transaction_id,provenance_revision) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,encode($4,'hex')::uuid,encode($5,'hex')::uuid,1)").bind(target.as_slice()).bind(id(42).as_slice()).bind(HOUSE).bind(owner_id).bind(id(74).as_slice()).execute(&mut *tx).await?;
    tx.commit().await?; Ok(())
}

async fn check_guild_acl_resume(
    h: &Harness,
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    use crate::durability::house_management::{HouseManagementError, HouseManagementRequest};
    use crate::foundation::{CommandId, CommandRef, GameSessionState};
    use crate::gameplay_transport::connection::ControlLossResult;
    use oteryn_gameplay_housing::house_management::{HouseManagementAction, HouseManagementList};
    use oteryn_protocol_oteryn::house as wire;

    let revision = || async {
        let value: String = sqlx::query_scalar(
            "SELECT acl_revision::text FROM game_house_properties WHERE world_id=encode($1,'hex')::uuid AND house_key=$2",
        )
        .bind(admitted.world_id.as_bytes().as_slice())
        .bind(HOUSE)
        .fetch_one(&h.pool)
        .await?;
        Ok::<u64, Box<dyn std::error::Error>>(value.parse()?)
    };
    let before = revision().await?;
    let payload =
        wire::encode_house_guild_acl(*admitted.world_id.as_bytes(), HOUSE, false, before, &[])
            .map_err(debug)?;
    let (lost, reference) = super::guild_wire_fixtures::commit_without_reply(
        owner,
        admitted,
        wire::COMMAND_TYPE_HOUSE_GUILD_ACL,
        &payload,
        &h.pool,
        "game_house_management_receipts",
    )
    .await?;
    assert_eq!(revision().await?, before + 1);
    h.root.await_ready().await?;
    assert_eq!(
        owner
            .lose_control(lost, std::time::Duration::ZERO, None)
            .await,
        ControlLossResult::Recorded
    );
    let current = FreshAdmissionStore::from_root(h.root.clone())
        .current_session(lost.game_session_id)
        .await?;
    assert_eq!(current.session_state(), GameSessionState::Reconnectable);

    let content_digest = owner
        .runtime
        .lock()
        .await
        .content_pin()
        .server_artifact_digest();
    let fresh = h
        .root
        .commit_house_management(
            owner.character,
            owner.holder,
            lost.item_fence.ok_or("House fence")?,
            HouseManagementRequest {
                house: HouseId::new(admitted.world_id, HOUSE).ok_or("House")?,
                command: CommandRef::new(
                    lost.game_session_id,
                    CommandId::new(reference.command_id().get() + 1).map_err(debug)?,
                ),
                action: HouseManagementAction::ReplaceGuildAcl {
                ordered: false,
                    list: HouseManagementList::Guest,
                    expected_revision: before + 1,
                    rules: vec![],
                },
                content_digest,
            },
        )
        .await;
    assert!(
        matches!(fresh, Err(HouseManagementError::AuthorityChanged)),
        "{fresh:?}"
    );

    let (_, replay) = super::item_mutation_receipt::resume_replay_command(
        owner,
        lost,
        reference,
        wire::COMMAND_TYPE_HOUSE_GUILD_ACL,
        &payload,
        admitted.continuity.server_sequence,
    )
    .await?;
    assert_eq!(
        replay,
        wire::encode_house_result(wire::HouseDisposition::Ok, before + 1)
    );
    assert_eq!(revision().await?, before + 1);
    Ok(())
}
