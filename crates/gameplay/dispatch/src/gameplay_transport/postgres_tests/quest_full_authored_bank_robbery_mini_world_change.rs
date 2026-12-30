//! Five native robberies on one character. Only the World clock, city draw,
//! adjacent banker, walkable hideout geometry and starter backpack are prepared.
use super::fixture::{Harness, debug, id};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::content::QualifiedNativeEntryRoom;
use crate::durability::character_authority::ReconciledCharacterAuthority;
use crate::durability::world_event::bank_robbery::{self, City, Projection};
use crate::foundation::{
    ChannelRuntimeV1, CommandId, CommandRef, ExactActorRef, MovementLocalPosition, NodeId,
    RuntimeScopeRefV1, ScopeOwnershipGeneration,
};

use oteryn_gameplay_content::content::channel_content_pin::ChannelContentPin;
use oteryn_gameplay_entities::carrier::RaidSpawnOutcome;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_world::bank_robbery as projection;

use bank_robbery::BAG;

use super::npc_paid_travel_fixtures::{dispatch_talk, line, talk};
use std::time::{Duration, Instant};

#[test]
fn five_returns_earn_goldhunter() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    let start = Instant::now();
    let result = super::scenario_thread::run_async(async move |_| {
        let h = Harness::create_with_admission_seed(admin, "bankrob_journey", false, false).await?;
        eprintln!("POSTGRES_DATABASE_READY five_returns_earn_goldhunter");
        super::scenario_thread::with_fixture(h, journey).await
    });
    eprintln!(
        "POSTGRES_CASE_COMPLETED five_returns_earn_goldhunter duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

async fn journey(h: &Harness) -> TestResult {
    let index: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../content/encounters/mini-world-changes/index.json"
    ))?;
    let dialogue: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../content/npcs/bank-robbery-dialogue.json"
    ))?;
    let cities = bank_robbery::cities()?;
    let profile: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../content/npcs/bank-robbery.json"
    ))?;
    assert_eq!(profile["city_count"], cities.len());
    assert_eq!(
        profile["greetings"],
        serde_json::json!(["hi", "hello", "hail"])
    );
    assert_eq!(profile["confirmation"], "yes");
    assert_eq!(profile["interval_ms"], 3_600_000);
    assert_eq!(
        profile["payout_item"],
        crate::domain::currency::Coin::Platinum.production_key()
    );
    assert_eq!(profile["milestones"][0][0], 1);
    assert_eq!(profile["milestones"][1][0], 5);
    let scope = super::fixture::fence(1)?.runtime_scope;
    let world = scope.world_id();
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;

    let (controller, activated) =
        super::death_ml_loss_composed_fixtures::production_generation_with_source(
            world,
            "content-1",
            None,
        )?;
    let active = controller.active().ok_or("active generation")?;
    let native = active.native_gameplay().ok_or("native gameplay")?;
    activate_content(h, scope, activated.qualified_room()).await?;
    super::world_journey_day::publish(h, world, 1).await?;
    let voices = {
        use crate::content::{NpcDataCatalogue, npc_catalogue_preproduction_limits};
        use crate::gameplay_transport::npc_talk::NpcTalkBook;
        let catalogue = NpcDataCatalogue::load(
            std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../content")),
            std::ffi::OsStr::new("world"),
            npc_catalogue_preproduction_limits(),
        )
        .map_err(debug)?;
        let model = catalogue.service_model_for_project().map_err(debug)?;
        let mut talk = NpcTalkBook::from_model(&model);
        talk.bind_source_voices(&catalogue, &model, |text| {
            crate::chat::ChatText::parse(text)
                .ok()
                .map(|text| text.as_str().to_owned())
        })
        .map_err(debug)?;
        talk
    };
    let fresh = prepare_current_session(h).await?;
    let generation = ScopeOwnershipGeneration::new(1).map_err(debug)?;
    let mut credits = 0u64;
    let mut previous_bodies = 0usize;
    for (i, city) in cities.iter().enumerate() {
        for banker in index["bank_robbery"]["cities"][i]["bankers"]
            .as_array()
            .ok_or("bankers")?
        {
            let banker = banker.as_str().ok_or("banker key")?;
            let epoch = credits + 1;
            if credits != 0 {
                super::world_journey_day::publish(h, world, epoch).await?;
            }
            let base = 100 * epoch;
            let mut deps = Dependencies::new()?;
            let mut origin = at(city.cell);
            origin.x -= 2;
            let scene = scene(scope, city, origin, native)?;
            let cells = scene
                .movement_cells(activated.qualified_room().movement_cells())
                .map_err(debug)?;
            let room = super::rust_lottery_fixtures::bundle_action_room(
                activated.qualified_room(),
                &scene,
                world,
                &cells,
            )?;
            let digest = active.identity().server_artifact_digest();
            let pin = ChannelContentPin::from_activation(
                world,
                1,
                digest,
                active.identity().client_artifact_digest(),
                room.frame_binding().digest(),
                room.map_revision_digest(),
                (origin.x, origin.y, origin.floor),
            );
            let mut runtime = ChannelRuntimeV1::from_committed_assignment(
                world,
                deps.admitted.channel_id,
                NodeId::decode(&id(1)).map_err(debug)?,
                1,
                1,
                1,
                "runtime-scope-assignment:1",
                64,
                pin,
            )
            .map_err(debug)?;
            runtime.use_classic_creature_deaths().map_err(debug)?;
            let reservation = runtime
                .reserve_fresh_session(deps.admitted.game_session_id)
                .map_err(debug)?;
            deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
            runtime
                .initialize_pinned_test_position(deps.actor, origin)
                .map_err(debug)?;
            native
                .install_companion_policies(&mut runtime)
                .map_err(debug)?;
            deps.combat_room = Some(room);
            deps.runtime = tokio::sync::Mutex::new(runtime);

            deps.admitted.runtime_actor = Some(deps.actor);
            let session = deps.admitted.game_session_id;
            let mut owner = deps.owner(h, &authority);
            owner.active_generation = Some(active);
            owner.movement_cells = (&cells).into();
            owner.reset_epoch = epoch;
            let fence = owner
                .current_quest_fence(session)
                .await
                .map_err(|()| "fence")?
                .ok_or("current fence")?;
            let [npc] =
                super::classic_quests_fixtures::install(&owner, &deps.admitted, [banker]).await?;
            let starter = crate::durability::starter_grant::StarterTemplate {
                definition: definition("oteryn:item.tibia.i2854"),
                ..crate::durability::starter_grant::StarterTemplate::main()
            };
            let sites = projection::loaded(&cells)?;
            if credits == 0 {
                h.root
                    .initialize_admission_equipment(
                        &authority,
                        &h.node,
                        &fence.item_fence(),
                        digest,
                        fresh.operation(),
                    )
                    .await
                    .map_err(debug)?;
                let weights =
                    crate::gameplay_transport::item_ref_admission::NativeItemWeights(native);
                h.root
                    .grant_starter_items(
                        &authority,
                        &h.node,
                        &fence.item_fence(),
                        &weights,
                        &starter,
                    )
                    .await
                    .map_err(debug)?;

                assert!(
                    h.root
                        .poll_bank_robbery(&authority, &h.node, scope, generation, epoch, sites)
                        .await?
                        .is_none()
                );
                // Advance only the boot clock. Subsequent save fixtures inherit this boot basis.
                sqlx::query("UPDATE game_bank_robbery_occurrences SET boot_ms=boot_ms-3600000 WHERE reset_epoch=1")
              .execute(&h.pool).await?;
            }
            deps.initialize(&owner).await;
            let selected = bank_robbery::with_test_roll(
                city.key.as_str(),
                h.root
                    .poll_bank_robbery(&authority, &h.node, scope, generation, epoch, sites),
            )
            .await?
            .ok_or("city occurrence")?;
            assert_eq!(selected.city.key, city.key);
            let announced = async |visible: bool| -> TestResult {
                let board = h
                    .root
                    .world_board_announcements(&authority, &h.node, fence.item_fence(), epoch)
                    .await
                    .map_err(debug)?;
                assert_eq!(board.iter().any(|s| s == bank_robbery::BOARD_LINE), visible);
                let cries = h
                    .root
                    .towncryer_announcements(&authority, &h.node, scope, generation, epoch)
                    .await?;
                assert_eq!(cries.contains(&bank_robbery::TOWNCRYER_LINE), visible);
                Ok(())
            };
            announced(true).await?;
            let mut cycle = {
                let runtime = owner.runtime.lock().await;
                crate::gameplay_transport::npc_voice::NpcVoiceCycle::new(&runtime, &voices)
            };
            let alarm = match banker {
                "oteryn:npc.naji" => Some(("Naji", "Those filthy bank robbers!")),
                "oteryn:npc.rokyn" => Some(("Rokyn", "Those lousy treehuggers! By Durin's beard!")),
                "oteryn:npc.eva" => Some(("Eva", "HELP! HELP! We've been robbed!!")),
                "oteryn:npc.finarfin" => Some(("Finarfin", "Oh no! We have been robbed!")),
                "oteryn:npc.suzy" => None,
                _ => return Err("unexpected banker".into()),
            };

            owner.clock_origin -= Duration::from_secs(2);
            let replies = &dialogue[&city.key];
            let clue = &replies["clue"];
            let hi = talk(&owner, &deps, npc, base + 1, "hi").await?;
            assert_eq!(line(&hi), clue.as_str().ok_or("city clue")?);
            let closed = talk(&owner, &deps, npc, base + 2, "balance").await?;
            assert_eq!(line(&closed), line(&hi));
            owner.clock_origin -= Duration::from_secs(2);
            let premature = talk(&owner, &deps, npc, base + 3, "yes").await?;
            assert!(!premature.inventory_changed);
            assert_eq!(line(&premature), line(&hi));
            assert_rewards(h, credits).await?;
            let target = {
                let mut runtime = deps.runtime.lock().await;
                // The cropped runtime is rebuilt for each hideout under the same
                // Channel generation. Keep earlier raid slots out of this spawn:
                // death receipts are keyed by scope, slot and actor generation.
                let mut reserved = Vec::new();
                for offset in 0..previous_bodies {
                    let visitor =
                        crate::foundation::GameSessionId::decode(&id(100 + u8::try_from(offset)?))
                            .map_err(debug)?;
                    reserved.push(runtime.reserve_fresh_session(visitor).map_err(debug)?);
                }
                projection::project(&mut runtime, &cells, selected).map_err(debug)?;
                projection::project(&mut runtime, &cells, selected).map_err(debug)?;
                previous_bodies += runtime
                    .raid_creatures(selected.firing_id)
                    .map_err(debug)?
                    .len();
                for slot in reserved {
                    runtime
                        .rollback_definitely_uncommitted(slot)
                        .map_err(debug)?;
                }
                assert_cohort(&runtime, selected)?
            };

            check_cries(&owner, &mut cycle, session, alarm, 0).await;
            let mut admitted = deps.admitted;
            owner.admit_progression_session(&mut admitted).await;
            assert!(owner.progression_binding(session).is_some());
            super::engworldchg_journals_fixtures::kill_actor(&owner, &admitted, target, base + 4)
                .await?;
            let mints: Vec<Vec<u8>> = sqlx::query_scalar(
                "SELECT uuid_send(b.item_instance_id) FROM game_bank_robbery_bags b
         JOIN game_bank_robbery_occurrences o USING (world_id,reset_epoch)
         JOIN game_item_instances i USING (item_instance_id)
         JOIN game_item_corpse_container_entries e USING (item_instance_id)
         JOIN game_item_mint_receipts r ON r.item_instance_id=e.parent_item_instance_id
         WHERE o.firing_id=encode($1,'hex')::uuid AND o.state=2
           AND i.definition_production_key=$2 AND i.quantity=1
           AND r.corpse_top_damage_character_id=encode($3,'hex')::uuid ORDER BY b.ordinal LIMIT 3",
            )
            .bind(selected.firing_id.as_slice())
            .bind(BAG)
            .bind(fence.character_id.as_bytes().as_slice())
            .fetch_all(&h.pool)
            .await?;

            assert_eq!(mints.len(), 1);
            let item = mints[0].as_slice().try_into().map_err(|_| "bag UUID")?;
            take_bag(
                h,
                &authority,
                fence.item_fence(),
                CommandRef::new(session, CommandId::new(base + 5).map_err(debug)?),
                native,
                &starter.definition,
                item,
            )
            .await
            .map_err(|error| format!("pick up the robbery bag: {error}"))?;

            owner.clock_origin -= Duration::from_secs(2);
            let word = profile["greetings"][i % 3].as_str().ok_or("greeting")?;
            let prompt = talk(&owner, &deps, npc, base + 6, word).await?;
            assert_eq!(line(&prompt), replies["recognition"]);
            let paid = talk(&owner, &deps, npc, base + 7, "YeS").await?;
            assert!(paid.inventory_changed, "{}", line(&paid));
            assert_eq!(line(&paid), replies["paid"]);
            let state: (i16, i16) = sqlx::query_as(
                "SELECT o.state, i.lifecycle FROM game_bank_robbery_bags b
          JOIN game_bank_robbery_occurrences o USING(world_id,reset_epoch)
          JOIN game_item_instances i USING(item_instance_id) WHERE b.item_instance_id=encode($1,'hex')::uuid",
            )
            .bind(item.as_slice())
            .fetch_one(&h.pool)
            .await?;
            assert_eq!(state, (3, 2));
            announced(false).await?;
            check_cries(&owner, &mut cycle, session, alarm, 900).await;
            credits += 1;
            assert_rewards(h, credits).await?;
            owner.clock_origin -= Duration::from_secs(2);
            let replay = dispatch_talk(&owner, &deps, npc, base + 8, "yes").await?;
            assert!(!replay.inventory_changed);
            let reopened = talk(&owner, &deps, npc, base + 9, "hi").await?;
            assert_eq!(line(&reopened), replies["reopened"]);
            owner.clock_origin -= Duration::from_secs(2);
            let open = talk(&owner, &deps, npc, base + 10, "balance").await?;
            assert!(line(&open).contains("account balance"), "{}", line(&open));
            assert_rewards(h, credits).await?;
            eprintln!("credited return {epoch} via {banker}");
        }
    }
    assert_eq!(credits, 5);
    Ok(())
}

