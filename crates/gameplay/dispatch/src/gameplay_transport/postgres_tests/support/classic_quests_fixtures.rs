use super::fixture::{Harness, debug};

use super::{AdmittedSession, ComposedFreshAdmission, TestResult};

use crate::content::{NpcDataCatalogue, npc_catalogue_preproduction_limits};

use crate::durability::character_authority::ReconciledCharacterAuthority;

use crate::foundation::{
    MovementFacing, MovementLocalPosition, NpcPlacement, NpcPlacementTable, NpcPlacements,
};
use crate::map::floor;

use crate::gameplay_transport::connection::{FreshAdmissionAuthority, UseCommand};

use crate::gameplay_transport::npc_talk::NpcTalkBook;

use oteryn_gameplay_quests::quest::world_callbacks::Position;

use oteryn_protocol_oteryn::npc_service::{NpcIntentDisposition, NpcTalkIntent};

use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;

pub(super) const DAWN: &str = "oteryn:quest-progress/quest/u10_55/dawnport/";

const MORRIS: &str = "oteryn:npc.mr_morris";

const WOBLIN: &str = "oteryn:npc.woblin";

const CHIEF: &str = "oteryn:npc.chief_grarkharok";

const JEROM: &str = "oteryn:npc.jerom";

const QUEEN: &str = "oteryn:npc.the_queen_of_the_banshees";

const ROTTIN: &str = "oteryn:npc.rottin_wood";

const TROLL: &str = "oteryn:quest-progress/quest/u8_2/troll_sabotage_quest/questline";

pub(super) async fn install<const N: usize>(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    keys: [&str; N],
) -> TestResult<[EntityRef; N]> {
    install_with_positions(owner, admitted, keys, None).await
}

pub(super) async fn install_positions<const N: usize>(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    keys: [&str; N],
    positions: [Position; N],
) -> TestResult<[EntityRef; N]> {
    install_with_positions(owner, admitted, keys, Some(positions)).await
}

async fn install_with_positions<const N: usize>(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    keys: [&str; N],
    positions: Option<[Position; N]>,
) -> TestResult<[EntityRef; N]> {
    install_offsets(owner, admitted, keys, positions, |i| {
        if N > 5 {
            (i % 5 - 2, 1 + i / 5)
        } else {
            (i, 1)
        }
    })
    .await
}

pub(super) async fn install_with_offsets<const N: usize>(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    keys: [&str; N],
    offsets: Option<[(i32, i32); N]>,
) -> TestResult<[EntityRef; N]> {
    install_offsets(owner, admitted, keys, None, |i| {
        offsets
            .as_ref()
            .and_then(|offsets| usize::try_from(i).ok().and_then(|i| offsets.get(i)))
            .copied()
            .unwrap_or((i, 1))
    })
    .await
}

pub(super) async fn install_above<const N: usize>(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    keys: [&str; N],
) -> TestResult<[EntityRef; N]> {
    install_offsets(owner, admitted, keys, None, |i| (i, -1)).await
}

async fn install_offsets<const N: usize>(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    keys: [&str; N],
    positions: Option<[Position; N]>,
    offset: impl Fn(i32) -> (i32, i32),
) -> TestResult<[EntityRef; N]> {
    install_npcs(
        owner,
        admitted,
        &keys,
        positions.as_ref().map(|positions| positions.as_slice()),
        offset,
    )
    .await?
    .try_into()
    .map_err(|_| "exact NPC refs".into())
}

pub(super) async fn install_npcs(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    keys: &[&str],
    positions: Option<&[Position]>,
    offset: impl Fn(i32) -> (i32, i32),
) -> TestResult<Vec<EntityRef>> {
    prepare_npc_service(owner, admitted, keys).await?;
    let mut runtime = owner.runtime.lock().await;
    let actor = admitted.runtime_actor.ok_or("actor")?;
    let at = runtime
        .read_actor_position(actor)
        .map_err(debug)?
        .position();
    let placements = keys
        .iter()
        .copied()
        .enumerate()
        .map(|(i, key)| {
            let p = if let Some(positions) = positions.as_ref() {
                positions[i]
            } else {
                let (dx, dy) = offset(i32::try_from(i)?);
                Position {
                    x: u16::try_from(at.x + dx)?,
                    y: u16::try_from(at.y + dy)?,
                    floor: -i8::try_from(at.floor)?,
                }
            };
            Ok(NpcPlacements {
                key: key.into(),
                placements: vec![NpcPlacement {
                    x: p.x,
                    y: p.y,
                    floor: p.floor,
                    direction: MovementFacing::South,
                }],
            })
        })
        .collect::<TestResult<Vec<_>>>()?;
    place_npcs(&mut runtime, keys, placements)
}

