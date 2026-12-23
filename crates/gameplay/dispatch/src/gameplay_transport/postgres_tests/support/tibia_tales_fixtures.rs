use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt as _;
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_gameplay_world::map::view::MapFacts;
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;
use oteryn_protocol_oteryn::world_object::{
    MapUseTarget, UseDisposition, UseIntent, UseTarget, WorldObjectTarget, encode_item_use_intent,
};

use crate::gameplay_transport::connection::FreshAdmissionAuthority;

use super::classic_quests_fixtures::{install, talk};
use super::fixture::{Harness, debug};
use super::m39_bone_journey_fixtures::{carried, stage, use_at};
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};

const ROOT: &str = "oteryn:quest-progress/quest/u8_1/";

pub(super) async fn exercise(
    name: &str,
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    harness: &Harness,
    target: Position,
) -> TestResult {
    let mut selected = admitted
        .continuity
        .selected_capabilities
        .as_slice()
        .to_vec();
    selected.extend([3, 4, 6, 11, 15, 18]);
    selected.sort_unstable();
    selected.dedup();
    let offered = crate::gameplay_transport::appearance_change::offer::offered(
        owner.offered_capabilities(),
        owner.appearance_available(),
    );
    admitted.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(&offered, &selected)
            .ok_or("Tibia Tales capabilities")?;

    if name.ends_with("-spider-cult") {
        return Box::pin(spider_cult(owner, admitted, harness, target)).await;
    }
    if name.ends_with("-jack") {
        return Box::pin(jack(owner, admitted, harness, target)).await;
    }
    if name.ends_with("-hallowed") {
        return Box::pin(hallowed(owner, admitted, harness)).await;
    }
    if name.ends_with("-appease") {
        use NpcIntentDisposition::{Ok as Accepted, Rejected};

        let track = format!("{ROOT}tibia_tales/to_appease_the_mighty_quest");
        assert_eq!(stage(harness, &track).await?, None);
        let [kazzan, melchior, umar, ubaid] = install(
            owner,
            admitted,
            [
                "oteryn:npc.kazzan",
                "oteryn:npc.melchior",
                "oteryn:npc.umar",
                "oteryn:npc.ubaid",
            ],
        )
        .await?;
        for (index, (npc, phrase, expected, disposition)) in [
            (kazzan, "hi", None, Accepted),
            (kazzan, "mission", None, Accepted),
            (kazzan, "yes", None, Accepted),
            (kazzan, "yes", Some(1), Accepted),
            (kazzan, "report", Some(1), Rejected),
            (kazzan, "bye", Some(1), Accepted),
            (melchior, "hi", Some(1), Accepted),
            (melchior, "word of greeting", Some(1), Accepted),
            (melchior, "bye", Some(1), Accepted),
            (umar, "djanni'hah", Some(1), Accepted),
            (umar, "mission", Some(1), Accepted),
            (umar, "kazzan", Some(2), Accepted),
            (umar, "bye", Some(2), Accepted),
            (kazzan, "hi", Some(2), Accepted),
            (kazzan, "report", Some(2), Rejected),
            (kazzan, "bye", Some(2), Accepted),
            (ubaid, "djanni'hah", Some(2), Accepted),
            (ubaid, "mission", Some(2), Accepted),
            (ubaid, "kazzan", Some(3), Accepted),
            (ubaid, "bye", Some(3), Accepted),
            (kazzan, "hi", Some(3), Accepted),
            (kazzan, "mission", Some(4), Accepted),
            (kazzan, "report", Some(4), Rejected),
        ]
        .into_iter()
        .enumerate()
        {
            assert_eq!(
                super::qengine_rewards_fixtures::talk(
                    owner,
                    admitted,
                    npc,
                    1000 + u64::try_from(index)?,
                    phrase,
                )
                .await?,
                disposition,
                "{phrase}"
            );
            assert_eq!(stage(harness, &track).await?, expected, "{phrase}");
        }
        assert_eq!(carried(harness, 3035).await?, 20);
        return Ok(());
    }

    let (npc, suffix, tool, transformed, rewards, terminal) = if name.ends_with("-booze") {
        (
            "oteryn:npc.boozer",
            "tibia_tales/ultimate_booze_quest",
            Some(138),
            Some(136),
            &[(5710, 1), (3035, 10)][..],
            3,
        )
    } else if name.ends_with("-exterminator") {
        (
            "oteryn:npc.padreia",
            "tibia_tales/the_exterminator",
            Some(135),
            Some(2874),
            &[(3033, 1), (3032, 1), (3030, 1), (3029, 1)][..],
            3,
        )
    } else {
        (
            "oteryn:npc.budrik",
            "to_outfox_afox_quest",
            None,
            Some(139),
            &[(875, 1)][..],
            2,
        )
    };
    let track = format!("{ROOT}{suffix}");
    let [npc] = install(owner, admitted, [npc]).await?;
    assert_eq!(stage(harness, &track).await?, None);
    for (id, phrase) in [(1001, "hi"), (1002, "mission"), (1003, "yes")] {
        talk(owner, admitted, npc, id, phrase).await?;
    }
    assert_eq!(stage(harness, &track).await?, Some(1));
    let initial_xp: i64 =
        sqlx::query_scalar("SELECT total_experience::bigint FROM game_character_progression_state")
            .fetch_one(&harness.pool)
            .await?;
    if let Some(tool) = tool {
        assert_eq!(carried(harness, tool).await?, 1);
        assert_eq!(
            use_tool(owner, admitted, target, tool).await?,
            UseDisposition::Committed
        );
        assert_eq!(stage(harness, &track).await?, Some(2));
        assert_eq!(carried(harness, tool).await?, 0);
    } else {
        assert_eq!(
            use_at(owner, admitted, target).await?.0,
            UseDisposition::Committed
        );
        assert_eq!(stage(harness, &track).await?, Some(1));
        // The chest pays once: a second use grants no second helmet.
        assert_ne!(
            use_at(owner, admitted, target).await?.0,
            UseDisposition::Committed
        );
    }
    if let Some(item) = transformed {
        assert_eq!(carried(harness, item).await?, 1);
    }
    talk(owner, admitted, npc, 1004, "hi").await?;
    talk(owner, admitted, npc, 1005, "mission").await?;
    assert_eq!(stage(harness, &track).await?, Some(terminal));
    for &(item, quantity) in rewards {
        assert_eq!(
            carried(harness, item).await?,
            quantity,
            "reward item {item}"
        );
    }
    let remaining = if name.ends_with("-exterminator") {
        1
    } else {
        0
    };
    assert_eq!(
        carried(harness, transformed.ok_or("quest item")?).await?,
        remaining
    );
    let experience: i64 =
        sqlx::query_scalar("SELECT total_experience::bigint FROM game_character_progression_state")
            .fetch_one(&harness.pool)
            .await?;
    assert_eq!(
        experience - initial_xp,
        if name.ends_with("-booze") { 100 } else { 0 }
    );
    Ok(())
}