async fn assert_rewards(h: &Harness, count: u64) -> TestResult {
    let rows: Vec<(i64, String, i64)> = sqlx::query_as(
        "SELECT b.return_count, i.definition_production_key, r.quantity
         FROM game_bank_robbery_returns b
         LEFT JOIN game_reward_claim_mint_receipts r USING(game_session_id,command_id)
         LEFT JOIN game_item_instances i ON i.item_instance_id=r.item_instance_id
         ORDER BY b.return_count LIMIT 6",
    )
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(rows.len(), usize::try_from(count)?);
    for (expected, (credit, key, quantity)) in (1..).zip(rows) {
        assert_eq!(credit, expected);
        assert_eq!(
            key,
            crate::domain::currency::Coin::Platinum.production_key()
        );
        assert_eq!(quantity, 10);
    }
    let achievements: Vec<String> = sqlx::query_scalar(
        "SELECT achievement_key FROM game_account_achievements ORDER BY achievement_key LIMIT 3",
    )
    .fetch_all(&h.pool)
    .await?;
    let honest = "oteryn:achievement/honest_finder";
    let hunter = "oteryn:achievement/goldhunter";
    assert_eq!(
        achievements,
        match count {
            0 => vec![],
            5 => vec![hunter, honest],
            _ => vec![honest],
        }
    );
    Ok(())
}

