//! The authored fixed route, with a database clock for the six timed care requests.
use super::full_world_support::*;
use oteryn_gameplay_quests::quest::carried_demand::{DEMONS_LULLABY as CARE, LULLABY_NPC};
use oteryn_protocol_oteryn::world_object::{UseDisposition, UseIntent, UseTarget};

#[test]
fn demon_s_lullaby_dispatch_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let started = std::time::Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        CARE.quest,
        256 << 20,
        || {
            run(async |admin| {
                let h = Harness::create_with_admission_seed(admin, "demon_lullaby", true, false)
                    .await?;
                let result = play(&h).await;
                h.cleanup().await?;
                result
            })
        },
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED {} duration={:?} success={}",
        CARE.quest,
        started.elapsed(),
        result.is_ok()
    );
    result
}

async fn play(h: &Harness) -> TestResult {
    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, pin) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(world, "content-1")?;
    let active = controller.active().ok_or("active generation")?;
    let place = super::npc_placement_fixtures::published(LULLABY_NPC)?.ok_or("Demon Mother")?;
    let cell = &place["cell"];
    let x = u16::try_from(cell["x"].as_u64().ok_or("x")?)?;
    let y = u16::try_from(cell["y"].as_u64().ok_or("y")?)?;
    let floor = i8::try_from(cell["floor"].as_i64().ok_or("floor")?)?;
    assert_eq!(place["direction"], "north");
    let start = oteryn_gameplay_quests::quest::world_callbacks::Position {
        x: x - 1,
        y,
        floor: -floor,
    };
    let (map, npcs) = super::annihilator_route_fixtures::source_world(
        active.native_gameplay().ok_or("native content")?,
        start,
        false,
    )?;
    let mother = npcs
        .npcs
        .iter()
        .find(|n| n.key == LULLABY_NPC)
        .ok_or("compiled Demon Mother")?;
    let [position] = mother.placements.as_slice() else {
        return Err("one Demon Mother placement".into());
    };
    assert_eq!((position.x, position.y, position.floor), (x, y, -floor));
    let cells = map
        .movement_cells(pin.qualified_room().movement_cells())
        .map_err(debug)?;
    let channel = ChannelContentPin::from_activation(
        world,
        1,
        pin.identity().server_artifact_digest(),
        pin.identity().client_artifact_digest(),
        pin.frame_binding().digest(),
        map.map_revision_digest(),
        (i32::from(start.x), i32::from(y), i16::from(floor)),
    );
    let deps = Dependencies::with_content(
        channel,
        crate::content::qualify_native_entry_room(world).map_err(debug)?,
        crate::spell::cast::v1_spell_book().map_err(debug)?,
    )?;
    let npc = {
        let mut runtime = deps.runtime.lock().await;
        runtime
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        runtime
            .place_npcs(
                &NpcPlacementTable {
                    npcs: vec![NpcPlacements {
                        key: LULLABY_NPC.into(),
                        placements: vec![NpcPlacement {
                            x,
                            y,
                            floor: -floor,
                            direction: MovementFacing::North,
                        }],
                    }],
                },
                |key| key == LULLABY_NPC,
                true,
            )
            .map_err(debug)?;
        let mother = runtime.visible_entities().npcs[0];
        EntityRef {
            identity: mother.actor.placement_identity(),
            generation: mother.generation,
        }
    };
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(active);
    owner.movement_cells = (&cells).into();
    let lowered = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
        .map_err(debug)?;
    owner.quest_catalogue = Some(Arc::new(lowered.catalogue().clone()));
    let mut admitted = deps.admitted;
    let session = admitted.game_session_id;
    let fence = super::death_ml_loss_composed_fixtures::current_fence(&owner, session)
        .await?
        .item_fence();
    deps.bind_lease(fence).await?;
    admitted.item_fence = Some(fence);
    admitted.first_entry = FirstEntryOutcome::Positioned;
    let model = NpcDataCatalogue::load(
        std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../content")),
        std::ffi::OsStr::new("world"),
        npc_catalogue_preproduction_limits(),
    )
    .map_err(debug)?
    .service_model_for_project()
    .map_err(debug)?;
    let keys = oteryn_gameplay_quests::quest::authored_bindings::native_dialogue_npcs()?;
    assert!(keys.iter().any(|key| key == LULLABY_NPC));
    owner
        .states
        .chat
        .install_npc_talk(Arc::new(NpcTalkBook::from_model_with_native_quests(
            &model,
            &keys.iter().map(String::as_str).collect::<Vec<_>>(),
        )));
    owner
        .states
        .chat
        .admit(session, "Infant caretaker", owner.owner_now());
    owner.states.chat.set_npc_service(session);
    super::qd_world_fixtures::select_talk_capabilities(
        &owner,
        &mut admitted,
        &[3, 4, 6, 11, 12, 15, 18],
    )?;
    for capability in [3, 11, 15] {
        assert!(
            admitted
                .continuity
                .selected_capabilities
                .contains(capability)
        );
    }
    deps.initialize(&owner).await;
    owner.admit_progression_session(&mut admitted).await;
    owner.admit_quest_session(&admitted).await;
    prepare(h, &pin).await?;
    journey(h, &mut owner, &mut admitted, npc).await
}