async fn use_tool(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    target: Position,
    tool: u32,
) -> TestResult<UseDisposition> {
    use_tool_at(owner, admitted, target, 1, tool).await
}

pub(super) async fn use_tool_at(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    target: Position,
    ordinal: u8,
    tool: u32,
) -> TestResult<UseDisposition> {
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(std::time::Duration::from_secs(2))
        .ok_or("clock")?;
    let map = owner.bundle_map().ok_or("map")?;
    let placement_key =
        oteryn_world_bundle::bundle::placement_key(target.floor, target.x, target.y, ordinal)
            .ok_or("target placement")?;
    let mut placement = map.overlay.base().digest().to_vec();
    placement.extend_from_slice(&placement_key.to_be_bytes());
    let item = format!("oteryn:item.tibia.i{tool}");
    let index = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .and_then(|native| native.item_index())
        .ok_or("item index")?;
    let definition = index
        .definition_ref("Item", &item, index.revision(&item).ok_or("tool revision")?)
        .ok_or("tool definition")?;
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::ItemByDefinition(definition),
        use_with: None,
        use_with_map_item: Some(MapUseTarget::Object(WorldObjectTarget {
            placement,
            expected_revision: map.facts.object_revision(placement_key),
        })),
        use_with_position: None,
    })
    .map_err(debug)?;
    let (next, disposition, _) = super::item_craft_fixtures::exchange(
        owner,
        *admitted,
        admitted.continuity.next_command_id,
        &payload,
        Some(definition),
    )
    .await?;
    *admitted = next;
    Ok(disposition)
}

