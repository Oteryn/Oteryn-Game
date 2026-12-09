use super::fixture::{Harness, debug, id, run};
use super::item_cosmetics_fixtures::positive::{fiery_remaining, grant_count, receipt_count};
use super::item_look_fixtures::{read_frame, seed_main_backpack};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::{MessageType, decode_wire_envelope};
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{
    FirstEntryOutcome, FreshAdmissionAuthority, IDLE_LIVENESS, serve_admitted,
};
use oteryn_protocol_oteryn::{self as wire, appearance, item_view, world_object};
use std::{num::NonZeroU64, time::Duration};
use tokio::io::AsyncWriteExt;
use tokio::io::DuplexStream;

const ADDON_DOLL: &str = "oteryn:item.tibia.i6579";
const HORSESHOE: &str = "oteryn:item.tibia.i36938";
const SPARKION_TOKEN: &str = "oteryn:item.tibia.i23538";
const STEED: &str = "oteryn:content.mount.singeing_steed";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Case {
    Complete,
    StaleHandle,
    LostReply,
    StaleGeneration,
    UnsupportedAppearance,
    Doll { owned: bool },
}

#[test]
fn f_w19d_fourth_horseshoe_publishes_steed_to_the_connected_client() -> TestResult {
    run_case(
        Case::Complete,
        "f_w19d_fourth_horseshoe_publishes_steed_to_the_connected_client",
    )
}

#[test]
fn f_w19d_consumed_horseshoe_handle_is_stale_and_preserves_other_components() -> TestResult {
    run_case(
        Case::StaleHandle,
        "f_w19d_consumed_horseshoe_handle_is_stale_and_preserves_other_components",
    )
}

#[test]
fn f_w19d_unmapped_mount_is_not_possible_and_preserves_the_token() -> TestResult {
    run_case(
        Case::UnsupportedAppearance,
        "f_w19d_unmapped_mount_is_not_possible_and_preserves_the_token",
    )
}

#[test]
fn f_w19d_addon_doll_draw_grants_the_exact_crystal_outfit_and_addon() -> TestResult {
    run_case(
        Case::Doll { owned: false },
        "f_w19d_addon_doll_draw_grants_the_exact_crystal_outfit_and_addon",
    )
}

#[test]
fn f_w19d_owned_addon_doll_draw_preserves_the_source_without_rerolling() -> TestResult {
    run_case(
        Case::Doll { owned: true },
        "f_w19d_owned_addon_doll_draw_preserves_the_source_without_rerolling",
    )
}

#[test]
fn f_w19d_reconnect_after_lost_component_reply_replays_the_single_debit() -> TestResult {
    run_case(
        Case::LostReply,
        "f_w19d_reconnect_after_lost_component_reply_replays_the_single_debit",
    )
}

#[test]
fn f_w19d_old_generation_cannot_grant_the_mount_after_reconnect() -> TestResult {
    run_case(
        Case::StaleGeneration,
        "f_w19d_old_generation_cannot_grant_the_mount_after_reconnect",
    )
}

fn run_case(case: Case, name: &str) -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || scenario(case).map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "live horseshoe scenario panicked")??;
    eprintln!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}

