//! Fandom https://tibia.fandom.com/wiki/The_Spirit_Will_Get_You_Quest/Spoiler?oldid=975082
//! Mission/yes aliases use the same receipts as spirit/wills. Prepare Premium,
//! an empty backpack and the Spirit fixture's NPC room. Move between native crops.
use super::classic_quests_fixtures::{install, talk, talk_expecting};
use super::fixture::{Harness, debug, id, run};
use super::m39_bone_journey_fixtures::{carried, stage};
use super::quest_world_callbacks_fixtures::scenario::install_rooms;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::item_mint::TypedDefinitionRef;
use crate::durability::starter_grant::StarterTemplate;
use crate::foundation::{ChannelContentPin, ChannelRuntimeV1, NodeId};
use crate::gameplay_transport::connection::{FirstEntryOutcome, FreshAdmissionAuthority};
use crate::gameplay_transport::item_ref_admission::NativeItemWeights;
use crate::gameplay_transport::spell_premium_coordinator::{
    SpellPremiumCoordinator, purchase_fixture,
};
use oteryn_gameplay_quests::quest::loader::load_embedded_quest_state;
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_protocol_oteryn::{npc_service::NpcIntentDisposition, world_object::UseDisposition};
use std::sync::Arc;

#[test]
fn mission_to_wayfarer_access() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = std::time::Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "spirit_mission",
        256 << 20,
        journey,
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED spirit_mission duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

fn journey() -> TestResult {
    run(async |admin| {
        let h = Harness::create_quest_reward(admin, "spirit_mission", true).await?;
        let result = exercise(&h).await;
        h.cleanup().await?;
        result
    })
}

