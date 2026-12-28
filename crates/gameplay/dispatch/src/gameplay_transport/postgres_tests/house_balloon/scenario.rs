use super::*;

const PROFICIENCY_RECEIPT_SELECTION: &[u32] = &[4, 6, 86, 195, 448, 736];
#[path = "family_replay.rs"]
mod family_replay;

pub(super) async fn scenario(h: &Harness, case: Case, replay_decoration: bool) -> TestResult {
    super::super::reset();
    let recovering_move = matches!(
        case,
        Case::ContainerMove(Some(_), _)
            | Case::ContainerMove(
                None,
                MoveCheck::ReceiptReadFailed
                    | MoveCheck::EquipmentReceiptReadFailed
                    | MoveCheck::ProbeBusyEof
                    | MoveCheck::GuardParkedReceiptReadFailed,
            )
            | Case::ResidentEquip(Some(_))
    );
    let (before_key, after_key) = match case {
        Case::Decoration(before, after) => (
            format!("oteryn:item.tibia.i{before}"),
            format!(
                "oteryn:item.tibia.i{}",
                if after == 0 { before } else { after }
            ),
        ),
        Case::Lantern { source, .. } => (
            format!("oteryn:item.tibia.i{source}"),
            format!(
                "oteryn:item.tibia.i{}",
                if source == 23734 { 23738 } else { 23734 }
            ),
        ),
        Case::ResidentTick
        | Case::ResidentExpiryTick
        | Case::ResidentLetter
        | Case::ResidentMail
        | Case::ResidentMount
        | Case::ResidentAppearanceRevoked
        | Case::ResidentQuest
        | Case::ResidentProficiencyReceipt => (
            "oteryn:item.tibia.i3505".into(),
            "oteryn:item.tibia.i3505".into(),
        ),
        Case::ResidentTimedEquip(_) => (
            "oteryn:item.tibia.i3051".into(),
            "oteryn:item.tibia.i3051".into(),
        ),
        Case::ResidentEquip(_) => (
            "oteryn:item.tibia.i3375".into(),
            "oteryn:item.tibia.i3375".into(),
        ),
        Case::CarpetTile { .. } | Case::CarpetWire { .. } => (
            "oteryn:item.tibia.i22736".to_owned(),
            "oteryn:item.tibia.i22737".to_owned(),
        ),
        Case::TimedRotation | Case::TimedNearExpiry | Case::TimedWrap => (
            "oteryn:item.tibia.i35949".to_owned(),
            "oteryn:item.tibia.i35969".to_owned(),
        ),
        Case::BedKit(kit) => (
            format!("oteryn:item.tibia.i{kit}"),
            format!("oteryn:item.tibia.i{kit}"),
        ),
        Case::ContainerCapacity => (
            "oteryn:item.tibia.i10210".to_owned(),
            "oteryn:item.tibia.i10210".to_owned(),
        ),
        Case::Container
        | Case::ContainerAccess(..)
        | Case::ContainerMove(..)
        | Case::Floor { .. } => (
            "oteryn:item.tibia.i34276".to_owned(),
            "oteryn:item.tibia.i34276".to_owned(),
        ),
        Case::NativeNoop(source) => (
            format!("oteryn:item.tibia.i{source}"),
            format!("oteryn:item.tibia.i{source}"),
        ),
        _ => (BEFORE.to_owned(), AFTER.to_owned()),
    };
    let other_key = match case {
        Case::CarpetTile { other, .. } | Case::CarpetWire { other, .. } => {
            format!("oteryn:item.tibia.i{other}")
        }
        _ => String::new(),
    };
    let before_key = before_key.as_str();
    let after_key = after_key.as_str();
    let placed = matches!(
        case,
        Case::Placed
            | Case::Lantern { placed: true, .. }
            | Case::Decoration(_, _)
            | Case::NativeNoop(_)
            | Case::StaticWindow
            | Case::StaticAqueduct
            | Case::TimedRotation
            | Case::TimedNearExpiry
            | Case::TimedWrap
            | Case::Container
            | Case::ContainerAccess(..)
            | Case::ContainerMove(..)
            | Case::ContainerCapacity
            | Case::Floor { .. }
            | Case::CarpetTile { .. }
            | Case::CarpetWire { .. }
    );
    let evidence = RecoverySource::start(h).await?;
    prepare_owned_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let base = Dependencies::new()?;
    let world = if case == Case::StaticAqueduct {
        super::super::house_wrap_fixtures::static_timed_decoration_bundle(
            base.admitted.world_id,
            base.admitted.channel_id,
        )?
    } else if matches!(case, Case::BedKit(_)) {
        super::super::house_wrap_fixtures::static_bed_decoration_bundle(
            base.admitted.world_id,
            base.admitted.channel_id,
        )?
    } else if matches!(
        case,
        Case::ResidentMount | Case::ResidentTick | Case::ResidentAppearanceRevoked
    ) || recovering_move
    {
        super::super::house_wrap_fixtures::walkable_house_bundle(
            base.admitted.world_id,
            base.admitted.channel_id,
        )?
    } else if let Case::CarpetWire { neighbor, .. } = case {
        let world_id = base.admitted.world_id;
        let channel_id = base.admitted.channel_id;
        let fixture = match neighbor {
            CarpetNeighbor::Diagonal => super::super::house_wrap_fixtures::walkable_house_bundle,
            CarpetNeighbor::TiedWithBase => {
                super::super::house_wrap_fixtures::carpet_top_tie_bundle
            }
            _ => super::super::house_wrap_fixtures::wrap_bundle,
        };
        fixture(world_id, channel_id)?
    } else if case == Case::StaticWindow {
        super::super::house_wrap_fixtures::static_decoration_bundle(
            base.admitted.world_id,
            base.admitted.channel_id,
        )?
    } else {
        super::super::house_wrap_fixtures::wrap_bundle(
            base.admitted.world_id,
            base.admitted.channel_id,
        )?
    };
    use crate::content::native_gameplay::test_support::cosmetics_fixture::{
        activated_with_optional_cosmetics, cosmetics_test_packet,
    };
    let cosmetics = if matches!(
        case,
        Case::ResidentMount | Case::ResidentTick | Case::ResidentAppearanceRevoked
    ) {
        let mut packet = cosmetics_test_packet();
        packet["authoring"]["document"]["content_revision"] = "content-1".into();
        let mount = packet["authoring"]["document"]["mounts"][0]["key"]
            .as_str()
            .ok_or("mount key")?
            .to_owned();
        packet["authoring"]["document"]["grant_mappings"] = serde_json::json!([
            {"grant_key":"resident-mount", "target":{"kind":"Mount","mount_key":mount}, "compatible_provenance":["content-1"]}
        ]);
        let mut promotion = packet["authoring"]["promotions"][0].clone();
        promotion["path"] = "/grant_mappings".into();
        promotion["value"] = packet["authoring"]["document"]["grant_mappings"].clone();
        packet["authoring"]["promotions"]
            .as_array_mut()
            .ok_or("promotions")?
            .push(promotion);
        Some((serde_json::to_vec(&packet)?, mount))
    } else {
        None
    };
    let (controller, native_pin) = if matches!(
        case,
        Case::ResidentTimedEquip(super::super::house_resident_reads_fixtures::ClockCase::Logout)
    ) {
        // Terminal training commits against the seeded Character interpretation.
        super::super::death_ml_loss_composed::production_generation_with_pin(
            base.admitted.world_id,
            "content-1",
        )?
    } else {
        activated_with_optional_cosmetics(
            base.admitted.world_id,
            None,
            cosmetics.as_ref().map(|(bytes, _)| bytes.as_slice()),
        )
    };
    // Cell collision and gameplay must use the same activated artifact. Native
    // House exit independently checks this generation before admitting a tile.
    let room = native_pin.qualified_room().clone();
    let cells = world.movement_cells(room.movement_cells()).map_err(debug)?;
    let active = controller.active().ok_or("active content")?;
    let native = active.native_gameplay().ok_or("native content")?;
    let index = native.item_index().ok_or("Item index")?;
    let before_ref = index
        .definition_ref("Item", before_key, "definition-r1")
        .ok_or("balloon input")?;
    let after_ref = index
        .definition_ref("Item", after_key, "definition-r1")
        .ok_or("balloon output")?;
    let inner_ref = index
        .definition_ref("Item", INNER, "definition-r1")
        .ok_or("inner bag")?;
    let pin = ChannelContentPin::from_activation(
        base.admitted.world_id,
        1,
        active.identity().server_artifact_digest(),
        [2; 32],
        [3; 32],
        [4; 32],
        (32309, 32805, 7),
    );
    let deps = Dependencies::with_content(pin, room, base.spells)?;
    let (required, offers): (&[u32], &'static [OfferedCapability]) =
        if placed || matches!(case, Case::BedKit(_)) {
            (&[11, 18], MAP_OFFERS)
        } else if case == Case::ResidentProficiencyReceipt {
            let offers = crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES
                .iter()
                .copied()
                .filter(|offer| PROFICIENCY_RECEIPT_SELECTION.contains(&offer.id))
                .collect::<Vec<_>>()
                .leak();
            (&[], offers)
        } else {
            (&[], INVENTORY_OFFERS)
        };
    let mut owner = deps.owner(h, &authority);
    let entry_cells = owner.movement_cells.clone();
    owner.movement_cells = (&cells).into();
    owner.evidence = &evidence.evidence;
    owner.active_generation = Some(active);
    owner.required_capabilities = crate::gameplay_transport::world_required_capabilities::BoundRequiredCapabilities::for_channel_boot(
        required, crate::foundation::RuntimeScopeRefV1::channel(deps.admitted.world_id, deps.admitted.channel_id), 1, "policy-1", offers,
    ).map_err(debug)?;
    if case == Case::ResidentProficiencyReceipt {
        // The boot catalogue is the live producer of offers 448 and 736. A House
        // transfer keeps a selection only while its producer is still present.
        owner.proficiency_catalogue = Some(
            crate::gameplay_transport::weapon_proficiency::ProductionProficiencyCatalogue::embedded()
                .ok_or("proficiency catalogue")?,
        );
    }
    if recovering_move {
        let lowered = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
            .map_err(debug)?;
        owner.quest_catalogue = Some(std::sync::Arc::new(lowered.catalogue().clone()));
    }
    if case == Case::ResidentQuest {
        let lowered = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
            .map_err(debug)?;
        use oteryn_gameplay_quests::quest::log::{
            QuestLogCatalogue, QuestLogContent, QuestLogKind,
        };
        let journal =
            oteryn_gameplay_quests::quest::log::loader::load_embedded_quest_log(&lowered)?;
        let catalogue = lowered.catalogue();
        let mut visible = journal
            .content
            .active()
            .quests()
            .iter()
            .find(|quest| {
                quest.kind == QuestLogKind::Storyline
                    && quest.shown_in_quest_log
                    && quest.start.is_some()
            })
            .ok_or("resident quest fixture")?
            .clone();
        let (track, threshold) = visible.start.as_mut().ok_or("quest start track")?;
        *threshold = catalogue.track(track).ok_or("quest track")?.initial;
        owner.quest_catalogue = Some(std::sync::Arc::new(catalogue.clone()));
        owner.quest_log_content = Some(
            crate::gameplay_transport::quest_log::QuestLogLines::new(QuestLogContent::new(
                QuestLogCatalogue::new(catalogue, vec![visible]).map_err(debug)?,
                Vec::new(),
            ))
            .ok_or("resident quest journal")?,
        );
    }
    if matches!(
        case,
        Case::ResidentLetter
            | Case::ResidentMail
            | Case::ResidentEquip(_)
            | Case::ResidentTimedEquip(_)
            | Case::ResidentMount
            | Case::ResidentTick
            | Case::ResidentAppearanceRevoked
    ) {
        super::super::tutorial_vitals_fixture::publish_native_activation(h, &native_pin).await?;
    }
    if matches!(
        case,
        Case::ResidentEquip(_)
            | Case::ResidentTimedEquip(_)
            | Case::ResidentMount
            | Case::ResidentTick
            | Case::ResidentAppearanceRevoked
    ) {
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1) ON CONFLICT DO NOTHING")
            .bind(id(41).as_slice()).execute(&h.pool).await?;
    }
    deps.initialize(&owner).await;
    {
        let mut runtime = owner.runtime.lock().await;
        runtime
            .initialize_pinned_test_position(
                deps.actor,
                MovementLocalPosition {
                    x: 32309,
                    y: 32805,
                    floor: 7,
                },
            )
            .map_err(debug)?;
        runtime
            .bind_attacker_lease(
                deps.actor,
                deps.admitted.game_session_id,
                CharacterLease::new(CharacterId::decode(&id(41)).map_err(debug)?, 2)
                    .map_err(debug)?,
            )
            .map_err(debug)?;
    }
    // Historical fixture only: a distinct owner Character, plus guest and exact
    // entrance-door ACL entries. The production access functions remain enabled.
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_character_roots(character_id,account_id,world_id,lifecycle,character_revision,profile_revision,ruleset_revision,content_revision,starter_template_revision,name,sex) SELECT encode($1,'hex')::uuid,r.account_id,r.world_id,r.lifecycle,r.character_revision,r.profile_revision,r.ruleset_revision,r.content_revision,r.starter_template_revision,'Balloon House Owner',r.sex FROM game_character_roots r WHERE r.character_id=encode($2,'hex')::uuid")
        .bind(id(101).as_slice()).bind(id(41).as_slice()).execute(&mut *tx).await?;
    tx.commit().await?;
    // Timed wrapping exercises the actual owner-only wrap contract; every other
    // ordinary decoration case continues to enter as a separately authorized guest.
    let owned = matches!(case, Case::TimedWrap | Case::Floor { owner: true });
    let house_owner = if owned { id(41) } else { id(101) };
    sqlx::query(include_str!(
        "../../../../../../../apps/game-server/tests/support/owned_house_fixture.sql"
    ))
    .bind(id(42).as_slice())
    .bind(HOUSE)
    .bind(house_owner.as_slice())
    .execute(&h.pool)
    .await?;
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    if !owned {
        sqlx::query("INSERT INTO game_house_acl_entries(world_id,house_key,list_key,character_id) SELECT encode($1,'hex')::uuid,$2,entry,encode($3,'hex')::uuid FROM unnest(ARRAY['guest','door:32309:32804:-7']) AS lists(entry)")
        .bind(id(42).as_slice()).bind(HOUSE).bind(id(41).as_slice()).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    let role: String = sqlx::query_scalar(
        "SELECT role FROM game_house_access(encode($1,'hex')::uuid,$2,encode($3,'hex')::uuid)",
    )
    .bind(id(42).as_slice())
    .bind(HOUSE)
    .bind(id(41).as_slice())
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(role, if owned { "OWNER" } else { "GUEST" });
    sqlx::query("INSERT INTO game_control_house_scope_grants SELECT session_user,encode($1,'hex')::uuid,$2,1")
        .bind(id(42).as_slice()).bind(HOUSE).execute(&h.pool).await?;
    h.root
        .assign_house_scope(HouseScopeAssignmentRequest {
            operation_key: OperationKey::from_bytes([82; 32]),
            actor: ControlActor::new("oteryn_test_admin").map_err(debug)?,
            actor_role: "oteryn_test_admin".into(),
            command: HouseScopeAssignmentCommand::Assign {
                house: HouseId::new(deps.admitted.world_id, HOUSE).ok_or("House")?,
                target: h.node.fact(),
            },
        })
        .await
        .map_err(debug)?;
    let (current, _) = FreshAdmissionStore::from_root(h.root.clone())
        .current_session_at(deps.admitted.game_session_id)
        .await?;
    let mut admitted = deps.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
    let capabilities: &[u32] = match case {
        Case::NativeNoop(_)
        | Case::Decoration(2358 | 2453 | 32473 | 34278, _)
        | Case::StaticAqueduct
        | Case::TimedRotation
        | Case::TimedNearExpiry
        | Case::TimedWrap => &[4, 6, 11, 15, 18, 49, 86, 445],
        Case::Container => &[4, 6, 11, 12, 14, 15, 18, 49, 86],
        Case::ContainerAccess(capabilities, _) => capabilities,
        Case::ContainerMove(None, MoveCheck::ProbeBusyEof) => {
            &[4, 6, 11, 12, 14, 15, 18, 49, 86, 510]
        }
        Case::ContainerMove(None, _) => &[
            4,
            6,
            11,
            12,
            14,
            15,
            18,
            49,
            oteryn_protocol_oteryn::refusal_detail::CAPABILITY_REFUSAL_DETAIL_V1,
            86,
            510,
            oteryn_protocol_oteryn::refusal_detail::CAPABILITY_HOUSE_ITEM_MOVE_REFUSAL_V1,
        ],
        Case::ContainerMove(Some(_), _) => &[4, 6, 11, 12, 14, 15, 18, 49, 86, 510],
        Case::Floor { .. } => &[4, 6, 11, 12, 14, 15, 18, 49, 86],
        Case::ContainerCapacity => &[4, 6, 11, 12, 14, 15, 18, 49, 86, 446],
        Case::BedKit(_) => &[4, 6, 11, 15, 18, 49, 86],
        Case::Placed
        | Case::Decoration(_, _)
        | Case::Lantern { placed: true, .. }
        | Case::StaticWindow
        | Case::CarpetTile { .. }
        | Case::CarpetWire { .. } => &[4, 6, 11, 15, 18, 49, 86],
        Case::Nested => &[4, 6, 12, 14, 15, 49, 86],
        Case::ResidentTick => &[
            3, 4, 6, 13, 15, 25, 49, 51, 86, 115, 165, 502, 508, 509, 511,
        ],
        Case::ResidentExpiryTick => &[3, 4, 6, 15, 49, 51, 86, 115, 165, 508, 509, 511],
        Case::ResidentLetter => &[4, 6, 15, 49, 86, 115, 508, 509, 511, 596],
        Case::ResidentMail => &[4, 6, 86, 115],
        Case::ResidentEquip(_) | Case::ResidentTimedEquip(_) => &[4, 6, 12, 15, 86],
        Case::ResidentMount | Case::ResidentAppearanceRevoked => &[6, 13, 25, 49, 86, 502],
        Case::ResidentQuest => &[6, 49, 86, 500],
        Case::ResidentProficiencyReceipt => PROFICIENCY_RECEIPT_SELECTION,
        Case::Carried | Case::Foreign | Case::Lantern { .. } => &[4, 6, 15, 49, 86],
    };
    let offered = crate::gameplay_transport::appearance_change::offer::offered(
        owner.offered_capabilities(),
        matches!(
            case,
            Case::ResidentMount | Case::ResidentTick | Case::ResidentAppearanceRevoked
        ),
    );
    let offered = crate::gameplay_transport::server_info::offered(&offered, true);
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(&offered, capabilities).ok_or("House USE offers")?;
    if matches!(
        case,
        Case::ContainerAccess(..) | Case::ContainerMove(..) | Case::ResidentProficiencyReceipt
    ) {
        assert_eq!(
            admitted.continuity.selected_capabilities.as_slice(),
            capabilities
        );
    }
    let contents = if matches!(case, Case::CarpetTile { .. } | Case::CarpetWire { .. }) {
        vec![(before_key, 1), (other_key.as_str(), 1)]
    } else if matches!(
        case,
        Case::Container
            | Case::ContainerAccess(..)
            | Case::ContainerMove(..)
            | Case::ContainerCapacity
            | Case::Floor { .. }
            | Case::Decoration(34278, _)
    ) {
        vec![(before_key, 1), (INNER, 1), ("oteryn:item.tibia.i3031", 10)]
    } else if case == Case::Nested {
        vec![(before_key, 1), (INNER, 1)]
    } else {
        vec![(before_key, 1)]
    };
    if matches!(
        case,
        Case::Nested
            | Case::Container
            | Case::ContainerAccess(..)
            | Case::ContainerMove(..)
            | Case::ContainerCapacity
            | Case::Floor { .. }
            | Case::TimedRotation
    ) {
        // Capability 12 reads the existing equipment owner even with no worn items.
        // Its independent activation fact must agree with the live runtime pin.
        sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
            .bind(id(41).as_slice()).execute(&h.pool).await?;
        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
            .bind(id(42).as_slice()).bind(id(43).as_slice())
            .bind(active.identity().server_artifact_digest().as_slice())
            .bind([2_u8; 32].as_slice()).bind([3_u8; 32].as_slice())
            .execute(&h.pool).await?;
    }
    super::super::item_look_fixtures::seed_main_backpack(h, &contents).await?;
    let body = encode_item_use_intent(&UseIntent {
        target: UseTarget::Item(std::num::NonZeroU64::new(1).ok_or("handle")?),
        use_with: None,
        use_with_map_item: None,
        use_with_position: None,
    })
    .map_err(debug)?;
    let before = item(h).await?;
    if !matches!(
        case,
        Case::ResidentTick
            | Case::ResidentExpiryTick
            | Case::ResidentLetter
            | Case::ResidentMail
            | Case::ResidentEquip(_)
            | Case::ResidentTimedEquip(_)
            | Case::ResidentMount
            | Case::ResidentAppearanceRevoked
            | Case::ResidentQuest
            | Case::ResidentProficiencyReceipt
            | Case::Decoration(_, _)
            | Case::Lantern { .. }
            | Case::NativeNoop(_)
            | Case::Container
            | Case::ContainerAccess(..)
            | Case::ContainerMove(..)
            | Case::ContainerCapacity
            | Case::Floor { .. }
            | Case::StaticAqueduct
            | Case::TimedRotation
            | Case::TimedNearExpiry
            | Case::TimedWrap
            | Case::BedKit(_)
            | Case::CarpetTile { .. }
            | Case::CarpetWire { .. }
    ) {
        let (next, refused, _) = super::super::rust_lottery_fixtures::exchange(
            &owner,
            admitted,
            1,
            &body,
            Some(before_ref),
            None,
        )
        .await?;
        admitted = next;
        assert_ne!(
            refused,
            UseDisposition::Committed,
            "a carried balloon outside a House cannot transform"
        );
        assert_eq!(item(h).await?, before);
        assert_eq!(receipts(h).await?, 0);
    }
    if let Some((_, mount_key)) = cosmetics {
        super::super::house_resident_reads_fixtures::select_mount(
            h,
            &owner,
            &mut admitted,
            mount_key,
        )
        .await?;
    }
    if case == Case::ResidentQuest {
        owner.admit_quest_session(&admitted).await;
        assert!(matches!(
            owner.quest_log_observation(deps.actor, admitted.game_session_id, None).await,
            crate::gameplay_transport::quest_log::QuestLogObservation::Changed(source)
                if source.titles().len() == 1
        ));
    }
    if matches!(
        case,
        Case::ResidentTimedEquip(super::super::house_resident_reads_fixtures::ClockCase::Logout)
    ) {
        super::super::house_resident_reads_fixtures::prepare_logout_vocation(&owner, admitted)
            .await?;
    }
    let mut transfer = vec![8, 1, 18, HOUSE.len() as u8];
    transfer.extend(HOUSE.as_bytes());
    let (inside, _) = owner
        .transfer_house(admitted, 2, &transfer)
        .await
        .ok_or("House transfer")?;
    let mut admitted = inside.ok_or("guest House admission")?;
    assert_eq!(
        admitted.continuity.next_command_id, 1,
        "the actual House handoff creates a new session"
    );
    if case == Case::ResidentProficiencyReceipt {
        return super::super::weapon_proficiency_receipt_fixtures::named_house(&owner, admitted).await;
    }
    if case == Case::ResidentMount {
        let floor = POSITION[2];
        let y = POSITION[1];
        for at in [
            [POSITION[0], y, floor],
            [32311, y, floor],
            [32312, y, floor],
            [32311, y - 1, floor],
        ] {
            let position: Vec<u8> = at.iter().flat_map(|v| v.to_be_bytes()).collect();
            sqlx::query("INSERT INTO game_house_tiles VALUES(encode($1,'hex')::uuid,$2,$3) ON CONFLICT DO NOTHING")
                .bind(id(42).as_slice()).bind(HOUSE).bind(position).execute(&h.pool).await?;
        }
    }
    if case == Case::ResidentAppearanceRevoked {
        return super::super::house_resident_reads_fixtures::appearance_revoked(
            h, &owner, admitted,
        )
        .await;
    }
    if matches!(case, Case::ResidentQuest | Case::ResidentMount) {
        return super::super::house_resident_reads_fixtures::presentation_exchange(
            &owner, admitted, case,
        )
        .await;
    }
    if matches!(
        case,
        Case::ResidentTimedEquip(
            super::super::house_resident_reads_fixtures::ClockCase::Logout
                | super::super::house_resident_reads_fixtures::ClockCase::Writer
        )
    ) {
        // These cases exercise resident custody and lifecycle. Use the fixture's
        // engineering collision cells to avoid unrelated bundle zone and terrain owners.
        owner.movement_cells = entry_cells;
    }
    if matches!(
        case,
        Case::ResidentTick
            | Case::ResidentExpiryTick
            | Case::ResidentLetter
            | Case::ResidentMail
            | Case::ResidentEquip(None)
            | Case::ResidentTimedEquip(_)
    ) {
        return super::super::house_resident_reads_fixtures::exchange(
            h, &mut owner, admitted, before_ref, case,
        )
        .await;
    }
    let actor_position = {
        let runtime = owner.runtime.lock().await;
        let state = runtime
            .house_actor_state(
                admitted.runtime_actor.ok_or("House actor")?,
                admitted.game_session_id,
            )
            .map_err(debug)?;
        [
            state.position.x,
            state.position.y,
            i32::from(state.position.floor),
        ]
    };
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    // Leave the interior tile east of the entry door open for the reconnecting resident.
    let placed_position = if recovering_move {
        [POSITION[0] + 1, POSITION[1], POSITION[2]]
    } else {
        POSITION
    };
    for at in [POSITION, actor_position, placed_position] {
        let position: Vec<u8> = at.iter().flat_map(|v| v.to_be_bytes()).collect();
        sqlx::query("INSERT INTO game_house_tiles VALUES(encode($1,'hex')::uuid,$2,$3) ON CONFLICT DO NOTHING")
            .bind(id(42).as_slice()).bind(HOUSE).bind(position).execute(&mut *tx).await?;
    }
    let equipped = matches!(case, Case::Lantern { equipped: true, .. });
    if equipped || placed || case == Case::Nested {
        sqlx::query(
            "DELETE FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid",
        )
        .bind(id(71).as_slice())
        .execute(&mut *tx)
        .await?;
    }
    if equipped {
        sqlx::query("INSERT INTO game_character_equipment_slots(character_id,slot,item_instance_id,world_id,placed_transaction_id) VALUES(encode($1,'hex')::uuid,10,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid)")
            .bind(id(41).as_slice()).bind(id(71).as_slice()).bind(id(42).as_slice()).bind(id(74).as_slice()).execute(&mut *tx).await?;
    }
    if placed {
        let position: Vec<u8> = placed_position
            .iter()
            .flat_map(|v| v.to_be_bytes())
            .collect();
        sqlx::query("INSERT INTO game_item_house_interior_locations VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,$4,1,encode($5,'hex')::uuid)")
            .bind(id(71).as_slice()).bind(id(42).as_slice()).bind(HOUSE).bind(&position).bind(id(74).as_slice()).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_item_house_reclaim_provenance(item_instance_id,world_id,house_key,reclaim_subject_character_id,placement_transaction_id,provenance_revision) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,encode($4,'hex')::uuid,encode($5,'hex')::uuid,1)")
            .bind(id(71).as_slice()).bind(id(42).as_slice()).bind(HOUSE).bind(house_owner.as_slice()).bind(id(74).as_slice()).execute(&mut *tx).await?;
    } else if case == Case::Nested {
        sqlx::query("INSERT INTO game_item_nested_entries(item_instance_id,world_id,parent_item_instance_id,placement_ordinal,placed_transaction_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,1,encode($4,'hex')::uuid)")
            .bind(id(71).as_slice()).bind(id(42).as_slice()).bind(id(72).as_slice()).bind(id(74).as_slice()).execute(&mut *tx).await?;
    }
    if matches!(case, Case::CarpetTile { .. } | Case::CarpetWire { .. }) {
        sqlx::query(
            "DELETE FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid",
        )
        .bind(id(72).as_slice())
        .execute(&mut *tx)
        .await?;
        let other_position = match case {
            Case::CarpetWire {
                neighbor: CarpetNeighbor::Adjacent,
                ..
            } => {
                assert_eq!(actor_position, [POSITION[0] - 1, POSITION[1], POSITION[2]]);
                actor_position
            }
            Case::CarpetWire {
                neighbor: CarpetNeighbor::Diagonal,
                ..
            } => [POSITION[0] + 1, POSITION[1] - 1, POSITION[2]],
            _ => POSITION,
        };
        if other_position != POSITION && other_position != actor_position {
            sqlx::query("INSERT INTO game_house_tiles VALUES(encode($1,'hex')::uuid,$2,$3) ON CONFLICT DO NOTHING")
                .bind(id(42).as_slice()).bind(HOUSE).bind(other_position.map(i32::to_be_bytes).concat())
                .execute(&mut *tx).await?;
        }
        let position = other_position.map(i32::to_be_bytes).concat();
        sqlx::query("INSERT INTO game_item_house_interior_locations VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,$4,2,encode($5,'hex')::uuid)")
            .bind(id(72).as_slice()).bind(id(42).as_slice()).bind(HOUSE).bind(position).bind(id(75).as_slice()).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_item_house_reclaim_provenance(item_instance_id,world_id,house_key,reclaim_subject_character_id,placement_transaction_id,provenance_revision) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,encode($4,'hex')::uuid,encode($5,'hex')::uuid,1)")
            .bind(id(72).as_slice()).bind(id(42).as_slice()).bind(HOUSE).bind(id(101).as_slice()).bind(id(75).as_slice()).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    if matches!(case, Case::Lantern { lost_ack: true, .. }) {
        lantern_lost_ack(&owner, admitted, before_ref).await?;
        assert_eq!(item(h).await?["definition_production_key"], after_key);
        assert_eq!(receipts(h).await?, 1);
        return Ok(());
    }
    if let Case::Lantern { definition, .. } = case {
        if placed {
            use oteryn_protocol_oteryn::house_rotation as wire;

            let mut rotating = admitted;
            let mut selected = admitted
                .continuity
                .selected_capabilities
                .as_slice()
                .to_vec();
            selected.push(wire::CAPABILITY_HOUSE_FURNITURE_ROTATION_V1);
            rotating.continuity.selected_capabilities =
                SelectedCapabilities::select(&offered, &selected).ok_or("House rotation offers")?;
            let before = item(h).await?;
            let target = wire::Target::Item {
                item: id(71),
                expected_revision: before["state_revision"]
                    .as_u64()
                    .ok_or("lantern revision")?,
            };
            assert_eq!(
                owner
                    .house_rotation(rotating, 2, wire::Request::Rotate(target))
                    .await,
                Some(wire::Reply::Applied(UseDisposition::NothingToUse))
            );
            assert_eq!(item(h).await?, before);
            assert_eq!(receipts(h).await?, 0);
        }
        let actor = admitted.runtime_actor.ok_or("House actor")?;
        owner
            .states
            .chat
            .admit(admitted.game_session_id, "House guest", owner.owner_now());
        let use_lantern = || {
            owner.use_event_item(
                actor,
                crate::gameplay_transport::connection::UseCommand {
                    game_session_id: admitted.game_session_id,
                    command_id: 1,
                    item_fence: admitted.item_fence,
                },
                UseIntent {
                    target: if definition {
                        UseTarget::ItemByDefinition(before_ref)
                    } else {
                        UseTarget::Item(std::num::NonZeroU64::MIN)
                    },
                    use_with: None,
                    use_with_map_item: None,
                    use_with_position: None,
                },
                (!definition).then_some(crate::gameplay_transport::item_view::ItemKey::Instance(
                    id(71),
                )),
                false,
            )
        };
        let lights = before_key == "oteryn:item.tibia.i23734";
        if lights {
            use crate::gameplay_transport::house_item_use::{
                LANTERN_WRITER_FAULT, LanternWriterFault,
            };
            let signal = std::sync::Arc::new(tokio::sync::Notify::new());
            let committed = signal.clone().notified_owned();
            LANTERN_WRITER_FAULT.scope(LanternWriterFault::PauseAfterCommit(signal), async {
                tokio::select! {
                    _ = committed => {},
                    result = use_lantern() => panic!("USE ended before its commit signal: {result:?}"),
                }
            }).await;
            assert_eq!(item(h).await?["definition_production_key"], after_key);
            assert!(owner.states.chat.drain(admitted.game_session_id).is_empty());
        }
        let mut cue_revision = {
            let runtime = owner.runtime.lock().await;
            owner
                .states
                .spell_states
                .lock()
                .await
                .sounds
                .observe(&runtime, actor, admitted.game_session_id, 0, true)
                .ok_or("House presentation")?
                .0
        };
        let fence = admitted.item_fence.ok_or("House USE fence")?;
        let generation = fence.connection_generation.get();
        for attempt in 0..2 {
            // The first request commits (or reads the lost acknowledgement).
            // The second uses the original fence after the session advances.
            if attempt == 1 {
                super::super::set_receipt_replay_generation(&h.pool, fence, generation + 1).await?;
            }
            let result = use_lantern().await.map_err(|_| "House lantern USE")?;
            if attempt == 1 {
                super::super::set_receipt_replay_generation(&h.pool, fence, generation).await?;
            }
            assert_eq!(
                result.map(|result| result.disposition),
                Some(UseDisposition::Committed),
                "{case:?}"
            );
            let lines = owner.states.chat.drain(admitted.game_session_id);
            let (revision, cues) = {
                let runtime = owner.runtime.lock().await;
                owner
                    .states
                    .spell_states
                    .lock()
                    .await
                    .sounds
                    .observe(
                        &runtime,
                        actor,
                        admitted.game_session_id,
                        cue_revision,
                        true,
                    )
                    .ok_or("House presentation")?
            };
            cue_revision = revision;
            if lights && attempt == 0 {
                assert!(
                    matches!(lines.as_slice(), [oteryn_protocol_oteryn::chat::ChatLine::Private { speaker_name, text }] if speaker_name == "Game" && text.starts_with("The lantern"))
                );
                assert_eq!(cues.len(), 1);
                assert!(matches!(
                    cues[0].kind,
                    oteryn_protocol_oteryn::presentation::PresentationEventKind::MagicEffect {
                        effect_id: 38,
                        ..
                    }
                ));
            } else {
                assert!(lines.is_empty());
                assert!(cues.is_empty());
            }
        }
        assert_eq!(item(h).await?["definition_production_key"], after_key);
        if equipped {
            let slot: i16 = sqlx::query_scalar("SELECT slot FROM game_character_equipment_slots WHERE item_instance_id=encode($1,'hex')::uuid AND character_id=encode($2,'hex')::uuid")
                .bind(id(71).as_slice()).bind(id(41).as_slice()).fetch_one(&h.pool).await?;
            assert_eq!(slot, 10);
        }
        assert_eq!(receipts(h).await?, 1);
        return Ok(());
    }
    if case == Case::Foreign {
        // Observe the real current handle, then move its historical fixture to a
        // distinct Character before sending USE. A visible handle is no custody grant.
        let (_, refused, _, deltas) = exchange(
            &owner,
            admitted,
            1,
            &body,
            HouseExchange {
                current: Some(before_ref),
                after: None,
                nested: None,
                foreign_after_snapshot: Some(h),
            },
        )
        .await?;
        assert_eq!(refused, UseDisposition::StaleState);
        assert_eq!(deltas, 0);
        assert_eq!(item(h).await?, before);
        assert_eq!(receipts(h).await?, 0);
        let other: Vec<u8> = sqlx::query_scalar("SELECT uuid_send(character_id) FROM game_item_container_entries WHERE item_instance_id=encode($1,'hex')::uuid")
            .bind(id(71).as_slice()).fetch_one(&h.pool).await?;
        assert_eq!(other, id(101));
        eprintln!(
            "W19 POSTGRES_CASE_COMPLETED house_balloon outside_house_and_changed_character_custody_refuse"
        );
        return Ok(());
    }
    if case == Case::TimedNearExpiry {
        return super::timed::near_expiry_scenario(&owner, h, admitted).await;
    }
    if case == Case::TimedWrap {
        return super::timed::wrap_scenario(&owner, h, admitted).await;
    }
    if case == Case::TimedRotation {
        return super::timed::scenario(&owner, h, admitted).await;
    }
    if case == Case::StaticAqueduct {
        return super::super::house_base_decorations::aqueduct_scenario(&owner, h, admitted).await;
    }
    let new_replay_owner = || -> TestResult<_> {
        let mut owner = deps.owner(h, &authority);
        owner.movement_cells = (&cells).into();
        owner.evidence = &evidence.evidence;
        owner.active_generation = Some(active);
        owner.required_capabilities = crate::gameplay_transport::world_required_capabilities::BoundRequiredCapabilities::for_channel_boot(
            required, crate::foundation::RuntimeScopeRefV1::channel(deps.admitted.world_id, deps.admitted.channel_id), 1, "policy-1", offers,
        ).map_err(debug)?;
        Ok(owner)
    };
    if replay_decoration {
        return family_replay::use_and_replay(h, &owner, new_replay_owner()?, admitted, case).await;
    }
    if let Case::BedKit(kit) = case {
        return super::super::house_base_decorations::bed_scenario(&owner, h, admitted, kit).await;
    }
    if let Case::ResidentEquip(Some(fault)) = case {
        return super::super::house_resident_reads_fixtures::recover_equipment_move(
            h, &owner, admitted, before_ref, fault,
        )
        .await;
    }
    if let Case::ContainerMove(fault, check) = case {
        return super::container::wire_move(
            &owner, h, admitted, before_ref, inner_ref, fault, check,
        )
        .await;
    }
    if let Case::Floor { owner: owned } = case {
        return super::floor::scenario(&owner, h, admitted, owned).await;
    }
    if case == Case::ContainerCapacity {
        return super::container::capacity_scenario(&owner, h, admitted).await;
    }
    if let Case::ContainerAccess(_, expected) = case {
        return super::container::access_scenario(&owner, h, admitted, before_ref, expected).await;
    }
    if case == Case::Container {
        return super::container::scenario(&owner, h, admitted).await;
    }
    if matches!(
        case,
        Case::NativeNoop(_) | Case::Decoration(2358 | 2453 | 32473 | 34278, _)
    ) {
        return super::rotation::scenario(&owner, h, admitted, case, &before).await;
    }
    if let Case::CarpetWire { result, .. } = case {
        return super::decorations::carpet_wire(
            &owner,
            h,
            admitted,
            (before_ref, after_ref),
            &body,
            result,
        )
        .await;
    }
    if matches!(
        case,
        Case::Decoration(_, _) | Case::NativeNoop(_) | Case::CarpetTile { .. }
    ) {
        return super::decorations::scenario(&owner, h, admitted, case, &body, &before).await;
    }
    if case == Case::StaticWindow {
        return super::super::house_base_decorations::window_scenario(&owner, h, admitted).await;
    }
    let original_custody = custody(h).await?;
    if case == Case::Nested {
        assert_house_equipment_observation(&owner, admitted).await?;
    }
    let nested = (case == Case::Nested).then_some(inner_ref);
    let command = if nested.is_some() { 2 } else { 1 };
    let (next, result, original, delta_count) = exchange(
        &owner,
        admitted,
        command,
        &body,
        HouseExchange {
            current: Some(before_ref),
            after: Some(after_ref),
            nested,
            foreign_after_snapshot: None,
        },
    )
    .await?;
    admitted = next;
    assert_eq!(result, UseDisposition::Committed);
    assert_eq!(delta_count, 1);
    let mut after = before.clone();
    after["definition_production_key"] = AFTER.into();
    after["state_revision"] = serde_json::json!(2);
    let stored = item(h).await?;
    after["last_transaction_id"] = stored["last_transaction_id"].clone();
    assert_eq!(
        stored, after,
        "exact instance/quantity/minted lineage is retained"
    );
    assert_eq!(
        custody(h).await?,
        original_custody,
        "the actual carried/House placement and reclaim provenance are retained"
    );
    assert_eq!(receipts(h).await?, 1);
    let at = if placed { POSITION } else { actor_position };
    let mut expected = oteryn_gameplay_items::novelty_items::plan_ground(
        native,
        &crate::durability::item_mint::TypedDefinitionRef {
            family: "Item".into(),
            production_key: BEFORE.into(),
            revision_ref: "definition-r1".into(),
        },
        *admitted.game_session_id.as_bytes(),
        command,
        id(71),
        oteryn_gameplay_items::novelty_items::GroundEffect {
            x: at[0],
            y: at[1],
            floor: i16::try_from(at[2])?,
        },
        true,
    )
    .ok_or("source House balloon plan")?;
    expected.effects["house_after"] =
        serde_json::json!({"key": AFTER, "revision": "definition-r1"});
    let retained: Value = sqlx::query_scalar(
        "SELECT effects FROM game_item_consume_transform_records WHERE source_kind=5",
    )
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(
        retained, expected.effects,
        "exact donor cues remain durable while presentation is unavailable"
    );
    assert_eq!(sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_item_audit_outbox a JOIN game_item_consume_transform_records r USING(transaction_id) WHERE r.source_kind=5")
        .fetch_one(&h.pool).await?, 1);

    // Recreate the command directory; the historical raw wire bytes contain a
    // now-obsolete handle and must replay the receipt before resolving it.
    drop(owner);
    let owner = new_replay_owner()?;
    admitted.continuity.next_command_id = 1;
    // For a nested source, OPEN1 is executed again before the original USE2.
    // The fresh directory never invents a high-water mark or a retained result.
    let (next, result, replay, delta_count) = exchange(
        &owner,
        admitted,
        command,
        &original,
        HouseExchange {
            current: None,
            after: None,
            nested,
            foreign_after_snapshot: None,
        },
    )
    .await?;
    admitted = next;
    assert_eq!(result, UseDisposition::Committed);
    assert_eq!(replay, original);
    assert_eq!(
        delta_count, 0,
        "replay neither transforms again nor publishes a second mutation"
    );
    assert_eq!(item(h).await?, after);
    assert_eq!(custody(h).await?, original_custody);
    assert_eq!(receipts(h).await?, 1);
    let reverse = if nested.is_some() { 4 } else { 2 };
    let (_, result, _, deltas) = exchange(
        &owner,
        admitted,
        reverse,
        &body,
        HouseExchange {
            current: Some(after_ref),
            after: Some(before_ref),
            nested,
            foreign_after_snapshot: None,
        },
    )
    .await?;
    assert_eq!(result, UseDisposition::Committed);
    assert_eq!(deltas, 1);
    assert_eq!(item(h).await?["definition_production_key"], BEFORE);
    assert_eq!(item(h).await?["state_revision"], 3);
    assert_eq!(custody(h).await?, original_custody);
    assert_eq!(receipts(h).await?, 2);
    {
        let runtime = owner.runtime.lock().await;
        let mut states = owner.states.spell_states.lock().await;
        if let Some(publisher) = states.presentations.as_mut() {
            assert!(
                publisher
                    .take_for_current_publisher(&runtime)
                    .map_err(debug)?
                    .is_empty(),
                "ANSWER A: House balloon cues are retained, never enqueued without a client consumer"
            );
        }
    }
    eprintln!(
        "W19 POSTGRES_CASE_COMPLETED house_balloon case={case:?} exact_custody_replay_and_reverse"
    );
    Ok(())
}