const GRAVES: &[(Position, Position, &[u32])] = &[
    (
        pos(33188, 31688, -6),
        pos(33189, 31689, -6),
        &[103, 4453, 1979],
    ),
    (pos(33190, 31691, -6), pos(33190, 31690, -6), &[103, 1979]),
    (pos(33192, 31688, -6), pos(33191, 31688, -6), &[103, 1979]),
    (pos(33196, 31691, -6), pos(33195, 31691, -6), &[103, 1979]),
    (pos(33197, 31687, -6), pos(33196, 31687, -6), &[103, 1979]),
    (pos(33202, 31689, -6), pos(33203, 31689, -6), &[103, 1979]),
    (pos(33203, 31687, -6), pos(33203, 31686, -6), &[103, 1979]),
    (pos(33204, 31688, -6), pos(33205, 31688, -6), &[103, 1979]),
    (pos(33203, 31682, -6), pos(33204, 31682, -6), &[103, 1979]),
    (
        pos(33205, 31680, -6),
        pos(33206, 31680, -6),
        &[103, 6482, 1979],
    ),
    (pos(33210, 31670, -7), pos(33211, 31670, -7), &[992, 1979]),
    (
        pos(33215, 31667, -7),
        pos(33214, 31666, -7),
        &[103, 997, 1979],
    ),
    (
        pos(33219, 31671, -7),
        pos(33220, 31672, -7),
        &[103, 1000, 1979],
    ),
    (pos(33223, 31665, -7), pos(33223, 31666, -7), &[992, 1979]),
    (pos(33217, 31661, -7), pos(33216, 31661, -7), &[4525, 1979]),
];

const fn pos(x: u16, y: u16, floor: i8) -> Position {
    Position { x, y, floor }
}

pub(super) const HALLOWED_START: Position = pos(33189, 31689, -6);
const HALLOWED_NPCS: [Position; 2] = [pos(33189, 31690, -6), pos(33191, 31690, -6)];

pub(super) fn hallowed_world(
    native: &crate::content::native_gameplay::NativeGameplayState,
) -> TestResult<crate::map::boot::BundleWorld> {
    use super::l6_world_pickups_fixtures::{ExpectedTile, NativeCrop, native_scene};
    let mut crops = Vec::new();
    for (at, items) in GRAVES
        .iter()
        .flat_map(|&(target, approach, ids)| [(target, ids), (approach, &[][..])])
        .chain(HALLOWED_NPCS.into_iter().map(|at| (at, &[][..])))
    {
        let bytes = if at.floor == -6 {
            include_bytes!("../../../../../../../content/world/placements/region-z06-x129-y123.b3")
                .as_slice()
        } else {
            include_bytes!("../../../../../../../content/world/placements/region-z07-x129-y123.b3")
                .as_slice()
        };
        crops.push(NativeCrop {
            bytes,
            region: (at.floor.unsigned_abs(), 129, 123),
            bounds: (at.x, at.y, at.x + 1, at.y + 1),
            start: (HALLOWED_START.x, HALLOWED_START.y),
            expected: if items.is_empty() {
                Vec::new()
            } else {
                vec![ExpectedTile {
                    position: (at.x, at.y),
                    ids: items.to_vec(),
                    counted_entry: None,
                }]
            },
        });
    }
    native_scene(native, crops, &[])
}

