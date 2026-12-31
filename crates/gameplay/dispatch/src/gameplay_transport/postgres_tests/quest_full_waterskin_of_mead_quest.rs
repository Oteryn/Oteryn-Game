//! Fresh Premium character, published Lurik placement and native Formorgar barrel.
//! The parent mission cannot be seeded here. Probe the inaccessible reward separately
//! by relocating the same character after the premature mission request.
use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::foundation::{ChannelContentPin, WorldId};
use crate::gameplay_transport::{
    connection::FreshAdmissionAuthority,
    spell_premium_coordinator::{SpellPremiumCoordinator, purchase_fixture},
};
use crate::map::overlay::TilePos;
use oteryn_gameplay_quests::quest::{reward_callbacks, world_callbacks::Position};
use oteryn_protocol_oteryn::{npc_service::NpcIntentDisposition, world_object::UseDisposition};

#[test]
fn lurik_and_barrel_refuse_without_ice_islands_progress() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let name = super::l6_mead_fixtures::NAME;
    let started = std::time::Instant::now();
    let result =
        super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(name, 256 << 20, || {
            run(async move |admin| {
                let h =
                    Harness::create_with_admission_seed(admin, "waterskin", true, false).await?;
                let result = scenario(&h).await;
                h.cleanup().await?;
                result
            })
        });
    eprintln!(
        "POSTGRES_CASE_COMPLETED {name} duration={:?} success={}",
        started.elapsed(),
        result.is_ok()
    );
    result
}

fn placement(key: &str) -> TestResult<Position> {
    let placements: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/world/npc-placements/placements-00500-00999.json"
    )))?;
    let npc = placements["records"]
        .as_array()
        .ok_or("NPC placements")?
        .iter()
        .map(|row| &row["declaration"])
        .find(|npc| npc["npc"] == key)
        .ok_or("Lurik placement")?;
    let coordinate = |key: &str| npc["cell"][key].as_u64().ok_or("Lurik coordinate");
    Ok(Position {
        x: coordinate("x")?.try_into()?,
        y: coordinate("y")?.try_into()?,
        floor: -i8::try_from(coordinate("floor")?)?,
    })
}