fn definition(key: &str) -> crate::durability::item_mint::TypedDefinitionRef {
    crate::durability::item_mint::TypedDefinitionRef {
        family: "Item".into(),
        production_key: key.into(),
        revision_ref: "definition-r1".into(),
    }
}

fn at([x, y, z]: [u16; 3]) -> MovementLocalPosition {
    MovementLocalPosition {
        x: i32::from(x),
        y: i32::from(y),
        floor: z as i16,
    }
}

fn scene(
    scope: RuntimeScopeRefV1,
    city: &City,
    origin: MovementLocalPosition,
    native: &crate::content::native_gameplay::NativeGameplayState,
) -> TestResult<crate::map::boot::BundleWorld> {
    use oteryn_world_bundle::{bundle, sector};
    let (bytes, mut pins) = crate::map::boot::tests::bundle();
    let mut manifest = bundle::read(&bytes)?.manifest;
    // Native grass makes both movement and sight readable at the raid cells.
    manifest.palette[0].key = "oteryn:terrain.tibia.i4526".into();
    let floor = i8::try_from(-origin.floor)?;
    let x = u16::try_from(origin.x)?;
    let y = u16::try_from(origin.y)?;
    manifest.world = bundle::Extent {
        min_x: x - 1,
        max_x: city.cell[0] + 3,
        min_y: y - 2,
        max_y: y + 3,
        floors: vec![floor],
    };
    let mut by_sector = std::collections::BTreeMap::<_, Vec<_>>::new();
    for ty in manifest.world.min_y..manifest.world.max_y {
        for tx in manifest.world.min_x..manifest.world.max_x {
            by_sector
                .entry((ty / 32, tx / 32))
                .or_default()
                .push(sector::Tile {
                    x: tx,
                    y: ty,
                    flags: 0,
                    house: 0,
                    zones: vec![],
                    items: std::iter::once(0)
                        .map(|palette| sector::Item {
                            palette,
                            depth: 0,
                            attrs: Default::default(),
                        })
                        .collect(),
                });
        }
    }
    let sectors: Vec<_> = by_sector
        .into_iter()
        .map(|((sy, sx), tiles)| bundle::Sector {
            floor,
            sx,
            sy,
            tiles,
        })
        .collect();
    let bytes = oteryn_world_bundle::writer::write(&manifest, &sectors, &Default::default())?;
    pins.digest = bundle::read(&bytes)?.digest;
    let map_revision = crate::map::overlay::map_revision(&crate::map::load(&bytes, &pins)?);
    Ok(crate::map::boot::check(
        bytes,
        crate::map::boot::BootPins {
            map_revision,
            bundle: pins,
            start: crate::map::overlay::TilePos { x, y, floor },
        },
    )?
    .boot(
        scope.world_id(),
        scope.channel_id().ok_or("channel")?,
        |key| {
            crate::map::boot::tests::items(key)
                .or_else(|| crate::map::boot::native_item_definition(Some(native), key))
        },
    )?)
}

