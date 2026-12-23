//! Drive the shipped ritual and fountain through the world object wire path.
use super::fixture::{Harness, debug};
use super::l6_world_pickups_fixtures::{ExpectedTile, NativeCrop, native_crop};
use super::quest_world_callbacks_fixtures::{offering, wire};
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::map::{overlay::TilePos, view::MapFacts};
use oteryn_gameplay_quests::quest::{QuestStateCatalogue, lions_rock::QUESTLINE, world_callbacks};
use oteryn_protocol_oteryn::world_object::{UseDisposition, WorldObjectTarget};

pub(super) const NAME: &str = "lions-rock/ritual";
const CLAIM: &str = "oteryn:quest-callback/lions-rock/fountain";
const RITUAL: &str = "oteryn:quest-callback/lions-rock/ritual";

pub(super) fn source() -> TestResult<world_callbacks::NativeSelector> {
    let callbacks = world_callbacks::load()?;
    callbacks
        .into_iter()
        .find(|c| c.key == CLAIM)
        .and_then(|c| c.selector.native)
        .ok_or_else(|| "fountain native selector".into())
}

pub(super) fn world(
    native: &crate::content::native_gameplay::NativeGameplayState,
) -> TestResult<crate::map::boot::BundleWorld> {
    let source = source()?;
    let at = source.position;
    native_crop(
        native,
        NativeCrop {
            bytes: include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../../content/world/placements/region-z09-x129-y126.b3"
            )),
            region: (9, 129, 126),
            bounds: (at.x - 8, at.y - 5, at.x + 9, at.y + 6),
            start: (at.x, at.y - 1),
            expected: vec![ExpectedTile {
                position: (at.x, at.y),
                ids: vec![543, u32::from(source.appearance)],
                counted_entry: None,
            }],
        },
    )
}

pub(super) fn catalogue(original: &QuestStateCatalogue) -> TestResult<QuestStateCatalogue> {
    let transition = |key| original.transition(key).cloned().ok_or("ritual transition");
    let ritual = transition(RITUAL)?;
    let claim = transition(CLAIM)?;
    let mut tracks = ritual
        .effects
        .iter()
        .map(|effect| original.track(&effect.track).cloned().ok_or("ritual track"))
        .collect::<Result<Vec<_>, _>>()?;
    let journal = tracks
        .iter_mut()
        .find(|track| track.key == QUESTLINE)
        .ok_or("journal track")?;
    journal.initial = 9;
    QuestStateCatalogue::new(original.content_revision(), tracks, vec![ritual, claim])
        .map_err(debug)
}

