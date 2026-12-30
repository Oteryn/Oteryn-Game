use super::classic_quests_fixtures::progress;
use super::fixture::Harness;
use super::l6_world_pickups_fixtures::{ExpectedTile, NativeCrop, native_scene_with_appearances};
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use crate::durability::character_authority::ReconciledCharacterAuthority;
use crate::map::view::MapFacts;
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_protocol_oteryn::world_object::{UseDisposition, WorldObjectTarget};

const EXPLORER: Position = Position {
    x: 33007,
    y: 32607,
    floor: -8,
};
pub(super) const START: Position = Position {
    x: 33008,
    ..EXPLORER
};
const SKELETON: &str = "oteryn:quest-progress/quest/u10_80/the_great_dragon_hunt/warrior_skeleton";
const GUILD: &str = "oteryn:quest-progress/quest/u9_80/adventurers_guild/quest_line";

pub(super) fn world(
    native: &crate::content::native_gameplay::NativeGameplayState,
) -> TestResult<crate::map::boot::BundleWorld> {
    native_scene_with_appearances(
        native,
        vec![
            NativeCrop {
                bytes: include_bytes!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../../../content/world/placements/region-z08-x128-y127.b3"
                )),
                region: (8, 128, 127),
                bounds: (33005, 32606, 33009, 32608),
                start: (START.x, START.y),
                expected: vec![ExpectedTile {
                    position: (33007, 32607),
                    ids: vec![351, 21412],
                    counted_entry: None,
                }],
            },
            NativeCrop {
                bytes: include_bytes!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../../../content/world/placements/region-z05-x128-y127.b3"
                )),
                region: (5, 128, 127),
                bounds: (33009, 32638, 33011, 32639),
                start: (33009, 32638),
                expected: vec![ExpectedTile {
                    position: (33010, 32638),
                    ids: vec![231, 13501],
                    counted_entry: None,
                }],
            },
            NativeCrop {
                bytes: include_bytes!("../../../../../../../content/world/placements/region-z07-x128-y127.b3"),
                region: (7, 128, 127), bounds: (32989, 32622, 32991, 32624), start: (32990, 32623),
                expected: vec![ExpectedTile { position: (32989, 32623), ids: vec![231], counted_entry: None }],
            },
        ],
        &[],
        &[],
    )
}

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    h: &Harness,
    authority: &ReconciledCharacterAuthority<'_, '_>,
) -> TestResult {
    let key = oteryn_world_bundle::bundle::placement_key(-8, 33007, 32607, 1)
        .ok_or("explorer placement")?;
    let mut placement = owner
        .bundle_map()
        .ok_or("explorer map")?
        .overlay
        .base()
        .digest()
        .to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    assert_eq!(progress(owner, admitted, authority, SKELETON).await?, 0);
    owner
        .states
        .chat
        .admit(admitted.game_session_id, "Dragon hunter", owner.owner_now());
    let mut session = *admitted;
    for (command_id, expected) in [
        (1, UseDisposition::Committed),
        (2, UseDisposition::Rejected),
    ] {
        let target = WorldObjectTarget {
            placement: placement.clone(),
            expected_revision: owner
                .bundle_map()
                .ok_or("explorer map")?
                .facts
                .object_revision(key),
        };
        let reply = super::questpc8_authored_programmes_fixtures::use_target(
            owner, &mut session, command_id, &target,
        ).await?;
        assert_eq!(reply, expected);
    }
    assert_eq!(progress(owner, admitted, authority, SKELETON).await?, 1);
    assert_eq!(progress(owner, admitted, authority, GUILD).await?, 1);
    let leather: i64 = sqlx::query_scalar("SELECT count(*) FROM game_item_instances WHERE lifecycle=1 AND definition_production_key='oteryn:item.tibia.i5882'")
        .fetch_one(&h.pool).await?;
    assert_eq!(leather, 1);

    let hoard = crate::map::overlay::TilePos {
        x: 33010,
        y: 32638,
        floor: -5,
    };
    super::questpc8_mystery_geometry_fixtures::arrive(
        owner,
        admitted,
        crate::map::overlay::TilePos { x: 33009, ..hoard },
    )
    .await?;
    let target = super::questpc8_authored_programmes_fixtures::object_target(owner, hoard, 1)?;
    let kills = "oteryn:quest-progress/quest/u10_80/the_great_dragon_hunt/dragon_counter";
    let claims = "oteryn:quest-progress/quest/u10_80/the_great_dragon_hunt/achievement";
    for (count, completed, command, expected) in [
        (49, 9, 3, UseDisposition::Rejected),
        (50, 9, 4, UseDisposition::Committed),
    ] {
        if count == 49 {
        super::qengine_outfit_stories_fixtures::seed_quest_prerequisites(
            h,
            owner,
            admitted,
            &[(kills.into(), count), (claims.into(), completed)],
            200 + u8::try_from(command)?,
        )
        .await?;
        owner
            .refresh_quest_session(admitted.game_session_id, false)
            .await;
        } else {
            use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
            let native = owner.active_generation.and_then(|g| g.native_gameplay()).ok_or("native content")?;
            native.install_companion_policies(&mut *owner.runtime.lock().await).map_err(super::fixture::debug)?;
            let at = crate::map::overlay::TilePos { x: 32990, y: 32623, floor: -7 };
            super::questpc8_mystery_geometry_fixtures::arrive(owner, admitted, at).await?;
            let spawn = crate::foundation::MovementLocalPosition { x: 32989, y: 32623, floor: 7 };
            let first = super::qengine_kill_stories_fixtures::queue_death_at(owner, admitted, "oteryn:creature.dragon_lord", 24001, None, Some(spawn)).await?;
            super::qengine_kill_stories_fixtures::drain_deaths(owner, admitted, &[first]).await?;
            assert_eq!(progress(owner, admitted, authority, kills).await?, 50);
            super::qengine_kill_stories_fixtures::queue_death_at(owner, admitted, "oteryn:creature.dragon_lord", 24002, None, Some(spawn)).await?;
            super::questpc8_mystery_geometry_fixtures::arrive(owner, admitted, crate::map::overlay::TilePos { x: 33009, ..hoard }).await?;
        }
        assert_eq!(
            super::questpc8_authored_programmes_fixtures::use_target(
                owner,
                &mut session,
                command,
                &target
            )
            .await?,
            expected
        );
    }
    let minted: String = sqlx::query_scalar(
        "SELECT i.definition_production_key FROM game_reward_claim_mint_receipts m
         JOIN game_item_instances i USING (item_instance_id)
         WHERE m.game_session_id=encode($1,'hex')::uuid AND m.command_id=4",
    )
    .bind(admitted.game_session_id.as_bytes().as_slice())
    .fetch_one(&h.pool)
    .await?;
    let description = match minted.as_str() {
        "oteryn:item.tibia.i3035" => "some platinum coins",
        "oteryn:item.tibia.i3029" => "some gems",
        "oteryn:item.tibia.i3089" => "a precious ring",
        "oteryn:item.tibia.i3039" => "a red gem",
        "oteryn:item.tibia.i237" => "some mana potions",
        "oteryn:item.tibia.i236" => "some health potions",
        _ => return Err(format!("unexpected hoard reward {minted}").into()),
    };
    let expected_message = format!("It is impossible to take along all of the treasures here. But you pick out {description}");
    let messages = owner.states.chat.drain(admitted.game_session_id);
    assert_eq!(messages.iter().filter(|line| matches!(line,
        oteryn_protocol_oteryn::chat::ChatLine::Private { text, .. } if text == &expected_message)).count(), 1);
    super::qengine_kill_stories_fixtures::drain_deaths(owner, admitted, &[]).await?;
    assert_eq!(progress(owner, admitted, authority, kills).await?, 0);
    assert_eq!(progress(owner, admitted, authority, claims).await?, 10);
    let grants: i64 = sqlx::query_scalar("SELECT count(*) FROM game_account_achievements WHERE achievement_key='oteryn:achievement/hoard_of_the_dragon'").fetch_one(&h.pool).await?;
    assert_eq!(grants, 1);
    assert_eq!(
        super::questpc8_authored_programmes_fixtures::use_target(owner, &mut session, 5, &target)
            .await?,
        UseDisposition::StaleState
    );
    let current = super::questpc8_authored_programmes_fixtures::object_target(owner, hoard, 1)?;
    assert_eq!(
        super::questpc8_authored_programmes_fixtures::use_target(owner, &mut session, 6, &current)
            .await?,
        UseDisposition::Rejected
    );
    Ok(())
}