fn assert_cohort(runtime: &ChannelRuntimeV1, selected: Projection) -> TestResult<ExactActorRef> {
    let city = selected.city;
    let specs = std::iter::once((city.robber.as_str(), city.cell)).chain(
        city.escort.iter().flat_map(|escort| {
            escort
                .cells
                .iter()
                .copied()
                .map(|cell| (escort.creature.as_str(), cell))
        }),
    );
    let bodies = runtime.raid_creatures(selected.firing_id).map_err(debug)?;
    assert_eq!(bodies.len(), if city.escort.is_some() { 5 } else { 1 });
    let mut robber = None;
    for (status, (key, cell)) in bodies.into_iter().zip(specs) {
        let RaidSpawnOutcome::Placed(actor) = status.outcome else {
            return Err("unplaced robber cohort".into());
        };
        assert!(status.alive);
        let body = runtime.companion_snapshot(actor).map_err(debug)?;
        assert_eq!(body.position, at(cell));
        assert_eq!(body.state.policy.definition_key, key);
        if status.boss {
            robber = Some(actor);
        }
    }
    robber.ok_or_else(|| "robber missing from projected cohort".into())
}

async fn activate_content(
    h: &Harness,
    scope: RuntimeScopeRefV1,
    room: &QualifiedNativeEntryRoom,
) -> TestResult {
    let world = scope.world_id();
    let channel = scope.channel_id().ok_or("channel")?;
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(world.as_bytes().as_slice()).bind(channel.as_bytes().as_slice()).execute(&h.pool).await?;
    let server = room.compiled().server_digest();
    let client = room.compiled().client_digest();
    let frame = room.frame_binding().digest();
    assert!(
        h.root
            .record_content_activation(
                &crate::durability::content_activation::ContentActivationRequest {
                    world_id: world,
                    channel_id: channel,
                    activation_sequence: 1,
                    previous_sequence: None,
                    server_artifact_digest: server,
                    client_artifact_digest: client,
                    frame_binding_digest: frame,
                }
            )
            .await?
    );
    Ok(())
}

