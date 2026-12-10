use super::super::fixture::{Harness, debug, id, run};
use super::super::{Dependencies, prepare_current_session, reset};
use super::TestResult;
use crate::foundation::{ChannelContentPin, ChannelRuntimeV1, MovementLocalPosition};
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    AdmittedSession, FirstEntryOutcome, FreshAdmissionAuthority,
};
use oteryn_protocol_oteryn as wire;

#[derive(Clone, Copy, Debug)]
pub(super) enum Case {
    BrowseField,
    DailyBoost,
    DepotDetail,
    DepotSearch,
    Hireling,
    HotkeyEquip,
    HotkeyEquipLeatherHelmet,
    HotkeyEquipOpenPvp,
    ItemForge,
    ItemForgeCommitFault(crate::durability::character_forge_dust::ForgeCommitPhase, bool),
    ItemForgeTypedRefusal,
    ItemForgeReceiptReadFailed,
    ItemForgeOutOfReach,
    ItemForgeLegacyOutOfReach,
    ItemForgeCapabilityUnavailable,
    S01,
    S02,
    S03,
    S04a,
    S04b,
    S04c,
    S05,
    S06,
    S08,
    S09,
    S11,
    S12,
    S14a,
    S18,
    S19,
    Store,
}

pub(super) fn scenario(case: Case) -> TestResult {
    let started = std::time::Instant::now();
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        eprintln!(
            "CLIENT-E2E-1 {case:?}: elapsed={:?}; SKIPPED (no PostgreSQL admin route); no database evidence",
            started.elapsed()
        );
        return Ok(());
    };
    scenario_with_admin(case, admin)
}

pub(super) fn scenario_with_admin(case: Case, admin: String) -> TestResult {
    let started = std::time::Instant::now();
    let result = std::thread::Builder::new()
        .name(format!("client-e2e-{case:?}"))
        .stack_size(256 << 20)
        .spawn(move || {
            if !matches!(case, Case::HotkeyEquipOpenPvp) {
                return body(case, admin).map_err(|error| error.to_string());
            }
            let mut result = Ok(());
            let lines = oteryn_error_codes::capture(|| {
                result = body(case, admin).map_err(|error| error.to_string());
            });
            result?;
            assert!(
                lines.iter().any(|line| {
                    line.contains("event=hotkey_equip_rejected")
                        && line.contains("stage=payload")
                        && line.contains("command_id=2")
                }),
                "the rejected command emits its operator event"
            );
            eprintln!("POSTGRES_CASE_COMPLETED hotkey_equip_open_pvp");
            Ok(())
        })?
        .join()
        .unwrap_or_else(|_| Err("CLIENT-E2E-1 scenario panicked".to_owned()));
    eprintln!(
        "CLIENT-E2E-1 {case:?}: elapsed={:?}, result={result:?}",
        started.elapsed()
    );
    result.map_err(Into::into)
}