fn scenario(case: Case) -> TestResult {
    run(async move |admin| {
        let h = Harness::create_appearance(admin, "f_w19d_components").await?;
        super::reset();
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
        use super::death_ml_loss_composed_fixtures::{
            production_generation_with_cosmetics, production_generation_with_pin,
        };
        let unsupported = case == Case::UnsupportedAppearance;
        let (generation, pin) = if unsupported {
            let mut packet = crate::content::native_gameplay::test_support::cosmetics_fixture::cosmetics_test_packet();
            packet["authoring"]["document"]["content_revision"] = "content-1".into();
            production_generation_with_cosmetics(
                world,
                "content-1",
                None,
                serde_json::to_vec(&packet)?,
            )?
        } else {
            production_generation_with_pin(world, "content-1")?
        };
        let source = match case {
            Case::UnsupportedAppearance => SPARKION_TOKEN,
            Case::Doll { .. } => ADDON_DOLL,
            _ => HORSESHOE,
        };
        super::tutorial_vitals_fixture::publish_native_activation(&h, &pin).await?;
        let active = generation.active().ok_or("active generation")?;
        let native = active.native_gameplay().ok_or("active native content")?;
        let index = native.item_index().ok_or("item definition index")?;
        let reference = |key: &str| index.definition_ref("Item", key, "definition-r1");
        let bag = "oteryn:item.tibia.i2854";
        let oven = "oteryn:item.tibia.i2535";
        let (bytes, bundle) = crate::map::boot::tests::bundle_with_item_ids(
            (bag, reference(bag).ok_or("backpack reference")?.get() - 1),
            (oven, reference(oven).ok_or("oven reference")?.get() - 1),
        );
        let base = crate::map::load(&bytes, &bundle).map_err(debug)?;
        let channel = crate::foundation::ChannelId::decode(&id(43)).map_err(debug)?;
        let map = crate::map::boot::boot(
            &bytes,
            &crate::map::boot::BootPins {
                map_revision: crate::map::overlay::map_revision(&base),
                bundle,
                start: crate::map::overlay::TilePos {
                    x: 6,
                    y: 0,
                    floor: -7,
                },
            },
            world,
            channel,
            |key| {
                let policy = native.item_policy(key, "definition-r1")?.record();
                Some(crate::map::facts::ItemDefinition {
                    reference: reference(key)?,
                    solid: policy.attributes.blocks_movement,
                    blocks_projectile: policy.attributes.blocks_projectile.unwrap_or(true),
                    pickupable: key == bag,
                    door: false,
                })
            },
        )
        .map_err(debug)?;
        let cells = map
            .movement_cells(pin.qualified_room().movement_cells())
            .map_err(debug)?;
        let room = super::rust_lottery_fixtures::bundle_action_room(
            pin.qualified_room(),
            &map,
            world,
            &cells,
        )?;
        let channel_pin = crate::foundation::ChannelContentPin::from_activation(
            world,
            pin.activation_sequence(),
            pin.identity().server_artifact_digest(),
            pin.identity().client_artifact_digest(),
            room.frame_binding().digest(),
            room.map_revision_digest(),
            (6, 0, 7),
        );
        let deps = Dependencies::with_content(
            channel_pin,
            room,
            crate::spell::cast::v1_spell_book().map_err(debug)?,
        )?;
        let mut admitted = deps.admitted;
        let recovery = if matches!(case, Case::LostReply | Case::StaleGeneration) {
            Some(super::house_transfer_fixtures::RecoverySource::start(&h).await?)
        } else {
            None
        };
        let mut owner = deps.owner(&h, &authority);
        if let Some(recovery) = &recovery {
            owner.evidence = &recovery.evidence;
        }
        owner.active_generation = Some(active);
        owner.movement_cells = (&cells).into();
        let definition = reference(source).ok_or("source item definition")?;
        if unsupported {
            use oteryn_gameplay_items::item_cosmetics as rules;
            let content = native.cosmetics().ok_or("populated appearance catalogue")?;
            let catalogue = rules::catalogue().ok_or("item cosmetic rules")?;
            let rule = rules::rule(source).ok_or("Sparkion token rule")?;
            assert!(rules::source_policy_allows(rule, Some(content), source));
            assert_eq!(
                rules::qualify_rule(catalogue, rule, content),
                Err(rules::Refusal::ContentUnavailable)
            );
        }
        {
            let mut runtime = deps.runtime.lock().await;
            runtime
                .initialize_first_entry_position(deps.actor)
                .map_err(debug)?;
            runtime
                .bind_attacker_lease(
                    deps.actor,
                    admitted.game_session_id,
                    crate::foundation::CharacterLease::new(
                        crate::foundation::CharacterId::decode(&id(41)).map_err(debug)?,
                        2,
                    )
                    .map_err(debug)?,
                )
                .map_err(debug)?;
        }
        deps.initialize(&owner).await;
        let (session, _) = FreshAdmissionStore::from_root(h.root.clone())
            .current_session_at(admitted.game_session_id)
            .await?;
        admitted.runtime_actor = Some(deps.actor);
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence = crate::gameplay_transport::item_fence_of(session);
        let offered = crate::gameplay_transport::appearance_change::offer::offered(
            owner.offered_capabilities(),
            owner.appearance_available(),
        );
        let supported: &[u32] = if unsupported {
            &[4, 6, 11, 15, 18, 25]
        } else {
            &[4, 6, 15, 25]
        };
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(&offered, supported)
                .ok_or("USE and appearance capabilities")?;
        if unsupported {
            assert!(
                admitted
                    .continuity
                    .selected_capabilities
                    .contains(wire::world_interaction::CAPABILITY_WORLD_INTERACTION_V1,)
            );
        }
        assert!(
            admitted
                .continuity
                .selected_capabilities
                .contains(world_object::CAPABILITY_ITEM_USE_V1)
        );
        assert!(
            admitted
                .continuity
                .selected_capabilities
                .contains(appearance::CAPABILITY_APPEARANCE_V1)
        );
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1) ON CONFLICT DO NOTHING")
            .bind(id(41).as_slice()).execute(&h.pool).await?;

        if let Case::Doll { owned } = case {
            seed_main_backpack(&h, &[(source, 1)]).await?;
            doll_draw(&owner, &h, admitted, definition, owned).await?;
            drop(owner);
            drop(authority);
            drop(seal);
            return h.cleanup().await;
        }

        // Crystal 201189f8, data/scripts/actions/items/usable_singeing_steed_items.lua:1-34.
        // four horseshoes unlock the Singeing Steed.
        let entries: Vec<_> = if unsupported {
            vec![(source, 1)]
        } else {
            vec![(source, 1); 5]
        };
        seed_main_backpack(&h, &entries).await?;
        if matches!(case, Case::LostReply | Case::StaleGeneration) {
            recover_components(&owner, &h, admitted, definition, case).await?;
            drop(owner);
            drop(authority);
            drop(seal);
            return h.cleanup().await;
        }
        if h.root.has_ready_demand() {
            h.root.maintain_ready_once().await.map_err(debug)?;
        }
        let (mut server, mut client) = tokio::io::duplex(1 << 20);
        let serving = async {
            use crate::gameplay_transport::connection::ConnectionEnd;
            let end = serve_admitted(&mut server, admitted, &owner, IDLE_LIVENESS).await;
            drop(server);
            match end {
                ConnectionEnd::AdmittedThenDisconnected(_) => Ok(()),
                other => Err(format!("live connection ended with {other:?}").into()),
            }
        };
        let playing = async {
            let mut handles = Vec::new();
            let mut initial_catalogue = None;
            loop {
                let raw = read_frame(&mut client).await?;
                let envelope = decode_wire_envelope(&raw)?;
                match envelope.message_type() {
                    MessageType::SnapshotChunk => {
                        let (_, domains) = wire::decode_snapshot_chunk(envelope.payload())?;
                        for domain in domains {
                            match domain.domain_id {
                                appearance::STATE_DOMAIN_APPEARANCE => {
                                    initial_catalogue = Some(
                                        appearance::Snapshot::decode(domain.payload)
                                            .map_err(debug)?
                                            .catalogue,
                                    );
                                }
                                item_view::STATE_DOMAIN_CHARACTER_INVENTORY => {
                                    let inventory =
                                        item_view::decode_character_inventory(domain.payload)
                                            .map_err(debug)?;
                                    handles.extend(
                                        inventory
                                            .entries
                                            .iter()
                                            .filter(|entry| entry.item_definition_ref == definition)
                                            .map(|entry| entry.handle),
                                    );
                                }
                                _ => {}
                            }
                        }
                    }
                    MessageType::SnapshotCommit => break,
                    _ => {}
                }
            }
            assert!(
                !initial_catalogue
                    .ok_or("initial wire catalogue")?
                    .mounts
                    .iter()
                    .any(|key| key == STEED)
            );
            assert_eq!(handles.len(), entries.len());
            let generation = admitted.continuity.connection_generation;
            if unsupported {
                let before =
                    super::item_cosmetics_fixtures::positive::carried_snapshot(&h, id(71)).await?;
                send_use(&mut client, generation, 1, handles[0]).await?;
                assert_eq!(
                    use_reply(&mut client, 1).await?,
                    world_object::UseDisposition::NotPossible
                );
                assert_eq!(
                    super::item_cosmetics_fixtures::positive::carried_snapshot(&h, id(71)).await?,
                    before
                );
                assert_eq!(grant_count(&h).await?, 0);
                assert_eq!(receipt_count(&h).await?, 0);
                client.shutdown().await?;
                return Ok(());
            }
            let first = handles[0];
            let spare = handles[4];
            let stale = case == Case::StaleHandle;
            let last = if stale { 1 } else { 4 };
            for (command, handle) in (1_u64..=last).zip(handles) {
                send_use(&mut client, generation, command, handle).await?;
                let mut replied = false;
                let mut saw_steed = false;
                let mut saw_debit = false;
                while !replied || !saw_debit || (command == 4 && !saw_steed) {
                    let raw = read_frame(&mut client).await?;
                    let envelope = decode_wire_envelope(&raw)?;
                    match envelope.message_type() {
                        MessageType::CommandResult => {
                            let receipt = wire::decode_command_result(envelope.payload())?;
                            assert_eq!(receipt.command_id, command);
                            assert_eq!(
                                world_object::decode_use_result(receipt.payload).map_err(debug)?,
                                world_object::UseDisposition::Committed
                            );
                            replied = true;
                        }
                        MessageType::StateDelta => {
                            let delta = wire::decode_state_delta(envelope.payload())?;
                            if delta.domain_id == appearance::STATE_DOMAIN_APPEARANCE
                                && delta.delta_type == appearance::DELTA_TYPE_APPEARANCE_CATALOGUE
                            {
                                let catalogue =
                                    appearance::Catalogue::decode(delta.payload).map_err(debug)?;
                                saw_steed = catalogue.mounts.iter().any(|key| key == STEED);
                                assert_eq!(saw_steed, command == 4);
                            }
                            if delta.domain_id == item_view::STATE_DOMAIN_CHARACTER_INVENTORY {
                                let inventory =
                                    item_view::decode_character_inventory(delta.payload)
                                        .map_err(debug)?;
                                let remaining = inventory
                                    .entries
                                    .iter()
                                    .filter(|entry| entry.item_definition_ref == definition)
                                    .count();
                                assert_eq!(remaining, 5 - usize::try_from(command)?);
                                assert!(
                                    inventory.entries.iter().all(|entry| entry.handle != handle)
                                );
                                saw_debit = true;
                            }
                        }
                        _ => {}
                    }
                }
                assert_eq!(fiery_remaining(&h).await?, 5 - i64::try_from(command)?);
                assert_eq!(grant_count(&h).await?, i64::from(command == 4));
                assert_eq!(receipt_count(&h).await?, i64::try_from(command)?);
            }
            if stale {
                send_use(&mut client, generation, 2, first).await?;
                assert_eq!(
                    use_reply(&mut client, 2).await?,
                    world_object::UseDisposition::StaleState
                );
                assert_eq!(fiery_remaining(&h).await?, 4);
                assert_eq!(grant_count(&h).await?, 0);
                assert_eq!(receipt_count(&h).await?, 1);
                client.shutdown().await?;
                return Ok(());
            }
            let grants: Vec<String> = sqlx::query_scalar(
                "SELECT unlock_key FROM game_account_appearance_unlock_receipts WHERE source_kind='item_action'",
            )
            .fetch_all(&h.pool)
            .await?;
            assert_eq!(grants, ["oteryn:item-grant.mount.184"]);
            send_use(&mut client, generation, 5, spare).await?;
            assert_eq!(
                use_reply(&mut client, 5).await?,
                world_object::UseDisposition::Committed
            );
            assert_eq!(
                fiery_remaining(&h).await?,
                1,
                "owned mount preserves the fifth horseshoe"
            );
            assert_eq!(grant_count(&h).await?, 1);
            assert_eq!(receipt_count(&h).await?, 5);
            client.shutdown().await?;
            Ok::<_, Box<dyn std::error::Error>>(())
        };
        let maintaining = super::item_craft_fixtures::maintain_ready(&owner);
        tokio::time::timeout(Duration::from_secs(30), async {
            tokio::select! {
                result = async { tokio::try_join!(serving, playing).map(|_| ()) } => result,
                result = maintaining => result,
            }
        })
        .await??;
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}

async fn send_use(
    client: &mut DuplexStream,
    generation: u64,
    command: u64,
    handle: NonZeroU64,
) -> TestResult {
    let payload = encode_use(handle)?;
    let frame = wire::encode_client_command(
        generation,
        &wire::ClientCommandValue {
            command_id: command,
            command_type: world_object::COMMAND_TYPE_USE_INTENT,
            payload: &payload,
        },
    )?;
    client.write_u32(u32::try_from(frame.len())?).await?;
    client.write_all(&frame).await?;
    Ok(())
}

fn encode_use(handle: NonZeroU64) -> TestResult<Vec<u8>> {
    world_object::encode_item_use_intent(&world_object::UseIntent {
        target: world_object::UseTarget::Item(handle),
        use_with: None,
        use_with_map_item: None,
        use_with_position: None,
    })
    .map_err(debug)
}

async fn use_reply(
    client: &mut DuplexStream,
    command: u64,
) -> TestResult<world_object::UseDisposition> {
    loop {
        let raw = read_frame(client).await?;
        let envelope = decode_wire_envelope(&raw)?;
        if envelope.message_type() == MessageType::CommandResult {
            let receipt = wire::decode_command_result(envelope.payload())?;
            assert_eq!(receipt.command_id, command);
            return world_object::decode_use_result(receipt.payload).map_err(debug);
        }
    }
}

// Crystal 201189f8, data-crystal/scripts/special/addon_doll.lua:3-47,53-70.
// Outfit order is significant. Lookup keys normalize each pair to ascending look IDs.
const DOLL_LOOKS: &[(u32, u32)] = &[
    (136, 128),
    (137, 129),
    (138, 130),
    (139, 131),
    (140, 132),
    (141, 133),
    (142, 134),
    (147, 143),
    (148, 144),
    (149, 145),
    (150, 146),
    (155, 151),
    (156, 152),
    (157, 153),
    (158, 154),
    (252, 251),
    (269, 268),
    (270, 273),
    (278, 279),
    (288, 289),
    (324, 325),
    (336, 335),
    (366, 367),
    (329, 328),
    (430, 431),
    (432, 433),
    (463, 464),
    (465, 466),
    (471, 472),
    (512, 513),
    (516, 514),
    (541, 542),
    (574, 575),
    (578, 579),
    (618, 619),
    (620, 621),
    (632, 633),
    (634, 635),
    (636, 637),
    (664, 665),
    (666, 667),
    (683, 684),
    (694, 695),
    (696, 697),
];

async fn doll_draw(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    admitted: crate::gameplay_transport::connection::AdmittedSession,
    definition: std::num::NonZeroU32,
    owned: bool,
) -> TestResult {
    use super::item_cosmetics_fixtures::positive::{appearance, carried_snapshot, item_quantity};
    use oteryn_gameplay_items::{item_cosmetics::PROVENANCE, reward_bag::reward_bag_bounded_draw};

    let command = admitted.continuity.next_command_id;
    let draw = |domain, upper| {
        reward_bag_bounded_draw(
            *admitted.game_session_id.as_bytes(),
            command,
            id(71),
            domain,
            upper,
        )
        .ok_or("addon doll draw")
    };
    let (male, female) = DOLL_LOOKS[usize::try_from(draw(224, u64::try_from(DOLL_LOOKS.len())?)?)?];
    let addon = u8::try_from(draw(225, 2)?)? + 1;
    let pair = format!(
        "oteryn:item-grant.outfit.{}-{}",
        male.min(female),
        male.max(female)
    );
    let base_key = format!("{pair}.base");
    let addon_key = format!("{pair}.addon{addon}");
    let addon_mask = 1 << (addon - 1);
    if owned {
        let mut tx = h.pool.begin().await?;
        for (row, key) in [(91, &base_key), (92, &addon_key)] {
            sqlx::query("INSERT INTO game_account_appearance_unlock_receipts(grant_occurrence_id,account_id,unlock_key,content_revision,granting_character_id,source_kind,source_event_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,$4,encode($5,'hex')::uuid,'npc',$6)")
                .bind(id(row).as_slice()).bind(id(40).as_slice()).bind(key).bind(PROVENANCE)
                .bind(id(41).as_slice()).bind(id(row + 10).as_slice()).execute(&mut *tx).await?;
            sqlx::query("INSERT INTO game_account_appearance_unlocks(account_id,unlock_key,grant_occurrence_id) VALUES(encode($1,'hex')::uuid,$2,encode($3,'hex')::uuid)")
                .bind(id(40).as_slice()).bind(key).bind(id(row).as_slice()).execute(&mut *tx).await?;
        }
        tx.commit().await?;
    }
    let before = appearance(owner, &admitted).await?.catalogue;
    let prior_mask = before
        .outfits
        .iter()
        .find(|outfit| [male, female].contains(&outfit.look_type))
        .map_or(0, |outfit| outfit.permitted_addons);
    assert_eq!(prior_mask & addon_mask != 0, owned);
    let original_item = carried_snapshot(h, id(71)).await?;
    let payload = world_object::encode_item_use_intent(&world_object::UseIntent {
        target: world_object::UseTarget::Item(NonZeroU64::MIN),
        use_with: None,
        use_with_map_item: None,
        use_with_position: None,
    })
    .map_err(debug)?;
    let (end, result, _) = super::rust_lottery_fixtures::exchange(
        owner,
        admitted,
        command,
        &payload,
        Some(definition),
        None,
    )
    .await?;
    assert_eq!(result, world_object::UseDisposition::Committed);
    assert_eq!(receipt_count(h).await?, 1);
    let (spent, feedback): (bool, String) = sqlx::query_as(
        "SELECT consume_source,effects->'cosmetic'->>'feedback' FROM game_item_consume_transform_records",
    ).fetch_one(&h.pool).await?;
    assert_eq!(spent, !owned);
    let grants: Vec<String> = sqlx::query_scalar(
        "SELECT unlock_key FROM game_account_appearance_unlock_receipts WHERE source_kind='item_action' ORDER BY unlock_key",
    ).fetch_all(&h.pool).await?;
    let after = appearance(owner, &end).await?.catalogue;
    if owned {
        assert_eq!(feedback, "You already have this outfit with this addon.");
        assert!(grants.is_empty());
        assert_eq!(after, before);
        assert_eq!(carried_snapshot(h, id(71)).await?, original_item);
    } else {
        let mut expected = vec![addon_key];
        if !before
            .outfits
            .iter()
            .any(|outfit| [male, female].contains(&outfit.look_type))
        {
            expected.push(base_key);
        }
        assert_eq!(grants, expected);
        assert_eq!(item_quantity(h, 71).await?, 0);
        let row = after
            .outfits
            .iter()
            .find(|outfit| [male, female].contains(&outfit.look_type))
            .ok_or("selected donor look in the earned catalogue")?;
        assert_eq!(row.permitted_addons, prior_mask | addon_mask);
    }
    Ok(())
}

async fn recover_components(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    h: &Harness,
    mut admitted: crate::gameplay_transport::connection::AdmittedSession,
    definition: std::num::NonZeroU32,
    case: Case,
) -> TestResult {
    use super::house_transfer_fixtures::{RecoverySource, resume_same_session};
    use super::rust_lottery_fixtures::exchange;
    use crate::gameplay_transport::connection::{ConnectionEnd, ControlLossResult, UseCommand};
    use crate::gameplay_transport::item_view::ItemKey;
    use world_object::UseDisposition;

    let placeholder = encode_use(NonZeroU64::MIN)?;
    for command in 1..=3 {
        let (current, disposition, _) = exchange(
            owner,
            admitted,
            command,
            &placeholder,
            Some(definition),
            None,
        )
        .await?;
        assert_eq!(disposition, UseDisposition::Committed);
        admitted = current;
    }
    assert_eq!(fiery_remaining(h).await?, 2);
    assert_eq!(grant_count(h).await?, 0);
    assert_eq!(receipt_count(h).await?, 3);

    let pending = if case == Case::LostReply {
        let (mut server, mut client) = tokio::io::duplex(1 << 20);
        let serving = async {
            let end = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await;
            drop(server);
            match end {
                ConnectionEnd::AdmittedThenDisconnected(current) => Ok(current),
                other => Err(format!("component transport ended with {other:?}").into()),
            }
        };
        let driving = async {
            let mut source = None;
            loop {
                let frame = read_frame(&mut client).await?;
                let envelope = decode_wire_envelope(&frame)?;
                if envelope.message_type() == MessageType::SnapshotChunk {
                    let (_, domains) = wire::decode_snapshot_chunk(envelope.payload())?;
                    for domain in domains {
                        if domain.domain_id == item_view::STATE_DOMAIN_CHARACTER_INVENTORY {
                            let inventory = item_view::decode_character_inventory(domain.payload)
                                .map_err(debug)?;
                            source = inventory
                                .entries
                                .iter()
                                .find(|entry| entry.item_definition_ref == definition)
                                .map(|entry| entry.handle);
                        }
                    }
                }
                if envelope.message_type() == MessageType::SnapshotCommit {
                    break;
                }
            }
            let handle = source.ok_or("last component handle")?;
            send_use(
                &mut client,
                admitted.continuity.connection_generation,
                4,
                handle,
            )
            .await?;
            // The client stops reading after USE. The independent durable read
            // confirms the grant committed before the abandoned reply is discarded.
            while grant_count(h).await? == 0 {
                tokio::task::yield_now().await;
            }
            client.shutdown().await?;
            encode_use(handle)
        };
        let (current, payload) = tokio::time::timeout(Duration::from_secs(30), async {
            tokio::select! {
                result = async { tokio::try_join!(serving, driving) } => result,
                result = super::item_craft_fixtures::maintain_ready(owner) => {
                    result?;
                    Err("maintenance exited unexpectedly".into())
                },
            }
        })
        .await??;
        admitted = current;
        assert_eq!(fiery_remaining(h).await?, 1);
        assert_eq!(grant_count(h).await?, 1);
        assert_eq!(receipt_count(h).await?, 4);
        Some(payload)
    } else {
        None
    };

    assert_eq!(
        owner
            .lose_control_for_cause(admitted, Duration::ZERO, None)
            .await,
        ControlLossResult::Recorded
    );
    let token = RecoverySource::token(92)?;
    let resumed = resume_same_session(
        owner,
        admitted.game_session_id,
        &token,
        92,
        admitted.continuity.selected_capabilities.as_slice(),
    )
    .await?;
    assert_eq!(
        resumed.continuity.connection_generation,
        admitted.continuity.connection_generation + 1
    );

    if let Some(payload) = pending {
        assert_eq!(resumed.continuity.next_command_id, 5);
        let (_, result, _) = exchange(owner, resumed, 4, &payload, None, None).await?;
        assert_eq!(result, UseDisposition::Committed);
    } else {
        let source: Vec<u8> = sqlx::query_scalar(
            "SELECT uuid_send(item_instance_id) FROM game_item_instances WHERE lifecycle=1 AND definition_production_key=$1 ORDER BY item_instance_id LIMIT 1",
        ).bind(HORSESHOE).fetch_one(&h.pool).await?;
        let old_generation_use = owner
            .use_cosmetic_item_impl(
                resumed.runtime_actor.ok_or("resumed actor")?,
                UseCommand {
                    game_session_id: resumed.game_session_id,
                    command_id: resumed.continuity.next_command_id,
                    item_fence: admitted.item_fence,
                },
                world_object::UseIntent {
                    target: world_object::UseTarget::Item(NonZeroU64::MIN),
                    use_with: None,
                    use_with_map_item: None,
                    use_with_position: None,
                },
                Some(ItemKey::Instance(source.try_into().map_err(debug)?)),
            )
            .await;
        assert!(
            old_generation_use.is_err(),
            "the old durable generation must be refused"
        );
        assert_eq!(fiery_remaining(h).await?, 2);
        assert_eq!(grant_count(h).await?, 0);
        assert_eq!(receipt_count(h).await?, 3);
        let (_, result, _) =
            exchange(owner, resumed, 4, &placeholder, Some(definition), None).await?;
        assert_eq!(result, UseDisposition::Committed);
    }
    assert_eq!(fiery_remaining(h).await?, 1);
    assert_eq!(grant_count(h).await?, 1);
    assert_eq!(receipt_count(h).await?, 4);
    Ok(())
}