async fn hallowed(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    harness: &Harness,
) -> TestResult {
    let questline = format!("{ROOT}rest_in_hallowed_ground/questline");
    let water = format!("{ROOT}rest_in_hallowed_ground/holy_water");
    let [amanda, costello] = super::classic_quests_fixtures::install_positions(
        owner,
        admitted,
        ["oteryn:npc.amanda", "oteryn:npc.costello"],
        HALLOWED_NPCS,
    )
    .await?;
    for (index, (npc, phrase)) in [
        (amanda, "hi"),
        (amanda, "mission"),
        (amanda, "yes"),
        (amanda, "bye"),
        (costello, "hi"),
        (costello, "holy water"),
        (costello, "amanda"),
        (costello, "bye"),
        (amanda, "hi"),
        (amanda, "mission"),
        (amanda, "bye"),
    ]
    .into_iter()
    .enumerate()
    {
        talk(owner, admitted, npc, 2000 + u64::try_from(index)?, phrase).await?;
    }
    assert_eq!(stage(harness, &questline).await?, Some(3));
    assert_eq!(stage(harness, &water).await?, Some(0));
    assert_eq!(carried(harness, 133).await?, 1);

    let actor = admitted.runtime_actor.ok_or("actor")?;
    let session = admitted.game_session_id;
    for (i, &(target, approach, ids)) in GRAVES.iter().enumerate() {
        super::l6_native_signs_fixtures::relocate(owner, actor, session, approach)
            .await
            .map_err(|error| format!("grave {target:?} approach {approach:?}: {error}"))?;
        let ordinal = u8::try_from(ids.len() - 1)?;
        assert_eq!(
            use_tool_at(owner, admitted, target, ordinal, 133).await?,
            UseDisposition::Committed,
            "grave {target:?}"
        );
        if i == 0 {
            assert_ne!(
                use_tool_at(owner, admitted, target, ordinal, 133).await?,
                UseDisposition::Committed
            );
        }
        let last = i + 1 == GRAVES.len();
        assert_eq!(
            stage(harness, &water).await?,
            Some(if last { -1 } else { i64::try_from(i)? + 1 })
        );
        assert_eq!(
            stage(harness, &questline).await?,
            Some(if last { 4 } else { 3 })
        );
    }
    assert_eq!(carried(harness, 133).await?, 0);
    assert_eq!(carried(harness, 2874).await?, 1);
    super::l6_native_signs_fixtures::relocate(owner, actor, session, HALLOWED_START).await?;
    talk(owner, admitted, amanda, 2011, "hi").await?;
    talk(owner, admitted, amanda, 2012, "mission").await?;
    assert_eq!(stage(harness, &questline).await?, Some(5));
    assert_eq!(carried(harness, 268).await?, 5);
    assert_eq!(carried(harness, 266).await?, 5);
    Ok(())
}

pub(super) fn physical_callbacks(
    suffix: &str,
) -> TestResult<Vec<oteryn_gameplay_quests::quest::world_callbacks::Callback>> {
    let prefix = format!("oteryn:quest-callback/tibia-tales/{suffix}");
    Ok(oteryn_gameplay_quests::quest::world_callbacks::load()?
        .into_iter()
        .filter(|callback| callback.key.starts_with(&prefix))
        .collect())
}

/// The source web that closes a native egg's cave opening. The other adjacent
/// positions contain cave walls in the source crop.
fn egg_web(target: Position) -> Position {
    let (x, y) = match (target.floor, target.x, target.y) {
        (-12, 33173, 31869) => (target.x + 1, target.y),
        (-12, 33178, 31862) => (target.x, target.y + 1),
        (-12, 33178, 31873) => (target.x, target.y - 1),
        _ => (target.x - 1, target.y),
    };
    Position { x, y, ..target }
}

pub(super) fn physical_start(target: Position) -> Position {
    // On floor -12, stand on the ground outside the solid web, two steps from the egg.
    let (x, y) = match (target.floor, target.x, target.y) {
        (-12, 33173, 31869) => (target.x + 2, target.y),
        (-12, 33178, 31862) => (target.x, target.y + 2),
        (-12, 33178, 31873) => (target.x, target.y - 2),
        (-12, _, _) => (target.x - 2, target.y),
        _ => (target.x - 1, target.y),
    };
    Position { x, y, ..target }
}

