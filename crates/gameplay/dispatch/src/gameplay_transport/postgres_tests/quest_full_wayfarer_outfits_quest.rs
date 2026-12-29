//! Start after Wrath's Payback report. Prepare three discovered wills,
//! level 80, Premium and the two external quest items. NPC travel is shortened.
use super::{
    AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult,
    classic_quests_fixtures::{install, talk},
    fixture::{Harness, debug, id},
    full_world_support::journey_quest_line,
    m39_bone_journey_fixtures::stage,
    prepare_current_session,
    qengine_outfit_stories_fixtures::{earn_level, quantity, select_outfit_capabilities},
    qengine_rewards_fixtures::{counts, wire_conversation, wire_reward},
    qengine_voucher_stories_fixtures::mask,
    questpc8_authored_programmes_fixtures::{object_target, use_target},
    source_map_walk_fixtures::{Place, tile},
};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::durability::{item_mint::TypedDefinitionRef, starter_grant::StarterTemplate};
use crate::foundation::{ChannelRuntimeV1, MovementLocalPosition};
use crate::gameplay_transport::connection::{FirstEntryOutcome, FreshAdmissionAuthority};
use crate::gameplay_transport::item_ref_admission::NativeItemWeights;
use crate::gameplay_transport::quest_log::QuestLogLines;
use crate::map::overlay::TilePos;
use crate::map::view::MapFacts;
use oteryn_gameplay_quests::quest::world_callbacks::{Offering, Position};
use oteryn_gameplay_quests::quest::{
    QuestStateCatalogue,
    loader::load_embedded_quest_state,
    log::loader::load_embedded_quest_log,
    reward_callbacks::{self, RewardCallback},
    world_callbacks::{self, Callback},
};
use oteryn_protocol_oteryn::{
    npc_service::NpcIntentDisposition::{Ok as Granted, Rejected},
    world_object::UseDisposition,
};
use std::time::Instant;

fn wardrobe() -> TestResult<&'static Callback> {
    world_callbacks::embedded_callbacks()?
        .iter()
        .find(|c| c.key.ends_with("/l1-wayfarer-wardrobe"))
        .ok_or_else(|| "wardrobe".into())
}

fn reward(name: &str) -> TestResult<&'static RewardCallback> {
    let key = format!("oteryn:quest-reward/{name}");
    reward_callbacks::embedded_callbacks()?
        .iter()
        .find(|c| c.key == key)
        .ok_or_else(|| key.into())
}

#[test]
fn wayfarer_outfits_full_journey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let p = wardrobe()?.selector.position.ok_or("wardrobe position")?;
    let place = Place {
        from: tile(p.x - 2, p.y - 1, p.floor),
        to: tile(p.x + 2, p.y + 3, p.floor),
        start: tile(p.x, p.y + 1, p.floor),
    };
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "wayfarer_outfits",
        256 << 20,
        move || super::fixture::run(async |admin| scenario(admin, place).await),
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED wayfarer_outfits duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

fn local(at: TilePos) -> MovementLocalPosition {
    MovementLocalPosition {
        x: i32::from(at.x),
        y: i32::from(at.y),
        floor: -i16::from(at.floor),
    }
}