// The seasonal owner uses statement_timestamp directly. Scope a controllable clock to
// this fixture's writer connection. No demand, deadline or return is seeded or changed.
async fn prepare(h: &Harness, pin: &crate::content::NativeEntryContentPin) -> TestResult {
    sqlx::raw_sql(
        "CREATE SCHEMA care_clock;
        CREATE TABLE care_clock.instant (at timestamptz NOT NULL);
        CREATE FUNCTION care_clock.statement_timestamp() RETURNS timestamptz
        LANGUAGE SQL STABLE AS 'SELECT at FROM care_clock.instant'",
    )
    .execute(&h.pool)
    .await?;
    sqlx::query("INSERT INTO care_clock.instant SELECT make_timestamptz(extract(year FROM current_date)::int,$1,$2,12,0,0,'Europe/Berlin')")
        .bind(CARE.month).bind(CARE.starts).execute(&h.pool).await?;
    h.root
        .issue_ready_semantic_pass()
        .await?
        .run(|holder, _| {
            Box::pin(async move {
                sqlx::query("SET search_path=care_clock,pg_catalog,public")
                    .execute(&mut **holder)
                    .await?;
                Ok(())
            })
        })
        .await?;
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_world_reset_epochs(world_id,reset_epoch,target_digest,map_revision,server_digest,client_digest,frame_digest,calendar,calendar_revision,activated_at,reset_month)
            VALUES(encode($1,'hex')::uuid,1,$2,'demon-lullaby',$2,$3,$4,'TIBIA_SERVER_SAVE_BERLIN_06',1,(SELECT at FROM care_clock.instant),to_char((SELECT at FROM care_clock.instant) AT TIME ZONE 'Europe/Berlin','YYYY-MM'))")
            .bind(id(42).as_slice()).bind(pin.identity().server_artifact_digest().as_slice())
            .bind(pin.identity().client_artifact_digest().as_slice()).bind(pin.frame_binding().digest().as_slice())
            .execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_world_reset_active VALUES(encode($1,'hex')::uuid,1) ON CONFLICT(world_id) DO UPDATE SET reset_epoch=excluded.reset_epoch")
            .bind(id(42).as_slice()).execute(&mut *tx).await?;
    // A backpack and the supplies bought elsewhere. Only the NPC can issue the infant.
    let supplies = |item| {
        (0..CARE.rules.goal)
            .map(|i| CARE.demand(i))
            .filter(|d| d.item == item)
            .map(|d| i64::from(d.quantity))
            .sum::<i64>()
    };
    let [cheese, ham, drum] = CARE.demands else {
        return Err("expected the authored ration and drum route".into());
    };
    for (seed, appearance, quantity) in [
        (70, 2854, 1_i64),
        (90, cheese.item, supplies(cheese.item)),
        (92, ham.item, supplies(ham.item)),
        (94, drum.item, i64::from(drum.quantity)),
    ] {
        sqlx::query("INSERT INTO game_item_instances(item_instance_id,world_id,definition_family,definition_production_key,definition_revision_ref,quantity,lifecycle,minted_transaction_id)
                VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,'Item',$3,'definition-r1',$4,1,encode($5,'hex')::uuid)")
                .bind(id(seed).as_slice()).bind(id(42).as_slice()).bind(format!("oteryn:item.tibia.i{appearance}"))
                .bind(quantity).bind(id(seed+1).as_slice()).execute(&mut *tx).await?;
    }
    sqlx::query("INSERT INTO game_character_equipment_state(character_id,revision) VALUES(encode($1,'hex')::uuid,1)")
            .bind(id(41).as_slice()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_item_container_slots(character_id,item_instance_id,world_id,placed_transaction_id)
            VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid)")
            .bind(id(41).as_slice()).bind(id(70).as_slice()).bind(id(42).as_slice()).bind(id(72).as_slice()).execute(&mut *tx).await?;
    for (ordinal, seed) in [(1_i64, 90), (2, 92), (3, 94)] {
        sqlx::query("INSERT INTO game_item_container_entries(character_id,parent_item_instance_id,item_instance_id,world_id,placement_ordinal,placed_transaction_id)
                VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,encode($4,'hex')::uuid,$5,encode($6,'hex')::uuid)")
                .bind(id(41).as_slice()).bind(id(70).as_slice()).bind(id(seed).as_slice()).bind(id(42).as_slice())
                .bind(ordinal).bind(id(seed+1).as_slice()).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    // Every carried transform proves the active Content pin of its Channel.
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
            .bind(id(42).as_slice()).bind(id(43).as_slice())
            .bind(pin.identity().server_artifact_digest().as_slice())
            .bind(pin.identity().client_artifact_digest().as_slice())
            .bind(pin.frame_binding().digest().as_slice())
            .execute(&h.pool).await?;

    Ok(())
}

async fn talk(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    npc: EntityRef,
    topic: &str,
    reply: &str,
) -> TestResult {
    use super::qh_authored_cases_fixtures::{Turn, framed_talk_turns};
    let lines: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../content/npcs/events-dialogue.json"
    ))?;
    let turn = |words, line| Turn {
        words,
        disposition: NpcIntentDisposition::Ok,
        line,
    };
    framed_talk_turns(
        owner,
        admitted,
        Some(npc),
        true,
        &[
            turn(topic, None),
            turn(
                "yes",
                Some(lines[reply].as_str().ok_or("confirmation text")?),
            ),
        ],
    )
    .await
}