fn body(case: Case, admin: String) -> TestResult {
    run(async move |_| {
        reset();
        let h = if matches!(case, Case::S06) {
            Harness::create_appearance(admin, "client_e2e_appearance").await?
        } else {
            Harness::create_with_admission_seed(admin, "client_e2e", true, false).await?
        };
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let mut deps = Dependencies::new()?;
        let (controller, activation) = if matches!(case, Case::S06) {
            use crate::content::native_gameplay::test_support::cosmetics_fixture::{
                activated_with_optional_cosmetics, cosmetics_test_packet,
            };
            let mut packet = cosmetics_test_packet();
            packet["authoring"]["document"]["content_revision"] = "content-1".into();
            activated_with_optional_cosmetics(deps.admitted.world_id, None, Some(&serde_json::to_vec(&packet)?))
        } else {
            super::super::death_ml_loss_composed::production_generation_with_pin(
                deps.admitted.world_id,
                "content-1",
            )?
        };
        deps.room = activation.qualified_room().clone();
        let generation = controller.active().ok_or("active generation")?;
        let native = generation.native_gameplay().ok_or("native gameplay")?;
        let index = native.item_index().ok_or("item index")?;
        let reference = |key: &str| index.definition_ref("Item", key, "definition-r1");
        // Reuse E2E-WORLD-1's actual bundle fixture, including the locker at x=6.
        let (bytes, mut pins) = crate::map::boot::tests::bundle_with_item_ids(
            (
                "oteryn:item.tibia.i2854",
                reference("oteryn:item.tibia.i2854").ok_or("bag")?.get() - 1,
            ),
            (
                "oteryn:item.tibia.i3031",
                reference("oteryn:item.tibia.i3031").ok_or("gold")?.get() - 1,
            ),
        );
        // E2E-WORLD-1 authors the depot town on the fixture's locker before boot.
        let mut bundle = oteryn_world_bundle::bundle::read(&bytes).map_err(debug)?;
        bundle.sectors.first_mut().ok_or("bundle sector")?
            .tiles.iter_mut().find(|tile| tile.x == 6).ok_or("locker tile")?
            .items.get_mut(1).ok_or("locker item")?.attrs.depot = Some(0);
        if matches!(case, Case::S09) {
            let start = bundle.sectors.first_mut().ok_or("bundle sector")?
                .tiles.iter_mut().find(|tile| tile.x == 7 && tile.y == 0).ok_or("start tile")?;
            start.flags |= 8; // OTBM NOLOGOUT.
        }
        use super::super::item_forge_fixtures::support::{FORGE_KEY, place_forge};
        if matches!(
            case,
            Case::ItemForge
                | Case::ItemForgeCommitFault(..)
                | Case::ItemForgeTypedRefusal
                | Case::ItemForgeOutOfReach
                | Case::ItemForgeLegacyOutOfReach
        ) {
            let forge_x = if matches!(case, Case::ItemForgeOutOfReach | Case::ItemForgeLegacyOutOfReach) {
                2
            } else {
                6
            };
            place_forge(&mut bundle, index, (forge_x, 0))?;
        }
        let bytes = oteryn_world_bundle::writer::write(
            &bundle.manifest, &bundle.sectors, &bundle.spawns,
        ).map_err(debug)?;
        pins.digest = oteryn_world_bundle::bundle::read(&bytes).map_err(debug)?.digest;
        let base = crate::map::load(&bytes, &pins).map_err(debug)?;
        let world = crate::map::boot::boot(
            &bytes,
            &crate::map::boot::BootPins {
                map_revision: crate::map::overlay::map_revision(&base),
                bundle: pins,
                start: crate::map::overlay::TilePos {
                    x: 7,
                    y: 0,
                    floor: -7,
                },
            },
            deps.admitted.world_id,
            deps.admitted.channel_id,
            |key| {
                if key == FORGE_KEY {
                    return crate::map::boot::native_item_definition(Some(native), key);
                }
                let policy = native.item_policy(key, "definition-r1")?.record();
                let crate::content::ReferenceItemField::Known(physical) =
                    &policy.semantics.physical
                else {
                    return None;
                };
                Some(crate::map::facts::ItemDefinition {
                    reference: reference(key)?,
                    solid: policy.attributes.blocks_movement,
                    blocks_projectile: policy.attributes.blocks_projectile.unwrap_or(true),
                    pickupable: physical.pickupable
                        == crate::content::ReferenceItemField::Known(true),
                    door: false,
                })
            },
        )
        .map_err(debug)?;
        let cells = world
            .movement_cells(deps.room.movement_cells())
            .map_err(debug)?;
        let pin = ChannelContentPin::from_activation(
            deps.admitted.world_id,
            1,
            generation.identity().server_artifact_digest(),
            generation.identity().client_artifact_digest(),
            activation.frame_binding().digest(),
            world.map_revision_digest(),
            (7, 0, 7),
        );
        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)").bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).bind(generation.identity().server_artifact_digest().as_slice())
            .bind(generation.identity().client_artifact_digest().as_slice()).bind(activation.frame_binding().digest().as_slice()).execute(&h.pool).await?;
        // Initialize epoch zero from the same issued generation, before seeding value.
        // The cyclopedia seed uses placeholder digests and cannot precede this activation.
        sqlx::query("SELECT game_world_reset_initialize(encode($1,'hex')::uuid,$2,$3,$4,$5,$6,'TIBIA_SERVER_SAVE_BERLIN_06',1)")
            .bind(id(42).as_slice()).bind(world.base().digest().as_slice())
            .bind("client-e2e-bundle")
            .bind(generation.identity().server_artifact_digest().as_slice())
            .bind(generation.identity().client_artifact_digest().as_slice())
            .bind(activation.frame_binding().digest().as_slice()).execute(&h.pool).await?;
        seed_values(&h).await?;
        let mut runtime = ChannelRuntimeV1::from_committed_assignment(
            deps.admitted.world_id,
            deps.admitted.channel_id,
            crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            4,
            pin,
        )
        .map_err(debug)?;
        if matches!(case, Case::Hireling) {
            deps.actor =
                super::hireling::prepare(h.pool.clone(), &mut runtime, deps.admitted).await?;
        } else {
            let reservation = runtime
                .reserve_fresh_session(deps.admitted.game_session_id)
                .map_err(debug)?;
            deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
            runtime
                .initialize_pinned_test_position(
                    deps.actor,
                    MovementLocalPosition {
                        x: 7,
                        y: 0,
                        floor: 7,
                    },
                )
                .map_err(debug)?;
        }
        deps.runtime = tokio::sync::Mutex::new(runtime);
        let mut owner = deps.owner(&h, &authority);
        use crate::gameplay_transport::spell_premium_coordinator::{
            SpellPremiumCoordinator, purchase_fixture,
        };
        let premium = matches!(case, Case::S04b).then(|| {
            let (consumer, clock, _, _) = purchase_fixture::current(id(40));
            SpellPremiumCoordinator::new(consumer, Some(clock), None, Some(h.root.clone()))
        });
        if let Some(premium) = premium.as_ref() {
            owner.premium_coordinator = Some(premium);
        }
        owner.active_generation = Some(generation);
        owner.movement_cells = (&cells).into();
        if !matches!(case, Case::Hireling) {
            deps.initialize(&owner).await;
        }
        let current =
            crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
                .current_session_at(deps.admitted.game_session_id)
                .await?
                .0;
        if matches!(
            case,
            Case::DailyBoost
                | Case::HotkeyEquip
                | Case::HotkeyEquipLeatherHelmet
                | Case::HotkeyEquipOpenPvp
                | Case::S02
                | Case::S05
                | Case::S06
                | Case::S08
                | Case::S09
                | Case::S14a
        ) {
            // Boost replies and equipment checkpoints fence the actor against the durable lease.
            deps.runtime.lock().await.bind_attacker_lease(
                deps.actor, deps.admitted.game_session_id, current.current_character_lease(),
            ).map_err(debug)?;
        }
        let mut admitted = deps.admitted;
        admitted.runtime_actor = Some(deps.actor);
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
        deps.bind_lease(admitted.item_fence.ok_or("item fence")?).await?;
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)").bind(id(41).as_slice()).execute(&h.pool).await?;
        if matches!(case, Case::Store) {
            owner.store = Some(super::super::store_fixtures::platform(admitted.world_id.as_bytes()));
        }
        if matches!(case, Case::S14a) {
            owner.admit_progression_session(&mut admitted).await;
            owner.admit_loop_training(&mut admitted).await;
        }
        let mut offers = if matches!(case, Case::S04b | Case::S04c | Case::S14a | Case::S19) {
            crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES.to_vec()
        } else {
            owner.offered_capabilities().to_vec()
        };
        offers =
            crate::gameplay_transport::daily_boost::offered(&offers, owner.daily_boost_available());
        let capability = match case {
            Case::BrowseField => 230,
            Case::DailyBoost => 151,
            Case::DepotDetail | Case::DepotSearch => 153,
            Case::Hireling => 165,
            Case::HotkeyEquip | Case::HotkeyEquipLeatherHelmet => {
                wire::hotkey_equip::CAPABILITY_HOTKEY_EQUIP_V1
            }
            Case::HotkeyEquipOpenPvp => {
                wire::hotkey_equip::CAPABILITY_HOTKEY_EQUIP_UPGRADE_TIER_V1
            }
            Case::ItemForge
            | Case::ItemForgeCommitFault(..)
            | Case::ItemForgeTypedRefusal
            | Case::ItemForgeReceiptReadFailed
            | Case::ItemForgeOutOfReach
            | Case::ItemForgeLegacyOutOfReach
            | Case::ItemForgeCapabilityUnavailable => wire::item_forge::CAPABILITY_ITEM_FORGE_V1,
            Case::S01 => wire::party::CAPABILITY_PARTY_V1,
            Case::S02 => wire::party_skull::CAPABILITY_PARTY_SKULL_V1,
            Case::S03 => wire::guild::CAPABILITY_GUILD_V1,
            Case::S04a => wire::vip::CAPABILITY_VIP_V1,
            Case::S04b => wire::chat::private_channel::CAPABILITY_CHAT_PRIVATE_CHANNEL_V1,
            Case::S04c => wire::chat::public_channels::CAPABILITY_CHAT_PUBLIC_CHANNELS_V1,
            Case::S05 => wire::house::CAPABILITY_HOUSE_V1,
            Case::S06 => wire::appearance::CAPABILITY_APPEARANCE_V1,
            Case::S08 => wire::pvp_expert::CAPABILITY_PVP_EXPERT_V1,
            Case::S09 => wire::logout::CAPABILITY_LOGOUT_V1,
            Case::S11 => wire::highscores::CAPABILITY_HIGHSCORES_V1,
            Case::S12 => wire::player_report::CAPABILITY_PLAYER_REPORT_V1,
            Case::S14a => wire::team_finder::CAPABILITY_TEAM_FINDER_LEADER_V1,
            Case::S18 => wire::chat::CAPABILITY_CHAT_V1,
            Case::S19 => wire::player_typing::CAPABILITY_PLAYER_TYPING_V1,
            Case::Store => 154,
        };
        // Use the registry's real prerequisite closure; never manufacture an offer.
        let mut supported = vec![capability];
        if matches!(case, Case::S08) {
            supported.push(wire::refusal_detail::CAPABILITY_COMMAND_REFUSAL_DETAIL_V1);
        }
        if matches!(case, Case::S09) {
            supported.push(wire::zones_nologout::CAPABILITY_ZONES_NOLOGOUT_V1);
        }
        if matches!(
            case,
            Case::ItemForgeCommitFault(..)
                | Case::ItemForgeTypedRefusal
                | Case::ItemForgeReceiptReadFailed
                | Case::ItemForgeOutOfReach
                | Case::ItemForgeCapabilityUnavailable
        ) {
            supported.push(wire::refusal_detail::CAPABILITY_REFUSAL_DETAIL_V1);
        }
        let mut at = 0;
        while at < supported.len() {
            if let Some(offer) = offers.iter().find(|offer| offer.id == supported[at]) {
                for required in offer.requires {
                    if !supported.contains(required) {
                        supported.push(*required);
                    }
                }
            }
            at += 1;
        }
        supported.sort_unstable();
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(&offers, &supported).ok_or("selection")?;
        // Store deliberately stops here until production composition offers it.
        assert!(
            admitted
                .continuity
                .selected_capabilities
                .contains(capability),
            "{case:?} is not offered by composed server"
        );
        match case {
            Case::BrowseField => super::browse_field::exercise(&h, &owner, &mut admitted).await?,
            Case::DailyBoost => super::daily_boost::exercise(&h, &owner, &mut admitted).await?,
            Case::DepotDetail => super::depot_search::detail(&h, &owner, &mut admitted).await?,
            Case::DepotSearch => super::depot_search::exercise(&h, &owner, &mut admitted).await?,
            Case::Hireling => super::hireling::exercise(&h, &owner, &mut admitted).await?,
            Case::HotkeyEquip => super::hotkey_equip::exercise(&h, &owner, &mut admitted).await?,
            Case::HotkeyEquipLeatherHelmet => {
                super::hotkey_equip::exercise_leather_helmet(&h, &owner, admitted).await?;
            }
            Case::HotkeyEquipOpenPvp => {
                super::hotkey_equip::exercise_open_pvp(&h, &owner, admitted).await?;
            }
            Case::ItemForge | Case::ItemForgeCommitFault(..) => {
                super::item_forge::exercise(
                    &h,
                    &owner,
                    &mut admitted,
                    match case {
                        Case::ItemForgeCommitFault(phase, fail_read) => Some((phase, fail_read)),
                        _ => None,
                    },
                )
                .await?;
            }
            Case::ItemForgeTypedRefusal
            | Case::ItemForgeReceiptReadFailed
            | Case::ItemForgeOutOfReach => {
                super::item_forge::exercise_refusal(&h, &owner, &mut admitted, case).await?;
            }
            Case::ItemForgeLegacyOutOfReach => {
                super::item_forge::exercise_legacy_reach(&h, &owner, &mut admitted).await?;
            }
            Case::ItemForgeCapabilityUnavailable => {
                owner.active_generation = None;
                super::item_forge::exercise_capability_unavailable(&h, &owner, admitted).await?;
            }
            Case::S01 => super::s01::exercise(&h, &owner, admitted).await?,
            Case::S02 => super::s02::exercise(&h, &owner, admitted).await?,
            Case::S03 => super::s03::exercise(&h, &owner, admitted).await?,
            Case::S04a => super::s04a::exercise(&h, &owner, admitted).await?,
            Case::S04b => super::s04b::exercise(&h, &owner, admitted).await?,
            Case::S04c => super::s04c::exercise(&h, &owner, admitted).await?,
            Case::S05 => super::s05::exercise(&h, &owner, admitted).await?,
            Case::S06 => super::s06::exercise(&h, &owner, admitted).await?,
            Case::S08 => super::s08::exercise(&h, &owner, admitted).await?,
            Case::S09 => super::s09::exercise(&h, &owner, admitted).await?,
            Case::S11 => super::s11::exercise(&h, &owner, admitted).await?,
            Case::S12 => super::s12::exercise(&h, &owner, admitted).await?,
            Case::S14a => super::s14a::exercise(&h, &owner, admitted).await?,
            Case::S18 => super::s18::exercise(&h, &owner, admitted).await?,
            Case::S19 => super::s19::exercise(&h, &owner, admitted).await?,
            Case::Store => super::store::exercise(&h, &owner, &mut admitted).await?,
        }
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}

