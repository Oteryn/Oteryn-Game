//! Slice from an active island's ladder landing. Fandom Nightmare_Teddy_Quest/Spoiler
//! requires participation in six Terrorsleep kills before using the drawers.
use super::{
    TestResult, classic_quest_native_fixtures as classic,
    fixture::debug,
    qc_pinned_world,
    quest_catalogue_chests_fixtures::{CatalogueChest, cases},
    quest_world_callbacks_fixtures::local,
    questpc6_native_goals_fixtures as kills,
    source_map_walk_fixtures::{Place, Walk, tile, walk_premium},
};
use crate::gameplay_transport::connection::FreshAdmissionAuthority as _;
use oteryn_gameplay_quests::quest::{native_kill_goals, world_callbacks::Position};
use oteryn_protocol_oteryn::world_spatial::{
    CAPABILITY_DIAGONAL_MOVEMENT_V1, CAPABILITY_PACED_MOVEMENT_V1,
};
use std::time::Instant;

fn drawers() -> TestResult<CatalogueChest> {
    let mut matches = cases()?
        .into_iter()
        .filter(|c| c.claim.ends_with(".nightmare_teddy_quest"));
    let chest = matches.next().ok_or("Teddy drawers")?;
    assert!(matches.next().is_none());
    Ok(chest)
}

#[test]
fn nightmare_teddy_islet_hunt_and_drawers_slice() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let started = Instant::now();
    let (x, y, floor) = drawers()?.position;
    #[derive(serde::Deserialize)]
    struct Gates {
        ladders: Vec<(u16, u16, u16, i8)>,
    }
    let gates: Gates = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/movement/daily-world-gates.json"
    )))?;
    let (_, sx, sy, z) = gates
        .ladders
        .into_iter()
        .find(|&(_, _, _, z)| -z == floor)
        .ok_or("islet landing")?;
    let start = tile(sx, sy, -z);
    let place = Place {
        from: tile(x, y, floor),
        to: start,
        start,
    };
    walk_premium("nightmare-teddy-slice", place, |w| Box::pin(play(w)))?;
    eprintln!(
        "POSTGRES_CASE_COMPLETED nightmare-teddy-slice duration={:?}",
        started.elapsed()
    );
    Ok(())
}

async fn play(w: &mut Walk<'_, '_, '_, '_>) -> TestResult {
    let chest = drawers()?;
    let (x, y, floor) = chest.position;
    let drawer = Position { x, y, floor };
    let owner = &mut *w.owner;
    let admitted = &mut *w.admitted;
    assert!(
        owner
            .session_premium_gate(admitted.game_session_id)
            .await
            .premium_current()
    );
    let ordinal = qc_pinned_world::ordinal(
        owner
            .bundle_map()
            .ok_or("map")?
            .overlay
            .base()
            .tile(x, y, floor)
            .ok_or("drawers")?,
        chest.appearance,
        Some(chest.unique),
    )?;
    // The distant check precedes the wire command with automatic approach.
    // Check the production owner's reach requirement before that automatic retry.
    let target = super::questpc8_authored_programmes_fixtures::object_target(
        owner,
        tile(x, y, floor),
        ordinal,
    )?;
    super::annihilator_route_fixtures::refuse_distant_use(owner, admitted, &target).await?;
    assert!(
        super::explorer_brooch_journey_fixtures::rewards(w.h, admitted)
            .await?
            .is_empty()
    );
    admitted.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(
            owner.offered_capabilities(),
            &[
                4,
                6,
                11,
                CAPABILITY_PACED_MOVEMENT_V1,
                15,
                18,
                CAPABILITY_DIAGONAL_MOVEMENT_V1,
            ],
        )
        .ok_or("diagonal movement capabilities")?;
    owner
        .runtime
        .lock()
        .await
        .use_classic_creature_deaths()
        .map_err(debug)?;
    kills::prepare(owner, admitted).await?;
    // Borrow only spawn positions from the island catalogue. Its separate
    // twenty-creature diary hunt is not a prerequisite for Nightmare Teddy.
    let island = native_kill_goals::load()?
        .iter()
        .find(|g| g.key.ends_with("/nightmare-isles"))
        .ok_or("island spawns")?;
    let counter = "oteryn:quest-progress/nightmare-teddy/participations";
    classic::walk_to(owner, admitted, drawer, 1).await?;
    assert_ne!(
        classic::use_object(owner, admitted, drawer, ordinal).await?,
        oteryn_protocol_oteryn::world_object::UseDisposition::Committed
    );
    assert!(
        super::explorer_brooch_journey_fixtures::rewards(w.h, admitted)
            .await?
            .is_empty()
    );
    let mut visited = std::collections::BTreeSet::new();
    for p in island
        .origins
        .iter()
        .filter(|p| p.creature.ends_with(".terrorsleep"))
        .take(6)
    {
        let spot = Position {
            x: p.x,
            y: p.y,
            floor: -i8::try_from(p.floor)?,
        };
        assert!(visited.insert((spot.x, spot.y, spot.floor)));
        classic::walk_to(owner, admitted, spot, 1).await?;
        assert!(
            owner
                .refresh_source_party_presence(
                    admitted.runtime_actor.ok_or("hunter")?,
                    admitted.game_session_id,
                )
                .await
        );
        let target = kills::capture_origin(
            owner,
            admitted,
            &p.creature,
            local(spot),
            u16::try_from(visited.len())?,
            true,
        )
        .await?;
        super::creature_death_fixtures::drain_deaths(owner, admitted, &[]).await?;
        owner
            .runtime
            .lock()
            .await
            .remove_test_actor(target)
            .map_err(debug)?;
        assert_eq!(
            super::quest_collect_owed_fixtures::track(w.h, counter).await?,
            i64::try_from(visited.len())?
        );
        if visited.len() == 5 {
            classic::walk_to(owner, admitted, drawer, 1).await?;
            assert_ne!(
                classic::use_object(owner, admitted, drawer, ordinal).await?,
                oteryn_protocol_oteryn::world_object::UseDisposition::Committed
            );
        }
    }
    assert_eq!(visited.len(), 6);
    assert!(
        super::explorer_brooch_journey_fixtures::rewards(w.h, admitted)
            .await?
            .is_empty()
    );
    classic::walk_to(owner, admitted, drawer, 1).await?;
    // Crystal 201189f8 data-global/startup/tables/chest.lua:2877-2885.
    assert_eq!(
        (chest.root.as_str(), chest.quantity),
        ("oteryn:item.tibia.i21982", 1)
    );
    classic::reward(owner, admitted, drawer, ordinal).await?;
    classic::reload_reward(owner, admitted, w.h, &chest.claim, &chest.root).await
}