// A named House retains its Channel carrier actor ref. Capability 12 must
// nevertheless observe that actor through the actual House equipment owner.
async fn assert_house_equipment_observation(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    let actor = admitted.runtime_actor.ok_or("House equipment actor")?;
    let fence = admitted
        .item_fence
        .ok_or("House equipment admitted fence")?;
    assert!(
        matches!(
            actor.runtime_scope(),
            crate::foundation::RuntimeScopeRefV1::Channel { .. }
        ),
        "the real House handoff retains its Channel carrier actor ref"
    );
    {
        let runtime = owner.runtime.lock().await;
        let house = runtime
            .house_actor_state(actor, admitted.game_session_id)
            .map_err(debug)?;
        assert!(
            matches!(
                house.scope,
                crate::foundation::RuntimeScopeRefV1::Instance { .. }
            ),
            "the actual House resident has an independent named-House scope"
        );
        assert_eq!(house.scope, fence.runtime_scope);
        assert_eq!(house.generation, fence.scope_ownership_generation);
        assert_eq!(
            house.lease.character_id().as_bytes(),
            fence.character_id.as_bytes()
        );
        assert_eq!(house.lease.generation(), fence.character_lease_generation);
    }
    let projected = owner
        .observe_character_equipment(actor, admitted.game_session_id)
        .await
        .ok_or("House equipment projection under the actual resident is unavailable")?;
    assert!(projected.is_empty(), "the valid fixture has no worn items");
    Ok(())
}