// Value preconditions from the cyclopedia fixture, without its unrelated reset epoch.
async fn seed_values(h: &Harness) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_type2_audit_activation VALUES(1,now())")
        .execute(&mut *tx)
        .await?;
    let uuid = |n| crate::durability::item_fee_burn::test_support::uuid(n);
    let seed = format!(
        "INSERT INTO game_account_bank_operations(operation_occurrence_id,transaction_id,event_id,kind,request_binding,acting_character_id,account_id,world_id,channel_id,runtime_scope_ownership_generation,amount,outcome,occurred_at,envelope_sha256,committed_at,planned_platinum_item_instance_id,planned_gold_item_instance_id,backpack_item_instance_id) VALUES({}, {}, {},1,sha256('seed'),{},{},{},{},1,1000,0,1,sha256('seed'),0,{},{},{}); INSERT INTO game_account_bank_entries(entry_id,transaction_id,account_id,world_id,kind,amount,balance_before,balance_after,acting_character_id) VALUES({},{},{},{},1,1000,0,1000,{}); INSERT INTO game_account_bank_balances VALUES({},{},1000,{});",
        uuid(80),
        uuid(81),
        uuid(82),
        uuid(41),
        uuid(40),
        uuid(42),
        uuid(43),
        uuid(83),
        uuid(84),
        uuid(70),
        uuid(85),
        uuid(81),
        uuid(40),
        uuid(42),
        uuid(41),
        uuid(40),
        uuid(42),
        uuid(85)
    );
    sqlx::raw_sql(sqlx::AssertSqlSafe(seed))
        .execute(&mut *tx)
        .await?;
    let seed = format!(
        "{}{} INSERT INTO game_item_container_slots(character_id,item_instance_id,world_id,placed_transaction_id) VALUES({},{},{},{}); INSERT INTO game_item_container_entries(character_id,parent_item_instance_id,item_instance_id,world_id,placement_ordinal,placed_transaction_id) VALUES({},{},{},{},1,{});",
        crate::durability::item_fee_burn::test_support::item(
            70,
            "oteryn:item.tibia.i2854",
            "definition-r1",
            1
        ),
        crate::durability::item_fee_burn::test_support::item(
            72,
            "oteryn:item.tibia.i3031",
            "definition-r1",
            5
        ),
        uuid(41),
        uuid(70),
        uuid(42),
        uuid(74),
        uuid(41),
        uuid(70),
        uuid(72),
        uuid(42),
        uuid(75)
    );
    sqlx::raw_sql(sqlx::AssertSqlSafe(seed))
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