async fn exercise(h: &Harness) -> TestResult {
    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut deps = Dependencies::new()?;
    let world_id = deps.admitted.world_id;
    let (controller, activated) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            world_id,
            "content-1",
        )?;
    let generation = controller.active().ok_or("active generation")?;
    let native = generation.native_gameplay().ok_or("native policies")?;
    let world = super::l6_spirit_fixtures::world(native)?;
    let cells = world
        .movement_cells(activated.qualified_room().movement_cells())
        .map_err(debug)?;
    let frame = world.frame_binding_digest(world_id);
    let start = Position {
        x: world.start().x,
        y: world.start().y,
        floor: world.start().floor,
    };
    let entry = crate::content::NativeEntryStart {
        x: start.x.into(),
        y: start.y.into(),
        floor: -i16::from(start.floor),
    };
    let room = activated
        .qualified_room()
        .bundle_view(cells.clone(), frame, world.map_revision_digest(), entry)
        .ok_or("Spirit Bundle room")?;
    let pin = ChannelContentPin::from_activation(
        world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        frame,
        world.map_revision_digest(),
        (entry.x, entry.y, entry.floor),
    );
    let mut admitted = deps.admitted;
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        world_id,
        admitted.channel_id,
        NodeId::decode(&id(1)).map_err(debug)?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        2,
        pin,
    )
    .map_err(debug)?;
    runtime.use_classic_creature_deaths().map_err(debug)?;
    let reservation = runtime
        .reserve_fresh_session(admitted.game_session_id)
        .map_err(debug)?;
    deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
    runtime
        .initialize_pinned_test_position(
            deps.actor,
            super::quest_world_callbacks_fixtures::local(start),
        )
        .map_err(debug)?;
    let current =
        crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
            .current_session_at(admitted.game_session_id)
            .await?
            .0;
    runtime
        .bind_attacker_lease(
            deps.actor,
            admitted.game_session_id,
            current.current_character_lease(),
        )
        .map_err(debug)?;
    deps.runtime = tokio::sync::Mutex::new(runtime);
    let fence = crate::gameplay_transport::item_fence_of(current).ok_or("item fence")?;
    admitted.runtime_actor = Some(deps.actor);
    admitted.first_entry = FirstEntryOutcome::Positioned;
    admitted.item_fence = Some(fence);

    sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 4)")
                .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
                .bind(id(42).as_slice()).bind(id(43).as_slice())
                .bind(generation.identity().server_artifact_digest().as_slice())
                .bind(generation.identity().client_artifact_digest().as_slice())
                .bind(frame.as_slice()).execute(&h.pool).await?;
    let fresh = super::fresh_fixture::fresh::Source::new(0)?.request()?;
    h.root
        .initialize_admission_equipment(
            &authority,
            &h.node,
            &fence,
            generation.identity().server_artifact_digest(),
            fresh.operation(),
        )
        .await
        .map_err(debug)?;
    let starter = StarterTemplate {
        definition: TypedDefinitionRef {
            family: "Item".into(),
            production_key: "oteryn:item.tibia.i2854".into(),
            revision_ref: "definition-r1".into(),
        },
        ..StarterTemplate::main()
    };
    h.root
        .grant_starter_items(
            &authority,
            &h.node,
            &fence,
            &NativeItemWeights(native),
            &starter,
        )
        .await
        .map_err(debug)?;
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
    let catalogue = Arc::new(
        load_embedded_quest_state("content-1")
            .map_err(debug)?
            .catalogue()
            .clone(),
    );
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.premium_coordinator = Some(&premium);
    owner.quest_catalogue = Some(catalogue);
    owner.movement_cells = (&cells).into();
    install_rooms(&mut owner, &room, true);
    let (initial_xp, expected_xp) = expected_reward(h, &owner, &admitted).await?;
    owner.admit_progression_session(&mut admitted).await;
    deps.initialize(&owner).await;
    owner.admit_quest_session(&admitted).await;

    let callbacks = oteryn_gameplay_quests::quest::reward_callbacks::load()?;
    let finish = callbacks
        .iter()
        .find(|c| c.key == "oteryn:quest-reward/l6-spirit-confession")
        .ok_or("confession")?;
    let track = &finish.storage[0].track;
    let [npc] = install(&owner, &admitted, [finish.npc.as_str()]).await?;
    let actor = admitted.runtime_actor.ok_or("actor")?;
    let session = admitted.game_session_id;
    let relocate = super::l6_native_signs_fixtures::relocate;
    let mut selected = admitted
        .continuity
        .selected_capabilities
        .as_slice()
        .to_vec();
    selected.extend([3, 6, 25]);
    selected.sort_unstable();
    selected.dedup();
    let offered = crate::gameplay_transport::appearance_change::offer::offered(
        owner.offered_capabilities(),
        owner.appearance_available(),
    );
    admitted.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(&offered, &selected)
            .ok_or("capabilities")?;
    talk(&mut owner, &admitted, npc, 9000, "hi").await?;
    let request = talk(&mut owner, &admitted, npc, 9001, "mission").await?;
    assert!(
        request
            .iter()
            .any(|line| line.contains("Will you help me?")),
        "{request:?}"
    );
    let experience = super::rottin_rewards_fixtures::experience;
    assert_eq!(stage(h, track).await?.unwrap_or(0), 0);
    let accepted = talk(&mut owner, &admitted, npc, 9002, "yes").await?;
    assert!(accepted.iter().any(|line| line.contains("pleaze hurry")));
    assert_eq!(stage(h, track).await?, Some(1));
    talk(&mut owner, &admitted, npc, 9003, "mission").await?;
    talk_expecting(
        &mut owner,
        &admitted,
        npc,
        9004,
        "yes",
        NpcIntentDisposition::Rejected,
    )
    .await?;
    assert_eq!(stage(h, track).await?, Some(1));

    let sources = oteryn_gameplay_quests::quest::world_callbacks::load()?;
    assert_eq!(experience(h).await?, initial_xp);
    let paper = finish.present[0]
        .item
        .strip_prefix("oteryn:item.tibia.i")
        .ok_or("will")?
        .parse()?;
    // The two boxes sit above scenery. The chest sits directly on ground.
    for (index, (west, ordinal)) in [(0, 2), (1, 2), (0, 1)].into_iter().enumerate() {
        let discovery = &finish.storage[index + 1].track;
        let source = sources
            .iter()
            .find(|c| c.quest == finish.quest && c.storage.iter().any(|s| &s.track == discovery))
            .ok_or("will source")?;
        let at = source.selector.position.ok_or("source position")?;
        relocate(
            &owner,
            actor,
            session,
            Position {
                x: at.x - west,
                y: at.y + 1,
                ..at
            },
        )
        .await?;
        let used = super::classic_quest_native_fixtures::use_object(
            &mut owner,
            &mut admitted,
            at,
            ordinal,
        )
        .await?;
        assert_eq!(used, UseDisposition::Committed);
        assert_eq!(stage(h, discovery).await?, Some(1));
        assert_eq!(carried(h, paper).await?, i64::try_from(index + 1)?);
    }
    relocate(&owner, actor, session, start).await?;
    talk(&mut owner, &admitted, npc, 9010, "hi").await?;
    let prompt = talk(&mut owner, &admitted, npc, 9011, "mission").await?;
    assert!(
        prompt.iter().any(|line| line.contains("lazt willz")),
        "{prompt:?}"
    );
    let confession = talk(&mut owner, &admitted, npc, 9012, "yes").await?;
    assert!(
        confession.iter().any(|line| line.contains("PUNISHMENT?")),
        "{confession:?}"
    );
    assert_eq!(stage(h, track).await?, Some(2));
    assert_eq!(experience(h).await?, expected_xp);
    for (id, word, item) in [(9020, "cape", "old cape"), (9030, "hat", "sedge hat")] {
        talk(&mut owner, &admitted, npc, id, "bye").await?;
        talk(&mut owner, &admitted, npc, id + 1, "hi").await?;
        let offer = talk(&mut owner, &admitted, npc, id + 2, word).await?;
        assert!(offer.iter().any(|line| line.contains(item)), "{offer:?}");
    }
    talk(&mut owner, &admitted, npc, 9040, "bye").await?;
    talk(&mut owner, &admitted, npc, 9041, "hi").await?;
    talk_expecting(
        &mut owner,
        &admitted,
        npc,
        9042,
        "wills",
        NpcIntentDisposition::Rejected,
    )
    .await?;
    let receipts:i64=sqlx::query_scalar("SELECT count(*) FROM game_character_quest_receipts WHERE quest_key=$1 AND transition_key=$2")
                .bind(&finish.quest).bind(&finish.key).fetch_one(&h.pool).await?;
    assert_eq!(receipts, 1);
    assert_eq!(experience(h).await?, expected_xp);
    assert_eq!(carried(h, paper).await?, i64::from(finish.present[0].count));
    let grants: i64 =
        sqlx::query_scalar("SELECT count(*) FROM game_account_appearance_unlock_receipts")
            .fetch_one(&h.pool)
            .await?;
    assert_eq!(grants, 0);
    eprintln!(
        "POSTGRES_EXECUTED spirit_mission one confession, three retained wills, both addon offers"
    );
    Ok(())
}

async fn expected_reward(
    h: &Harness,
    owner: &super::ComposedFreshAdmission<'_, '_, '_>,
    admitted: &super::AdmittedSession,
) -> TestResult<(i64, i64)> {
    super::qengine_outfit_stories_fixtures::seed_production_progression_context(
        h,
        owner,
        admitted.game_session_id,
    )
    .await?;
    let (level, initial_xp): (i64, i64) = sqlx::query_as(
        "SELECT level,total_experience FROM game_character_progression_state WHERE character_id=encode($1,'hex')::uuid",
    ).bind(id(41).as_slice()).fetch_one(&h.pool).await?;
    assert!(level > 1);
    Ok((initial_xp, initial_xp + level * 50))
}