pub(super) async fn exercise(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    fence: CurrentCharacterGameplayFence,
    full: bool,
) -> TestResult {
    let callbacks = owner.callback_content();
    let ritual = callbacks.iter().find(|c| c.key == RITUAL).ok_or("ritual")?;
    let claim = callbacks.iter().find(|c| c.key == CLAIM).ok_or("claim")?;
    let source = source()?;
    let at = source.position;
    let map = owner.bundle_map().ok_or("map")?;
    let key = oteryn_world_bundle::bundle::placement_key(at.floor, at.x, at.y, source.ordinal)
        .ok_or("placement")?;
    let mut placement = map.overlay.base().digest().to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    let use_ = async |admitted: &mut AdmittedSession,
                      id,
                      expected_revision|
           -> TestResult<UseDisposition> {
        let target = WorldObjectTarget {
            placement: placement.clone(),
            expected_revision,
        };
        let payload =
            oteryn_protocol_oteryn::world_object::encode_use_intent(&target).map_err(debug)?;
        let response = wire(owner, admitted, id, 2, payload).await?;
        oteryn_protocol_oteryn::world_object::decode_use_result(&response).map_err(debug)
    };
    let live = || -> TestResult<u16> {
        let tile = map
            .overlay
            .base()
            .tile(at.x, at.y, at.floor)
            .ok_or("tile")?;
        let (id, _) = tile
            .ids()
            .iter()
            .zip(tile.depths())
            .filter(|(_, d)| **d == 0)
            .nth(usize::from(source.ordinal))
            .ok_or("source ordinal")?;
        Ok(map
            .facts
            .base_entry(
                TilePos {
                    x: at.x,
                    y: at.y,
                    floor: at.floor,
                },
                source.ordinal,
                *id,
            )
            .ok_or("live source")?
            .appearance_id)
    };
    assert_eq!(use_(admitted, 1, 0).await?, UseDisposition::Rejected);
    assert_eq!(live()?, source.appearance);
    for (n, gem) in ritual.offerings.iter().enumerate() {
        offering(owner, fence.item_fence(), gem, u64::try_from(n)? + 1).await?;
    }
    assert_eq!(use_(admitted, 2, 0).await?, UseDisposition::Committed);
    let fountain = ritual.effects.transform.ok_or("fountain appearance")?;
    assert_eq!(live()?, fountain);
    assert_eq!(map.facts.object_revision(key), 1);

    if full {
        let native = owner
            .active_generation
            .and_then(|g| g.native_gameplay())
            .ok_or("native")?;
        let bag = crate::gameplay_transport::item_ref_admission::generation_item_facts(
            native,
            &crate::durability::item_mint::TypedDefinitionRef {
                family: "Item".into(),
                production_key: "oteryn:item.tibia.i2854".into(),
                revision_ref: "definition-r1".into(),
            },
        )
        .map_err(debug)?;
        let occupied: i64 = sqlx::query_scalar("SELECT count(*) FROM game_item_container_entries")
            .fetch_one(&h.pool)
            .await?;
        let mut ordinal = 9000;
        for _ in occupied..i64::from(bag.container_capacity.ok_or("bag capacity")?) {
            super::qengine_voucher_stories_fixtures::mint(owner, admitted, 3031, 100, &mut ordinal)
                .await?;
        }
    }

    // The fountain USE is new input: wait for the world action clock of the ritual.
    super::m44_source_lifecycle_fixtures::wait_for_world_action(owner, admitted).await?;
    if full {
        assert_eq!(use_(admitted, 3, 1).await?, UseDisposition::Rejected);
    } else {
        owner
            .states
            .quest_callbacks
            .interrupt_after_commit
            .store(true, std::sync::atomic::Ordering::Release);
        assert!(use_(admitted, 3, 1).await.is_err());
        assert_eq!(
            live()?,
            fountain,
            "the acknowledged projection is still pending"
        );
        assert!(owner.has_pending_quest_callback(admitted.game_session_id));
        assert!(
            owner
                .reconcile_quest_callbacks(admitted.game_session_id)
                .await
        );
        assert_eq!(use_(admitted, 3, 1).await?, UseDisposition::Committed);
    }
    let clock = &claim.state_operations[0].track;
    let (journal, time, mints): (i64, i64, i64) = sqlx::query_as(
        "SELECT coalesce((SELECT value FROM game_character_quest_tracks WHERE track_key=$1),-1),
                coalesce((SELECT value FROM game_character_quest_tracks WHERE track_key=$2),-1),
                (SELECT count(*) FROM game_quest_reward_sources WHERE transition_key=$3)",
    )
    .bind(QUESTLINE)
    .bind(clock)
    .bind(CLAIM)
    .fetch_one(&h.pool)
    .await?;
    if full {
        assert_eq!((journal, time, mints), (10, -1, 0));
        assert_eq!(live()?, fountain);
        assert_eq!(map.facts.object_revision(key), 1);
        return Ok(());
    }

    assert_eq!((journal, mints), (11, 1));
    assert!(time > 0);
    assert_eq!(live()?, source.appearance);
    assert_eq!(map.facts.object_revision(key), 2);
    let (item, owns_mount, atomic): (String, bool, bool) = sqlx::query_as(
        "SELECT s.plan #>> '{give,item}', (s.plan #>> '{world_reward_draw,owns_mount}')::boolean,
                s.created_xact_id=q.created_xact_id AND m.created_xact_id=q.created_xact_id
         FROM game_quest_reward_sources s
         JOIN game_character_quest_receipts q USING(character_id,cause_id,cause_ordinal,transition_key)
         JOIN game_reward_claim_mint_receipts m ON m.transaction_id=s.mint_transaction_id
         WHERE s.transition_key=$1",
    ).bind(CLAIM).fetch_one(&h.pool).await?;
    let ordinary = claim.item_reward().as_ref().ok_or("ordinary prize")?;
    let pool = claim
        .effects
        .mount_filtered_rewards
        .as_ref()
        .ok_or("prize pool")?;
    assert!(!owns_mount);
    assert!(
        atomic
            && pool
                .eligible_items(ordinary, owns_mount)
                .any(|key| key == item)
    );

    for (n, gem) in ritual.offerings.iter().enumerate() {
        offering(owner, fence.item_fence(), gem, u64::try_from(n)? + 11).await?;
    }
    super::m44_source_lifecycle_fixtures::wait_for_world_action(owner, admitted).await?;
    assert_eq!(
        use_(admitted, 4, 2).await?,
        UseDisposition::Rejected,
        "cooldown blocks a second ritual"
    );
    assert_eq!(map.facts.object_revision(key), 2);
    let consumed: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_quest_callback_consumptions WHERE transition_key=$1",
    )
    .bind(RITUAL)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(consumed, i64::try_from(ritual.offerings.len())?);
    Ok(())
}