pub(super) async fn install_published<const N: usize>(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    keys: [&str; N],
    table: &oteryn_world_bundle::npc::Table,
) -> TestResult<[EntityRef; N]> {
    use oteryn_world_bundle::npc::Direction;
    let placements = keys
        .iter()
        .map(|key| {
            let row = table
                .npcs
                .iter()
                .find(|row| row.key == *key)
                .ok_or_else(|| format!("missing published NPC {key}"))?;
            Ok(NpcPlacements {
                key: row.key.clone(),
                placements: row
                    .placements
                    .iter()
                    .map(|p| NpcPlacement {
                        x: p.x,
                        y: p.y,
                        floor: p.floor,
                        direction: match p.direction {
                            Direction::North => MovementFacing::North,
                            Direction::East => MovementFacing::East,
                            Direction::South => MovementFacing::South,
                            Direction::West => MovementFacing::West,
                        },
                    })
                    .collect(),
            })
        })
        .collect::<TestResult<Vec<_>>>()?;
    prepare_npc_service(owner, admitted, &keys).await?;
    let mut runtime = owner.runtime.lock().await;
    place_npcs(&mut runtime, &keys, placements)?
        .try_into()
        .map_err(|_| "exact NPC refs".into())
}

async fn prepare_npc_service(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    keys: &[&str],
) -> TestResult {
    let catalogue = NpcDataCatalogue::load(
        std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../content")),
        std::ffi::OsStr::new("world"),
        npc_catalogue_preproduction_limits(),
    )
    .map_err(debug)?;
    let model = catalogue.service_model_for_project().map_err(debug)?;
    let source =
        oteryn_gameplay_quests::quest::npc_rules::NpcRuleCatalog::runtime().map_err(debug)?;
    let rewards = oteryn_gameplay_quests::quest::reward_callbacks::load().map_err(debug)?;
    let native_npcs = source
        .programs()
        .iter()
        .flat_map(|program| program.document.rules.iter().map(|rule| rule.npc.as_str()))
        .chain(
            rewards
                .iter()
                .filter(|reward| reward.npc == ROTTIN && reward.carried_item.is_none())
                .map(|reward| reward.npc.as_str()),
        )
        .chain(std::iter::once("oteryn:npc.viola"))
        .chain(keys.iter().copied().filter(|key| *key != ROTTIN))
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect::<Vec<_>>();
    owner.states.chat.install_npc_talk(std::sync::Arc::new(
        NpcTalkBook::from_model_with_native_quests(&model, &native_npcs),
    ));
    owner
        .states
        .chat
        .admit(admitted.game_session_id, "Quest witness", owner.owner_now());
    owner.states.chat.set_npc_service(admitted.game_session_id);
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "fence")?
        .ok_or("fence")?;
    let mut runtime = owner.runtime.lock().await;
    let actor = admitted.runtime_actor.ok_or("actor")?;
    runtime
        .bind_attacker_lease(
            actor,
            admitted.game_session_id,
            crate::foundation::CharacterLease::new(
                crate::foundation::CharacterId::decode(fence.character_id.as_bytes())
                    .map_err(debug)?,
                fence.character_lease_generation,
            )
            .map_err(debug)?,
        )
        .map_err(debug)?;
    Ok(())
}

