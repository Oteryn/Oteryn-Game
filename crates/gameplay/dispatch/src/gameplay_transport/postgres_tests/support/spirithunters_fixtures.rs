use super::fixture::{Harness, debug};
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use crate::foundation::{MovementFacing, NpcPlacement, NpcPlacementTable, NpcPlacements};
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use crate::map::{overlay::TilePos, view::MapFacts};
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt as _;
use oteryn_gameplay_quests::quest::world_callbacks::{Callback, Position};
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;
use oteryn_protocol_oteryn::world_object::{
    MapUseTarget, UseDisposition, UseIntent, UseTarget, WorldObjectTarget, encode_item_use_intent,
};
use std::{num::NonZeroU64, path::Path, sync::Arc};

pub(super) const NAME: &str = "spirithunters/measure-33188-31688";
const SPECTULUS: Position = Position {
    x: 33268,
    y: 31835,
    floor: -1,
};
const SINCLAIR: Position = Position {
    floor: -2,
    ..SPECTULUS
};
pub(super) const START: Position = Position {
    x: SPECTULUS.x - 1,
    ..SPECTULUS
};
const TRACK: &str = "oteryn:quest-progress/quest/u8_7/spirit_hunters/";

fn grave(callback: &Callback) -> TestResult<Position> {
    callback
        .selector
        .position
        .ok_or_else(|| "grave selector".into())
}

pub(super) fn world(
    native: &crate::content::native_gameplay::NativeGameplayState,
    callback: &Callback,
) -> TestResult<crate::map::boot::BundleWorld> {
    let grave = grave(callback)?;
    let patches =
        [grave, SPECTULUS, SINCLAIR].map(|p| (p.x - 3, p.y - 3, p.x + 3, p.y + 3, p.floor));
    super::questpc8_native_slice::world(
        native,
        &patches,
        &[5993, 4094, 9001, 9002, 11675, 11676],
        TilePos {
            x: START.x,
            y: START.y,
            floor: START.floor,
        },
    )
}