async fn use_infant(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    target: Option<u32>,
    expected: &str,
    h: &Harness,
) -> TestResult {
    use oteryn_protocol_oteryn::world_object::encode_item_use_intent;
    let index = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .and_then(|n| n.item_index())
        .ok_or("item index")?;
    let reference = |item| {
        index
            .definition_ref(
                "Item",
                &format!("oteryn:item.tibia.i{item}"),
                "definition-r1",
            )
            .ok_or("item reference")
    };
    // exchange replaces the source and target with the current snapshot handles.
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::ItemByDefinition(reference(CARE.item)?),
        use_with: None,
        use_with_map_item: None,
        use_with_position: None,
    })
    .map_err(debug)?;
    let (next, outcome, _) = super::rust_lottery_fixtures::exchange(
        owner,
        *admitted,
        admitted.continuity.next_command_id,
        &payload,
        Some(reference(CARE.item)?),
        target.map(reference).transpose()?,
    )
    .await?;
    let line:String=sqlx::query_scalar("SELECT effects->>'speech' FROM game_item_consume_transform_records WHERE game_session_id=encode($1,'hex')::uuid AND command_id=$2")
        .bind(admitted.game_session_id.as_bytes().as_slice()).bind(i64::try_from(admitted.continuity.next_command_id)?).fetch_one(&h.pool).await?;
    assert_eq!(line, expected);
    *admitted = next;
    assert_eq!(outcome, UseDisposition::Committed);
    Ok(())
}