// The generic map walk uses a historical character with no appearance facts.
async fn scenario(admin: String, place: Place) -> TestResult {
    let h = Harness::create_quest_reward(admin, "wayfarer_outfits", true).await?;
    let fresh = prepare_current_session(&h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut deps = Dependencies::new()?;
    let (controller, content_pin) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            deps.admitted.world_id,
            "content-1",
        )?;
    let generation = controller.active().ok_or("native generation")?;
    let native = generation.native_gameplay().ok_or("native items")?;
    let world = super::source_world_crop::node_regions(place.from, place.to, place.start, native)?;
    let cells = world
        .movement_cells(content_pin.qualified_room().movement_cells())
        .map_err(debug)?;
    let frame = content_pin.frame_binding().digest();
    let start = local(place.start);
    let pin = ChannelContentPin::from_activation(
        deps.admitted.world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        frame,
        world.map_revision_digest(),
        (start.x, start.y, start.floor),
    );
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        deps.admitted.world_id,
        deps.admitted.channel_id,
        crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        // The player, a spare one, and the creatures that a case places.
        8,
        pin,
    )
    .map_err(debug)?;
    let reservation = runtime
        .reserve_fresh_session(deps.admitted.game_session_id)
        .map_err(debug)?;
    deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
    runtime
        .initialize_pinned_test_position(deps.actor, start)
        .map_err(debug)?;
    deps.runtime = tokio::sync::Mutex::new(runtime);
    deps.admitted.runtime_actor = Some(deps.actor);
    let mut admitted = deps.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid, encode($2,'hex')::uuid, 1, NULL, $3, $4, $5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice())
        .bind(generation.identity().server_artifact_digest().as_slice())
        .bind(generation.identity().client_artifact_digest().as_slice()).bind(frame.as_slice())
        .execute(&h.pool).await?;
    let premium = super::qengine_endgame_stories_fixtures::current_premium(&h).await?;
    let mut owner = deps.owner(&h, &authority);
    owner.premium_coordinator = Some(&premium);
    owner.admit_premium(id(40), admitted.game_session_id);
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    let state = load_embedded_quest_state("content-1").map_err(debug)?;
    let log = load_embedded_quest_log(&state)?.content;
    owner.quest_log_content = Some(QuestLogLines::new(log).ok_or("journal bounds")?);
    owner.quest_catalogue = Some(
        hand_ins(
            state.catalogue(),
            reward("wrath-city/izsh-confirm")?,
            reward("l6-spirit-confession")?,
            reward("l1-wayfarer-cape")?,
        )?
        .into(),
    );
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "quest fence")?
        .ok_or("current quest fence")?;
    deps.bind_lease(fence.item_fence()).await?;
    admitted.item_fence = Some(fence.item_fence());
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
    h.root
        .grant_starter_items(
            &authority,
            &h.node,
            &fence.item_fence(),
            &NativeItemWeights(native),
            &StarterTemplate {
                definition: TypedDefinitionRef {
                    family: "Item".into(),
                    production_key: "oteryn:item.tibia.i2854".into(),
                    revision_ref: "definition-r1".into(),
                },
                ..StarterTemplate::main()
            },
        )
        .await
        .map_err(debug)?;
    admitted.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(
            owner.offered_capabilities(),
            &[4, 6, 11, 15, 18],
        )
        .ok_or("USE capabilities")?;
    owner.admit_progression_session(&mut admitted).await;
    deps.initialize(&owner).await;
    owner.admit_quest_session(&admitted).await;
    owner
        .states
        .chat
        .admit(admitted.game_session_id, "Walker", owner.owner_now());
    let result = Box::pin(play(&mut owner, &mut admitted, &h)).await;
    drop(owner);
    drop(authority);
    drop(seal);
    h.cleanup().await?;
    result
}

async fn give(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    item: &str,
    position: Position,
    ordinal: &mut u64,
) -> TestResult {
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|_| "item fence")?
        .ok_or("fence")?;
    *ordinal += 1;
    super::quest_world_callbacks_fixtures::input_item(
        owner,
        fence.item_fence(),
        &Offering {
            position,
            item: item.into(),
            count: 1,
        },
        *ordinal,
        true,
    )
    .await
}