fn place_npcs(
    runtime: &mut crate::foundation::ChannelRuntimeV1,
    keys: &[&str],
    mut placements: Vec<NpcPlacements>,
) -> TestResult<Vec<EntityRef>> {
    placements.sort_by(|left, right| left.key.cmp(&right.key));
    runtime
        .place_npcs(&NpcPlacementTable { npcs: placements }, |_| true, true)
        .map_err(debug)?;
    let mut found = Vec::new();
    for key in keys {
        found.push(
            runtime
                .visible_entities()
                .npcs
                .into_iter()
                .find_map(|npc| {
                    (runtime.npc_key(npc.actor) == Some(*key)).then_some(EntityRef {
                        identity: npc.actor.placement_identity(),
                        generation: npc.generation,
                    })
                })
                .ok_or("placed source NPC")?,
        );
    }
    Ok(found)
}

/// PostgreSQL checks a stored time against its own transaction clock, so waiting time passes by
/// aging the stored time instead of installing a fixture clock. Refresh the quest session after it.
pub(super) async fn age_quest_track(h: &Harness, key: &str, seconds: i64) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    let aged = sqlx::query(
        "UPDATE game_character_quest_tracks SET value=value-$2 WHERE track_key=$1 AND value>0",
    )
    .bind(key)
    .bind(seconds)
    .execute(&mut *tx)
    .await?;
    assert_eq!(aged.rows_affected(), 1);
    tx.commit().await?;
    Ok(())
}

pub(super) async fn talk(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    npc: EntityRef,
    command_id: u64,
    text: &str,
) -> TestResult<Vec<String>> {
    talk_expecting(
        owner,
        admitted,
        npc,
        command_id,
        text,
        NpcIntentDisposition::Ok,
    )
    .await
}

pub(super) async fn talk_expecting(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    npc: EntityRef,
    command_id: u64,
    text: &str,
    expected: NpcIntentDisposition,
) -> TestResult<Vec<String>> {
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(std::time::Duration::from_secs(2))
        .ok_or("clock")?;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "fence")?
        .ok_or("fence")?;
    let result = owner
        .npc_talk(
            admitted.runtime_actor.ok_or("actor")?,
            UseCommand {
                game_session_id: admitted.game_session_id,
                command_id,
                item_fence: Some(fence.item_fence()),
            },
            NpcTalkIntent {
                npc_actor: npc,
                text: text.into(),
            },
        )
        .await;
    assert_eq!(
        result.disposition,
        expected,
        "{command_id}: {text}; answered {:?}",
        result.conversation.as_ref().map(|c| &c.lines)
    );
    assert!(!result.unknown);
    Ok(result.conversation.map(|c| c.lines).unwrap_or_default())
}

pub(super) async fn travel(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    destination: Position,
) -> TestResult {
    let map = owner.bundle_map().ok_or("journey map")?;
    let actor = admitted.runtime_actor.ok_or("quest player")?;
    let mut runtime = owner.runtime.lock().await;
    let before = runtime.read_actor_position(actor).map_err(debug)?;
    let doors = floor::BundleDoors(&map.facts);
    let next = MovementLocalPosition {
        x: i32::from(destination.x),
        y: i32::from(destination.y),
        floor: -i16::from(destination.floor),
    };
    let proof = floor::prepare_quest_callback_teleport(
        &runtime,
        &owner.movement_cells,
        actor,
        admitted.game_session_id,
        before,
        next,
        false,
        &doors,
    )
    .map_err(|error| format!("travel to {destination:?}: {error:?}"))?;
    runtime.commit_source_step(proof).map_err(debug)?;
    Ok(())
}

pub(super) async fn progress(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    track: &str,
) -> TestResult<i64> {
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "fence")?
        .ok_or("fence")?;
    let copy = owner
        .root
        .read_character_quest_state(authority, fence.character_id)
        .await
        .map_err(debug)?;
    Ok(copy.tracks().get(track).copied().unwrap_or(0))
}