async fn journey(
    h: &Harness,
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    npc: EntityRef,
) -> TestResult {
    use super::m39_bone_journey_fixtures::carried;
    let lines: std::collections::BTreeMap<String, String> = serde_json::from_str(include_str!(
        "../../../../../../content/quests/demons-lullaby-speech.json"
    ))?;
    let progress = || {
        sqlx::query_as::<_,(i16,bool,i64,i64)>("SELECT satisfied,returned_at IS NOT NULL,
        ready_at_ms - floor(extract(epoch FROM at)*1000)::bigint,
        attentive_until_ms - floor(extract(epoch FROM at)*1000)::bigint
        FROM game_carried_quest_demands CROSS JOIN care_clock.instant WHERE quest_key=$1 AND character_id=encode($2,'hex')::uuid")
        .bind(CARE.quest).bind(id(41).to_vec()).fetch_one(&h.pool)
    };
    assert_eq!(carried(h, CARE.item).await?, 0);
    talk(owner, admitted, npc, "challenge", "carried_demand_infant").await?;
    assert_eq!(carried(h, CARE.item).await?, 1);
    assert_eq!(progress().await?.0, 0);
    talk(
        owner,
        admitted,
        npc,
        "challenge",
        "carried_demand_care_denied",
    )
    .await?;
    talk(owner, admitted, npc, "baby", "carried_demand_return_denied").await?;
    assert_eq!(carried(h, CARE.item).await?, 1);
    let (bytes,year):(Vec<u8>,i32)=sqlx::query_as("SELECT uuid_send(item_instance_id),season FROM game_carried_quest_demands WHERE quest_key=$1")
        .bind(CARE.quest).fetch_one(&h.pool).await?;
    let infant: [u8; 16] = bytes.as_slice().try_into()?;
    for completed in 0..CARE.rules.goal {
        let demand = CARE.demand(completed);
        if completed > 0 {
            use_infant(owner, admitted, None, &lines["sleeping"], h).await?;
            let asleep = progress().await?;
            assert_eq!(asleep.2, CARE.rules.rest_ms);
            assert!(asleep.3 < 0);
            sqlx::query("UPDATE care_clock.instant SET at=at+$1*interval '1 millisecond'")
                .bind(CARE.rules.rest_ms)
                .execute(&h.pool)
                .await?;
        }
        use_infant(owner, admitted, None, demand.prompt, h).await?;
        assert_eq!(
            progress().await?,
            (i16::from(completed), false, 0, CARE.rules.attention_ms)
        );
        let before = carried(h, demand.item).await?;
        use_infant(
            owner,
            admitted,
            Some(demand.item),
            &lines[if completed + 1 == CARE.rules.goal {
                "ready"
            } else {
                "satisfied"
            }],
            h,
        )
        .await?;
        assert_eq!(
            carried(h, demand.item).await?,
            before - i64::from(demand.consumes)
        );
        let after = progress().await?;
        assert_eq!(
            (after.0, after.1, after.2),
            (i16::from(completed) + 1, false, CARE.rules.rest_ms)
        );
    }
    use_infant(owner, admitted, None, &lines["ready"], h).await?;
    let draw = oteryn_gameplay_items::reward_bag::reward_bag_bounded_draw(
        infant,
        u64::try_from(year)?,
        infant,
        1,
        u64::try_from(CARE.rewards.len())?,
    )
    .ok_or("doll draw")?;
    let doll = CARE.rewards[usize::try_from(draw)?];
    for reply in ["carried_demand_reward", "carried_demand_return_denied"] {
        talk(owner, admitted, npc, "baby", reply).await?;
        assert!(progress().await?.1);
        assert_eq!(carried(h, CARE.item).await?, 0);
        assert_eq!(carried(h, doll).await?, 1);
        assert_eq!(ledger(h).await?.backpack.len(), 2, "only the drum and doll");
        let awards: Vec<String> = sqlx::query_scalar(
            "SELECT achievement_key FROM game_account_achievements ORDER BY achievement_key",
        )
        .fetch_all(&h.pool)
        .await?;
        assert_eq!(
            awards,
            [
                "oteryn:achievement/baby_sitter",
                "oteryn:achievement/i_did_my_part"
            ]
        );
    }
    Ok(())
}