#[allow(
    clippy::too_many_arguments,
    reason = "current-session custody bindings are explicit"
)]
async fn take_bag(
    h: &Harness,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    fence: crate::durability::item_transfer::CurrentCharacterItemFence,
    command: CommandRef,
    native: &crate::content::native_gameplay::NativeGameplayState,
    backpack: &crate::durability::item_mint::TypedDefinitionRef,
    item: [u8; 16],
) -> TestResult {
    use crate::durability::item_transfer::{
        ItemTransferDestination, ItemTransferOutcome, ItemTransferRequest,
    };
    use crate::gameplay_transport::item_ref_admission::{NativeItemWeights, generation_item_facts};
    let weights = NativeItemWeights(native);
    let request = ItemTransferRequest {
        weight_generation_digest: native.source_digest(),
        command,
        source_item_instance_id: item,
        destination: ItemTransferDestination::MainBackpack,
        item: generation_item_facts(native, &definition(BAG)).map_err(debug)?,
        backpack: Some(generation_item_facts(native, backpack).map_err(debug)?),
        content_revision: "content-1".into(),
        ruleset_revision: "ruleset-1".into(),
        sim_revision: "sim-1".into(),
    };
    let permit =
        crate::durability::spell_owner_commit::SpellLanePermit::of_fresh_scope(fence.runtime_scope)
            .await
            .map_err(debug)?;
    let mut candidate = h
        .root
        .freeze_item_transfer(authority, &h.node, fence, request, &weights)
        .await
        .map_err(debug)?;
    assert!(matches!(
        h.root
            .commit_item_transfer(&permit, authority, &h.node, fence, &mut candidate, &weights)
            .await
            .map_err(debug)?,
        ItemTransferOutcome::Committed(_)
    ));
    Ok(())
}

async fn check_cries(
    owner: &super::ComposedFreshAdmission<'_, '_, '_>,
    cycle: &mut crate::gameplay_transport::npc_voice::NpcVoiceCycle,
    session: crate::foundation::GameSessionId,
    alarm: Option<(&str, &str)>,
    start: u64,
) {
    use oteryn_protocol_oteryn::chat::ChatLine;
    for tick in start + 1..=start + 900 {
        owner.emit_npc_voices(cycle, tick * 1_000_000).await;
        for line in owner.states.chat.drain(session) {
            if let ChatLine::Local {
                speaker_name, text, ..
            } = line
            {
                if let Some((name, expected)) = alarm {
                    if text == expected {
                        assert_eq!(speaker_name, name);
                        assert_eq!(start, 0, "cry after recovery");
                        owner.emit_npc_voices(cycle, tick * 1_000_000).await;
                        assert!(owner.states.chat.drain(session).is_empty());
                        return;
                    }
                } else {
                    assert_ne!(text, "Those filthy bank robbers!");
                }
            }
        }
    }
    assert!(
        alarm.is_none() || start != 0,
        "missing robbery cry {alarm:?}"
    );
}