// As in the Order of the Stag journey, start the earlier quests at their
// hand-ins. Keep every Wayfarer track at its production initial value.
fn hand_ins(
    catalogue: &QuestStateCatalogue,
    izsh: &RewardCallback,
    spirit: &RewardCallback,
    cape: &RewardCallback,
) -> TestResult<QuestStateCatalogue> {
    let report = reward("chosen/wrath/payback-report")?;
    let mut tracks = catalogue
        .declared_tracks()
        .filter(|t| t.quest == izsh.quest || t.quest == spirit.quest || t.quest == cape.quest)
        .cloned()
        .collect::<Vec<_>>();
    for track in &mut tracks {
        if let Some(s) = report.storage.iter().find(|s| s.track == track.key) {
            track.initial = s.set;
        }
        if let Some(s) = spirit.storage.iter().find(|s| s.track == track.key) {
            track.initial = s.minimum;
        }
    }
    let mut transitions = Vec::new();
    for key in [
        &reward("wrath-city/izsh-offer")?.key,
        &izsh.key,
        &wardrobe()?.key,
        &spirit.key,
        &cape.key,
        &reward("l1-wayfarer-cape-complete")?.key,
        &reward("l1-wayfarer-hat")?.key,
        &reward("l1-wayfarer-hat-complete")?.key,
    ] {
        transitions.push(catalogue.transition(key).ok_or(key.as_str())?.clone());
    }
    Ok(
        QuestStateCatalogue::new(catalogue.content_revision(), tracks, transitions)
            .map_err(debug)?,
    )
}

async fn verify(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    h: &Harness,
    cape: &RewardCallback,
    addons: u8,
) -> TestResult {
    mask(owner, admitted, "oteryn:outfit.wayfarer", addons).await?;
    let (_, line) = journey_quest_line(owner, admitted, &cape.quest).await?;
    let line = line.ok_or("Wayfarer journal")?;
    assert_eq!(line.completed, addons == 3);
    let names = ["Wayfarer Outfit", "Cape Addon", "Sedge Hat Addon"];
    assert_eq!(line.missions.len(), 1 + addons.count_ones() as usize);
    for (mission, name) in line.missions.iter().zip(names) {
        assert_eq!(mission.name, name);
        assert!(mission.done);
    }
    eprintln!("Wayfarer journal verified for addon mask {addons}");
    let achievements: Vec<String> = sqlx::query_scalar(
        "SELECT achievement_key FROM game_account_achievements ORDER BY achievement_key LIMIT 2",
    )
    .fetch_all(&h.pool)
    .await?;
    if addons == 3 {
        assert_eq!(achievements, ["oteryn:achievement/peazzekeeper"]);
    } else {
        assert!(achievements.is_empty());
    }
    Ok(())
}

