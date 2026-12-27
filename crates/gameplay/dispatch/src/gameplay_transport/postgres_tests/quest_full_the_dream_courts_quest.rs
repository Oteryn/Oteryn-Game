//! Crystal 201189f8 myzzi.lua:67-95, vanys.lua and undal.lua:66-117 and Fandom's Dream Courts transcript.
use super::fixture::{Harness, debug, id};
use super::{
    AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult, prepare_current_session,
};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::durability::{item_mint::TypedDefinitionRef, starter_grant::StarterTemplate};
use crate::foundation::{ChannelRuntimeV1, MovementLocalPosition};
use crate::gameplay_transport::connection::{FirstEntryOutcome, FreshAdmissionAuthority};
use crate::gameplay_transport::item_ref_admission::NativeItemWeights;

use super::classic_quest_native_fixtures::{use_tool, walkable};
use super::classic_quests_fixtures::{install_positions, talk, travel};
use super::kill_reward_e2e_fixtures::scenario_thread;
use super::m39_bone_journey_fixtures::{carried, stage};
use super::qengine_rewards_fixtures::talk_outcome;
use oteryn_gameplay_quests::quest::{
    reward_callbacks,
    world_callbacks::{self, Position},
};
use oteryn_protocol_oteryn::{world_object::UseDisposition, world_spatial::StepDirection};
use std::{sync::Arc, time::Instant};

fn placement(key: &str, shard: &str) -> TestResult<Position> {
    let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(format!(
        "../../../content/world/npc-placements/placements-{shard}.json"
    ));
    let placements: serde_json::Value = serde_json::from_slice(&std::fs::read(file)?)?;
    let row = placements["records"]
        .as_array()
        .ok_or("NPC placements")?
        .iter()
        .map(|r| &r["declaration"])
        .find(|r| r["npc"] == key)
        .ok_or("NPC placement")?;
    let mut pos: Position = serde_json::from_value(row["cell"].clone())?;
    pos.floor = -pos.floor;
    Ok(pos)
}