async fn lantern_lost_ack(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    lantern: std::num::NonZeroU32,
) -> TestResult {
    use crate::foundation::{CommandId, CommandRef};
    use crate::gameplay_transport::house_item_use::{
        LANTERN_WRITER_FAULT, LanternWriterFault,
    };
    use crate::gameplay_transport::session_ingress::UseReceipt;
    use crate::gameplay_transport::tcp_tls::{read_frame, write_frame};
    use oteryn_protocol_oteryn::world_object::COMMAND_TYPE_USE_INTENT;

    let wire = encode_item_use_intent(&UseIntent {
        target: UseTarget::ItemByDefinition(lantern),
        use_with: None,
        use_with_map_item: None,
        use_with_position: None,
    }).map_err(debug)?;
    let command_id = admitted.continuity.next_command_id;
    let frame = encode_client_command(admitted.continuity.connection_generation, &ClientCommandValue {
        command_id,
        command_type: COMMAND_TYPE_USE_INTENT,
        payload: &wire,
    }).map_err(debug)?;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async move {
        LANTERN_WRITER_FAULT
            .scope(
                LanternWriterFault::LostAcknowledgement,
                serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS),
            )
            .await
    };
    let reading = async {
        loop {
            let frame = read_frame(&mut client).await?;
            if decode_wire_envelope(&frame).map_err(debug)?.message_type() == MessageType::SnapshotCommit {
                break;
            }
        }
        write_frame(&mut client, &frame).await?;
        loop {
            match read_frame(&mut client).await {
                Ok(frame) => {
                    let envelope = decode_wire_envelope(&frame).map_err(debug)?;
                    assert_ne!(
                        envelope.message_type(), MessageType::CommandResult,
                        "a House USE whose COMMIT acknowledgement was lost must await recovery"
                    );
                }
                Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => return Ok::<_, Box<dyn std::error::Error>>(()),
                Err(error) => return Err(error.into()),
            }
        }
    };
    let (end, result) = tokio::time::timeout(std::time::Duration::from_secs(12), async {
        tokio::join!(serving, reading)
    }).await?;
    result?;
    let ConnectionEnd::AdmittedThenDisconnected(lost) = end else {
        return Err(format!("House USE connection ended with {end:?}").into());
    };
    let reference = CommandRef::new(lost.game_session_id, CommandId::new(command_id).map_err(debug)?);
    let ingress = &owner.states.command_ingress;
    assert!(ingress.pending_reconciliation(reference));
    let (pending, original, receipt) = ingress.pending_use_receipt(lost.game_session_id, lost.item_fence)
        .flatten().ok_or("pending House USE receipt")?;
    assert_eq!(pending, reference);
    assert_eq!(original, wire);
    assert!(matches!(receipt, UseReceipt::House));
    super::super::item_mutation_receipt::fail_recovery_read(owner, &lost, reference).await?;
    owner.recover_pending_use_receipt(&lost).await.ok_or("recover House USE")?;
    assert!(ingress.original_terminalized(reference));
    Ok(())
}