pub(super) async fn exercise_explorer_enrollment(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    authority: &ReconciledCharacterAuthority<'_, '_>,
) -> TestResult {
    let [angus, uzgod] = install(owner, admitted, ["oteryn:npc.angus", "oteryn:npc.uzgod"]).await?;
    let prefix = "oteryn:quest-progress/quest/u7_6/explorer_society/";
    let stage = format!("{prefix}joining_the_explorers");
    let door = format!("{prefix}dwacatra_door");
    for (command, text) in [(1200, "hi"), (1201, "yes"), (1202, "join"), (1203, "yes")] {
        talk(owner, admitted, angus, command, text).await?;
    }
    assert_eq!(progress(owner, admitted, authority, &stage).await?, 0);
    talk(owner, admitted, angus, 1204, "yes").await?;
    assert_eq!(progress(owner, admitted, authority, &stage).await?, 1);
    assert_eq!(progress(owner, admitted, authority, &door).await?, 0);
    talk(owner, admitted, angus, 1205, "bye").await?;
    for (command, text) in [(1206, "hi"), (1207, "pickaxe"), (1208, "yes")] {
        talk(owner, admitted, uzgod, command, text).await?;
    }
    assert_eq!(progress(owner, admitted, authority, &door).await?, 0);
    let confirmation = talk(owner, admitted, uzgod, 1209, "yes").await?;
    assert!(
        confirmation
            .iter()
            .any(|line| line.contains("Brooch from my family."))
    );
    assert_eq!(progress(owner, admitted, authority, &stage).await?, 2);
    assert_eq!(progress(owner, admitted, authority, &door).await?, 1);
    assert_eq!(
        progress(owner, admitted, authority, &format!("{prefix}quest_line")).await?,
        2
    );
    Ok(())
}

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    authority: &ReconciledCharacterAuthority<'_, '_>,
) -> TestResult {
    let [morris, woblin, jerom, queen, chief] =
        install(owner, admitted, [MORRIS, WOBLIN, JEROM, QUEEN, CHIEF]).await?;
    talk(owner, admitted, morris, 1200, "hi").await?;
    talk(owner, admitted, morris, 1201, "yes").await?;
    assert_eq!(
        progress(
            owner,
            admitted,
            authority,
            &format!("{DAWN}the_lost_amulet")
        )
        .await?,
        0
    );
    let offer = talk(owner, admitted, morris, 1202, "amulet").await?;
    assert!(
        !offer.iter().any(|line| line.contains("ancient amulet")),
        "Dawnport offer is excluded"
    );
    let accepted = talk(owner, admitted, morris, 1203, "yes").await?;
    assert!(
        !accepted.iter().any(|line| line.contains("Dormovo alive")),
        "Dawnport confirmation is excluded"
    );
    assert_eq!(
        progress(
            owner,
            admitted,
            authority,
            &format!("{DAWN}the_lost_amulet")
        )
        .await?,
        0
    );
    talk(owner, admitted, morris, 1204, "yes").await?;
    talk(owner, admitted, morris, 1205, "herbs").await?;
    let herbs = talk(owner, admitted, morris, 1206, "yes").await?;
    assert!(
        !herbs
            .iter()
            .any(|line| line.contains("light grey-brown sand")),
        "Dawnport herbs are excluded"
    );
    assert_eq!(
        progress(owner, admitted, authority, &format!("{DAWN}the_rare_herb")).await?,
        0
    );
    assert_eq!(
        progress(owner, admitted, authority, &format!("{DAWN}herb_flower")).await?,
        0
    );
    talk(owner, admitted, morris, 1207, "key").await?;
    talk(owner, admitted, morris, 1208, "yes").await?;
    assert_eq!(
        progress(owner, admitted, authority, &format!("{DAWN}the_dorm_key")).await?,
        0
    );
    talk(owner, admitted, woblin, 1209, "hi").await?;
    let fish = talk(owner, admitted, woblin, 1210, "precious reward").await?;
    assert!(
        !fish.iter().any(|line| line.contains("Old Nasty")),
        "Dawnport Woblin transition is excluded"
    );
    assert_eq!(
        progress(owner, admitted, authority, &format!("{DAWN}the_dorm_key")).await?,
        0
    );
    // An offer made to Morris is not a Jerom confirmation.
    talk(owner, admitted, morris, 1211, "hi").await?;
    talk(owner, admitted, morris, 1212, "log book").await?;
    talk(owner, admitted, jerom, 1213, "hi").await?;
    talk(owner, admitted, jerom, 1214, "yes").await?;
    assert_eq!(progress(owner, admitted, authority, TROLL).await?, 0);
    let mission = talk(owner, admitted, jerom, 1215, "mission").await?;
    assert_eq!(mission.len(), 3);
    talk(owner, admitted, jerom, 1216, "yes").await?;
    assert_eq!(progress(owner, admitted, authority, TROLL).await?, 1);
    talk(owner, admitted, jerom, 1217, "yes").await?;
    talk(owner, admitted, chief, 1221, "hi").await?;
    for (id, message) in [
        (1222, "kill"),
        (1223, "lady"),
        (1224, "yes"),
        (1225, "Griselda"),
    ] {
        talk(owner, admitted, chief, id, message).await?;
    }
    assert_eq!(progress(owner, admitted, authority, TROLL).await?, 2);
    talk(owner, admitted, jerom, 1226, "hi").await?;
    talk(owner, admitted, jerom, 1227, "quest").await?;
    assert_eq!(progress(owner, admitted, authority, TROLL).await?, 3);
    talk(owner, admitted, jerom, 1228, "quest").await?;
    let loot: Vec<(String, i64)> = sqlx::query_as(
        "SELECT i.definition_production_key, i.quantity::bigint FROM game_item_instances i JOIN game_item_container_entries e USING(item_instance_id) WHERE i.lifecycle=1 AND i.definition_production_key IN ('oteryn:item.tibia.i646', 'oteryn:item.tibia.i7754') ORDER BY i.definition_production_key",
    ).fetch_all(&h.pool).await?;
    assert_eq!(loot, vec![("oteryn:item.tibia.i646".into(), 1)]);
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "completion fence")?
        .ok_or("completion fence")?;
    let state = owner
        .root
        .read_character_quest_state(authority, fence.character_id)
        .await
        .map_err(debug)?;
    assert!(
        state
            .states()
            .get("oteryn:quest.troll_sabotage_quest")
            .is_some_and(|row| row.completed)
    );

    talk(owner, admitted, queen, 1229, "hi").await?;
    talk(owner, admitted, queen, 1230, "seventh seal").await?;
    let refused = talk_expecting(
        owner,
        admitted,
        queen,
        1231,
        "yes",
        NpcIntentDisposition::Rejected,
    )
    .await?;
    assert!(
        refused
            .iter()
            .any(|line| line.contains("not passed the seal of sacrifice"))
    );
    let receipts: i64 = sqlx::query_scalar("SELECT count(*) FROM game_character_quest_receipts WHERE transition_key LIKE 'oteryn:quest-transition/classic/%'")
        .fetch_one(&h.pool).await?;
    assert_eq!(
        receipts, 1,
        "only Jerom mutates; excluded Dawnport commands and repeated yes write no receipts"
    );
    Ok(())
}