pub(super) fn physical_world(
    target: Position,
    native: &crate::content::native_gameplay::NativeGameplayState,
) -> TestResult<crate::map::boot::BundleWorld> {
    use super::l6_world_pickups_fixtures::{NativeCrop, native_scene_with_appearances};
    let start = physical_start(target);
    let coords = (start.x, start.y);
    let (file, bounds, appearances) = if target.floor == -7 {
        let mut appearances = physical_callbacks("jack-kit-")?
            .iter()
            .filter_map(|callback| callback.effects.place_item)
            .collect::<Vec<_>>();
        appearances.extend(
            physical_callbacks("jack-statue")?
                .iter()
                .filter_map(|callback| callback.effects.transform),
        );
        (
            include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../../content/world/placements/region-z07-x129-y124.b3"
            ))
            .as_slice(),
            (33270, 31753, 33280, 31763),
            appearances,
        )
    } else {
        (
            include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../../content/world/placements/region-z12-x129-y124.b3"
            ))
            .as_slice(),
            (33170, 31859, 33192, 31877),
            physical_callbacks("spider-egg-")?
                .iter()
                .filter_map(|callback| callback.effects.transform)
                .collect(),
        )
    };
    native_scene_with_appearances(
        native,
        vec![NativeCrop {
            bytes: file,
            region: (target.floor.unsigned_abs(), 129, 124),
            bounds,
            start: coords,
            expected: Vec::new(),
        }],
        &[],
        &appearances,
    )
}

/// Put single items into the starter backpack that the scenario already granted.
async fn carry(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    position: Position,
    items: &[&str],
) -> TestResult {
    for (n, item) in (500..).zip(items) {
        let fence =
            super::death_ml_loss_composed_fixtures::current_fence(owner, admitted.game_session_id)
                .await?;
        super::quest_world_callbacks_fixtures::input_item(
            owner,
            fence.item_fence(),
            &oteryn_gameplay_quests::quest::world_callbacks::Offering {
                position,
                item: (*item).to_owned(),
                count: 1,
            },
            n,
            true,
        )
        .await?;
    }
    Ok(())
}

async fn spider_cult(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    harness: &Harness,
    target: Position,
) -> TestResult {
    const WEAPON: u32 = 3271;
    // A destroyed egg spawns its spider from the runtime's installed native policies.
    owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
        .ok_or("native spider policy")?
        .install_companion_policies(&mut *owner.runtime.lock().await)
        .map_err(debug)?;
    carry(
        owner,
        admitted,
        physical_start(target),
        &["oteryn:item.tibia.i3271"],
    )
    .await?;
    let [daniel] = install(owner, admitted, ["oteryn:npc.daniel_steelsoul"]).await?;
    for (id, phrase) in [
        (1001, "hi"),
        (1002, "mission"),
        (1003, "yes"),
        (1004, "bye"),
    ] {
        talk(owner, admitted, daniel, id, phrase).await?;
    }
    let track = format!("{ROOT}tibia_tales/against_the_spider_cult");
    assert_eq!(stage(harness, &track).await?, Some(1));
    let actor = admitted.runtime_actor.ok_or("actor")?;
    let session = admitted.game_session_id;
    for (index, egg) in physical_callbacks("spider-egg-")?.into_iter().enumerate() {
        let at = egg.selector.position.ok_or("egg placement")?;
        super::l6_native_signs_fixtures::relocate(owner, actor, session, physical_start(at))
            .await?;
        let web = egg_web(at);
        let web_key =
            oteryn_world_bundle::bundle::placement_key(web.floor, web.x, web.y, 1).ok_or("web")?;
        for _ in 0..160 {
            assert_eq!(
                use_tool_at(owner, admitted, web, 1, WEAPON).await?,
                UseDisposition::Committed
            );
            if owner
                .bundle_map()
                .ok_or("map")?
                .facts
                .object_revision(web_key)
                > 0
            {
                break;
            }
        }
        assert_eq!(
            owner
                .bundle_map()
                .ok_or("map")?
                .facts
                .object_revision(web_key),
            1
        );
        super::l6_native_signs_fixtures::relocate(owner, actor, session, web).await?;
        let ordinal = u8::try_from(egg.selector.ordinal.ok_or("egg ordinal")?)?;
        let before = i64::try_from(index)? + 1;
        for _ in 0..160 {
            assert_eq!(
                use_tool_at(owner, admitted, at, ordinal, WEAPON).await?,
                UseDisposition::Committed
            );
            if stage(harness, &track).await? == Some(before + 1) {
                break;
            }
        }
        assert_eq!(stage(harness, &track).await?, Some(before + 1));
        let spawn = egg
            .effects
            .weapon_destruction
            .as_ref()
            .ok_or("fixed spawn")?;
        let runtime = owner.runtime.lock().await;
        let fixed = crate::gameplay_transport::quest_callbacks::tile(spawn.position);
        assert_eq!(
            runtime
                .positioned_melee_census()
                .map_err(debug)?
                .iter()
                .filter(|(actor, position, _)| {
                    crate::gameplay_transport::quest_callbacks::native(position.position())
                        == Some(fixed)
                        && runtime.matches_live_creature_identity(*actor, spawn.creature.as_bytes())
                })
                .count(),
            1
        );
    }
    assert_eq!(carried(harness, WEAPON).await?, 1);
    super::l6_native_signs_fixtures::relocate(owner, actor, session, physical_start(target))
        .await?;
    talk(owner, admitted, daniel, 1005, "hi").await?;
    talk(owner, admitted, daniel, 1006, "mission").await?;
    assert_eq!(stage(harness, &track).await?, Some(6));
    assert_eq!(carried(harness, 814).await?, 1);
    Ok(())
}