#[test]
fn both_courts_to_unsafe_release() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let name = "dream-courts-wards";

    let result = scenario_thread::run_async_with_stack(256 << 20, async |admin: String| {
        let h =
            Harness::create_with_admission_seed(admin.clone(), "dream_courts_summer", false, false)
                .await?;
        scenario_thread::with_fixture(h, async |h| play(h, false).await).await?;
        let winter =
            Harness::create_with_admission_seed(admin, "dream_courts_winter", false, false).await?;
        scenario_thread::with_fixture(winter, async |h| play(h, true).await).await
    });
    eprintln!(
        "POSTGRES_CASE_COMPLETED {name} duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

async fn beside(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    a: &AdmittedSession,
    p: Position,
) -> TestResult<StepDirection> {
    use StepDirection::{East, North, South, West};
    for (dx, dy, direction) in [(0, 1, North), (0, -1, South), (1, 0, West), (-1, 0, East)] {
        let to = Position {
            x: p.x.checked_add_signed(dx).ok_or("x")?,
            y: p.y.checked_add_signed(dy).ok_or("y")?,
            ..p
        };
        if walkable(owner, to) {
            travel(owner, a, to).await?;
            return Ok(direction);
        }
    }
    Err(format!("no approach to {p:?}").into())
}

async fn play(h: &Harness, winter: bool) -> TestResult {
    let fresh = prepare_current_session(h).await?;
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

    let side = if winter { "winter" } else { "summer" };
    let key = format!("oteryn:quest-reward/dream-courts-join-{side}");
    let join = reward_callbacks::embedded_callbacks()?
        .iter()
        .find(|r| r.key == key)
        .ok_or("court task")?;
    assert_eq!(join.minimum_level, Some(250));
    assert!(join.requires_premium);
    let npcs: [&str; 3] = ["oteryn:npc.myzzi", &join.npc, "oteryn:npc.andrew_lyze"];
    let spots = [
        placement(npcs[0], "00500-00999")?,
        placement(npcs[1], "01000-01201")?,
        placement(npcs[2], "00000-00055")?,
    ];
    let all = world_callbacks::embedded_callbacks()?;
    let find = |suffix: &str| {
        all.iter()
            .find(|c| c.quest == join.quest && c.key.ends_with(suffix))
            .ok_or_else(|| format!("missing {suffix}"))
    };
    let portal = find(if winter { "/portal-02" } else { "/portal-04" })?;
    let entrance = portal.selector.native.as_ref().ok_or("entrance")?.position;
    let landing = portal.teleport.ok_or("Court landing")?;
    let wards = [
        "okolnir", "folda", "cormaya", "meriana", "calassa", "feyrist",
    ]
    .map(|place| find(&format!("/ward-{place}")))
    .into_iter()
    .collect::<Result<Vec<_>, _>>()?;
    let mut cells_to_keep = spots.to_vec();
    cells_to_keep.extend([entrance, landing]);
    for ward in &wards {
        cells_to_keep.push(
            ward.selector
                .native
                .as_ref()
                .ok_or("ward placement")?
                .position,
        );
    }
    // Use the same published map for each command, shortening travel between regions.
    let world = super::qc_pinned_world::crop(native, spots[0], &cells_to_keep)?;
    let cells = world
        .movement_cells(content_pin.qualified_room().movement_cells())
        .map_err(debug)?;
    let frame = content_pin.frame_binding().digest();
    let start = MovementLocalPosition {
        x: spots[0].x.into(),
        y: spots[0].y.into(),
        floor: -i16::from(spots[0].floor),
    };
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
        2,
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

    super::tutorial_vitals_fixture::publish_native_activation(h, &content_pin).await?;
    let coordinator = super::qengine_endgame_stories_fixtures::current_premium(h).await?;
    let mut owner = deps.owner(h, &authority);
    owner.premium_coordinator = Some(&coordinator);
    owner.admit_premium(id(40), admitted.game_session_id);
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    owner.quest_catalogue = Some(Arc::new(
        oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
            .map_err(debug)?
            .catalogue()
            .clone(),
    ));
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

    super::annihilator_route_fixtures::level(
        &owner,
        admitted,
        join.minimum_level.ok_or("level")?,
        61,
    )
    .await?;
    let owner = &mut owner;
    let a = &mut admitted;
    beside(owner, a, spots[0]).await?;
    let [messenger, master, andrew] = install_positions(owner, a, npcs, spots).await?;
    let main = "oteryn:quest-progress/quest/u12_00/the_dream_courts/main/questline";
    let membership =
        format!("oteryn:quest-progress/quest/u12_00/the_dream_courts/main/the_{side}_court");
    let mission = "oteryn:quest-progress/quest/u12_00/the_dream_courts/ward_stones/questline";
    talk(owner, a, messenger, 1, "hi").await?;
    talk_outcome(owner, a, messenger, 2, "yes").await?;
    assert_eq!(stage(h, main).await?, None);
    for (id, word, expected) in [
        (3, "good", "messenger"),
        (4, "help", "Lady Alivar"),
        (5, "threat", "access"),
        (6, "courts", "Tyrsung"),
        (7, "entrances", "willing"),
    ] {
        if winter && word != "entrances" {
            continue;
        }
        let lines = talk(owner, a, messenger, id, word).await?;
        assert!(
            lines.iter().any(|s| s.contains(expected)),
            "{word}: {lines:?}"
        );
        assert_eq!(stage(h, main).await?, None);
    }
    let grant = talk(owner, a, messenger, 8, "yes").await?;
    assert!(grant.iter().any(|s| s.contains("enchantment")), "{grant:?}");
    assert_eq!(stage(h, main).await?, Some(1));
    talk(owner, a, messenger, 9, "bye").await?;

    let direction = beside(owner, a, entrance).await?;
    super::questpc8_authored_programmes_fixtures::step(
        owner,
        a,
        a.continuity.next_command_id,
        direction,
    )
    .await?;
    assert_eq!(
        super::l6_paradox_native_fixtures::at(owner, a).await?,
        landing
    );
    beside(owner, a, spots[1]).await?;
    talk(owner, a, master, 10, "hi").await?;
    talk(owner, a, master, 11, "talk").await?;
    assert_eq!(carried(h, 30132).await?, 0);
    let reply = talk(owner, a, master, 12, "task").await?;
    assert!(reply.iter().any(|s| s.contains("talisman")), "{reply:?}");
    assert_eq!(stage(h, &membership).await?, Some(1));
    assert_eq!(stage(h, mission).await?, Some(1));
    assert_eq!(carried(h, 30132).await?, 1);
    talk(owner, a, master, 13, "talk").await?;
    talk_outcome(owner, a, master, 14, "task").await?;
    assert_eq!(carried(h, 30132).await?, 1);
    assert_eq!(stage(h, mission).await?, Some(1));

    talk(owner, a, master, 15, "bye").await?;
    for (i, ward) in wards.iter().enumerate() {
        let target = ward.selector.native.as_ref().ok_or("ward")?;
        beside(owner, a, target.position).await?;
        assert_eq!(
            use_tool(owner, a, 30132, target.position, target.ordinal, 0).await?,
            UseDisposition::Committed,
            "{}",
            ward.key
        );
        let flag = ward
            .storage
            .iter()
            .find(|s| s.track.ends_with("_stone"))
            .ok_or("stone flag")?;
        assert_eq!(stage(h, &flag.track).await?, Some(1));
        assert_eq!(
            stage(
                h,
                "oteryn:quest-progress/quest/u12_00/the_dream_courts/ward_stones/count"
            )
            .await?,
            Some(i64::try_from(i + 1)?)
        );
        assert_eq!(carried(h, 30132).await?, 1);
    }
    beside(owner, a, spots[2]).await?;
    for (id, word) in (30..).zip(["hi", "monument", "deep", "sarcophagus", "materials"]) {
        talk(owner, a, andrew, id, word).await?;
    }
    assert_eq!(
        stage(
            h,
            "oteryn:quest-progress/quest/u12_00/the_dream_courts/unsafe_release/questline"
        )
        .await?,
        Some(1)
    );
    // The compass and plates may be traded. No mined crystals, boss drops or progress are seeded.
    let materials = [(25746, 1), (29345, 50), (29346, 15), (29347, 5)];
    let mut ordinal = 700;
    let at = super::l6_paradox_native_fixtures::at(owner, a).await?;
    for (item, count) in materials {
        super::qengine_voucher_stories_fixtures::mint_at(owner, a, item, count, &mut ordinal, at)
            .await?;
    }
    talk(owner, a, andrew, 35, "materials").await?;
    talk(owner, a, andrew, 36, "yes").await?;
    for (item, _) in materials {
        assert_eq!(carried(h, item.into()).await?, 0);
    }
    assert_eq!(carried(h, 29291).await?, 1);
    assert_eq!(
        stage(
            h,
            "oteryn:quest-progress/quest/u12_00/the_dream_courts/unsafe_release/questline"
        )
        .await?,
        Some(2)
    );
    talk(owner, a, andrew, 37, "yes").await?;
    assert_eq!(
        stage(
            h,
            "oteryn:quest-progress/quest/u12_00/the_dream_courts/unsafe_release/got_axe"
        )
        .await?,
        Some(1)
    );
    assert_eq!(carried(h, 29286).await?, 1);
    talk(owner, a, andrew, 38, "bait").await?;
    assert!(
        stage(
            h,
            "oteryn:quest-progress/quest/u12_00/the_dream_courts/unsafe_release/has_bait"
        )
        .await?
        .is_some_and(|expiry| expiry > 0)
    );
    eprintln!(
        "Verified Myzzi, {side} portal, one talisman, six wards, compass repair, axe and bait"
    );
    Ok(())
}