pub(super) async fn exercise_rottin(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    authority: &ReconciledCharacterAuthority<'_, '_>,
) -> TestResult {
    const TRACK: &str =
        "oteryn:quest-progress/crystalserver/quest/u8_7/rottin_wood_and_the_married_men/";
    let [rottin] = install(owner, admitted, [ROTTIN]).await?;
    talk(owner, admitted, rottin, 1700, "hi").await?;
    talk(owner, admitted, rottin, 1701, "yes").await?;
    assert_eq!(
        progress(owner, admitted, authority, &format!("{TRACK}questline")).await?,
        0
    );
    // Stage the completed Lucky Charms history. The payout now owns both
    // progress tracks and the older state-only command cannot write them.
    super::qengine_outfit_stories_fixtures::seed_quest_prerequisites(
        h,
        owner,
        admitted,
        &[
            (format!("{TRACK}questline"), 2),
            (format!("{TRACK}mission01"), 2),
        ],
        167,
    )
    .await?;
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
    let offered = talk(owner, admitted, rottin, 1703, "mission").await?;
    assert_eq!(offered.len(), 5);
    assert!(offered[1].contains("deer stands"));
    let accepted = talk(owner, admitted, rottin, 1704, "yes").await?;
    assert!(
        accepted
            .iter()
            .any(|line| line.contains("it was not made by us"))
    );
    assert_eq!(
        progress(owner, admitted, authority, &format!("{TRACK}questline")).await?,
        3
    );
    assert_eq!(
        progress(owner, admitted, authority, &format!("{TRACK}mission02")).await?,
        1
    );
    assert_eq!(
        progress(
            owner,
            admitted,
            authority,
            "oteryn:quest-progress/crystalserver/kv/rottinwood-wallcount"
        )
        .await?,
        0
    );
    talk(owner, admitted, rottin, 1705, "yes").await?;
    let receipts: i64 = sqlx::query_scalar("SELECT count(*) FROM game_character_quest_receipts WHERE transition_key='oteryn:quest-transition/classic/rottin-wood/start-disrepair'")
        .fetch_one(&h.pool).await?;
    assert_eq!(receipts, 1);
    // The donor refuses an incomplete repair without changing state or money.
    talk(owner, admitted, rottin, 1706, "mission").await?;
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(std::time::Duration::from_secs(2))
        .ok_or("clock")?;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "fence")?
        .ok_or("fence")?;
    let refused = owner
        .npc_talk(
            admitted.runtime_actor.ok_or("actor")?,
            UseCommand {
                game_session_id: admitted.game_session_id,
                command_id: 1707,
                item_fence: Some(fence.item_fence()),
            },
            NpcTalkIntent {
                npc_actor: rottin,
                text: "yes".into(),
            },
        )
        .await;
    assert_eq!(refused.disposition, NpcIntentDisposition::Ok);
    assert!(!refused.inventory_changed);
    assert!(refused.conversation.is_some_and(|reply| {
        reply
            .lines
            .iter()
            .any(|line| line.contains("walls haven't been repaired"))
    }));
    assert_eq!(
        progress(owner, admitted, authority, &format!("{TRACK}questline")).await?,
        3
    );
    Ok(())
}