async fn device(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    session: &mut AdmittedSession,
    source: &str,
    target: MapUseTarget,
    body: Option<&str>,
) -> TestResult<UseDisposition> {
    super::explorer_society_journey_fixtures::allow_next_action(owner)?;
    let index = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .and_then(|n| n.item_index())
        .ok_or("native Item index")?;
    let reference = |key| {
        index
            .definition_ref("Item", key, "definition-r1")
            .ok_or("Item reference")
    };
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::Item(NonZeroU64::MIN),
        use_with: None,
        use_with_map_item: Some(target),
        use_with_position: None,
    })
    .map_err(debug)?;
    let (next, result, _) = super::rust_lottery_fixtures::exchange(
        owner,
        *session,
        session.continuity.next_command_id,
        &payload,
        Some(reference(source)?),
        body.map(reference).transpose()?,
    )
    .await?;
    *session = next;
    Ok(result)
}

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    session: &mut AdmittedSession,
    h: &Harness,
    callback: &Callback,
) -> TestResult {
    use super::explorer_society_journey_fixtures::{conversation, npc, relocate};
    let content = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../content"));
    let model = crate::content::NpcDataCatalogue::load(
        content,
        std::ffi::OsStr::new("world"),
        crate::content::npc_catalogue_preproduction_limits(),
    )
    .map_err(debug)?
    .service_model_for_project()
    .map_err(debug)?;
    owner.states.chat.install_npc_talk(Arc::new(
        crate::gameplay_transport::npc_talk::NpcTalkBook::from_model_with_native_quests(
            &model,
            &["oteryn:npc.sinclair", "oteryn:npc.spectulus"],
        ),
    ));
    owner
        .states
        .chat
        .admit(session.game_session_id, "Researcher", owner.owner_now());
    owner.states.chat.set_npc_service(session.game_session_id);
    owner
        .runtime
        .lock()
        .await
        .place_npcs(
            &NpcPlacementTable {
                npcs: [
                    ("oteryn:npc.sinclair", SINCLAIR),
                    ("oteryn:npc.spectulus", SPECTULUS),
                ]
                .into_iter()
                .map(|(key, at)| NpcPlacements {
                    key: key.into(),
                    placements: vec![NpcPlacement {
                        x: at.x,
                        y: at.y,
                        floor: at.floor,
                        direction: MovementFacing::North,
                    }],
                })
                .collect(),
            },
            |_| true,
            true,
        )
        .map_err(debug)?;
    let offered = crate::gameplay_transport::appearance_change::offer::offered(
        owner.offered_capabilities(),
        owner.appearance_available(),
    );
    session.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(
            &offered,
            &[3, 4, 6, 11, 12, 13, 15, 16, 17, 18],
        )
        .ok_or("quest USE and dialogue capabilities")?;
    let spectulus = npc(owner, "oteryn:npc.spectulus").await?;
    let sinclair = npc(owner, "oteryn:npc.sinclair").await?;
    assert_eq!(
        conversation(
            owner,
            session,
            spectulus,
            &[
                "hi",
                "research",
                "yes",
                "yes",
                "yes",
                "collective apparitions",
                "yes",
                "research",
                "yes",
            ]
        )
        .await?,
        NpcIntentDisposition::Ok
    );

    let grave = grave(callback)?;
    // The grave stands on the west edge of its source floor.
    let approach = Position {
        x: grave.x + 1,
        y: grave.y - 1,
        ..grave
    };
    relocate(owner, session, approach).await?;
    let map = owner.bundle_map().ok_or("bundle")?;
    let placement_key = crate::map::view::placement_key(
        TilePos {
            x: grave.x,
            y: grave.y,
            floor: grave.floor,
        },
        u8::try_from(callback.selector.ordinal.ok_or("grave ordinal")?)?,
    )
    .ok_or("grave placement")?;
    let mut placement = map.overlay.base().digest().to_vec();
    placement.extend_from_slice(&placement_key.to_be_bytes());
    let meter = callback.item_on_target.as_ref().ok_or("meter")?;
    // A Channel installs the native creature policies at boot. Without them the grave's
    // slime has no policy and does not appear.
    owner
        .active_generation
        .and_then(|active| active.native_gameplay())
        .ok_or("grave creature policies")?
        .install_companion_policies(&mut *owner.runtime.lock().await)
        .map_err(debug)?;
    let spawn = callback
        .effects
        .actor_relative_spawn
        .as_ref()
        .ok_or("relative spawn")?;
    let at = super::quest_world_callbacks_fixtures::local(
        spawn.resolve(approach).ok_or("spawn offset")?,
    );
    for _ in 0..3 {
        let target = WorldObjectTarget {
            placement: placement.clone(),
            expected_revision: owner
                .bundle_map()
                .ok_or("bundle")?
                .facts
                .object_revision(placement_key),
        };
        assert_eq!(
            device(
                owner,
                session,
                &meter.item,
                MapUseTarget::Object(target),
                None
            )
            .await?,
            UseDisposition::Committed
        );
    }
    // The first use spawns at actor+offset. It occupies that cell on subsequent uses.
    let runtime = owner.runtime.lock().await;
    let creatures = runtime.positioned_melee_census().map_err(debug)?;
    assert_eq!(
        creatures
            .iter()
            .filter(|(_, position, session)| session.is_none() && position.position() == at)
            .count(),
        1
    );
    drop(runtime);

    relocate(owner, session, START).await?;
    assert_eq!(
        conversation(owner, session, spectulus, &["hi", "research", "yes"]).await?,
        NpcIntentDisposition::Ok
    );
    let sinclair_side = Position {
        y: SINCLAIR.y - 1,
        ..SINCLAIR
    };
    relocate(owner, session, sinclair_side).await?;
    assert_eq!(
        conversation(owner, session, sinclair, &["hi", "mission", "yes", "yes"]).await?,
        NpcIntentDisposition::Ok
    );
    relocate(owner, session, approach).await?;
    super::questpc7_native_deaths_fixtures::prepare_native_hunter(owner, session).await?;
    let body_at = Position {
        x: approach.x + 1,
        y: approach.y + 1,
        ..approach
    };
    let cage = "oteryn:item.tibia.i4050";
    let ghost = "oteryn:item.tibia.i5993";
    let sample = MapUseTarget::Item(NonZeroU64::MIN);
    super::questpc7_goblin_fixtures::stalker_death(
        owner,
        session,
        "oteryn:creature.ghost",
        body_at,
        91_000,
    )
    .await?;
    assert_eq!(
        device(owner, session, cage, sample.clone(), Some(ghost)).await?,
        UseDisposition::Committed
    );
    let changed: (String, i64, bool) = sqlx::query_as(
        "SELECT i.definition_production_key,tool.quantity::bigint,
                EXISTS(SELECT 1 FROM game_item_ground_locations g WHERE g.item_instance_id=i.item_instance_id
                   AND to_jsonb(g)=s.before_ground)
         FROM game_quest_corpse_samples s JOIN game_item_instances i ON i.item_instance_id=s.corpse_item
         JOIN game_item_instances tool ON tool.item_instance_id=s.source_item
         WHERE s.decay_transaction_id=i.last_transaction_id",
    ).fetch_one(&h.pool).await?;
    assert_eq!(changed, ("oteryn:item.tibia.i4094".into(), 1, true));
    assert_ne!(
        device(owner, session, cage, sample.clone(), Some(&changed.0)).await?,
        UseDisposition::Committed
    );

    relocate(owner, session, sinclair_side).await?;
    assert_eq!(
        conversation(owner, session, sinclair, &["hi", "mission", "yes"]).await?,
        NpcIntentDisposition::Ok
    );
    assert_eq!(
        conversation(owner, session, sinclair, &["hi", "research", "yes"]).await?,
        NpcIntentDisposition::Ok
    );
    relocate(owner, session, approach).await?;
    for (species, appearance, initial) in [
        ("oteryn:creature.ghost", ghost, 91_010),
        (
            "oteryn:creature.nightstalker",
            "oteryn:item.tibia.i9001",
            91_020,
        ),
        (
            "oteryn:creature.souleater",
            "oteryn:item.tibia.i11675",
            91_030,
        ),
    ] {
        for command in initial..initial + 5 {
            super::questpc7_goblin_fixtures::stalker_death(
                owner, session, species, body_at, command,
            )
            .await?;
            assert_eq!(
                device(owner, session, cage, sample.clone(), Some(appearance)).await?,
                UseDisposition::Committed
            );
        }
    }
    relocate(owner, session, sinclair_side).await?;
    assert_eq!(
        conversation(owner, session, sinclair, &["hi", "research", "yes", "yes"]).await?,
        NpcIntentDisposition::Ok
    );
    assert_eq!(
        super::questpc7_ferumbras_fixtures::value(owner, session, &format!("{TRACK}mission01"))
            .await?,
        6
    );
    let samples: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_quest_corpse_samples WHERE decay_transaction_id IS NOT NULL",
    )
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(samples, 16);
    Ok(())
}