/// Same envelope codec used by the session's gated_command path. The existing fixture
/// drives serve_admitted over a duplex gameplay connection and decodes COMMAND_RESULT.
pub(super) async fn exchange(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    command: u64,
    kind: u32,
    payload: &[u8],
) -> TestResult<Vec<u8>> {
    let (status, bytes) =
        super::super::cyclopedia_fixtures::support::exchange(owner, admitted, command, kind, payload)
            .await?;
    assert!(
        matches!(
            status,
            wire::CommandStatus::Accepted | wire::CommandStatus::DuplicateReplay
        ),
        "{kind}/{command}: {status:?}"
    );
    Ok(bytes)
}

pub(super) async fn count(h: &Harness, sql: &'static str) -> TestResult<i64> {
    Ok(sqlx::query_scalar(sql).fetch_one(&h.pool).await?)
}

/// Retain actual server events as well as replies (rather than inventing a client delta).
pub(super) async fn events(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    commands: &[(u64, u32, Vec<u8>)],
) -> TestResult<Vec<Vec<u8>>> {
    let mut input = Vec::new();
    for (id, kind, payload) in commands {
        let frame = wire::encode_client_command(
            admitted.continuity.connection_generation,
            &wire::ClientCommandValue {
                command_id: *id,
                command_type: *kind,
                payload,
            },
        )
        .map_err(debug)?;
        input.extend(u32::try_from(frame.len())?.to_be_bytes());
        input.extend(frame);
    }
    let (end, output) = tokio::time::timeout(
        std::time::Duration::from_secs(30),
        super::super::weather_wire_fixtures::fixture_access::serve_input(owner, admitted, &input),
    )
    .await??;
    assert!(end.contains("AdmittedThenDisconnected"), "{end}");
    let mut at = 0;
    let mut frames = Vec::new();
    while at < output.len() {
        let size =
            u32::from_be_bytes(output.get(at..at + 4).ok_or("frame length")?.try_into()?) as usize;
        at += 4;
        frames.push(output.get(at..at + size).ok_or("truncated frame")?.to_vec());
        at += size;
    }
    Ok(frames)
}

