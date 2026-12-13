//! Q7 reward-access journeys: Throwing Star, Time Ring, Troll Cave and Wedding Ring.
//!
//! The pinned native map holds each reward room as a closed pocket of walkable tiles, and
//! none of the four has a gate in content (no door, lever, key or callback binds near
//! the chests). The route starts at the far end of the pocket, walks the source tiles
//! and claims through the real use dispatch.
use super::classic_quest_native_fixtures::{reward, use_object, walk_to};
use super::fixture::{Harness, debug};
use super::l6_world_pickups_fixtures::{NativeCrop, native_scene_with_appearances};
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};

use crate::content::native_gameplay::NativeGameplayState;
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_protocol_oteryn::world_object::UseDisposition;

const fn p(x: u16, y: u16, z: i8) -> Position {
    Position { x, y, floor: -z }
}

struct Chest {
    at: Position,
    claim: &'static str,
    item: &'static str,
    quantity: u32,
}

struct Route {
    bytes: &'static [u8],
    region: (u8, u16, u16),
    // Half-open bounds, like `NativeCrop`.
    bounds: (u16, u16, u16, u16),
    start: Position,
}

macro_rules! region {
    ($file:literal) => {
        include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../content/world/placements/",
            $file
        ))
    };
}

const THROWING_STAR: [Chest; 1] = [Chest {
    at: p(32522, 32111, 15),
    claim: "oteryn:reward-claim.kv.throwingstar",
    item: "oteryn:item.tibia.i3287",
    quantity: 10,
}];

const TIME_RING: [Chest; 3] = [
    Chest {
        at: p(33038, 32171, 9),
        claim: "oteryn:reward-claim.kv.timering1",
        item: "oteryn:item.tibia.i3076",
        quantity: 1,
    },
    Chest {
        at: p(33039, 32171, 9),
        claim: "oteryn:reward-claim.kv.timering2",
        item: "oteryn:item.tibia.i3053",
        quantity: 1,
    },
    Chest {
        at: p(33040, 32171, 9),
        claim: "oteryn:reward-claim.kv.timering3",
        item: "oteryn:item.tibia.i3082",
        quantity: 1,
    },
];

// Both boxes share one claim: the first claimed box is the chosen reward.
const TROLL_CAVE: [Chest; 2] = [
    Chest {
        at: p(33143, 31719, 10),
        claim: "oteryn:reward-claim.kv.trollcave1",
        item: "oteryn:item.tibia.i3083",
        quantity: 1,
    },
    Chest {
        at: p(33143, 31721, 10),
        claim: "oteryn:reward-claim.kv.trollcave1",
        item: "oteryn:item.tibia.i3372",
        quantity: 1,
    },
];

const WEDDING_RING: [Chest; 2] = [
    Chest {
        at: p(33158, 31621, 15),
        claim: "oteryn:reward-claim.kv.weddingring1",
        item: "oteryn:item.tibia.i3085",
        quantity: 1,
    },
    Chest {
        at: p(33158, 31622, 15),
        claim: "oteryn:reward-claim.kv.weddingring2",
        item: "oteryn:item.tibia.i3004",
        quantity: 1,
    },
];

fn route(name: &str) -> TestResult<Route> {
    Ok(match name {
        "throwing-star" => Route {
            bytes: region!("region-z15-x127-y125.b3"),
            region: (15, 127, 125),
            bounds: (32514, 32106, 32532, 32122),
            start: p(32520, 32120, 15),
        },
        "time-ring" => Route {
            bytes: region!("region-z09-x129-y125.b3"),
            region: (9, 129, 125),
            bounds: (33030, 32170, 33049, 32184),
            start: p(33039, 32183, 9),
        },
        "troll-cave" => Route {
            bytes: region!("region-z10-x129-y123.b3"),
            region: (10, 129, 123),
            bounds: (33136, 31715, 33146, 31728),
            start: p(33136, 31722, 10),
        },
        "wedding-ring" => Route {
            bytes: region!("region-z15-x129-y123.b3"),
            region: (15, 129, 123),
            bounds: (33151, 31617, 33161, 31629),
            start: p(33156, 31627, 15),
        },
        _ => return Err("unknown Q7 route".into()),
    })
}

pub(super) fn run(name: &'static str) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let started = std::time::Instant::now();
    let start = route(name)?.start;
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(name, 256 << 20, move || {
        super::quest_world_callbacks_fixtures::scenario(
            &format!("classic-native-q7-{name}"),
            start,
            false,
        )
    })?;
    println!(
        "POSTGRES_CASE_COMPLETED classic-native-q7-{name} duration={:?}",
        started.elapsed()
    );
    Ok(())
}

pub(super) fn world(
    native: &NativeGameplayState,
    name: &str,
) -> TestResult<crate::map::boot::BundleWorld> {
    let route = route(name)?;
    native_scene_with_appearances(
        native,
        vec![NativeCrop {
            bytes: route.bytes,
            region: route.region,
            bounds: route.bounds,
            start: (route.start.x, route.start.y),
            expected: vec![],
        }],
        &[],
        &[],
    )
}

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    name: &str,
) -> TestResult {
    match name {
        "throwing-star" => claim_all(owner, admitted, h, &THROWING_STAR).await,
        "time-ring" => claim_all(owner, admitted, h, &TIME_RING).await,
        "wedding-ring" => claim_all(owner, admitted, h, &WEDDING_RING).await,
        "troll-cave" => {
            let [chosen, other] = &TROLL_CAVE;
            walk_to(owner, admitted, chosen.at, 1).await?;
            reward(owner, admitted, chosen.at, 1).await?;
            // The second box answers to the claim the first one already spent.
            walk_to(owner, admitted, other.at, 1).await?;
            assert_eq!(
                use_object(owner, admitted, other.at, 1).await?,
                UseDisposition::NothingToUse,
                "{} second box",
                other.claim
            );
            reloaded(owner, admitted, h, chosen).await
        }
        _ => Err("unknown Q7 route".into()),
    }
}

async fn claim_all(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    chests: &[Chest],
) -> TestResult {
    for chest in chests {
        walk_to(owner, admitted, chest.at, 1).await?;
        reward(owner, admitted, chest.at, 1).await?;
    }
    for chest in chests {
        reloaded(owner, admitted, h, chest).await?;
    }
    Ok(())
}

// The reward is in the reloaded backpack once, and its mint receipt names the claim.
async fn reloaded(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    h: &Harness,
    chest: &Chest,
) -> TestResult {
    let fence = admitted.item_fence.ok_or("reward fence")?;
    let bag = owner
        .root
        .read_character_backpack(owner.character, fence.character_id)
        .await
        .map_err(debug)?
        .ok_or("reloaded backpack")?;
    let rewards: Vec<_> = bag
        .entries
        .iter()
        .map(|entry| &entry.item)
        .filter(|entry| entry.definition.production_key == chest.item)
        .collect();
    assert_eq!(rewards.len(), 1, "{}", chest.claim);
    assert_eq!(
        rewards[0].quantity.to_string(),
        chest.quantity.to_string(),
        "{}",
        chest.claim
    );
    let receipts: Vec<Vec<u8>> = sqlx::query_scalar(
        "SELECT uuid_send(item_instance_id) FROM game_reward_claim_mint_receipts
         WHERE character_id=encode($1,'hex')::uuid AND claim_production_key=$2 LIMIT 2",
    )
    .bind(fence.character_id.as_bytes().as_slice())
    .bind(chest.claim)
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(receipts, vec![rewards[0].item_instance_id.to_vec()]);
    Ok(())
}