async fn jack(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    harness: &Harness,
    statue: Position,
) -> TestResult {
    let kits = physical_callbacks("jack-kit-")?;
    let mut items = kits
        .iter()
        .map(|callback| Ok(callback.item_on_target.as_ref().ok_or("kit")?.item.as_str()))
        .collect::<TestResult<Vec<_>>>()?;
    let first_kit = *items.first().ok_or("kit")?;
    items.extend(["oteryn:item.tibia.i3456", first_kit]);
    carry(owner, admitted, physical_start(statue), &items).await?;
    super::qengine_outfit_stories_fixtures::seed_quest_prerequisites(
        harness,
        owner,
        admitted,
        &[(
            "oteryn:quest-progress/quest/u8_54/sea_of_light/questline".to_owned(),
            10,
        )],
        115,
    )
    .await?;
    // The seed writes the store only; Spectulus selects his line from the session's copy.
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
    let [spectulus, jack, mother, sister] = super::classic_quests_fixtures::install_with_offsets(
        owner,
        admitted,
        [
            "oteryn:npc.spectulus",
            "oteryn:npc.jack",
            "oteryn:npc.mother_of_jack",
            "oteryn:npc.sister_of_jack",
        ],
        Some([(0, 1), (1, 1), (2, 1), (2, 2)]),
    )
    .await?;
    let line = "oteryn:quest-progress/quest/u8_7/jack_future_quest/quest_line";
    for (index, (npc, phrase)) in [
        (spectulus, "hi"),
        (spectulus, "mission"),
        (spectulus, "yes"),
        (spectulus, "yes"),
        (spectulus, "yes"),
        (spectulus, "bye"),
        (jack, "hi"),
        (jack, "spectulus"),
        (jack, "yes"),
        (jack, "yes"),
        (jack, "bye"),
        (spectulus, "hi"),
        (spectulus, "mission"),
        (spectulus, "yes"),
        (spectulus, "yes"),
        (spectulus, "bye"),
    ]
    .into_iter()
    .enumerate()
    {
        talk(owner, admitted, npc, 1001 + u64::try_from(index)?, phrase).await?;
    }
    assert_eq!(stage(harness, line).await?, Some(3));
    let actor = admitted.runtime_actor.ok_or("actor")?;
    let session = admitted.game_session_id;
    let kit_cell = pos(33278, 31759, -7);
    super::l6_native_signs_fixtures::relocate(owner, actor, session, kit_cell).await?;
    for kit in &kits {
        let source = &kit.item_on_target.as_ref().ok_or("kit")?.item;
        assert_eq!(
            direct_use(owner, admitted, source).await?,
            UseDisposition::Committed
        );
        let at = crate::gameplay_transport::quest_callbacks::tile(kit_cell);
        let map = owner.bundle_map().ok_or("map")?;
        let tile = oteryn_gameplay_world::map::view::compose_tile(&map.overlay, &map.facts, at)
            .map_err(debug)?
            .ok_or("furniture tile")?;
        assert_eq!(
            tile.entries
                .iter()
                .filter(|entry| { Some(entry.facts.appearance_id) == kit.effects.place_item })
                .count(),
            1
        );
        let receipt = kit.storage.last().ok_or("kit receipt")?;
        assert_eq!(stage(harness, &receipt.track).await?, Some(1));
    }
    let first = &kits
        .first()
        .and_then(|row| row.item_on_target.as_ref())
        .ok_or("kit")?
        .item;
    assert_ne!(
        direct_use(owner, admitted, first).await?,
        UseDisposition::Committed
    );
    assert_eq!(
        carried(harness, first.rsplit('i').next().ok_or("kit id")?.parse()?).await?,
        1
    );
    super::l6_native_signs_fixtures::relocate(owner, actor, session, physical_start(statue))
        .await?;
    for (index, (npc, phrase)) in [
        (jack, "hi"),
        (jack, "furniture"),
        (jack, "spectulus"),
        (jack, "bye"),
        (spectulus, "hi"),
        (spectulus, "mission"),
        (spectulus, "yes"),
        (spectulus, "bye"),
        (mother, "hi"),
        (mother, "jack"),
        (mother, "yes"),
        (mother, "no"),
        (mother, "yes"),
        (mother, "bye"),
        (sister, "hi"),
        (sister, "jack"),
        (sister, "yes"),
        (sister, "yes"),
        (sister, "spectulus"),
        (sister, "yes"),
        (sister, "bye"),
        (spectulus, "hi"),
        (spectulus, "mission"),
        (spectulus, "yes"),
        (spectulus, "bye"),
        (jack, "hi"),
        (jack, "hobby"),
        (jack, "bye"),
    ]
    .into_iter()
    .enumerate()
    {
        talk(owner, admitted, npc, 1050 + u64::try_from(index)?, phrase).await?;
    }
    assert_eq!(stage(harness, line).await?, Some(7));
    assert_eq!(
        use_tool_at(owner, admitted, statue, 1, 3456).await?,
        UseDisposition::Committed
    );
    assert_eq!(stage(harness, line).await?, Some(8));
    assert_eq!(carried(harness, 10426).await?, 1);
    for (index, (npc, phrase)) in [
        (jack, "hi"),
        (jack, "bye"),
        (spectulus, "hi"),
        (spectulus, "mission"),
        (spectulus, "bye"),
        (jack, "hi"),
        (jack, "yes"),
        (jack, "yes"),
    ]
    .into_iter()
    .enumerate()
    {
        talk(owner, admitted, npc, 1100 + u64::try_from(index)?, phrase).await?;
    }
    assert_eq!(stage(harness, line).await?, Some(11));
    Ok(())
}

async fn direct_use(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    item: &str,
) -> TestResult<UseDisposition> {
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(std::time::Duration::from_secs(2))
        .ok_or("clock")?;
    let index = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .and_then(|native| native.item_index())
        .ok_or("kit index")?;
    let definition = index
        .definition_ref("Item", item, index.revision(item).ok_or("kit revision")?)
        .ok_or("kit definition")?;
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::ItemByDefinition(definition),
        use_with: None,
        use_with_map_item: None,
        use_with_position: None,
    })
    .map_err(debug)?;
    let (next, disposition, _) = super::item_craft_fixtures::exchange(
        owner,
        *admitted,
        admitted.continuity.next_command_id,
        &payload,
        Some(definition),
    )
    .await?;
    *admitted = next;
    Ok(disposition)
}
