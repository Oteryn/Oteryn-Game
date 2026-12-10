pub(super) use super::super::client_e2e_runtime::{join_selected, play_selected};
use super::super::fixture::{Harness, debug, id, run};
pub(super) use super::super::source_boss_handoff_fixtures::with_step_peer;
pub(super) use super::super::weather_wire_fixtures::fixture_access::with_client;
use super::super::{Dependencies, prepare_current_session, reset};
use super::TestResult;
use crate::foundation::{ChannelContentPin, ChannelRuntimeV1, MovementLocalPosition};
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{AdmittedSession, FirstEntryOutcome};
pub(super) use oteryn_dev_client::client_runtime as runtime;
use oteryn_protocol_oteryn as wire;

#[derive(Clone, Copy, Debug)]
pub(super) enum Case {
    Add0012,
    Add0066,
    Add0083,
    Add0146,
    BrowseField,
    DailyBoost,
    DepotDetail,
    DepotSearch,
    E01,
    E02,
    E03,
    E05,
    E06,
    E07,
    E08,
    E09,
    E10,
    E11,
    Hireling,
    HotkeyEquip,
    HotkeyEquipLeatherHelmet,
    HotkeyEquipOpenPvp,
    I01,
    I04,
    I05,
    I07,
    I08,
    I09,
    I10,
    I11,
    I12,
    I13,
    I14,
    I15,
    I17a,
    I17b,
    I17c,
    I17d,
    I19,
    ItemForge,
    ItemForgeCommitFault(
        crate::durability::character_forge_dust::ForgeCommitPhase,
        bool,
    ),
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
            activated_with_optional_cosmetics(
                deps.admitted.world_id,
                None,
                Some(&serde_json::to_vec(&packet)?),
            )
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
        let floor_item = if matches!(case, Case::E09) {
            super::e09::MAILBOX
        } else {
            "oteryn:item.tibia.i3031"
        };
        // Reuse E2E-WORLD-1's actual bundle fixture, including the locker at x=6.
        let (bytes, mut pins) = crate::map::boot::tests::bundle_with_item_ids(
            (
                "oteryn:item.tibia.i2854",
                reference("oteryn:item.tibia.i2854").ok_or("bag")?.get() - 1,
            ),
            (
                floor_item,
                reference(floor_item).ok_or("fixture tile item")?.get() - 1,
            ),
        );
        // E2E-WORLD-1 authors the depot town on the fixture's locker before boot.
        let mut bundle = oteryn_world_bundle::bundle::read(&bytes).map_err(debug)?;
        bundle
            .sectors
            .first_mut()
            .ok_or("bundle sector")?
            .tiles
            .iter_mut()
            .find(|tile| tile.x == 6)
            .ok_or("locker tile")?
            .items
            .get_mut(1)
            .ok_or("locker item")?
            .attrs
            .depot = Some(0);
        if matches!(case, Case::S09) {
            let start = bundle
                .sectors
                .first_mut()
                .ok_or("bundle sector")?
                .tiles
                .iter_mut()
                .find(|tile| tile.x == 7 && tile.y == 0)
                .ok_or("start tile")?;
            start.flags |= 8; // OTBM NOLOGOUT.
        }
        if matches!(case, Case::E09) {
            let sector = bundle.sectors.first_mut().ok_or("bundle sector")?;
            let start = sector
                .tiles
                .iter_mut()
                .find(|tile| tile.x == 7)
                .ok_or("start tile")?;
            let mut mailbox = start.clone();
            start.items.truncate(1);
            mailbox.x = 8;
            sector.tiles.push(mailbox);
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
            let forge_x = if matches!(
                case,
                Case::ItemForgeOutOfReach | Case::ItemForgeLegacyOutOfReach
            ) {
                2
            } else {
                6
            };
            place_forge(&mut bundle, index, (forge_x, 0))?;
        }
        let bytes =
            oteryn_world_bundle::writer::write(&bundle.manifest, &bundle.sectors, &bundle.spawns)
                .map_err(debug)?;
        pins.digest = oteryn_world_bundle::bundle::read(&bytes)
            .map_err(debug)?
            .digest;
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
        let market_premium = matches!(case, Case::E05 | Case::E06);
        let coordinator = if market_premium {
            let (consumer, clock, activation, _) = purchase_fixture::current(id(40));
            h.root
                .latch_premium_activation(
                    &activation.activation_id,
                    activation.switch_over_us,
                    activation.switch_over_us + 60_000_000,
                )
                .await
                .map_err(debug)?;
            Some(SpellPremiumCoordinator::new(
                consumer,
                Some(clock),
                Some(activation),
                Some(h.root.clone()),
            ))
        } else {
            None
        };
        if let Some(coordinator) = coordinator.as_ref() {
            owner.premium_coordinator = Some(coordinator);
        }
        if !matches!(case, Case::Hireling) {
            deps.initialize(&owner).await;
        }
        if market_premium {
            owner.admit_premium(id(40), deps.admitted.game_session_id);
            owner
                .admit_promotion(deps.admitted.game_session_id)
                .await
                .map_err(debug)?;
            assert!(
                owner
                    .session_premium_gate(deps.admitted.game_session_id)
                    .await
                    .premium_current()
            );
        }
        let current =
            crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
                .current_session_at(deps.admitted.game_session_id)
                .await?
                .0;
        if matches!(
            case,
            Case::Add0012
                | Case::Add0066
                | Case::DailyBoost
                | Case::HotkeyEquip
                | Case::HotkeyEquipLeatherHelmet
                | Case::HotkeyEquipOpenPvp
                | Case::S02
                | Case::S05
                | Case::S06
                | Case::S08
                | Case::S09
                | Case::S14a
                | Case::E05
                | Case::E06
                | Case::I17c
                | Case::I14
                | Case::I15
                | Case::I17a
                | Case::I17b
                | Case::I17d
        ) {
            // Boost replies and equipment checkpoints fence the actor against the durable lease.
            deps.runtime
                .lock()
                .await
                .bind_attacker_lease(
                    deps.actor,
                    deps.admitted.game_session_id,
                    current.current_character_lease(),
                )
                .map_err(debug)?;
        }
        let mut admitted = deps.admitted;
        admitted.runtime_actor = Some(deps.actor);
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
        deps.bind_lease(admitted.item_fence.ok_or("item fence")?)
            .await?;
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)").bind(id(41).as_slice()).execute(&h.pool).await?;
        if matches!(case, Case::E10 | Case::Store) {
            owner.store = Some(super::super::store_fixtures::platform(
                admitted.world_id.as_bytes(),
            ));
        }
        if matches!(case, Case::E11) {
            owner.store = Some(super::e11::platform(&h).await?);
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
            Case::Add0012 => 12,
            Case::Add0066 => 66,
            Case::Add0083 => 83,
            Case::Add0146 => 146,
            Case::BrowseField => 230,
            Case::DailyBoost => 151,
            Case::DepotDetail | Case::DepotSearch | Case::E08 => {
                wire::depot_search::CAPABILITY_DEPOT_SEARCH_V1
            }
            Case::E01 | Case::E02 => wire::npc_service::CAPABILITY_NPC_SERVICE_V1,
            Case::E03 => wire::coin_conversion::CAPABILITY_COIN_CONVERSION_V1,
            Case::I01 => wire::item_view::CAPABILITY_ITEM_STACK_COUNT_V1,
            Case::I04 => wire::item_inscription::CAPABILITY_ITEM_INSCRIPTION_READ_V1,
            Case::I05 => wire::timed_item::CAPABILITY_TIMED_ITEM_REFUSAL_REVISION_V1,
            Case::I07 => wire::quick_loot::CAPABILITY_QUICK_LOOT_V1,
            Case::I15 => wire::item_view::CAPABILITY_ITEM_EQUIP_DROP_V1,
            Case::I09 => wire::item_rotate::CAPABILITY_ITEM_ROTATE_V1,
            Case::I08 | Case::I10 | Case::I11 | Case::I12 | Case::I13 | Case::I14 | Case::I19 => {
                wire::world_object::CAPABILITY_ITEM_USE_V1
            }
            Case::I17a | Case::I17b | Case::I17c | Case::I17d => {
                wire::hotkey_equip::CAPABILITY_HOTKEY_EQUIP_CARRIED_V1
            }
            Case::E05 | Case::E06 => wire::market::CAPABILITY_MARKET_V1,
            Case::E07 => wire::stash::CAPABILITY_STASH_V1,
            Case::E09 => u32::from(wire::mail::CAPABILITY_MAIL_V1),
            Case::E10 | Case::E11 => wire::store::CAPABILITY_STORE_V1,
            Case::Hireling => 165,
            Case::HotkeyEquip | Case::HotkeyEquipLeatherHelmet => {
                wire::hotkey_equip::CAPABILITY_HOTKEY_EQUIP_V1
            }
            Case::HotkeyEquipOpenPvp => wire::hotkey_equip::CAPABILITY_HOTKEY_EQUIP_UPGRADE_TIER_V1,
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
        if matches!(case, Case::Add0066) {
            supported.push(12);
        }
        if matches!(case, Case::E01 | Case::E02) {
            supported.push(wire::item_view::CAPABILITY_ITEM_VIEW_MOVE_V1);
        }
        if matches!(case, Case::E05 | Case::E06 | Case::E07 | Case::E09) {
            supported.push(wire::world_map::CAPABILITY_WORLD_MAP_VIEW_V1);
        }
        if matches!(case, Case::E09) {
            supported.push(wire::item_view::CAPABILITY_ITEM_EQUIP_DROP_V1);
        }
        if matches!(case, Case::I17c) {
            supported.push(wire::container_tree::CAPABILITY_CONTAINER_TREE_V1);
        }
        if matches!(
            case,
            Case::E03
                | Case::I08
                | Case::I10
                | Case::I11
                | Case::I12
                | Case::I13
                | Case::I14
                | Case::I19
        ) {
            supported.push(wire::world_object::CAPABILITY_WORLD_INTERACTION_V1);
        }
        if matches!(case, Case::E03) {
            supported.push(wire::item_view::CAPABILITY_ITEM_APPEARANCE_V1);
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
            Case::Add0012 => super::add0012::exercise(&h, &owner, admitted).await?,
            Case::Add0066 => super::add0066::exercise(&h, &owner, admitted).await?,
            Case::Add0083 => super::add0083::exercise(&h, &owner, admitted).await?,
            Case::Add0146 => super::add0146::exercise(&h, &owner, admitted).await?,
            Case::BrowseField => super::browse_field::exercise(&h, &owner, &mut admitted).await?,
            Case::DailyBoost => super::daily_boost::exercise(&h, &owner, &mut admitted).await?,
            Case::DepotDetail => super::depot_search::detail(&h, &owner, &mut admitted).await?,
            Case::DepotSearch => super::depot_search::exercise(&h, &owner, &mut admitted).await?,
            Case::E01 => super::e01::exercise(&h, &owner, admitted).await?,
            Case::E02 => super::e02::exercise(&h, &owner, admitted).await?,
            Case::E03 => super::e03::exercise(&h, &owner, admitted).await?,
            Case::E05 => super::e05::exercise(&h, &owner, admitted).await?,
            Case::E06 => super::e06::exercise(&h, &owner, admitted).await?,
            Case::E07 => super::e07::exercise(&h, &owner, admitted).await?,
            Case::E08 => super::e08::exercise(&h, &owner, admitted).await?,
            Case::E09 => super::e09::exercise(&h, &owner, admitted).await?,
            Case::E10 => super::e10::exercise(&h, &owner, admitted).await?,
            Case::E11 => super::e11::exercise(&h, &owner, admitted).await?,
            Case::Hireling => super::hireling::exercise(&h, &owner, &mut admitted).await?,
            Case::HotkeyEquip => super::hotkey_equip::exercise(&h, &owner, &mut admitted).await?,
            Case::HotkeyEquipLeatherHelmet => {
                super::hotkey_equip::exercise_leather_helmet(&h, &owner, admitted).await?;
            }
            Case::HotkeyEquipOpenPvp => {
                super::hotkey_equip::exercise_open_pvp(&h, &owner, admitted).await?;
            }
            Case::I05 => super::i05::exercise(&h, &owner, admitted).await?,
            Case::I07 => super::i07::exercise(&h, &owner, admitted).await?,
            Case::I15 => super::i15::exercise(&h, &owner, admitted).await?,
            Case::I10 => super::i10::exercise(&h, &owner, admitted).await?,
            Case::I14 => super::i14::exercise(&h, &owner, admitted).await?,
            Case::I01 => super::i01::exercise(&h, &owner, admitted).await?,
            Case::I04 => super::i04::exercise(&h, &owner, admitted).await?,
            Case::I09 => super::i09::exercise(&h, &owner, admitted).await?,
            Case::I08 => super::i08::exercise(&h, &owner, admitted).await?,
            Case::I11 => super::i11::exercise(&h, &owner, admitted).await?,
            Case::I12 => super::i12::exercise(&h, &owner, admitted).await?,
            Case::I19 => super::i19::exercise(&h, &owner, admitted).await?,
            Case::I13 => super::i13::exercise(&h, &owner, admitted).await?,
            Case::I17a => super::i17a::exercise(&h, &owner, admitted).await?,
            Case::I17b => super::i17b::exercise(&h, &owner, admitted).await?,
            Case::I17c => super::i17c::exercise(&h, &owner, admitted).await?,
            Case::I17d => super::i17d::exercise(&h, &owner, admitted).await?,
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
    let (status, bytes) = super::super::cyclopedia_fixtures::support::exchange(
        owner, admitted, command, kind, payload,
    )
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

pub(super) async fn open_pvp(h: &Harness) -> TestResult {
    let policy = h.readiness_world_policy_revision().await?;
    sqlx::query("INSERT INTO game_control_field_policy_grants VALUES(session_user,encode($1,'hex')::uuid,$2)")
        .bind(id(42).as_slice()).bind(&policy).execute(&h.pool).await?;
    sqlx::query("INSERT INTO game_spell_field_world_policies(world_id,world_policy_revision,world_type,protection_level,in_fight_ms,source_pin,control_role,decision_identity) VALUES(encode($1,'hex')::uuid,$2,2,8,60000,'99902524e052f37574194466c2949c576e4ab269',session_user,'ce2e-s02')")
        .bind(id(42).as_slice()).bind(&policy).execute(&h.pool).await?;
    Ok(())
}

pub(super) type Client = oteryn_session::Session<tokio::io::DuplexStream>;
pub(super) const WAIT: std::time::Duration = std::time::Duration::from_secs(10);

pub(super) async fn wait_for_session_events(
    session: &mut Client,
    ready: impl Fn(&Client) -> bool,
) -> TestResult {
    tokio::time::timeout(WAIT, async {
        while !ready(session) {
            session.wait_for_events(WAIT).await?;
        }
        Ok::<_, oteryn_session::SessionError>(())
    })
    .await??;
    Ok(())
}

pub(super) async fn browse_open(
    client: &mut Client,
    position: runtime::inventory::WorldTilePosition,
) -> TestResult<oteryn_client_ui::browse_field::BrowseFieldPanel> {
    use oteryn_client_ui::browse_field::{BrowseFieldPanel, apply_result, open};

    let mut panel = BrowseFieldPanel {
        selected: client.is_selected(wire::browse_field::CAPABILITY_BROWSE_FIELD_V1),
        x: position.x,
        y: position.y,
        floor: position.floor,
        ..Default::default()
    };
    let command = open(&mut panel).ok_or("client browse command")?;
    let reply = send_command(client, &command).await?;
    apply_result(&mut panel, &reply);
    Ok(panel)
}

pub(super) async fn wait_views(
    client: &mut Client,
    ready: impl Fn(&runtime::container_tree::ContainerViews) -> bool,
) -> TestResult<runtime::container_tree::ContainerViews> {
    loop {
        if let Some(views) = client.container_views()
            && ready(views)
        {
            return Ok(views.clone());
        }
        client
            .wait_for_events(std::time::Duration::from_secs(5))
            .await?;
    }
}

pub(super) async fn move_for_player(
    client: &mut Client,
    source: runtime::inventory::ItemHandle,
    destination: runtime::inventory::ItemMoveDestination,
) -> TestResult<&'static str> {
    use runtime::inventory::{self, MoveRequest};
    Ok(inventory::feedback(
        inventory::send(
            client,
            MoveRequest {
                source,
                destination,
                count: None,
            },
        )
        .await?,
    ))
}

pub(super) async fn count_for_item(h: &Harness, sql: &'static str, seed: u8) -> TestResult<i64> {
    Ok(sqlx::query_scalar(sql)
        .bind(id(seed).as_slice())
        .fetch_one(&h.pool)
        .await?)
}

pub(super) async fn send_command(
    client: &mut Client,
    command: &runtime::server_mechanic::ServerMechanicCommand,
) -> TestResult<runtime::server_mechanic::ServerMechanicResponse> {
    Ok(client
        .gated_command(command.capability, command.command_type, &command.payload)
        .await?)
}

pub(super) fn item_ref(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    key: &str,
) -> TestResult<std::num::NonZeroU32> {
    owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
        .and_then(|native| native.item_index())
        .and_then(|index| index.definition_ref("Item", key, "definition-r1"))
        .ok_or_else(|| format!("No definition ref for {key}").into())
}

pub(super) async fn use_carried(
    client: &mut Client,
    handle: runtime::inventory::ItemHandle,
) -> TestResult<String> {
    use runtime::world_interaction::{Action, Command, Target, send};
    Ok(send(
        client,
        &Command {
            target: Target::Item(handle),
            action: Action::Use,
            selection: None,
        },
    )
    .await?)
}

pub(super) async fn wait_inventory(
    client: &mut Client,
    ready: impl Fn(&runtime::inventory::CharacterInventory) -> bool,
) -> TestResult {
    loop {
        if client.inventory().is_some_and(&ready) {
            return Ok(());
        }
        client
            .wait_for_events(std::time::Duration::from_secs(5))
            .await?;
    }
}

pub(super) async fn reward_bag_case(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    bag: &'static str,
) -> TestResult {
    use super::super::item_forge_fixtures::support::seed_items;
    use oteryn_gameplay_items::reward_bag::{reward_bag_conversion, reward_bag_draw};

    seed_items(h, &[(90, bag, 1, 0), (91, bag, 1, 0)]).await?;
    let reference = item_ref(owner, bag)?;
    let native = owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
        .ok_or("native content")?;
    let index = native.item_index().ok_or("native item index")?;
    let definition = crate::gameplay_transport::item_look::typed_definition(index, reference)
        .ok_or("reward bag definition")?;
    let draw = reward_bag_draw(
        *admitted.game_session_id.as_bytes(),
        admitted.continuity.next_command_id,
        id(90),
    );
    let reward = reward_bag_conversion(native, &definition, draw).ok_or("reachable bag reward")?;
    let expected: Vec<_> = reward
        .outputs
        .iter()
        .map(|(definition, quantity)| Ok((item_ref(owner, &definition.production_key)?, *quantity)))
        .collect::<TestResult<_>>()?;

    with_step_peer(owner, admitted, async |mut client| {
        let inventory = client.inventory().ok_or("initial backpack")?;
        // Backpack rows are newest-first, while the draw fixture uses the older seed.
        let mut handles = inventory.entries.iter().rev().filter(|entry| entry.item_definition_ref == reference).map(|entry| entry.handle);
        let first = handles.next().ok_or("first bag")?;
        let second = handles.next().ok_or("second bag")?;
        assert!(handles.next().is_none());
        assert_eq!(use_carried(&mut client, first).await?, "Use: completed");
        wait_inventory(&mut client, |inventory| inventory.entries.iter().all(|entry| entry.handle != first)).await?;
        let inventory = client.inventory().ok_or("updated backpack")?;
        for (definition, quantity) in &expected {
            assert_eq!(inventory.entries.iter().filter(|entry| entry.item_definition_ref == *definition).map(|entry| entry.count.get()).sum::<u32>(), *quantity);
        }
        let outputs: serde_json::Value = sqlx::query_scalar("SELECT outputs FROM game_item_craft_records")
            .fetch_one(&h.pool).await?;
        let outputs = outputs.as_array().ok_or("durable reward outputs")?;
        assert_eq!(outputs.len(), reward.outputs.len());
        for (output, (definition, quantity)) in outputs.iter().zip(&reward.outputs) {
            assert_eq!(output["key"], definition.production_key);
            assert_eq!(output["count"], *quantity);
        }
        assert_eq!(count_for_item(h, "SELECT count(*) FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid AND quantity=0 AND lifecycle=2", 90).await?, 1);

        // Reuse the capacity refusal from the server reward-bag fixture. The
        // second bag's current client handle remains visible while capacity falls.
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica").execute(&mut *tx).await?;
        assert_eq!(sqlx::query("UPDATE game_character_progression_state SET level=1 WHERE character_id=encode($1,'hex')::uuid")
            .bind(id(41).as_slice()).execute(&mut *tx).await?.rows_affected(), 1);
        tx.commit().await?;
        let ballast: Vec<_> = (100..107).map(|seed| (seed, "oteryn:item.tibia.i43872", 1, 0)).collect();
        seed_items(h, &ballast).await?;
        assert_eq!(use_carried(&mut client, second).await?, "Use: not possible");
        assert!(client.inventory().ok_or("backpack after refusal")?.entries.iter().any(|entry| entry.handle == second && entry.item_definition_ref == reference));
        assert_eq!(count_for_item(h, "SELECT count(*) FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid", 91).await?, 1);
        assert_eq!(count(h, "SELECT count(*) FROM game_item_craft_records").await?, 1);
        Ok(())
    }).await
}

pub(super) async fn equip_for_player(
    client: &mut Client,
    definition: std::num::NonZeroU32,
) -> TestResult<&'static str> {
    use oteryn_client_ui::hotkey_equip::{
        HotkeyEquipPanel, apply_result, control_request, outcome_label,
    };

    let mut panel = HotkeyEquipPanel {
        selected: client.is_selected(wire::hotkey_equip::CAPABILITY_HOTKEY_EQUIP_V1),
        item_definition: definition.get(),
        ..Default::default()
    };
    let command = control_request(&mut panel).ok_or("client hotkey command")?;
    let reply = send_command(client, &command).await?;
    if let Some(notice) = apply_result(&mut panel, &reply) {
        return Ok(notice);
    }
    Ok(outcome_label(panel.outcome.ok_or("hotkey outcome")?))
}