#[allow(
    clippy::too_many_arguments,
    reason = "existing callback fixture owner and source binding"
)]
pub(super) async fn exercise_step(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    world: &crate::map::boot::BundleWorld,
    callback: &oteryn_gameplay_quests::quest::world_callbacks::Callback,
    trigger: Position,
    origin: crate::foundation::MovementLocalPosition,
) -> TestResult {
    let step = oteryn_protocol_oteryn::world_spatial::encode_step_intent(
        oteryn_protocol_oteryn::world_spatial::StepDirection::East,
    );
    super::quest_world_callbacks_fixtures::wire(owner, admitted, 1, 1, step.clone()).await?;
    let actor = admitted.runtime_actor.ok_or("actor")?;
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .read_actor_position(actor)
            .map_err(debug)?
            .position(),
        super::quest_world_callbacks_fixtures::local(callback.teleport.ok_or("teleport")?)
    );
    for effect in &callback.storage {
        assert_eq!(
            progress(owner, admitted, authority, &effect.track).await?,
            effect.set
        );
    }
    if callback.key.ends_with("banshees-second-seal") {
        {
            let mut runtime = owner.runtime.lock().await;
            let expected = runtime.read_actor_position(actor).map_err(debug)?;
            let doors = crate::map::floor::BundleDoors(world.facts().doors());
            let proof = crate::map::floor::prepare_quest_callback_teleport_facing(
                &runtime,
                owner.movement_cells(),
                actor,
                admitted.game_session_id,
                expected,
                origin,
                false,
                &doors,
                None,
            )
            .map_err(debug)?;
            runtime.commit_source_step(proof).map_err(debug)?;
        }
        owner.clock_origin = owner
            .clock_origin
            .checked_sub(std::time::Duration::from_secs(2))
            .ok_or("clock")?;
        super::quest_world_callbacks_fixtures::wire(owner, admitted, 2, 1, step).await?;
        assert_eq!(
            owner
                .runtime
                .lock()
                .await
                .read_actor_position(actor)
                .map_err(debug)?
                .position(),
            origin,
            "a completed Second Seal must return to the previous tile"
        );
        let receipts: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_character_quest_receipts WHERE transition_key=$1",
        )
        .bind(&callback.key)
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(receipts, 1);
    }
    let key = oteryn_world_bundle::bundle::placement_key(trigger.floor, trigger.x, trigger.y, 1)
        .ok_or("source key")?;
    assert!(world.facts().quest_callback_matches(
        key,
        callback.selector.unique,
        callback.selector.action,
        callback.selector.appearance
    ));
    Ok(())
}