async fn scenario(h: &Harness) -> TestResult {
    let handoff = reward_callbacks::load()?
        .into_iter()
        .find(|row| row.key == "oteryn:quest-reward/waterskin-of-mead-mine-handoff")
        .ok_or("mine handoff")?;
    // Crystal lurik.lua:98-139 and nor.lua:62-68: offer, acceptance, crystal, report.
    let callbacks = reward_callbacks::load()?;
    let mut mission = None;
    for (key, before, after) in [
        ("contact-offer", None, None),
        ("contact-accept", Some(1), Some(2)),
        ("memory-crystal", Some(2), Some(3)),
    ] {
        let key = format!("oteryn:quest-reward/waterskin-of-mead-{key}");
        let row = callbacks
            .iter()
            .find(|row| row.key == key)
            .ok_or("Nor contact step")?;
        assert_eq!(row.quest, handoff.quest);
        let step = row
            .storage
            .iter()
            .find(|s| !s.preserve && s.track.ends_with("mission08"));
        assert_eq!(step.map(|s| s.maximum), before, "{key}");
        assert_eq!(step.map(|s| s.set), after, "{key}");
        mission = mission.or(step.map(|s| s.track.clone()));
    }
    assert!(mission.is_some());
    let lurik = placement(&handoff.npc)?;
    let barrel = super::quest_world_callbacks_fixtures::callback(super::l6_mead_fixtures::NAME)?;
    assert_eq!(barrel.quest, handoff.quest);
    let target = barrel.selector.position.ok_or("barrel")?;
    let quest = barrel
        .effects
        .quest_completion
        .as_ref()
        .and_then(|c| c.child_quest())
        .ok_or("side quest")?;
    let start = TilePos {
        x: lurik.x,
        y: lurik.y + 1,
        floor: lurik.floor,
    };
    let patches = [lurik, target].map(|p| (p.x - 3, p.y - 3, p.x + 3, p.y + 3, p.floor));
    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world_id = WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, activated) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            world_id,
            "content-1",
        )?;
    let generation = controller.active().ok_or("generation")?;
    let map = super::questpc8_native_slice::world_with_production_items(
        generation.native_gameplay().ok_or("native")?,
        &patches,
        &[],
        start,
    )?;
    let cells = map
        .movement_cells(activated.qualified_room().movement_cells())
        .map_err(debug)?;
    let frame = map.frame_binding_digest(world_id);
    let entry = (
        i32::from(start.x),
        i32::from(start.y),
        -i16::from(start.floor),
    );
    let room = activated
        .qualified_room()
        .bundle_view(
            cells.clone(),
            frame,
            map.map_revision_digest(),
            crate::content::NativeEntryStart {
                x: entry.0,
                y: entry.1,
                floor: entry.2,
            },
        )
        .ok_or("bundle room")?;
    let pin = ChannelContentPin::from_activation(
        world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        frame,
        map.map_revision_digest(),
        entry,
    );
    let deps = Dependencies::with_content_and_capacity(
        pin,
        crate::content::qualify_native_entry_room(world_id).map_err(debug)?,
        crate::spell::cast::v1_spell_book().map_err(debug)?,
        8,
    )?;
    let (consumer, clock, activation, _) = purchase_fixture::current(id(40));
    h.root
        .latch_premium_activation(
            &activation.activation_id,
            activation.switch_over_us,
            activation.switch_over_us + 60_000_000,
        )
        .await?;
    let premium = SpellPremiumCoordinator::new(
        consumer,
        Some(clock),
        Some(activation),
        Some(h.root.clone()),
    );
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    owner.rooms = crate::gameplay_transport::SeamRooms::new(Some(&room), Some(&room));
    owner.quest_catalogue = Some(std::sync::Arc::new(
        oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
            .map_err(debug)?
            .catalogue()
            .clone(),
    ));
    let mut admitted = deps.admitted;
    owner.premium_coordinator = Some(&premium);
    owner.admit_premium(id(40), admitted.game_session_id);
    assert!(
        owner
            .session_premium_gate(admitted.game_session_id)
            .await
            .premium_current()
    );
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice())
        .bind(generation.identity().server_artifact_digest().as_slice())
        .bind(generation.identity().client_artifact_digest().as_slice())
        .bind(frame.as_slice()).execute(&h.pool).await?;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(debug)?
        .ok_or("fence")?;
    let fresh = super::fresh_fixture::fresh::Source::new(0)?.request()?;
    h.root
        .initialize_admission_equipment(
            &authority,
            &h.node,
            &fence.item_fence(),
            generation.identity().server_artifact_digest(),
            fresh.operation(),
        )
        .await
        .map_err(debug)?;
    super::w11_journey_session::prepare(&deps, &owner, &mut admitted).await?;
    // Wire capabilities from support/classic_quest_native_fixtures.rs:903-918.
    admitted.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(
            owner.offered_capabilities(),
            &[
                4,
                6,
                11,
                oteryn_protocol_oteryn::world_spatial::CAPABILITY_PACED_MOVEMENT_V1,
                15,
                18,
                oteryn_protocol_oteryn::world_spatial::CAPABILITY_DIAGONAL_MOVEMENT_V1,
            ],
        )
        .ok_or("classic quest capabilities")?;
    let [npc] = super::classic_quests_fixtures::install_positions(
        &owner,
        &admitted,
        [&handoff.npc],
        [lurik],
    )
    .await?;
    super::classic_quests_fixtures::talk(&mut owner, &admitted, npc, 101, "hi").await?;
    let request = handoff.keywords.first().ok_or("mission keyword")?;
    let lines = super::classic_quests_fixtures::talk_expecting(
        &mut owner,
        &admitted,
        npc,
        102,
        request,
        NpcIntentDisposition::Rejected,
    )
    .await?;
    assert!(lines.is_empty(), "premature mission reply: {lines:?}");
    assert!(!lines.iter().any(|line| handoff.reply.contains(line)));
    let state = owner
        .root
        .read_character_quest_state(owner.character, fence.character_id)
        .await
        .map_err(debug)?;
    for gate in &handoff.storage {
        assert!(
            !state.tracks().contains_key(&gate.track),
            "premature grant: {}",
            gate.track
        );
    }
    super::explorer_society_journey_fixtures::relocate(
        &owner,
        &admitted,
        Position {
            y: target.y + 1,
            ..target
        },
    )
    .await?;
    // Native barrel ordinal verified in l6_mead_fixtures::world.
    for _ in 0..2 {
        assert_eq!(
            super::classic_quest_native_fixtures::use_object(&mut owner, &mut admitted, target, 2)
                .await?,
            UseDisposition::Rejected
        );
        let after = owner
            .root
            .read_character_quest_state(owner.character, fence.character_id)
            .await
            .map_err(debug)?;
        assert_eq!(after.tracks(), state.tracks());
        assert!(!after.states().contains_key(quest));
        let claims: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_reward_claim_mint_receipts WHERE claim_production_key=$1",
        )
        .bind(&barrel.key)
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(claims, 0);
        let bag = barrel.effects.item_reward.as_ref().ok_or("fur bag")?;
        let bags: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_item_instances WHERE lifecycle=1 AND definition_production_key=$1",
        )
        .bind(&bag.item)
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(bags, 0);
    }
    eprintln!("POSTGRES_ASSERTED {quest} Lurik, premature USE and repeat USE");
    Ok(())
}