async fn play(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    let wardrobe = wardrobe()?;
    let p = wardrobe.selector.position.ok_or("wardrobe position")?;
    let at = tile(p.x, p.y, p.floor);
    let here = Position { y: p.y + 1, ..p };
    let mut given = 700;
    let map = owner.bundle_map().ok_or("map")?;
    let base = map
        .overlay
        .base()
        .tile(at.x, at.y, at.floor)
        .ok_or("wardrobe tile")?;
    let appearance = wardrobe.selector.appearance.ok_or("wardrobe appearance")?;
    let mut matches = base
        .ids()
        .iter()
        .zip(base.depths())
        .filter(|(_, depth)| **depth == 0)
        .enumerate()
        .filter_map(|(n, (id, _))| {
            let ordinal = u8::try_from(n).ok()?;
            (map.facts.base_entry(at, ordinal, *id)?.appearance_id == appearance).then_some(ordinal)
        });
    let ordinal = matches.next().ok_or("native wardrobe")?;
    assert!(matches.next().is_none());
    let target = object_target(owner, at, ordinal)?;
    let izsh = reward("wrath-city/izsh-confirm")?;
    let cape = reward("l1-wayfarer-cape")?;
    let hat = reward("l1-wayfarer-hat")?;
    select_outfit_capabilities(owner, admitted)?;
    earn_level(owner, admitted, owner.character, 80).await?;
    let spirit = reward("l6-spirit-confession")?;
    eprintln!("Wayfarer: Premium, level 80, prior quests prepared");
    let before = counts(h).await?;
    assert_eq!(
        use_target(
            owner,
            admitted,
            admitted.continuity.next_command_id,
            &target
        )
        .await?,
        UseDisposition::Rejected
    );
    assert_eq!(counts(h).await?, before);
    assert_eq!(stage(h, &wardrobe.storage[0].track).await?, None);
    let [magistrate, crone] = install(owner, admitted, [&izsh.npc, &cape.npc]).await?;
    assert_eq!(
        wire_conversation(
            owner,
            admitted,
            magistrate,
            izsh,
            false,
            vec!["hi", "mission", "yes"]
        )
        .await?
        .0,
        Granted
    );
    assert_eq!(stage(h, &izsh.storage[0].track).await?, Some(34));
    assert!(
        journey_quest_line(owner, admitted, &cape.quest)
            .await?
            .1
            .is_none()
    );
    assert_eq!(
        use_target(
            owner,
            admitted,
            admitted.continuity.next_command_id,
            &target
        )
        .await?,
        UseDisposition::Committed
    );
    for s in &wardrobe.storage {
        assert_eq!(stage(h, &s.track).await?, Some(s.set));
    }
    verify(owner, admitted, h, cape, 0).await?;
    let will = spirit.present.first().ok_or("faded wills")?;
    for _ in 0..will.count {
        give(owner, admitted, &will.item, here, &mut given).await?;
    }
    assert_eq!(
        wire_reward(owner, admitted, crone, spirit, false).await?.0,
        Granted
    );
    assert_eq!(
        stage(h, &spirit.storage[0].track).await?,
        Some(spirit.storage[0].set)
    );
    assert_eq!(quantity(h, &will.item).await?, i64::from(will.count));
    for (row, item, addons) in [
        (cape, "oteryn:item.tibia.i11701", 1),
        (hat, "oteryn:item.tibia.i11700", 3),
    ] {
        assert_eq!(row.take.len(), 1);
        assert_eq!((row.take[0].item.as_str(), row.take[0].count), (item, 1));
        give(owner, admitted, item, here, &mut given).await?;
        assert_eq!(quantity(h, item).await?, 1);
        if addons == 1 {
            let premium = owner.premium_coordinator.take();
            let refused = wire_reward(owner, admitted, crone, row, false).await?;
            owner.premium_coordinator = premium;
            assert_eq!(refused.0, Rejected);
            assert_eq!(quantity(h, item).await?, 1);
            verify(owner, admitted, h, cape, 0).await?;
        }
        assert_eq!(
            wire_reward(owner, admitted, crone, row, true).await?.0,
            Granted
        );
        assert_eq!(quantity(h, item).await?, 0);
        assert_eq!(stage(h, &row.storage[0].track).await?, Some(1));
        verify(owner, admitted, h, cape, addons).await?;
    }
    let item = &hat.take[0].item;
    give(owner, admitted, item, here, &mut given).await?;
    let before = counts(h).await?;
    // The duplicate offer is a successful conversation with a refusal line.
    // It must not reopen topic 2 or consume another hat.
    talk(owner, admitted, crone, 9900, "hi").await?;
    let refusal = talk(owner, admitted, crone, 9901, "hat").await?;
    assert!(
        refusal
            .iter()
            .any(|line| line.contains("It seems you already have this addon")),
        "{refusal:?}"
    );
    talk(owner, admitted, crone, 9902, "yes").await?;
    assert_eq!(counts(h).await?, before);
    assert_eq!(quantity(h, item).await?, 1);

    // A new command targets the post-grant revision, not a stale object.
    let mut replay = target;
    replay.expected_revision += 1;
    let next = admitted.continuity.next_command_id;
    assert_eq!(
        use_target(owner, admitted, next, &replay).await?,
        UseDisposition::Rejected
    );
    assert_eq!(counts(h).await?, before);
    assert_eq!(quantity(h, item).await?, 1);
    verify(owner, admitted, h, cape, 3).await
}