/// Join the fixture's committed lease through Session, then exchange live dispatch frames.
pub(super) async fn with_client<T>(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    character: wire::CharacterId,
    exercise: impl AsyncFnOnce(oteryn_session::Session<tokio::io::DuplexStream>) -> TestResult<T>,
) -> TestResult<T> {
    use crate::gameplay_transport::connection::{ConnectionEnd, IDLE_LIVENESS, serve_admitted};
    use crate::gameplay_transport::tcp_tls::{read_frame, write_frame};
    use std::time::Duration;

    let (mut server, stream) = tokio::io::duplex(256 * 1024);
    let capabilities = admitted.continuity.selected_capabilities.as_slice();
    let serving = async {
        let bootstrap = read_frame(&mut server).await?;
        assert_eq!(
            wire::decode_wire_envelope(&bootstrap)
                .map_err(debug)?
                .message_type(),
            wire::MessageType::ClientBootstrap,
        );
        let acceptance = wire::encode_server_accepted(&wire::ServerAcceptedValue {
            game_session_id: admitted.game_session_id,
            world_id: admitted.world_id,
            channel_id: admitted.channel_id,
            connection_generation: admitted.continuity.connection_generation,
            current_server_sequence: admitted.continuity.server_sequence,
            next_command_id: admitted.continuity.next_command_id,
            schema_revision: 1,
            selected_capabilities: capabilities,
        })
        .map_err(debug)?;
        write_frame(&mut server, &acceptance).await?;
        Ok::<_, Box<dyn std::error::Error>>(
            serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await,
        )
    };
    let driving = async {
        let session = oteryn_session::Session::admit(
            stream,
            oteryn_session::Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: character,
                admission_material: b"committed fixture admission",
                client_build_id: "ce2e-s",
                supported_capabilities: capabilities,
                deadline: Duration::from_secs(10),
            },
        )
        .await?;
        exercise(session).await
    };
    let (end, result) = tokio::time::timeout(Duration::from_secs(30), async {
        tokio::try_join!(serving, driving)
    })
    .await??;
    assert!(
        matches!(end, ConnectionEnd::AdmittedThenDisconnected(_) | ConnectionEnd::AdmittedThenLoggedOut(_)),
        "{end:?}"
    );
    Ok(result)
}

pub(super) async fn open_pvp(h: &Harness) -> TestResult {
    let policy = h.readiness_world_policy_revision().await?;
    sqlx::query("INSERT INTO game_control_field_policy_grants VALUES(session_user,encode($1,'hex')::uuid,$2)")
        .bind(id(42).as_slice()).bind(&policy).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_spell_field_world_policies(world_id,world_policy_revision,world_type,protection_level,in_fight_ms,source_pin,control_role,decision_identity) VALUES(encode($1,'hex')::uuid,$2,2,8,60000,'99902524e052f37574194466c2949c576e4ab269',session_user,'ce2e-s02')")
        .bind(id(42).as_slice()).bind(&policy).execute(&h.pool).await?;
    Ok(())
}