pub(super) async fn sell_offer(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    expired: bool,
) -> TestResult {
    use oteryn_client_ui::market::{
        Intent, MarketPanel, MarketView, apply_result, request, row_text,
    };
    use runtime::market::{market::CAPABILITY_MARKET_V1, send};

    let coin = "oteryn:item.tibia.i3031";
    let definition = item_ref(owner, coin)?;
    super::super::item_forge_fixtures::support::seed_items(h, &[(90, coin, 1, 0)]).await?;
    let offer = id(190);
    let life = crate::durability::market::LIFETIME_US;
    let created = if expired {
        1
    } else {
        i64::try_from(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_micros(),
        )?
    };
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_market_books VALUES (encode($1,'hex')::uuid,$2)")
        .bind(id(42).as_slice())
        .bind(coin)
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_market_offers(offer_id,world_id,definition_key,definition_revision,side,account_id,character_id,piece_price,amount,remaining,created_at_us,expires_at_us,state,escrow_gold,held_credit_gold,inbox_reservation)
        SELECT encode($1,'hex')::uuid,world_id,$2,'definition-r1',2,account_id,character_id,1,1,1,$3,$4,1,0,0,1 FROM game_character_roots WHERE character_id=encode($5,'hex')::uuid")
        .bind(offer.as_slice()).bind(coin).bind(created).bind(created+life).bind(id(41).as_slice()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_character_inbox_counters(character_id,market_reserved) VALUES(encode($1,'hex')::uuid,1)
        ON CONFLICT (character_id) DO UPDATE SET market_reserved=1")
        .bind(id(41).as_slice()).execute(&mut *tx).await?;
    sqlx::query(
        "DELETE FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid",
    )
    .bind(id(90).as_slice())
    .execute(&mut *tx)
    .await?;
    sqlx::query("INSERT INTO game_item_market_escrow_locations VALUES (encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,1)")
        .bind(id(90).as_slice()).bind(id(42).as_slice()).bind(offer.as_slice()).execute(&mut *tx).await?;
    tx.commit().await?;

    with_step_peer(owner, admitted, async |mut client| {
        let mut panel = MarketPanel { selected: client.is_selected(CAPABILITY_MARKET_V1), ..Default::default() };
        if !expired {
            let own = request(&mut panel, Intent::OwnOffers).ok_or("own offers command")?;
            assert!(apply_result(&mut panel, &send(&mut client, &own).await?));
            assert_eq!(panel.view, MarketView::Own);
            assert_eq!(panel.rows.len(), 1);
            assert_eq!(panel.rows[0].offer, offer);
            panel.selected_offer = Some(offer);
            let cancel = request(&mut panel, Intent::CancelOffer).ok_or("cancel command")?;
            assert!(apply_result(&mut panel, &send(&mut client, &cancel).await?));
            assert_eq!(panel.feedback, Some("The server confirmed the market request"));
        }
        let history = request(&mut panel, Intent::History).ok_or("history command")?;
        assert!(apply_result(&mut panel, &send(&mut client, &history).await?));
        assert_eq!(panel.view, MarketView::History);
        assert_eq!(panel.rows.len(), 1);
        let row = &panel.rows[0];
        assert_eq!((row.offer, row.state), (offer, 2));
        assert_eq!(row_text(row), format!("Item {definition} · sell · amount 1 · price 1 · total 1"));

        panel.selected_offer = Some(offer);
        let cancel = request(&mut panel, Intent::CancelOffer).ok_or("closed offer cancellation")?;
        assert!(!apply_result(&mut panel, &send(&mut client, &cancel).await?));
        assert_eq!(panel.feedback, Some("Market refused: offer is no longer available"));
        assert_eq!(panel.rows.len(), 1);
        let state: i16 = sqlx::query_scalar("SELECT state FROM game_market_offers WHERE offer_id=encode($1,'hex')::uuid")
            .bind(offer.as_slice()).fetch_one(&h.pool).await?;
        assert_eq!(state, if expired { 4 } else { 3 });
        assert_eq!(count(h, "SELECT count(*) FROM game_item_market_escrow_locations").await?, 0);
        assert_eq!(count_for_item(h, "SELECT count(*) FROM game_item_character_inbox_locations WHERE item_instance_id=encode($1,'hex')::uuid", 90).await?, 1);
        Ok(())
    }).await
}

pub(super) async fn banker(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult<runtime::npc_shop::EntityRef> {
    use crate::content::{NpcDataCatalogue, npc_catalogue_preproduction_limits};
    use crate::foundation::{MovementFacing, NpcPlacement, NpcPlacementTable, NpcPlacements};
    use crate::gameplay_transport::npc_talk::NpcTalkBook;

    let catalogue = NpcDataCatalogue::load(
        std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../content")),
        std::ffi::OsStr::new("world"),
        npc_catalogue_preproduction_limits(),
    )
    .map_err(debug)?;
    let model = catalogue.service_model_for_project().map_err(debug)?;
    owner
        .states
        .chat
        .install_npc_talk(std::sync::Arc::new(NpcTalkBook::from_model(&model)));
    owner
        .states
        .chat
        .admit(admitted.game_session_id, "Fixture Hero", owner.owner_now());
    owner.states.chat.set_npc_service(admitted.game_session_id);

    let mut world = owner.runtime.lock().await;
    let position = world
        .read_actor_position(admitted.runtime_actor.ok_or("bank customer")?)
        .map_err(debug)?
        .position();
    world
        .place_npcs(
            &NpcPlacementTable {
                npcs: vec![NpcPlacements {
                    key: "oteryn:npc.paulie".into(),
                    placements: vec![NpcPlacement {
                        floor: -i8::try_from(position.floor)?,
                        x: u16::try_from(position.x + 1)?,
                        y: u16::try_from(position.y)?,
                        direction: MovementFacing::South,
                    }],
                }],
            },
            |_| true,
            true,
        )
        .map_err(debug)?;
    let npc = world
        .visible_entities()
        .npcs
        .first()
        .copied()
        .ok_or("placed banker")?;
    Ok(runtime::npc_shop::EntityRef {
        identity: npc.actor.placement_identity(),
        generation: npc.generation,
    })
}

pub(super) async fn npc_line(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    client: &mut Client,
    panel: &mut oteryn_client_ui::npc_dialogue::DialoguePanel,
    npc: runtime::npc_shop::EntityRef,
    input: &str,
) -> TestResult {
    // One semantic second per message stays clear of the server's sliding talk window.
    owner.states.test_owner_time.store(
        owner.owner_now().get() + oteryn_gameplay_npc::npc_command::RATE_WINDOW_MICROS + 1,
        std::sync::atomic::Ordering::Relaxed,
    );
    let intent = panel.request(npc, input).ok_or("NPC input")?;
    let result = runtime::npc_dialogue::send_talk(client, &intent).await?;
    panel.result(result);
    assert_eq!(
        result,
        runtime::npc_shop::NpcIntentDisposition::Ok,
        "{input}"
    );
    loop {
        for event in client
            .wait_for_events(std::time::Duration::from_secs(5))
            .await?
        {
            if let oteryn_session::SessionEvent::NpcConversation(update) = event {
                panel.apply(update.value);
                return Ok(());
            }
        }
    }
}

pub(super) fn carried_handle(
    client: &Client,
    definition: std::num::NonZeroU32,
) -> TestResult<runtime::inventory::ItemHandle> {
    client
        .inventory()
        .and_then(|inventory| {
            inventory
                .entries
                .iter()
                .find(|entry| entry.item_definition_ref == definition)
        })
        .map(|entry| entry.handle)
        .ok_or_else(|| format!("No carried item for definition {definition}").into())
}

pub(super) async fn use_on_carried(
    client: &mut Client,
    source: runtime::inventory::ItemHandle,
    target: runtime::inventory::ItemHandle,
) -> TestResult<String> {
    use runtime::world_interaction::{Action, Command, Target, send};
    Ok(send(
        client,
        &Command {
            target: Target::Item(target),
            action: Action::UseOn(source),
            selection: None,
        },
    )
    .await?)
}

pub(super) async fn wait_vitals(
    client: &mut Client,
    ready: impl Fn(&oteryn_session::ActorVitals) -> bool,
) -> TestResult {
    loop {
        if client.actor_vitals().is_some_and(&ready) {
            return Ok(());
        }
        client
            .wait_for_events(std::time::Duration::from_secs(5))
            .await?;
    }
}