pub(super) async fn item(h: &Harness) -> TestResult<Value> {
    Ok(sqlx::query_scalar("SELECT to_jsonb(i) FROM game_item_instances i WHERE item_instance_id=encode($1,'hex')::uuid")
        .bind(id(71).as_slice()).fetch_one(&h.pool).await?)
}
pub(super) async fn custody(h: &Harness) -> TestResult<Value> {
    Ok(sqlx::query_scalar("SELECT jsonb_build_object('container',(SELECT to_jsonb(e) FROM game_item_container_entries e WHERE item_instance_id=encode($1,'hex')::uuid),'nested',(SELECT to_jsonb(n) FROM game_item_nested_entries n WHERE item_instance_id=encode($1,'hex')::uuid),'equipment',(SELECT to_jsonb(s) FROM game_character_equipment_slots s WHERE item_instance_id=encode($1,'hex')::uuid),'house',(SELECT to_jsonb(h) FROM game_item_house_interior_locations h WHERE item_instance_id=encode($1,'hex')::uuid),'provenance',(SELECT to_jsonb(p) FROM game_item_house_reclaim_provenance p WHERE item_instance_id=encode($1,'hex')::uuid))")
        .bind(id(71).as_slice()).fetch_one(&h.pool).await?)
}
pub(super) async fn receipts(h: &Harness) -> TestResult<i64> {
    Ok(
        sqlx::query_scalar("SELECT count(*) FROM game_item_consume_transform_records")
            .fetch_one(&h.pool)
            .await?,
    )
}
