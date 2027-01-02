//! Real-world journeys use the same pinned bundle and native content as `serve`.
use super::*;
use crate::map::boot::BundleWorld;
use crate::map::overlay::TilePos;
use std::collections::{BTreeMap, VecDeque};
use std::path::Path;

#[path = "client_row_wheel.rs"]
mod client_row_wheel;

#[path = "full_e2ef3.rs"]
mod full_e2ef3;

#[path = "general_stats.rs"]
mod general_stats;

pub(super) mod harness_support;
use harness_support::logout_retrying_busy;

#[path = "creature_sweep.rs"]
mod creature_sweep;
#[path = "interaction_sweep.rs"]
mod interaction_sweep;
#[path = "item_sweep.rs"]
mod item_sweep;
#[path = "look_sweep.rs"]
mod look_sweep;
#[path = "mp/mount.rs"]
mod mp;
#[path = "quest_sweep.rs"]
mod quest_sweep;
#[path = "seen.rs"]
mod seen;
pub(in crate::qualification) use mp::legacy_d150;
#[path = "npc_lookup.rs"]
mod npc_lookup;
#[path = "npc_sweep.rs"]
mod npc_sweep;

include!("character_core.rs");
include!("character_release.rs");
include!("e2e_row_batch.rs");
include!("floor_journey.rs");
include!("full_e2ef7_mount.rs");
include!("full_row_c03_mount.rs");
include!("full_row_c12_mount.rs");
include!("client_row_c01_mount.rs");
include!("client_row_c02_mount.rs");
include!("client_row_c03_mount.rs");
include!("client_row_c04_mount.rs");
include!("client_row_c05_mount.rs");
include!("client_row_c06_mount.rs");
include!("client_row_c07_mount.rs");
include!("client_row_c09_mount.rs");
include!("client_row_c10_mount.rs");
include!("client_row_c11_mount.rs");
include!("client_row_c12_mount.rs");
include!("client_row_c13_mount.rs");
include!("client_row_c14_mount.rs");
include!("client_row_c15_mount.rs");
include!("client_row_c16a_mount.rs");
include!("client_row_c16b_mount.rs");
include!("client_row_c16c_mount.rs");
include!("client_row_c16d_mount.rs");
include!("client_row_c17a_mount.rs");
include!("client_row_c17b_mount.rs");
include!("client_row_c17d_mount.rs");
include!("client_row_c18a_mount.rs");
include!("client_row_c18b_mount.rs");
include!("client_row_c20a_mount.rs");
include!("client_row_c20b_mount.rs");
include!("client_row_c20c_mount.rs");
include!("client_row_c20d_mount.rs");
include!("client_row_e01_mount.rs");
include!("client_row_i01_mount.rs");
include!("client_row_i03_mount.rs");
include!("client_row_i04_mount.rs");
include!("client_row_i05_mount.rs");
include!("client_row_i06_mount.rs");
include!("client_row_i07_mount.rs");
include!("client_row_i08_mount.rs");
include!("client_row_i09_mount.rs");
include!("client_row_i10_mount.rs");
include!("client_row_i11_mount.rs");
include!("client_row_i12_mount.rs");
include!("client_row_i13_mount.rs");
include!("client_row_i14_mount.rs");
include!("client_row_i15_mount.rs");
include!("client_row_i16_mount.rs");
include!("client_row_m01_mount.rs");
include!("client_row_m02_mount.rs");
include!("client_row_m03_mount.rs");
include!("client_row_m04_mount.rs");
include!("client_row_m05_mount.rs");
include!("client_row_m06_mount.rs");
include!("client_row_m07_mount.rs");
include!("client_row_m08_mount.rs");
include!("client_row_m09_mount.rs");
include!("client_row_m10_mount.rs");
include!("client_row_m11a_mount.rs");
include!("client_row_m11b_mount.rs");
include!("client_row_n01_mount.rs");
include!("client_row_n02_mount.rs");
include!("client_row_n03_mount.rs");
include!("client_row_n04_mount.rs");
include!("client_row_c08_mount.rs");
include!("client_row_c17c_mount.rs");
include!("client_row_c19a_mount.rs");
include!("client_row_e02_mount.rs");
include!("client_row_e03_mount.rs");
#[path = "client_row_e04.rs"]
mod client_row_e04;
include!("client_row_e05_mount.rs");
include!("client_row_e06_mount.rs");
include!("client_row_e07_mount.rs");
include!("client_row_e08_mount.rs");
include!("client_row_e09_mount.rs");
include!("client_row_e10_mount.rs");
include!("client_row_e12_mount.rs");
include!("client_row_p01_mount.rs");
include!("client_row_p02_mount.rs");
include!("client_row_p03_mount.rs");
include!("client_row_p04_mount.rs");
include!("client_row_p05_mount.rs");
include!("client_row_p06_mount.rs");
include!("client_row_p07_mount.rs");
include!("client_row_p08_mount.rs");
include!("client_row_p09_mount.rs");
include!("client_row_p10_mount.rs");
include!("client_row_p11_mount.rs");
include!("client_row_p12a_mount.rs");
include!("client_row_p12c_mount.rs");
include!("client_row_p13_mount.rs");
include!("client_row_p14_mount.rs");
include!("client_row_p15_mount.rs");
include!("client_row_p16_mount.rs");
include!("client_row_p17_mount.rs");
include!("client_row_p18_mount.rs");
include!("client_row_p19_mount.rs");
include!("client_row_p20_mount.rs");
include!("client_row_p21_mount.rs");
include!("client_row_p23c_mount.rs");
include!("client_row_s01_mount.rs");
include!("client_row_s02_mount.rs");
include!("client_row_s03_mount.rs");
include!("client_row_s04a_mount.rs");
include!("client_row_s04b_mount.rs");
include!("client_row_s18_mount.rs");
include!("client_row_w01a_mount.rs");
include!("client_row_w01b_mount.rs");
include!("client_row_w01c_mount.rs");
include!("client_row_w02_mount.rs");
include!("client_row_w03_mount.rs");
include!("client_row_w04_mount.rs");
include!("client_row_w05a_mount.rs");
include!("client_row_w05c_mount.rs");
include!("client_row_w10_mount.rs");
include!("client_row_w11_mount.rs");
include!("client_row_w12_mount.rs");
include!("client_row_w13_mount.rs");
include!("client_row_s06_mount.rs");
include!("client_row_s08_mount.rs");
include!("client_row_s13c_mount.rs");
include!("client_row_s13b_mount.rs");
include!("client_row_s13a_mount.rs");
include!("client_row_s15b_mount.rs");
include!("client_row_s04c_mount.rs");
include!("client_row_s07_mount.rs");
include!("client_row_s16b_mount.rs");
include!("client_row_s09_mount.rs");
include!("client_row_s05_mount.rs");
include!("client_row_s10_mount.rs");
include!("client_row_s16a_mount.rs");
include!("client_row_s11_mount.rs");
include!("client_row_w15a_mount.rs");
include!("client_row_w15b_mount.rs");
include!("client_row_w15d_mount.rs");
include!("client_row_w16_mount.rs");
include!("client_row_w17_mount.rs");
include!("client_row_w19a_mount.rs");
include!("client_row_w20a_mount.rs");
include!("client_row_w20b_mount.rs");
include!("client_row_w22a_mount.rs");
include!("client_row_w22b_mount.rs");
include!("client_row_w23_mount.rs");
include!("client_row_w24_mount.rs");
include!("client_row_n07a_mount.rs");
include!("client_row_n07b_mount.rs");
include!("client_row_n07c_mount.rs");
include!("client_row_n07d_mount.rs");
include!("full_row_c09_mount.rs");
include!("full_row_c06_mount.rs");
include!("full_row_c02_mount.rs");
include!("full_row_c01_mount.rs");
include!("full_row_w22b_mount.rs");
include!("full_row_c05_mount.rs");
include!("full_row_c04_mount.rs");
include!("full_row_w18_mount.rs");
include!("full_row_c11_mount.rs");
include!("full_row_w19a_mount.rs");
include!("full_row_w01b_mount.rs");
include!("full_row_w23_mount.rs");
include!("full_row_w15d_mount.rs");
include!("full_row_w15a_mount.rs");
include!("full_row_w10_mount.rs");
include!("full_row_w08_mount.rs");
include!("full_row_w24_mount.rs");
include!("full_row_w25_mount.rs");
include!("full_row_a01_mount.rs");
include!("full_row_a13_mount.rs");
include!("full_row_a14_mount.rs");
include!("full_row_a15_mount.rs");
include!("full_row_a16_mount.rs");
include!("full_row_a17_mount.rs");
include!("full_row_a18_mount.rs");
include!("full_row_a19_mount.rs");
include!("full_row_a20_mount.rs");
include!("full_row_a21_mount.rs");
include!("full_row_a22_mount.rs");
include!("full_row_a23_mount.rs");
include!("full_row_a24_mount.rs");
include!("full_row_a25_mount.rs");
include!("full_row_a26_mount.rs");
include!("full_row_a27_mount.rs");
include!("full_row_a28_mount.rs");
include!("full_row_a29_mount.rs");
include!("full_row_a30_mount.rs");
include!("full_row_a31_mount.rs");
include!("full_row_a32_mount.rs");
include!("full_row_a33_mount.rs");
include!("full_row_a34_mount.rs");
include!("full_row_a35_mount.rs");
include!("full_row_a36_mount.rs");
include!("full_row_a37_mount.rs");
include!("full_row_a38_mount.rs");
include!("full_row_a12_mount.rs");
include!("full_row_a10_mount.rs");
include!("full_row_a03_mount.rs");
include!("full_row_a07_mount.rs");
include!("full_row_a05_mount.rs");
include!("full_row_a06_mount.rs");
include!("full_row_a09_mount.rs");
include!("full_row_a04_mount.rs");
include!("full_row_w22a_mount.rs");
include!("full_row_w15b_mount.rs");
include!("full_row_w11_mount.rs");
include!("full_row_w05a_mount.rs");
include!("full_row_w03_mount.rs");
include!("full_row_w01a_mount.rs");
#[path = "full_e2ef6.rs"]
mod full_e2ef6;
include!("full_row_s16b_mount.rs");
include!("full_row_s15b_mount.rs");
include!("full_row_s10_mount.rs");
include!("full_row_s07_mount.rs");
include!("full_row_s06_mount.rs");
include!("full_row_s05_mount.rs");
include!("full_row_p07_mount.rs");
include!("full_row_w17_mount.rs");
include!("full_row_w16_mount.rs");
include!("full_row_w13_mount.rs");
include!("full_row_w12_mount.rs");
include!("full_row_w05c_mount.rs");
include!("full_row_w04_mount.rs");
include!("full_row_w02_mount.rs");
include!("full_row_w01c_mount.rs");
include!("full_row_s13c_mount.rs");
include!("full_row_s04c_mount.rs");
include!("full_row_s04a_mount.rs");
include!("full_row_s02_mount.rs");
include!("full_row_p23c_mount.rs");
include!("full_row_p20_mount.rs");
include!("full_row_p18_mount.rs");
include!("full_row_p17_mount.rs");
include!("full_row_p15_mount.rs");
include!("full_row_p14_mount.rs");
include!("full_row_p13_mount.rs");
include!("full_row_p12c_mount.rs");
include!("full_row_p12a_mount.rs");
include!("full_row_p11_mount.rs");
include!("full_row_p09_mount.rs");
include!("full_row_p08_mount.rs");
include!("full_row_p06_mount.rs");
include!("full_row_p05_mount.rs");
include!("full_row_p04_mount.rs");
include!("full_row_p03_mount.rs");
include!("full_row_p02_mount.rs");
include!("full_row_p01_mount.rs");
include!("full_row_e10_mount.rs");
include!("full_row_e09_mount.rs");
include!("full_row_e08_mount.rs");
include!("full_row_e06_mount.rs");
include!("full_row_i11_mount.rs");
include!("full_row_i10_mount.rs");
include!("full_row_i05_mount.rs");
include!("full_row_m11b_mount.rs");
include!("full_row_m11a_mount.rs");
include!("full_row_m08_mount.rs");
include!("full_row_c18b_mount.rs");
include!("full_row_c17b_mount.rs");
include!("full_row_c10_mount.rs");
include!("full_row_c07_mount.rs");
include!("full_row_e12_mount.rs");
include!("full_row_i14_mount.rs");
include!("full_row_i03_mount.rs");
include!("full_row_m10_mount.rs");
include!("full_row_m09_mount.rs");
include!("full_row_m06_mount.rs");
include!("full_row_c15_mount.rs");
include!("full_row_c08_mount.rs");
include!("full_row_c19b_mount.rs");
include!("full_row_g01_mount.rs");
include!("full_row_g02_mount.rs");
include!("full_row_g03_mount.rs");
include!("full_row_g04_mount.rs");
include!("full_row_g05_mount.rs");
include!("full_row_g06_mount.rs");
include!("full_row_g07_mount.rs");
include!("full_row_g08_mount.rs");
include!("full_row_g09_mount.rs");
include!("full_row_g10_mount.rs");
include!("full_row_g11_mount.rs");
include!("full_row_g12_mount.rs");
include!("full_row_g13_mount.rs");
include!("full_row_g14_mount.rs");
include!("full_row_g15_mount.rs");
include!("full_row_g16_mount.rs");
include!("full_row_g17_mount.rs");
include!("full_row_g18_mount.rs");
include!("full_row_g19_mount.rs");
include!("full_row_g20_mount.rs");
include!("full_row_g21_mount.rs");
include!("full_row_g22_mount.rs");
include!("full_row_g23_mount.rs");
include!("full_row_g24_mount.rs");
include!("full_row_g25_mount.rs");
include!("full_row_g26_mount.rs");
include!("full_row_g27_mount.rs");
include!("full_row_g28_mount.rs");
include!("full_row_g29_mount.rs");
include!("full_row_g30_mount.rs");
include!("full_row_g31_mount.rs");
include!("full_row_g32_mount.rs");
include!("full_row_g33_mount.rs");
include!("full_row_g34_mount.rs");
include!("full_row_g35_mount.rs");
include!("full_row_g36_mount.rs");
include!("full_row_g37_mount.rs");
include!("full_row_g38_mount.rs");
include!("full_row_i17a_mount.rs");
include!("full_row_i17b_mount.rs");
include!("full_row_i17c_mount.rs");
include!("full_row_i17d_mount.rs");
include!("full_row_i18a_mount.rs");
include!("full_row_i18b_mount.rs");
include!("full_row_i18c_mount.rs");
include!("full_row_i19_mount.rs");
include!("full_row_p12b_mount.rs");
include!("full_row_p22a_mount.rs");
include!("full_row_p22b_mount.rs");
include!("full_row_p22c_mount.rs");
include!("full_row_p22d_mount.rs");
include!("full_row_s14a_mount.rs");
include!("full_row_s14b_mount.rs");
include!("full_row_s14c_mount.rs");
include!("full_row_s15a_mount.rs");
include!("full_row_s16c_mount.rs");
include!("full_row_s16d_mount.rs");
include!("full_row_s17a_mount.rs");
include!("full_row_s17b_mount.rs");
include!("full_row_s17c_mount.rs");
include!("full_row_s19_mount.rs");
include!("full_row_w05b_mount.rs");
include!("full_row_w05d_mount.rs");
include!("full_row_w06_mount.rs");
include!("full_row_w07_mount.rs");
include!("full_row_w09_mount.rs");
include!("full_row_w15c_mount.rs");
include!("full_row_w19b_mount.rs");
include!("full_row_w19c_mount.rs");
include!("full_row_w19d_mount.rs");
include!("full_row_w19e_mount.rs");
include!("full_row_w21_mount.rs");
include!("full_e2ef19_mount.rs");
include!("full_e2ef18_mount.rs");
include!("full_e2ef20_mount.rs");
include!("full_e2ef5_mount.rs");
#[path = "map_journey.rs"]
mod map_journey;
include!("native_content.rs");
#[path = "character_prep.rs"]
mod character_prep;
pub(super) use character_prep::{SettledReply, move_item_unless_busy, take_busy_answers};
#[path = "full_e2ef1.rs"]
mod provisioning;
#[path = "pvp_fixture.rs"]
mod pvp_fixture;
include!("quest_journal.rs");
#[path = "spatial_basis.rs"]
mod spatial_basis;
#[path = "starter_inventory.rs"]
mod starter_inventory;
#[path = "verdict.rs"]
pub(crate) mod verdict;

pub(super) fn report_progress(phase: &'static str) {
    verdict::Harness::global().progress(phase);
}

#[path = "town_actions.rs"]
mod town_actions;
use town_actions::{
    CARDINAL_STEPS, TownAction, route_near_placement, town_action_route,
    town_action_route_avoiding, use_town_action, walk_town_actions,
};

pub(crate) const TOWN: TilePos = TilePos {
    x: 32369,
    y: 32238,
    floor: -7,
};

struct QualificationWorld {
    world_id: WorldId,
    channel_id: ChannelId,
    bundle: BundleWorld,
    rewards: std::sync::Arc<crate::content::creature_reward::CreatureRewardTable>,
}

/// One production generation per test process. Keep its pinned reward table for
/// the sweep's seeded loot expectation as well as the observed World bundle.
fn load_world_generation(
    data: Vec<u8>,
    pin: &serde_json::Value,
    world: WorldId,
    channel: ChannelId,
) -> TestResult<&'static QualificationWorld> {
    static LOADED: std::sync::OnceLock<QualificationWorld> = std::sync::OnceLock::new();
    if LOADED.get().is_none() {
        let booted = boot_world(data, pin, world, channel)?;
        let _ = LOADED.set(booted);
    }
    match LOADED.get() {
        Some(loaded) if loaded.world_id == world && loaded.channel_id == channel => Ok(loaded),
        Some(_) => Err("world loader asked for a different world or channel".into()),
        None => Err("world loader cache empty".into()),
    }
}

pub(crate) fn load_world(
    data: Vec<u8>,
    pin: &serde_json::Value,
    world: WorldId,
    channel: ChannelId,
) -> TestResult<&'static BundleWorld> {
    Ok(&load_world_generation(data, pin, world, channel)?.bundle)
}

fn boot_world(
    data: Vec<u8>,
    pin: &serde_json::Value,
    world: WorldId,
    channel: ChannelId,
) -> TestResult<QualificationWorld> {
    let digest = hex32(pin["digest"].as_str().ok_or("World digest")?)?;
    let checked = crate::map::boot::check(
        data,
        crate::map::boot::BootPins {
            bundle: crate::map::BundlePins {
                digest,
                project_format_version: pin["project_format_version"]
                    .as_str()
                    .ok_or("World project")?
                    .into(),
                world_schema_version: pin["world_schema_version"]
                    .as_str()
                    .ok_or("World schema")?
                    .into(),
                content_revision: pin["content_revision"]
                    .as_str()
                    .ok_or("World content")?
                    .into(),
                production: false,
            },
            map_revision: format!("sha256:{}", pin["digest"].as_str().ok_or("World digest")?),
            start: TOWN,
        },
    )?;
    let input = native_input()?;
    // Prewarm before the world pass admits its first client.
    native_spell_book()?;
    let room = crate::content::qualify_selected_native_gameplay_room(world, input)?;
    let issuance = crate::content::NativeEntryActivationIssuance {
        world_id: world,
        activation_sequence: 1,
        server_artifact_digest: room.compiled().server_digest(),
        client_artifact_digest: room.compiled().client_digest(),
        frame_binding_digest: room.frame_binding().digest(),
    };
    let mut controller = crate::content::ContentActivationController::new();
    crate::content::activate_native_entry_room_with_gameplay(
        &mut controller,
        &crate::content::NodeBootQuiescence::before_channel_runtime(),
        world,
        &issuance,
        input,
    )?;
    let native = controller
        .active()
        .and_then(|active| active.native_gameplay())
        .ok_or("world has no native generation")?;
    let rat = native
        .reward_table()
        .row("oteryn:creature.rat")
        .map_err(|reason| format!("rat reward unavailable: {reason:?}"))?;
    if rat.loot_table.entries.is_empty() {
        return Err("town hunt has no production loot table".into());
    }
    let bundle = crate::node::serve::boot_bundle_world(checked, world, channel, Some(native))
        .map_err(|error| format!("production world loader: {error:?}"))?;
    Ok(QualificationWorld {
        world_id: world,
        channel_id: channel,
        bundle,
        rewards: native.reward_table().clone(),
    })
}

fn tile(position: ActorPosition) -> TestResult<TilePos> {
    Ok(TilePos {
        x: u16::try_from(position.x)?,
        y: u16::try_from(position.y)?,
        floor: -i8::try_from(position.floor)?,
    })
}

async fn npc_approach_path(
    client: &mut oteryn_dev_client::DevClientSession,
    world: &'static BundleWorld,
    npc: &oteryn_world_bundle::npc::Npc,
) -> TestResult<Option<Vec<StepDirection>>> {
    let from = tile(client.world_spatial().actor_position)?;
    let placements = npc.placements.clone();
    if placements.is_empty() {
        return Ok(None);
    }
    let search = tokio::task::spawn_blocking(move || {
        route(world, from, |at| {
            placements.iter().any(|placement| {
                placement.floor == at.floor
                    && at.x.abs_diff(placement.x).max(at.y.abs_diff(placement.y)) <= 3
            })
        })
    });
    let path = mp::observations::while_servicing_liveness(search, async || {
        client.service_liveness(Duration::from_millis(50)).await?;
        Ok(())
    })
    .await??;
    Ok(path)
}

/// Run a long parse or route search off the session task, answering liveness meanwhile.
async fn off_session_task<T: Send + 'static>(
    client: &mut oteryn_dev_client::DevClientSession,
    work: impl FnOnce() -> T + Send + 'static,
) -> TestResult<T> {
    let task = tokio::task::spawn_blocking(work);
    let output = mp::observations::while_servicing_liveness(task, async || {
        client.service_liveness(Duration::from_millis(50)).await?;
        Ok(())
    })
    .await??;
    Ok(output)
}

/// Walk a bundle's tables. A full walk decodes every sector, which on the session task can
/// outlast server liveness, so the served bundle is walked once, before any admission.
fn served_walk(
    data: &[u8],
) -> Result<oteryn_world_bundle::bundle::Visited, oteryn_world_bundle::Error> {
    static WALKED: std::sync::OnceLock<oteryn_world_bundle::bundle::Visited> =
        std::sync::OnceLock::new();
    let copy =
        |walked: &oteryn_world_bundle::bundle::Visited| oteryn_world_bundle::bundle::Visited {
            layers: walked.layers.clone(),
            manifest: walked.manifest.clone(),
            spawns: walked.spawns.clone(),
            npcs: walked.npcs.clone(),
            digest: walked.digest,
        };
    // A bundle ends with its digest.
    if let Some(walked) = WALKED.get().filter(|walked| data.ends_with(&walked.digest)) {
        return Ok(copy(walked));
    }
    let walked = oteryn_world_bundle::bundle::visit(data, |_, _| Ok(()))?;
    let _ = WALKED.set(copy(&walked));
    Ok(walked)
}

/// A sector search over the whole bundle, run off the session task.
async fn walk_off_session<T: Send + 'static>(
    client: &mut oteryn_dev_client::DevClientSession,
    data: &[u8],
    work: impl FnOnce(&[u8]) -> TestResult<T> + Send + 'static,
) -> TestResult<T> {
    let data = data.to_vec();
    Ok(off_session_task(client, move || {
        work(&data).map_err(|error| error.to_string())
    })
    .await??)
}

/// Plan from immutable production map facts; only replies to real STEP commands prove travel.
fn route(
    world: &BundleWorld,
    from: TilePos,
    goal: impl Fn(TilePos) -> bool,
) -> Option<Vec<StepDirection>> {
    route_avoiding(world, from, goal, |_| true)
}

fn route_avoiding(
    world: &BundleWorld,
    from: TilePos,
    goal: impl Fn(TilePos) -> bool,
    available: impl Fn(TilePos) -> bool,
) -> Option<Vec<StepDirection>> {
    route_with_landings(from, goal, available, |at, direction| {
        destination(world, at, direction)
    })
}

fn route_with_landings(
    from: TilePos,
    goal: impl Fn(TilePos) -> bool,
    available: impl Fn(TilePos) -> bool,
    landing: impl Fn(TilePos, StepDirection) -> Option<TilePos>,
) -> Option<Vec<StepDirection>> {
    find_route(from, goal, |at, direction| {
        let next = landing(at, direction)?;
        (map_journey::in_town(next, from) && available(next)).then_some(next)
    })
    .ok()
}

fn route_around_blocker(
    from: TilePos,
    center: TilePos,
    occupied: TilePos,
    visible_blockers: &std::collections::BTreeSet<TilePos>,
    remaining: &VecDeque<StepDirection>,
    available: impl Fn(TilePos) -> bool,
    landing: impl Fn(TilePos, StepDirection) -> Option<TilePos>,
) -> Option<Vec<StepDirection>> {
    if !visible_blockers.contains(&occupied) {
        return None;
    }
    let goal = remaining
        .iter()
        .try_fold(occupied, |at, &direction| landing(at, direction))?;
    find_route(
        from,
        |at| at == goal,
        |at, direction| {
            let next = landing(at, direction)?;
            (map_journey::in_town(next, center)
                && next != occupied
                && !visible_blockers.contains(&next)
                && available(next))
            .then_some(next)
        },
    )
    .ok()
}

fn find_route(
    from: TilePos,
    goal: impl Fn(TilePos) -> bool,
    landing: impl Fn(TilePos, StepDirection) -> Option<TilePos>,
) -> Result<Vec<StepDirection>, usize> {
    let landing = &landing;
    find_route_with_edges(from, goal, |at| {
        CARDINAL_STEPS
            .into_iter()
            .filter_map(move |direction| landing(at, direction).map(|next| (next, direction)))
    })
}

fn find_route_with_edges<A: Copy, E: IntoIterator<Item = (TilePos, A)>>(
    from: TilePos,
    goal: impl Fn(TilePos) -> bool,
    edges: impl Fn(TilePos) -> E,
) -> Result<Vec<A>, usize> {
    let mut queue = VecDeque::from([from]);
    let mut parents = BTreeMap::from([(from, None)]);
    while let Some(at) = queue.pop_front() {
        if goal(at) {
            let mut path = Vec::new();
            let mut cursor = at;
            while let Some(Some((previous, direction))) = parents.get(&cursor) {
                path.push(*direction);
                cursor = *previous;
            }
            path.reverse();
            return Ok(path);
        }
        for (next, direction) in edges(at) {
            if let std::collections::btree_map::Entry::Vacant(entry) = parents.entry(next) {
                entry.insert(Some((at, direction)));
                queue.push_back(next);
            }
        }
    }
    Err(parents.len())
}

/// Use the production floor resolver over the production bundle's collision facts.
fn destination(world: &BundleWorld, from: TilePos, direction: StepDirection) -> Option<TilePos> {
    destination_with_teleports(world, from, direction, true)
}

fn destination_with_teleports(
    world: &BundleWorld,
    from: TilePos,
    direction: StepDirection,
    allow_teleport: bool,
) -> Option<TilePos> {
    destination_with_floor_table(world, world.floors(), from, direction, allow_teleport)
}

fn destination_with_floor_table(
    world: &BundleWorld,
    floors: &crate::map::floor::FloorTable,
    from: TilePos,
    direction: StepDirection,
    allow_teleport: bool,
) -> Option<TilePos> {
    use crate::map::floor::{Ground, resolve_landing};
    use crate::movement::CardinalStep;
    let direction = match direction {
        StepDirection::North => CardinalStep::North,
        StepDirection::East => CardinalStep::East,
        StepDirection::South => CardinalStep::South,
        StepDirection::West => CardinalStep::West,
        StepDirection::NorthEast => CardinalStep::NorthEast,
        StepDirection::SouthEast => CardinalStep::SouthEast,
        StepDirection::SouthWest => CardinalStep::SouthWest,
        StepDirection::NorthWest => CardinalStep::NorthWest,
    };
    let position = |(x, y, z): (i32, i32, i32)| {
        Some(TilePos {
            x: u16::try_from(x).ok()?,
            y: u16::try_from(y).ok()?,
            floor: -i8::try_from(z).ok().filter(|z| (0..=15).contains(z))?,
        })
    };
    let ground =
        |cell| position(cell).map_or(Ground::Absent, |at| world.qualification_step_ground(at));
    let next = resolve_landing(
        floors,
        ground,
        |_| allow_teleport,
        (i32::from(from.x), i32::from(from.y), -i32::from(from.floor)),
        direction,
    )
    .ok()?;
    position(next)
}

fn near_locker(world: &BundleWorld, at: TilePos) -> bool {
    (-1..=1).any(|dy| {
        (-1..=1).any(|dx| {
            let Some((x, y)) = at.x.checked_add_signed(dx).zip(at.y.checked_add_signed(dy)) else {
                return false;
            };
            let pos = TilePos {
                x,
                y,
                floor: at.floor,
            };
            world.base().tile(x, y, at.floor).is_some_and(|tile| {
                (0..tile.depths().iter().filter(|depth| **depth == 0).count()).any(|ordinal| {
                    u8::try_from(ordinal)
                        .ok()
                        .is_some_and(|ordinal| world.facts().depot_at(pos, ordinal).is_some())
                })
            })
        })
    })
}

fn town_route_retry_delay(
    disposition: StepDisposition,
    stationary: bool,
    attempt: u8,
) -> Option<Duration> {
    let refused = matches!(
        disposition,
        StepDisposition::Rejected | StepDisposition::TooEarly
    );
    (refused && stationary && attempt <= 5).then_some(Duration::from_millis(500))
}

struct HuntDeath {
    actor: crate::foundation::ExactActorRef,
    stamina: u16,
    reward_occurrence: Option<[u8; 16]>,
    shared: bool,
    committed_at_ms: i64,
    awards: BTreeMap<[u8; 16], u64>,
}

/// Match the durable Channel death key to the exact wire incarnation before deriving
/// its corpse identity. Creature type and a neighbouring floor tile are insufficient.
async fn committed_hunt_death(
    client: &mut oteryn_dev_client::DevClientSession,
    clients: &SeamClients<'_>,
    principal: Option<[u8; 16]>,
    key: &str,
    target: oteryn_dev_client::EntityRef,
    deadline: tokio::time::Instant,
) -> TestResult<HuntDeath> {
    use crate::foundation::{
        ActorLocalGeneration, ActorLocalId, ActorRef, ExactActorRef, ScopeOwnershipGeneration,
    };
    let world = WorldId::decode(&clients.world)?;
    let channel = ChannelId::decode(&clients.channel)?;
    let scope = ScopeOwnershipGeneration::new(clients.scope_generation)
        .map_err(|error| format!("invalid hunt scope generation: {error:?}"))?;
    let prefix = [
        clients.world.as_slice(),
        clients.channel.as_slice(),
        &clients.scope_generation.to_be_bytes(),
    ]
    .concat();
    type ReceiptRow = (Vec<u8>, i32, bool, Option<Vec<u8>>, i64);
    tokio::time::timeout_at(deadline, async {
        let mut database = sqlx::PgConnection::connect(clients.url).await?;
        loop {
            // The Channel death key is the exact byte sequence hashed by
            // ExactActorRef::placement_identity after its domain separator.
            let row: Option<ReceiptRow> = sqlx::query_as(
                "SELECT r.death_key, m.stamina_minutes, r.shared,
                        uuid_send(coalesce(m.reward_occurrence_id, m.grouped_reward_id)),
                        floor(EXTRACT(EPOCH FROM r.committed_at) * 1000)::bigint
                 FROM game_party_kill_xp_receipts r JOIN game_party_kill_xp_members m
                 ON m.death_key=r.death_key AND m.character_id=r.principal_id
                 WHERE ($1::bytea IS NULL OR r.principal_id=encode($1,'hex')::uuid)
                 AND r.creature_key=$2
                 AND octet_length(r.death_key)=52 AND substring(r.death_key FROM 1 FOR 40)=$3
                 AND substring(r.death_key FROM 45 FOR 8)=$4
                 AND substring(sha256(convert_to('oteryn:runtime-player-placement:v1','UTF8')
                     || r.death_key) FROM 1 FOR 16)=$5",
            )
            .bind(principal.as_ref().map(|id| id.as_slice()))
            .bind(key)
            .bind(&prefix)
            .bind(target.generation.to_be_bytes().as_slice())
            .bind(target.identity.as_slice())
            .fetch_optional(&mut database)
            .await?;
            if let Some((death_key, stamina, shared, reward_occurrence, committed_at_ms)) = row {
                let slot = death_key
                    .get(40..44)
                    .ok_or("missing death actor slot")?
                    .try_into()?;
                let actor = ExactActorRef(ActorRef::from_owner_parts(
                    world,
                    channel,
                    scope,
                    ActorLocalId(u32::from_be_bytes(slot)),
                    ActorLocalGeneration(target.generation),
                ));
                if actor.placement_identity() != target.identity {
                    return Err("durable death key did not match target".into());
                }
                let awards: Vec<(Vec<u8>, i64)> = sqlx::query_as(
                    "SELECT uuid_send(character_id), xp_awarded FROM game_party_kill_xp_members
                     WHERE death_key=$1 AND xp_awarded>0 LIMIT 51",
                )
                .bind(death_key)
                .fetch_all(&mut database)
                .await?;
                if awards.len() > 50 {
                    return Err("too many hunt award members".into());
                }
                return Ok(HuntDeath {
                    actor,
                    stamina: u16::try_from(stamina)?,
                    reward_occurrence: reward_occurrence
                        .map(|id| id.as_slice().try_into())
                        .transpose()?,
                    shared,
                    committed_at_ms,
                    awards: awards
                        .into_iter()
                        .map(|(id, xp)| {
                            TestResult::Ok((id.as_slice().try_into()?, u64::try_from(xp)?))
                        })
                        .collect::<TestResult<_>>()?,
                });
            }
            client.service_liveness(Duration::from_millis(100)).await?;
            client.take_events();
        }
    })
    .await
    .map_err(|_| "no committed death receipt for the spawned creature")?
}

pub(crate) fn parse_spawned_entity(answer: &str) -> TestResult<oteryn_dev_client::EntityRef> {
    let fields: Vec<_> = answer.split_ascii_whitespace().collect();
    let ["spawned", identity, generation] = fields.as_slice() else {
        return Err(format!("invalid hunt spawn response: {answer}").into());
    };
    let identity = crate::node::operator_files::hex_bytes::<16>(identity)
        .map_err(|_| "invalid hunt spawn identity")?;
    let generation = generation.parse::<std::num::NonZeroU64>()?.get();
    Ok(oteryn_dev_client::EntityRef {
        identity,
        generation,
    })
}

/// `spawn <session> <key>` through `provision.py --spawn`; Err carries the rejected token.
/// Shared by `creature_sweep` and MP09 (both reach it through `use super::*`).
async fn request_spawn(session: String, key: String) -> Result<String, String> {
    request_fixture_control(session, "--spawn", key).await
}

pub(crate) async fn request_fixture_control(
    session: String,
    operation: &'static str,
    argument: impl Into<Option<String>>,
) -> Result<String, String> {
    request_fixture_control_at("NODE_BOOT_CONTROL_SOCKET", session, operation, argument).await
}

async fn walk(
    client: &mut oteryn_dev_client::DevClientSession,
    world: &BundleWorld,
    path: &[StepDirection],
) -> TestResult {
    walk_with_landings(client, path, |at, direction| {
        destination(world, at, direction)
    })
    .await
}

#[derive(Debug)]
struct WalkLandingRedirect {
    message: String,
    /// The tile the last step should have reached.
    expected: Option<TilePos>,
}

impl std::fmt::Display for WalkLandingRedirect {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for WalkLandingRedirect {}

async fn walk_with_landings(
    client: &mut oteryn_dev_client::DevClientSession,
    path: &[StepDirection],
    landing: impl Fn(TilePos, StepDirection) -> Option<TilePos>,
) -> TestResult {
    walk_with_landing_budget(client, path, landing, None, None, None, |_| {}).await
}

fn visible_blocking_tiles(
    client: &oteryn_dev_client::DevClientSession,
) -> std::collections::BTreeSet<TilePos> {
    use oteryn_dev_client::EntityKind;
    client
        .world_entities()
        .into_iter()
        .flat_map(|entities| {
            entities.iter().filter(move |entity| {
                &entity.entity.identity != entities.own_identity()
                    && matches!(
                        entity.kind,
                        EntityKind::Creature | EntityKind::Npc | EntityKind::Player
                    )
            })
        })
        .filter_map(|entity| tile(entity.position).ok())
        .collect()
}

fn check_route_deadline(deadline: Option<tokio::time::Instant>) -> TestResult {
    if deadline.is_some_and(|deadline| tokio::time::Instant::now() >= deadline) {
        return Err("walking budget exhausted before the next action".into());
    }
    Ok(())
}

/// How often a walk waits half a second for one occupied tile before it fails.
const BLOCKED_STEP_WAITS: u32 = 6;

/// How many creatures one walk may fight out of its way between two steps before it fails. A
/// crowded cave has more of them than that, but each step taken shows the walk still advances.
const BLOCKING_CREATURE_FIGHTS: u32 = 8;
/// Waits before a creature that is seen standing in the way is fought: a chasing one stays.
const SEEN_CREATURE_WAITS: u32 = 2;

/// How many more steps a way around a creature may take before it is fought instead. A cave can
/// offer a way around that is ten times as long, with the next creature in it.
const LONG_DETOUR_STEPS: usize = 24;

/// The creature this client sees on `at`, if any.
fn blocking_creature(
    client: &oteryn_dev_client::DevClientSession,
    at: TilePos,
) -> Option<oteryn_dev_client::WorldSpatialEntity> {
    client
        .world_entities()?
        .others()
        .find(|entry| {
            entry.kind == oteryn_dev_client::EntityKind::Creature
                && tile(entry.position).is_ok_and(|position| position == at)
        })
        .copied()
}

/// Pushes a creature off `occupied` onto the first tile beside it that the server allows.
async fn push_blocking_creature(
    client: &mut oteryn_dev_client::DevClientSession,
    target: oteryn_dev_client::EntityRef,
    occupied: TilePos,
) -> TestResult<bool> {
    let own = tile(client.world_spatial().actor_position)?;
    let taken = visible_blocking_tiles(client);
    for (dx, dy) in [
        (0, -1),
        (0, 1),
        (-1, 0),
        (1, 0),
        (-1, -1),
        (1, -1),
        (-1, 1),
        (1, 1),
    ] {
        let to = TilePos {
            x: occupied.x.saturating_add_signed(dx),
            y: occupied.y.saturating_add_signed(dy),
            floor: occupied.floor,
        };
        if to == own || taken.contains(&to) {
            continue;
        }
        let answer = full_row_a19::push(client, target, to).await?;
        evidence(&format!(
            "town_route blocker_push occupied={occupied:?} target={target:?} to={to:?} answer={answer}"
        ));
        if answer == full_row_a19::MOVED {
            // The push lands after a short delay.
            client
                .service_liveness(Duration::from_millis(1_200))
                .await?;
            return Ok(true);
        }
    }
    Ok(false)
}

/// A monster that chases the character stands still beside it, so in a corridor it never
/// leaves the way. Attack it, as a player does, until it dies or moves off `occupied`. One that
/// outlasts a minute is left alone: the caller looks for a way around it again, a bounded
/// number of times.
/// Returns false when the server refuses the attack; the caller then reports the blocked step.
async fn fight_blocking_creature(
    client: &mut oteryn_dev_client::DevClientSession,
    creature: oteryn_dev_client::WorldSpatialEntity,
    occupied: TilePos,
    route_deadline: Option<tokio::time::Instant>,
    observe: &mut impl FnMut(&oteryn_dev_client::SessionEvent),
) -> TestResult<bool> {
    let target = creature.entity;
    let attack = client.session_mut().attack_target(Some(&target)).await?;
    evidence(&format!(
        "town_route blocker_attack occupied={occupied:?} target={target:?} detail={:?} status={:?} disposition={:?}",
        creature.detail, attack.status, attack.disposition,
    ));
    // The character's own summon cannot be attacked; its owner pushes it aside.
    if attack.disposition
        == oteryn_protocol_oteryn::attack::AttackIntentDisposition::TargetNotACreature
    {
        return push_blocking_creature(client, target, occupied).await;
    }
    if attack.status != CommandStatus::Accepted
        || attack.disposition != oteryn_protocol_oteryn::attack::AttackIntentDisposition::Ok
    {
        return Ok(false);
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(60);
    loop {
        check_route_deadline(route_deadline)?;
        verdict::Harness::global().bounded_wait(deadline, "town-route-blocker");
        client.service_liveness(Duration::from_millis(100)).await?;
        for event in client.take_events() {
            observe(&event);
        }
        let position = client
            .world_entities()
            .and_then(|entities| entities.get(&target))
            .map(|entry| entry.position);
        if position.is_none_or(|position| tile(position).is_ok_and(|at| at != occupied)) {
            client.session_mut().attack_target(None).await?;
            evidence(&format!(
                "town_route blocker_cleared occupied={occupied:?} target={target:?} moved_to={position:?}"
            ));
            return Ok(true);
        }
        if tokio::time::Instant::now() >= deadline {
            client.session_mut().attack_target(None).await?;
            let detail = client
                .world_entities()
                .and_then(|entities| entities.get(&target))
                .map(|entry| entry.detail);
            evidence(&format!(
                "town_route blocker_survived occupied={occupied:?} target={target:?} detail={detail:?}"
            ));
            return Ok(true);
        }
    }
}

async fn walk_with_landing_budget(
    client: &mut oteryn_dev_client::DevClientSession,
    path: &[StepDirection],
    landing: impl Fn(TilePos, StepDirection) -> Option<TilePos>,
    step_budget: Option<Duration>,
    detour_center: Option<TilePos>,
    route_deadline: Option<tokio::time::Instant>,
    mut observe: impl FnMut(&oteryn_dev_client::SessionEvent),
) -> TestResult {
    let mut path = VecDeque::from(path.to_vec());
    let mut blocked = std::collections::BTreeSet::new();
    let mut waits = 0;
    let mut fights = 0;
    while let Some(direction) = path.pop_front() {
        check_route_deadline(route_deadline)?;
        let before = client.world_spatial().actor_position;
        let movement = async {
            let mut outcome = client.step_retrying(direction).await?;
            for attempt in 1..=6 {
                if !matches!(
                    outcome.disposition,
                    StepDisposition::Rejected | StepDisposition::TooEarly
                ) || client.world_spatial().actor_position != before
                {
                    break;
                }
                evidence(&format!(
                    "town_route step_rejected attempt={attempt} direction={direction:?} from={before:?} expected={:?} actual={:?} vitals={:?}",
                    landing(tile(before)?, direction),
                    client.world_spatial().actor_position,
                    client.actor_vitals(),
                ));
                let Some(delay) = town_route_retry_delay(
                    outcome.disposition,
                    client.world_spatial().actor_position == before,
                    attempt,
                ) else {
                    break;
                };
                tokio::time::sleep(delay).await;
                outcome = client.step_retrying(direction).await?;
            }
            TestResult::Ok(outcome)
        };
        let outcome = match step_budget {
            Some(budget) => tokio::time::timeout(budget, movement).await.map_err(|_| {
                format!("town route step deadline direction={direction:?} from={before:?}")
            })?,
            None => movement.await,
        }?;
        let from = tile(before)?;
        let expected = landing(from, direction);
        if outcome.disposition == StepDisposition::Blocked
            && outcome.world_spatial_delta.is_none()
            && client.world_spatial().actor_position == before
            && let Some(occupied) = expected
        {
            let visible_blockers = visible_blocking_tiles(client);
            if blocked.len() < 8
                && !blocked.contains(&occupied)
                && let Some(detour) = route_around_blocker(
                    from,
                    detour_center.unwrap_or(from),
                    occupied,
                    &visible_blockers,
                    &path,
                    |at| !blocked.contains(&at),
                    &landing,
                )
                && (fights > 0
                    || detour.len() <= path.len() + 1 + LONG_DETOUR_STEPS
                    || blocking_creature(client, occupied).is_none())
            {
                blocked.insert(occupied);
                path = detour.into();
                continue;
            }
            // Someone may stand there that this client has not been shown yet, or no way
            // around exists. Creatures move on; a tile that stays blocked still fails.
            let patience = if fights < BLOCKING_CREATURE_FIGHTS
                && blocking_creature(client, occupied).is_some()
            {
                SEEN_CREATURE_WAITS
            } else {
                BLOCKED_STEP_WAITS
            };
            if waits < patience {
                waits += 1;
                let occupant: Vec<_> = client
                    .world_entities()
                    .into_iter()
                    .flat_map(|entities| entities.others())
                    .filter(|entry| tile(entry.position).is_ok_and(|at| at == occupied))
                    .map(|entry| (entry.kind, entry.entity))
                    .collect();
                evidence(&format!(
                    "town_route step_blocked wait={waits} direction={direction:?} from={before:?} occupied={occupied:?} seen={} occupant={occupant:?}",
                    visible_blockers.contains(&occupied),
                ));
                client.service_liveness(Duration::from_millis(500)).await?;
                path.push_front(direction);
                continue;
            }
            if fights < BLOCKING_CREATURE_FIGHTS
                && let Some(creature) = blocking_creature(client, occupied)
            {
                fights += 1;
                if fight_blocking_creature(client, creature, occupied, route_deadline, &mut observe)
                    .await?
                {
                    waits = 0;
                    // The creatures met earlier have moved since; only what stands there now
                    // closes a tile for the next detour.
                    blocked.clear();
                    path.push_front(direction);
                    continue;
                }
            }
        }
        if outcome.disposition != StepDisposition::Moved || outcome.world_spatial_delta.is_none() {
            return Err(format!(
                "town route step {direction:?} from={before:?} expected={:?} actual={:?}: {outcome:?}",
                expected,
                client.world_spatial().actor_position,
            )
            .into());
        }
        waits = 0;
        fights = 0;
        verdict::Harness::global().progress("walk");
        let after = client.world_spatial().actor_position;
        // A quest teleport that refuses the character puts it back where it stood. The tile is no
        // way through for this character, so the walk leads around it.
        if after == before
            && let Some(refused) = expected.filter(|at| *at != from)
            && blocked.len() < 8
            && blocked.insert(refused)
        {
            let mut closed = visible_blocking_tiles(client);
            closed.insert(refused);
            if let Some(detour) = route_around_blocker(
                from,
                detour_center.unwrap_or(from),
                refused,
                &closed,
                &path,
                |at| !blocked.contains(&at),
                &landing,
            ) {
                evidence(&format!(
                    "town_route put_back direction={direction:?} at={from:?} refused={refused:?}"
                ));
                path = detour.into();
                continue;
            }
        }
        if Some(tile(after)?) != expected {
            return Err(Box::new(WalkLandingRedirect {
                message: format!(
                    "town step changed position unexpectedly: {before:?} -> {after:?} direction={direction:?} expected={expected:?} vitals={:?}",
                    client.actor_vitals(),
                ),
                expected,
            }));
        }
        for event in client.take_events() {
            observe(&event);
        }
    }
    Ok(())
}

pub(super) fn is_logout_rest_tile(world: &BundleWorld, at: TilePos) -> bool {
    world
        .base()
        .tile(at.x, at.y, at.floor)
        .is_some_and(|tile| tile.protection_zone() && !tile.no_logout())
}

/// Use on mechanic commands that are expected to succeed on their first attempt.
pub(super) fn require_mechanic_acceptance(
    status: oteryn_protocol_oteryn::CommandStatus,
    operation: &str,
) -> TestResult {
    if status == oteryn_protocol_oteryn::CommandStatus::Accepted {
        Ok(())
    } else {
        Err(format!("{operation} refused on first attempt: {status:?}").into())
    }
}

type LogoutResult = oteryn_protocol_oteryn::logout::LogoutResult;
type LogoutAttempt = (Option<LogoutResult>, String);
type LogoutReport = (Option<LogoutResult>, String, usize, bool);
type LogoutObserver<'a> = dyn FnMut(usize, &str) + 'a;

/// Mechanic and durability checks observe the first command result.
pub(super) async fn logout_once(
    client: &mut oteryn_dev_client::DevClientSession,
) -> TestResult<LogoutReport> {
    logout_attempts(
        None,
        async |_| {
            let outcome = client.session_mut().logout().await?;
            Ok((outcome.result, format!("{outcome:?}")))
        },
        |_| {},
    )
    .await
}

/// Fixture setup and cleanup can wait for an explicit transient Busy reply.
pub(super) async fn fixture_logout_retrying_busy(
    client: &mut oteryn_dev_client::DevClientSession,
) -> TestResult<LogoutReport> {
    fixture_logout_retrying_busy_observed(client, None).await
}

pub(super) async fn fixture_logout_retrying_busy_observed(
    client: &mut oteryn_dev_client::DevClientSession,
    mut observe: Option<&mut LogoutObserver<'_>>,
) -> TestResult<LogoutReport> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
    logout_attempts(
        Some(deadline),
        async |attempt| {
            if attempt > 1 {
                client
                    .service_liveness(Duration::from_millis(250))
                    .await
                    .map_err(|error| {
                        format!("fixture logout Busy retry liveness failed: {error}")
                    })?;
            }
            let outcome = client.session_mut().logout().await.map_err(|error| {
                if let Some(observe) = observe.as_mut() {
                    observe(attempt, &format!("command_error={error}"));
                }
                format!("logout attempt {attempt} failed: {error}")
            })?;
            let detail = format!("{outcome:?}");
            if let Some(observe) = observe.as_mut() {
                observe(attempt, &format!("reply={detail}"));
            }
            Ok((outcome.result, detail))
        },
        |attempt| {
            evidence(&format!(
                "FIXTURE_RETRY step=logout reason=busy attempt={attempt}"
            ));
        },
    )
    .await
}

async fn logout_attempts(
    fixture_deadline: Option<tokio::time::Instant>,
    mut logout: impl AsyncFnMut(usize) -> TestResult<LogoutAttempt>,
    mut fixture_retry: impl FnMut(usize),
) -> TestResult<LogoutReport> {
    let mut attempts = 1;
    loop {
        let (result, detail) = logout(attempts).await?;
        if result != Some(LogoutResult::Busy) {
            return Ok((result, detail, attempts, false));
        }
        let Some(deadline) = fixture_deadline else {
            return Err(format!("mechanic logout refused Busy on first attempt: {detail}").into());
        };
        if tokio::time::Instant::now() >= deadline {
            return Ok((result, detail, attempts, true));
        }
        attempts += 1;
        fixture_retry(attempts);
    }
}

#[cfg(test)]
mod logout_attempt_tests {
    use super::*;

    #[test]
    fn required_mechanic_reply_rejects_nonaccepted_status() {
        use oteryn_protocol_oteryn::CommandStatus;
        assert!(require_mechanic_acceptance(CommandStatus::Accepted, "badge-query").is_ok());
        assert!(require_mechanic_acceptance(CommandStatus::Rejected, "badge-query").is_err());
        assert!(
            require_mechanic_acceptance(CommandStatus::DuplicateReplay, "badge-query").is_err()
        );
    }

    #[tokio::test]
    async fn mechanic_busy_stops_after_one_attempt() -> TestResult {
        let retries = std::cell::Cell::new(0);
        let outcome = logout_attempts(
            None,
            async |attempt| {
                assert_eq!(attempt, 1);
                Ok((Some(LogoutResult::Busy), String::new()))
            },
            |_| retries.set(retries.get() + 1),
        )
        .await;
        assert!(outcome.is_err());
        assert_eq!(retries.get(), 0);
        Ok(())
    }

    #[tokio::test]
    async fn fixture_busy_retry_is_observed_before_the_next_attempt() -> TestResult {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
        let retries = std::cell::Cell::new(0);
        let outcome = logout_attempts(
            Some(deadline),
            async |attempt| {
                assert_eq!(retries.get(), attempt - 1);
                let result = if attempt == 1 {
                    LogoutResult::Busy
                } else {
                    LogoutResult::Accepted
                };
                Ok((Some(result), String::new()))
            },
            |attempt| retries.set(attempt - 1),
        )
        .await?;
        assert_eq!(outcome.0, Some(LogoutResult::Accepted));
        assert_eq!(outcome.2, 2);
        assert_eq!(retries.get(), 1);
        Ok(())
    }

    #[tokio::test]
    async fn expired_fixture_busy_is_not_retried() -> TestResult {
        let retries = std::cell::Cell::new(0);
        let outcome = logout_attempts(
            Some(tokio::time::Instant::now()),
            async |_| Ok((Some(LogoutResult::Busy), String::new())),
            |_| retries.set(retries.get() + 1),
        )
        .await?;
        assert_eq!(retries.get(), 0);
        assert_eq!(outcome.0, Some(LogoutResult::Busy));
        assert_eq!(outcome.2, 1);
        assert!(outcome.3);
        Ok(())
    }
}

struct WorldFixturePair {
    accounts: [String; 2],
    characters: [[u8; 16]; 2],
}

impl WorldFixturePair {
    fn clients<'a>(&'a self, scope: &SeamClients<'a>) -> SeamClients<'a> {
        SeamClients {
            accounts: &self.accounts,
            characters: &self.characters,
            ..*scope
        }
    }
}

async fn extra_world_fixtures(
    core: &SeamClients<'_>,
    packets: &SeamClients<'_>,
) -> TestResult<[WorldFixturePair; 3]> {
    let configured = required("NODE_BOOT_EXTRA_WORLD_ACCOUNTS")?;
    let ids: [String; 6] = configured
        .split(',')
        .map(str::to_owned)
        .collect::<Vec<_>>()
        .try_into()
        .map_err(|_| "expected six dedicated MP and sweep Accounts")?;
    let mut accounts = std::collections::BTreeSet::new();
    let mut characters = std::collections::BTreeSet::new();
    for pair in [core, packets] {
        for account in pair.accounts {
            accounts.insert(crate::node::uuid_bytes(account).ok_or("invalid fixture Account")?);
        }
        characters.extend(pair.characters.iter().copied());
    }
    let mut database = sqlx::PgConnection::connect(core.url).await?;
    let mut resolved = Vec::new();
    let [a, b, c, d, e, f] = ids;
    for pair_accounts in [[a, b], [c, d], [e, f]] {
        let mut pair = WorldFixturePair {
            accounts: pair_accounts,
            characters: [[0; 16]; 2],
        };
        for (account, character) in pair.accounts.iter().zip(&mut pair.characters) {
            if !accounts.insert(crate::node::uuid_bytes(account).ok_or("invalid fixture Account")?)
            {
                return Err("dedicated World fixture reused an Account".into());
            }
            let rows: Vec<Vec<u8>> = sqlx::query_scalar(
                "SELECT uuid_send(character_id) FROM game_character_roots
                 WHERE account_id=$1::uuid AND world_id=encode($2,'hex')::uuid",
            )
            .bind(account)
            .bind(core.world.as_slice())
            .fetch_all(&mut database)
            .await?;
            let [row] = rows.as_slice() else {
                return Err("dedicated World fixture must own one Character".into());
            };
            *character = row.as_slice().try_into()?;
            if !characters.insert(*character) {
                return Err("dedicated World fixture reused a Character".into());
            }
        }
        resolved.push(pair);
    }
    database.close().await?;
    resolved
        .try_into()
        .map_err(|_| "dedicated World fixture count".into())
}

/// Where the node puts a new character: the town, or the Newhaven islet for row A38.
fn pinned_entry(pin: &[u8]) -> TestResult<TilePos> {
    let pin: serde_json::Value = serde_json::from_slice(pin)?;
    let start = |name: &str| {
        pin["entry_start"][name]
            .as_i64()
            .ok_or_else(|| format!("World pin has no entry_start {name}"))
    };
    Ok(TilePos {
        x: u16::try_from(start("x")?)?,
        y: u16::try_from(start("y")?)?,
        floor: i8::try_from(start("floor")?)?,
    })
}

pub(super) async fn journeys(
    clients: &SeamClients<'_>,
    packet_clients: &SeamClients<'_>,
    path: &Path,
) -> TestResult {
    let started = std::time::Instant::now();
    let bytes = std::fs::read(path)?;
    let metadata = served_walk(&bytes)?;
    let pin_bytes = std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?;
    let pin = serde_json::from_slice(&pin_bytes)?;
    let entry = pinned_entry(&pin_bytes)?;
    let generation = load_world_generation(
        bytes.clone(),
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    let world = &generation.bundle;
    // Parses the creature catalogue now, before any session is admitted.
    creature_sweep::display_name("oteryn:creature.rat")?;
    evidence(&format!(
        "world_loader state=booted duration_ms={} start={TOWN:?}",
        started.elapsed().as_millis()
    ));
    let groups = verdict::Groups::from_env()?;
    if groups.only("npc_sweep") {
        let [_, _, sweep] = extra_world_fixtures(clients, packet_clients).await?;
        return npc_sweep::run(&sweep.clients(clients), world).await;
    }
    if groups.only("item_sweep") {
        let [_, _, sweep] = extra_world_fixtures(clients, packet_clients).await?;
        return item_sweep::run(&sweep.clients(clients), world).await;
    }
    if groups.only("interaction_sweep") {
        let [_, _, sweep] = extra_world_fixtures(clients, packet_clients).await?;
        return interaction_sweep::run(&sweep.clients(clients), world, &bytes).await;
    }
    // A fixture left behind between groups fails the stage at its end, after
    // the rows that do not need it had their turn.
    let mut packets_released: TestResult = Ok(());
    // The required core keeps its ordinary pair; packet journeys own a separate pair.
    let mut client = connect_world(clients, 0x70).await?;
    let entered_at = tile(client.world_spatial().actor_position)?;
    evidence(&format!(
        "world_fixture role=core phase=first_entry position={entered_at:?}"
    ));
    if entered_at != entry {
        return Err(format!(
            "Platform-created character did not enter the configured start: expected={entry:?} actual={entered_at:?}"
        )
        .into());
    }
    let (result, logout, attempts, busy_timed_out) =
        fixture_logout_retrying_busy(&mut client).await?;
    if result != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted) {
        return Err(format!("first town entry logout refused: {logout}; attempts={attempts}; busy_timed_out={busy_timed_out}").into());
    }
    drop(client);
    {
        let core_clients = clients;
        let clients = packet_clients;
        share_row_characters(clients);
        // Default runs retain the ordinary packets alongside the indexed rows.
        // Explicit groups can isolate those packets from the row batch.
        let verified_deaths = include!("full_e2ef6_mount.rs");
        if groups.runs("rows") {
            packets_released = packets_released.and(all_characters_released(clients).await);
            // The packet journeys above moved the pair.
            reset_shared_row_characters(clients).await;
            if e2e_row_selected(1) {
                verdict::indexed("C03.full", async {
                    full_row_c03::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(2) {
                // Requires current Premium.
                verdict::indexed("C12.full", async {
                    full_row_c12::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(3) {
                verdict::indexed("C09.full", async {
                    full_row_c09::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(4) {
                // Requires current Premium.
                verdict::indexed("C06.full", async {
                    full_row_c06::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(5) {
                // Requires current Premium.
                verdict::indexed("C02.full", async {
                    full_row_c02::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(6) {
                verdict::indexed("C01.full", async {
                    full_row_c01::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(7) {
                full_row_w22b::run_packet("W22b.full", clients).await;
            }
            if e2e_row_selected(8) {
                verdict::indexed("C05.full", async {
                    full_row_c05::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(9) {
                verdict::indexed("C04.full", async {
                    full_row_c04::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(10) {
                verdict::indexed("W18.full", async {
                    full_row_w18::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(11) {
                verdict::indexed("C11.full", async {
                    full_row_c11::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(12) {
                verdict::indexed("W19a.full", async {
                    full_row_w19a::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(13) {
                verdict::indexed("W01b.full", async {
                    full_row_w01b::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(14) {
                full_row_w23::run_packet("W23.full", clients).await;
            }
            if e2e_row_selected(15) {
                full_row_w15d::run_packet("W15d.full", clients).await;
            }
            if e2e_row_selected(16) {
                character_prep::indexed_with_position_restore(
                    "W15a.full",
                    clients,
                    1,
                    async |fixture| full_row_w15a::run_packet(clients, fixture).await,
                )
                .await;
            }
            if e2e_row_selected(17) {
                character_prep::indexed_with_position_restore(
                    "W10.full",
                    clients,
                    W10_CHARACTER,
                    async |fixture| full_row_w10::run_packet(clients, fixture).await,
                )
                .await;
            }
            if e2e_row_selected(18) {
                verdict::indexed("W08.full", async {
                    full_row_w08::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(19) {
                verdict::indexed("W24.full", async {
                    full_row_w24::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(20) {
                verdict::indexed("W22a.full", async {
                    full_row_w22a::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(21) {
                verdict::indexed("W15b.full", async {
                    full_row_w15b::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(22) {
                full_row_w11::run_packet("W11.full", clients).await;
            }
            if e2e_row_selected(23) {
                verdict::indexed("W05a.full", async {
                    full_row_w05a::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(24) {
                full_row_w03::run_packet("W03.full", clients).await;
            }
            if e2e_row_selected(25) {
                verdict::indexed("W01a.full", async {
                    full_row_w01a::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(26) {
                verdict::indexed("S16b.full", async {
                    full_row_s16b::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(27) {
                verdict::indexed("S15b.full", async {
                    full_row_s15b::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(28) {
                verdict::indexed("S10.full", async {
                    full_row_s10::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(29) {
                // Requires current Premium.
                verdict::indexed("S07.full", async {
                    full_row_s07::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(30) {
                verdict::indexed("S06.full", async {
                    full_row_s06::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(31) {
                // Requires current Premium.
                verdict::indexed("S05.full", async {
                    full_row_s05::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(32) {
                // Requires current Premium.
                verdict::indexed("P07.full", async {
                    full_row_p07::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(33) {
                verdict::indexed("W17.full", async {
                    full_row_w17::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(34) {
                character_prep::indexed_with_position_restore(
                    "W16.full",
                    clients,
                    1,
                    async |fixture| full_row_w16::run_packet(clients, fixture).await,
                )
                .await;
            }
            if e2e_row_selected(35) {
                full_row_w13::run_packet("W13.full", clients).await;
            }
            if e2e_row_selected(36) {
                // Requires current Premium.
                verdict::indexed("W12.full", async {
                    full_row_w12::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(37) {
                character_prep::indexed_with_position_restore(
                    "W05c.full",
                    clients,
                    1,
                    async |fixture| full_row_w05c::run_packet(clients, fixture).await,
                )
                .await;
            }
            if e2e_row_selected(38) {
                character_prep::indexed_with_position_restore(
                    "W04.full",
                    clients,
                    1,
                    async |fixture| full_row_w04::run_packet(clients, fixture).await,
                )
                .await;
            }
            if e2e_row_selected(39) {
                full_row_w02::run_packet("W02.full", clients).await;
            }
            if e2e_row_selected(40) {
                verdict::indexed("W01c.full", async {
                    full_row_w01c::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(41) {
                // Requires current Premium.
                verdict::indexed("S13c.full", async {
                    full_row_s13c::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(42) {
                verdict::indexed("S04c.full", async {
                    full_row_s04c::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(43) {
                verdict::indexed("S04a.full", async {
                    full_row_s04a::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(44) {
                verdict::indexed("S02.full", async {
                    full_row_s02::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(45) {
                verdict::indexed("P23c.full", async {
                    full_row_p23c::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(46) {
                // Requires current Premium.
                verdict::indexed("P20.full", async {
                    full_row_p20::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(47) {
                verdict::indexed("P18.full", async {
                    full_row_p18::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(48) {
                verdict::indexed("P17.full", async {
                    full_row_p17::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(49) {
                verdict::indexed("P15.full", async {
                    full_row_p15::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(50) {
                // Requires current Premium.
                verdict::indexed("P14.full", async {
                    full_row_p14::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(51) {
                verdict::indexed("P13.full", async {
                    full_row_p13::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(52) {
                verdict::indexed("P12c.full", async {
                    full_row_p12c::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(53) {
                verdict::indexed("P12a.full", async {
                    full_row_p12a::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(54) {
                verdict::indexed("P11.full", async {
                    full_row_p11::run_packet(clients, core_clients).await;
                    let packets = release_row_characters(clients).await;
                    let core = release_row_characters(core_clients).await;
                    packets.and(core)
                })
                .await;
            }
            if e2e_row_selected(55) {
                verdict::indexed("P09.full", async {
                    full_row_p09::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(56) {
                verdict::indexed("P08.full", async {
                    full_row_p08::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(57) {
                // Requires current Premium.
                verdict::indexed("P06.full", async {
                    full_row_p06::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(58) {
                verdict::indexed("P05.full", async {
                    full_row_p05::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(59) {
                verdict::indexed("P04.full", async {
                    full_row_p04::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(60) {
                verdict::indexed("P03.full", async {
                    full_row_p03::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(61) {
                // Requires current Premium.
                verdict::indexed("P02.full", async {
                    full_row_p02::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(62) {
                // Requires current Premium.
                verdict::indexed("P01.full", async {
                    full_row_p01::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(63) {
                verdict::indexed("E10.full", async {
                    full_row_e10::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(64) {
                verdict::indexed("E09.full", async {
                    full_row_e09::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(65) {
                verdict::indexed("E08.full", async {
                    full_row_e08::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(66) {
                // Requires current Premium.
                verdict::indexed("E06.full", async {
                    full_row_e06::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(67) {
                verdict::indexed("I11.full", async {
                    full_row_i11::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(68) {
                verdict::indexed("I10.full", async {
                    full_row_i10::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(69) {
                verdict::indexed("I05.full", async {
                    full_row_i05::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(70) {
                // Requires current Premium.
                verdict::indexed("M11b.full", async {
                    full_row_m11b::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(71) {
                verdict::indexed("M11a.full", async {
                    full_row_m11a::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(72) {
                verdict::indexed("M08.full", async {
                    full_row_m08::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(73) {
                verdict::indexed("C18b.full", async {
                    full_row_c18b::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(74) {
                // Requires current Premium.
                verdict::indexed("C17b.full", async {
                    full_row_c17b::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(75) {
                // Requires current Premium.
                verdict::indexed("C10.full", async {
                    full_row_c10::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(76) {
                verdict::indexed("C07.full", async {
                    full_row_c07::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(77) {
                verdict::indexed("E12.full", async {
                    full_row_e12::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(78) {
                verdict::indexed("I14.full", async {
                    full_row_i14::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(79) {
                verdict::indexed("I03.full", async {
                    full_row_i03::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(80) {
                character_prep::indexed_with_position_restore(
                    "M10.full",
                    clients,
                    1,
                    async |fixture| full_row_m10::run_packet(clients, fixture).await,
                )
                .await;
            }
            if e2e_row_selected(81) {
                verdict::indexed("M09.full", async {
                    full_row_m09::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(82) {
                verdict::indexed("M06.full", async {
                    full_row_m06::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(83) {
                verdict::indexed("C15.full", async {
                    full_row_c15::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(84) {
                // Requires current Premium.
                verdict::indexed("C08.full", async {
                    full_row_c08::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(85) {
                verdict::indexed("S04b.full", async {
                    full_e2ef19::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(86) {
                verdict::indexed("C14.full", async {
                    full_e2ef18::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(87) {
                verdict::indexed("E02.full", async {
                    full_e2ef20::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(88) {
                verdict::indexed("C01.client", async {
                    client_row_c01::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(89) {
                verdict::indexed("C02.client", async {
                    client_row_c02::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(90) {
                // Requires current Premium.
                verdict::indexed("C03.client", async {
                    client_row_c03::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(91) {
                verdict::indexed("C04.client", async {
                    client_row_c04::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(92) {
                verdict::indexed("C05.client", async {
                    client_row_c05::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(93) {
                verdict::indexed("C06.client", async {
                    client_row_c06::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(227) {
                verdict::indexed("C07.client", async {
                    client_row_c07::run_client_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(94) {
                verdict::indexed("C09.client", async {
                    client_row_c09::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(95) {
                verdict::indexed("C10.client", async {
                    client_row_c10::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(96) {
                verdict::indexed("C11.client", async {
                    client_row_c11::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(97) {
                verdict::indexed("C12.client", async {
                    client_row_c12::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(98) {
                // Requires current Premium.
                verdict::indexed("C13.client", async {
                    client_row_c13::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(99) {
                verdict::indexed("C14.client", async {
                    client_row_c14::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(100) {
                verdict::indexed("C15.client", async {
                    client_row_c15::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(101) {
                verdict::indexed("C16a.client", async {
                    client_row_c16a::run_packet(clients, world).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(102) {
                character_prep::indexed_with_position_restore(
                    "C16b.client",
                    clients,
                    1,
                    async |fixture| client_row_c16b::run_packet(clients, world, fixture).await,
                )
                .await;
            }
            if e2e_row_selected(103) {
                verdict::indexed("C16c.client", async {
                    client_row_c16c::run_packet(clients, world).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(104) {
                verdict::indexed("C16d.client", async {
                    client_row_c16d::run_packet(clients, world).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(105) {
                // Requires current Premium.
                verdict::indexed("C17a.client", async {
                    client_row_c17a::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(106) {
                // Requires current Premium.
                verdict::indexed("C17b.client", async {
                    client_row_c17b::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(107) {
                // Requires current Premium.
                verdict::indexed("C17d.client", async {
                    client_row_c17d::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(108) {
                verdict::indexed("C18a.client", async {
                    client_row_c18a::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(109) {
                verdict::indexed("C18b.client", async {
                    client_row_c18b::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(228) {
                // Requires current Premium.
                verdict::indexed("C20a.client", async {
                    client_row_c20a::run_packet(clients, world, &metadata.spawns).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(110) {
                verdict::indexed("C20b.client", async {
                    client_row_c20b::run_packet(
                        verified_deaths.map(|(verified, _)| verified),
                        full_e2ef6::run_dedicated_item_loss(
                            clients,
                            world,
                            &metadata.spawns,
                            &metadata.npcs,
                        ),
                    )
                    .await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(111) {
                verdict::indexed("C20c.client", async {
                    client_row_c20c::run_packet(
                        verified_deaths.map(|(_, verified)| verified),
                        full_e2ef6::run_blessing_death(
                            clients,
                            world,
                            &metadata.spawns,
                            &metadata.npcs,
                        ),
                    )
                    .await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(229) {
                verdict::indexed("C20d.client", async {
                    client_row_c20d::run_packet(clients, world, &metadata.spawns).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(112) {
                verdict::indexed("E01.client", async {
                    client_row_e01::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(113) {
                verdict::indexed("I01.client", async {
                    client_row_i01::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(114) {
                verdict::indexed("I03.client", async {
                    client_row_i03::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(115) {
                verdict::indexed("I04.client", async {
                    client_row_i04::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(116) {
                verdict::indexed("I05.client", async {
                    client_row_i05::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(117) {
                verdict::indexed("I06.client", async {
                    client_row_i06::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(118) {
                // Requires current Premium.
                verdict::indexed("I07.client", async {
                    client_row_i07::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(119) {
                verdict::indexed("I08.client", async {
                    client_row_i08::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(120) {
                verdict::indexed("I09.client", async {
                    client_row_i09::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(121) {
                verdict::indexed("I10.client", async {
                    client_row_i10::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(122) {
                verdict::indexed("I11.client", async {
                    client_row_i11::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(123) {
                verdict::indexed("I12.client", async {
                    client_row_i12::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(124) {
                verdict::indexed("I13.client", async {
                    client_row_i13::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(125) {
                verdict::indexed("I14.client", async {
                    client_row_i14::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(126) {
                verdict::indexed("I15.client", async {
                    client_row_i15::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(127) {
                verdict::indexed("I16.client", async {
                    client_row_i16::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(128) {
                verdict::indexed("M01.client", async {
                    client_row_m01::run_packet(clients, "M01.client").await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(129) {
                verdict::indexed("M02.client", async {
                    client_row_m02::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(130) {
                verdict::indexed("M03.client", async {
                    client_row_m03::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(131) {
                verdict::indexed("M04.client", async {
                    client_row_m04::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(132) {
                verdict::indexed("M05.client", async {
                    client_row_m05::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(133) {
                verdict::indexed("M06.client", async {
                    client_row_m06::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(134) {
                verdict::indexed("M07.client", async {
                    client_row_m07::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(135) {
                verdict::indexed("M08.client", async {
                    client_row_m08::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(136) {
                verdict::indexed("M09.client", async {
                    client_row_m09::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(137) {
                verdict::indexed("M10.client", async {
                    client_row_m10::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(138) {
                verdict::indexed("M11a.client", async {
                    client_row_m11a::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(139) {
                // Requires current Premium.
                verdict::indexed("M11b.client", async {
                    client_row_m11b::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(140) {
                verdict::indexed("N01.client", async {
                    client_row_n01::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(141) {
                verdict::indexed("N02.client", async {
                    client_row_n02::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(142) {
                verdict::indexed("N03.client", async {
                    client_row_n03::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(143) {
                verdict::indexed("N04.client", async {
                    client_row_n04::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(144) {
                verdict::indexed("C08.client", async {
                    client_row_c08::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(145) {
                verdict::indexed("C17c.client", async {
                    client_row_c17c::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(146) {
                verdict::indexed("C19a.client", async {
                    client_row_c19a::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(147) {
                verdict::indexed("E02.client", async {
                    client_row_e02::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(148) {
                verdict::indexed("E03.client", async {
                    client_row_e03::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(149) {
                // Requires current Premium.
                verdict::indexed("E05.client", async {
                    client_row_e05::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(150) {
                // Requires current Premium.
                verdict::indexed("E06.client", async {
                    client_row_e06::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(151) {
                verdict::indexed("E07.client", async {
                    client_row_e07::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(152) {
                verdict::indexed("E08.client", async {
                    client_row_e08::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(153) {
                verdict::indexed("E09.client", async {
                    client_row_e09::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(154) {
                verdict::indexed("E10.client", async {
                    client_row_e10::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(155) {
                verdict::indexed("E12.client", async {
                    client_row_e12::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(156) {
                verdict::indexed("P01.client", async {
                    client_row_p01::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(157) {
                verdict::indexed("P02.client", async {
                    client_row_p02::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(158) {
                verdict::indexed("P03.client", async {
                    client_row_p03::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(159) {
                // Requires current Premium.
                verdict::indexed("P04.client", async {
                    client_row_p04::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(160) {
                verdict::indexed("P05.client", async {
                    client_row_p05::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(161) {
                verdict::indexed("P06.client", async {
                    client_row_p06::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(162) {
                verdict::indexed("P07.client", async {
                    client_row_p07::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(163) {
                verdict::indexed("P08.client", async {
                    client_row_p08::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(164) {
                verdict::indexed("P09.client", async {
                    client_row_p09::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(165) {
                // Requires current Premium.
                verdict::indexed("P10.client", async {
                    client_row_p10::run_packet(clients, world).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(166) {
                verdict::indexed("P11.client", async {
                    client_row_p11::run_packet(clients, core_clients).await;
                    let packets = release_row_characters(clients).await;
                    let core = release_row_characters(core_clients).await;
                    packets.and(core)
                })
                .await;
            }
            if e2e_row_selected(167) {
                verdict::indexed("P12a.client", async {
                    client_row_p12a::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(168) {
                verdict::indexed("P12c.client", async {
                    client_row_p12c::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(169) {
                verdict::indexed("P13.client", async {
                    client_row_p13::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(170) {
                // Requires current Premium.
                verdict::indexed("P14.client", async {
                    client_row_p14::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(171) {
                verdict::indexed("P15.client", async {
                    client_row_p15::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(172) {
                character_prep::indexed_with_position_restore(
                    "P16.client",
                    clients,
                    0,
                    async |fixture| client_row_p16::run_packet(clients, fixture).await,
                )
                .await;
            }
            if e2e_row_selected(173) {
                verdict::indexed("P17.client", async {
                    client_row_p17::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(174) {
                verdict::indexed("P18.client", async {
                    client_row_p18::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(175) {
                verdict::indexed("P19.client", async {
                    client_row_p19::run_packet(clients, world).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(176) {
                verdict::indexed("P20.client", async {
                    client_row_p20::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(177) {
                verdict::indexed("P21.client", async {
                    client_row_p21::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(178) {
                verdict::indexed("P23c.client", async {
                    client_row_p23c::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(179) {
                verdict::indexed("S01.client", async {
                    client_row_s01::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(180) {
                verdict::indexed("S02.client", async {
                    client_row_s02::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(181) {
                verdict::indexed("S03.client", async {
                    client_row_s03::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(182) {
                verdict::indexed("S04a.client", async {
                    client_row_s04a::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(183) {
                verdict::indexed("S04b.client", async {
                    client_row_s04b::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(184) {
                verdict::indexed("S18.client", async {
                    client_row_s18::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(185) {
                verdict::indexed("W01a.client", async {
                    client_row_w01a::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(186) {
                verdict::indexed("W01b.client", async {
                    client_row_w01b::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(187) {
                verdict::indexed("W01c.client", async {
                    client_row_w01c::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(188) {
                verdict::indexed("W02.client", async {
                    client_row_w02::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(189) {
                verdict::indexed("W03.client", async {
                    client_row_w03::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(190) {
                verdict::indexed("W04.client", async {
                    client_row_w04::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(191) {
                verdict::indexed("W05a.client", async {
                    client_row_w05a::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(192) {
                verdict::indexed("W05c.client", async {
                    client_row_w05c::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(193) {
                verdict::indexed("W10.client", async {
                    client_row_w10::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(194) {
                verdict::indexed("W11.client", async {
                    client_row_w11::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(195) {
                verdict::indexed("W12.client", async {
                    client_row_w12::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(196) {
                verdict::indexed("W13.client", async {
                    client_row_w13::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(197) {
                verdict::indexed("S06.client", async {
                    client_row_s06::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(198) {
                verdict::indexed("S08.client", async {
                    client_row_s08::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(199) {
                // Requires current Premium.
                verdict::indexed("S13c.client", async {
                    client_row_s13c::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(200) {
                // Requires current Premium.
                verdict::indexed("S13b.client", async {
                    client_row_s13b::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(201) {
                // Requires current Premium.
                verdict::indexed("S13a.client", async {
                    client_row_s13a::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(202) {
                verdict::indexed("S15b.client", async {
                    client_row_s15b::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(203) {
                // Requires current Premium.
                verdict::indexed("S04c.client", async {
                    client_row_s04c::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(204) {
                verdict::indexed("S07.client", async {
                    client_row_s07::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(205) {
                verdict::indexed("S16b.client", async {
                    client_row_s16b::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(206) {
                verdict::indexed("S09.client", async {
                    client_row_s09::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(207) {
                verdict::indexed("S05.client", async {
                    client_row_s05::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(208) {
                verdict::indexed("S10.client", async {
                    client_row_s10::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(209) {
                verdict::indexed("S16a.client", async {
                    client_row_s16a::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(210) {
                verdict::indexed("S11.client", async {
                    client_row_s11::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(211) {
                verdict::indexed("W15a.client", async {
                    client_row_w15a::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(212) {
                verdict::indexed("W15b.client", async {
                    client_row_w15b::run_packet(clients, world).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(213) {
                verdict::indexed("W15d.client", async {
                    client_row_w15d::run_packet(clients, world).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(214) {
                // Requires current Premium.
                character_prep::indexed_with_position_restore(
                    "W16.client",
                    clients,
                    1,
                    async |fixture| client_row_w16::run_packet(clients, fixture).await,
                )
                .await;
            }
            if e2e_row_selected(215) {
                verdict::indexed("W17.client", async {
                    client_row_w17::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(216) {
                verdict::indexed("W19a.client", async {
                    client_row_w19a::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(217) {
                verdict::indexed("W20a.client", async {
                    client_row_w20a::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(218) {
                verdict::indexed("W20b.client", async {
                    client_row_w20b::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(219) {
                verdict::indexed("W22a.client", async {
                    client_row_w22a::run_packet(clients, world).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(220) {
                verdict::indexed("W22b.client", async {
                    client_row_w22b::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(221) {
                verdict::indexed("W23.client", async {
                    client_row_w23::run_packet(clients, world).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(222) {
                verdict::indexed("W24.client", async {
                    client_row_w24::run_packet(clients, world).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(223) {
                verdict::indexed("N07a.client", async {
                    client_row_n07a::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(224) {
                verdict::indexed("N07b.client", async {
                    client_row_n07b::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(225) {
                verdict::indexed("N07c.client", async {
                    client_row_n07c::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(226) {
                verdict::indexed("N07d.client", async {
                    client_row_n07d::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
        }
        if groups.runs("f5") {
            full_e2ef5::run(clients, world).await;
        }
        packets_released = packets_released.and(all_characters_released(clients).await);
        // The journeys above can leave the shared pair away from town, where F4 starts.
        reset_shared_row_characters(clients).await;
        if groups.runs("f4") {
            include!("full_e2ef4_mount.rs");
        }
        // F4 can drop its socket; require terminal release before the next journey.
        packets_released = packets_released.and(all_characters_released(clients).await);
        reset_shared_row_characters(clients).await;
        if groups.runs("rows") {
            if e2e_row_selected(233) {
                verdict::indexed("G01.full", async {
                    full_row_g01::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(234) {
                // Requires current Premium.
                verdict::indexed("G02.full", async {
                    full_row_g02::run_packet(clients, world, &metadata.npcs).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(235) {
                verdict::indexed("G03.full", async {
                    full_row_g03::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(236) {
                verdict::indexed("G04.full", async {
                    full_row_g04::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(237) {
                verdict::indexed("G05.full", async {
                    full_row_g05::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(238) {
                verdict::indexed("G06.full", async {
                    full_row_g06::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(239) {
                verdict::indexed("G07.full", async {
                    full_row_g07::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(240) {
                verdict::indexed("G08.full", async {
                    full_row_g08::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(241) {
                verdict::indexed("G09.full", async {
                    full_row_g09::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(242) {
                verdict::indexed("G10.full", async {
                    full_row_g10::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(243) {
                verdict::indexed("G11.full", async {
                    full_row_g11::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(244) {
                verdict::indexed("G12.full", async {
                    full_row_g12::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(245) {
                verdict::indexed("G13.full", async {
                    full_row_g13::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(246) {
                verdict::indexed("G14.full", async {
                    full_row_g14::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(247) {
                verdict::indexed("G15.full", async {
                    full_row_g15::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(248) {
                verdict::indexed("G16.full", async {
                    full_row_g16::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(249) {
                verdict::indexed("G17.full", async {
                    full_row_g17::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(250) {
                verdict::indexed("G18.full", async {
                    full_row_g18::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(251) {
                verdict::indexed("G19.full", async {
                    full_row_g19::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(252) {
                verdict::indexed("G20.full", async {
                    full_row_g20::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(253) {
                verdict::indexed("G21.full", async {
                    full_row_g21::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(254) {
                verdict::indexed("G22.full", async {
                    full_row_g22::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(255) {
                // Requires current Premium.
                verdict::indexed("G23.full", async {
                    full_row_g23::run_packet(clients, world, &metadata.npcs).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(256) {
                verdict::indexed("G24.full", async {
                    full_row_g24::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(257) {
                verdict::indexed("G25.full", async {
                    full_row_g25::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(258) {
                verdict::indexed("G26.full", async {
                    full_row_g26::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(259) {
                verdict::indexed("G27.full", async {
                    full_row_g27::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(260) {
                verdict::indexed("G28.full", async {
                    full_row_g28::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(261) {
                character_prep::indexed_with_position_restore(
                    "G29.full",
                    clients,
                    0,
                    async |fixture| full_row_g29::run_packet(clients, fixture).await,
                )
                .await;
            }
            if e2e_row_selected(262) {
                verdict::indexed("G30.full", async {
                    full_row_g30::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(263) {
                verdict::indexed("G31.full", async {
                    full_row_g31::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(264) {
                verdict::indexed("G32.full", async {
                    full_row_g32::run_packet(clients, world).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(265) {
                verdict::indexed("G33.full", async {
                    full_row_g33::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(266) {
                verdict::indexed("G34.full", async {
                    full_row_g34::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(267) {
                verdict::indexed("G35.full", async {
                    full_row_g35::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(268) {
                verdict::indexed("G36.full", async {
                    full_row_g36::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(269) {
                verdict::indexed("C19b.full", async {
                    full_row_c19b::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(270) {
                verdict::indexed("I17a.full", async {
                    full_row_i17a::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(271) {
                verdict::indexed("I17b.full", async {
                    full_row_i17b::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(272) {
                verdict::indexed("I17c.full", async {
                    full_row_i17c::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(273) {
                character_prep::indexed_with_position_restore(
                    "I17d.full",
                    clients,
                    1,
                    async |fixture| full_row_i17d::run_packet(clients, fixture).await,
                )
                .await;
            }
            if e2e_row_selected(274) {
                verdict::indexed("I18a.full", async {
                    full_row_i18a::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(275) {
                verdict::indexed("I18b.full", async {
                    full_row_i18b::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(276) {
                verdict::indexed("I18c.full", async {
                    full_row_i18c::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(277) {
                // Requires current Premium.
                verdict::indexed("I19.full", async {
                    full_row_i19::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(278) {
                verdict::indexed("P12b.full", async {
                    full_row_p12b::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(279) {
                verdict::indexed("P22a.full", async {
                    full_row_p22a::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(280) {
                verdict::indexed("P22b.full", async {
                    full_row_p22b::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(281) {
                verdict::indexed("P22c.full", async {
                    full_row_p22c::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(282) {
                // Requires current Premium.
                verdict::indexed("P22d.full", async {
                    full_row_p22d::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(283) {
                verdict::indexed("S14a.full", async {
                    full_row_s14a::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(284) {
                verdict::indexed("S14b.full", async {
                    full_row_s14b::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(285) {
                verdict::indexed("S14c.full", async {
                    full_row_s14c::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(286) {
                verdict::indexed("S15a.full", async {
                    full_row_s15a::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(287) {
                verdict::indexed("S16c.full", async {
                    full_row_s16c::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(288) {
                verdict::indexed("S16d.full", async {
                    full_row_s16d::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(289) {
                verdict::indexed("S17a.full", async {
                    full_row_s17a::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(290) {
                verdict::indexed("S17b.full", async {
                    full_row_s17b::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(291) {
                verdict::indexed("S17c.full", async {
                    full_row_s17c::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(292) {
                verdict::indexed("S19.full", async {
                    full_row_s19::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(293) {
                verdict::indexed("W05b.full", async {
                    full_row_w05b::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(294) {
                verdict::indexed("W05d.full", async {
                    full_row_w05d::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(295) {
                verdict::indexed("W06.full", async {
                    full_row_w06::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(296) {
                verdict::indexed("W07.full", async {
                    full_row_w07::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(297) {
                // Requires current Premium.
                verdict::indexed("W09.full", async {
                    full_row_w09::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(298) {
                // Requires current Premium.
                full_row_w15c::run_packet("W15c.full", clients).await;
            }
            if e2e_row_selected(299) {
                verdict::indexed("W19b.full", async {
                    full_row_w19b::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(300) {
                character_prep::indexed_with_position_restore(
                    "W19c.full",
                    clients,
                    1,
                    async |fixture| full_row_w19c::run_packet(clients, fixture).await,
                )
                .await;
            }
            if e2e_row_selected(301) {
                verdict::indexed("W19d.full", async {
                    full_row_w19d::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(302) {
                verdict::indexed("W19e.full", async {
                    full_row_w19e::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(303) {
                full_row_w21::run_packet("W21.full", clients).await;
            }
            if e2e_row_selected(304) {
                verdict::indexed("G37.full", async {
                    full_row_g37::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(305) {
                verdict::indexed("G38.full", async {
                    full_row_g38::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(306) {
                // Requires current Premium.
                verdict::indexed("E04.client", async {
                    client_row_e04::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(307) {
                verdict::indexed("W25.full", async {
                    full_row_w25::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(308) {
                verdict::indexed("A04.full", async {
                    full_row_a04::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(313) {
                verdict::indexed("A09.full", async {
                    full_row_a09::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(310) {
                verdict::indexed("A06.full", async {
                    full_row_a06::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(309) {
                verdict::indexed("A05.full", async {
                    full_row_a05::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(311) {
                verdict::indexed("A07.full", async {
                    full_row_a07::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(318) {
                verdict::indexed("A03.full", async {
                    full_row_a03::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(314) {
                verdict::indexed("A10.full", async {
                    full_row_a10::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(316) {
                verdict::indexed("A12.full", async {
                    full_row_a12::run_packet(clients, world, &metadata.npcs).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(317) {
                verdict::indexed("A13.full", async {
                    full_row_a13::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(319) {
                verdict::indexed("A01.full", async {
                    full_row_a01::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(320) {
                // Requires current Premium.
                verdict::indexed("A14.full", async {
                    full_row_a14::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(321) {
                verdict::indexed("A15.full", async {
                    full_row_a15::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(322) {
                verdict::indexed("A16.full", async {
                    full_row_a16::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(323) {
                verdict::indexed("A17.full", async {
                    full_row_a17::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(324) {
                verdict::indexed("A18.full", async {
                    full_row_a18::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(325) {
                verdict::indexed("A19.full", async {
                    full_row_a19::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(326) {
                verdict::indexed("A20.full", async {
                    full_row_a20::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(327) {
                verdict::indexed("A21.full", async {
                    full_row_a21::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(328) {
                verdict::indexed("A22.full", async {
                    full_row_a22::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(329) {
                verdict::indexed("A23.full", async {
                    full_row_a23::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(330) {
                verdict::indexed("A24.full", async {
                    full_row_a24::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(331) {
                verdict::indexed("A25.full", async {
                    full_row_a25::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(332) {
                verdict::indexed("A26.full", async {
                    full_row_a26::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(333) {
                verdict::indexed("A27.full", async {
                    full_row_a27::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(334) {
                verdict::indexed("A28.full", async {
                    full_row_a28::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(335) {
                verdict::indexed("A29.full", async {
                    full_row_a29::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(336) {
                verdict::indexed("A30.full", async {
                    full_row_a30::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(337) {
                verdict::indexed("A31.full", async {
                    full_row_a31::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(338) {
                verdict::indexed("A32.full", async {
                    full_row_a32::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(339) {
                verdict::indexed("A33.full", async {
                    full_row_a33::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(340) {
                verdict::indexed("A34.full", async {
                    full_row_a34::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(341) {
                verdict::indexed("A35.full", async {
                    full_row_a35::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(342) {
                verdict::indexed("A36.full", async {
                    full_row_a36::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(343) {
                verdict::indexed("A37.full", async {
                    full_row_a37::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
            if e2e_row_selected(344) {
                verdict::indexed("A38.full", async {
                    full_row_a38::run_packet(clients).await;
                    release_row_characters(clients).await
                })
                .await;
            }
        }
        packets_released = packets_released.and(all_characters_released(clients).await);
        if packets_released.is_ok() {
            evidence(&format!(
                "world_fixture role=packets phase=terminal_release accounts={}",
                clients.accounts.len()
            ));
        }
    }
    let mp_selected = groups.runs("mp");
    let sweep_selected = groups.runs("creature_sweep")
        && std::env::var("NODE_BOOT_E2E_ONLY").is_ok_and(|list| !list.trim().is_empty());
    let interaction_selected = groups.opted_in("interaction_sweep");
    let item_selected = groups.opted_in("item_sweep");
    let npc_selected = groups.opted_in("npc_sweep");
    let quest_selected = groups.runs("quest_sweep")
        && std::env::var("NODE_BOOT_E2E_ONLY").is_ok_and(|list| !list.trim().is_empty());
    // A failed sweep fails the stage at its end; the other groups still run.
    let mut sweeps: TestResult = Ok(());
    let mut swept = |group: &str, result: TestResult| {
        if let Err(error) = &result {
            evidence(&format!("e2e_groups {group}=failed error={error}"));
        }
        if sweeps.is_ok() {
            sweeps = result;
        }
    };
    if mp_selected
        || sweep_selected
        || interaction_selected
        || item_selected
        || npc_selected
        || quest_selected
    {
        match extra_world_fixtures(clients, packet_clients).await {
            Err(error) => swept("extra_fixtures", Err(error)),
            Ok([mp_first, mp_second, sweep]) => {
                let sweep = sweep.clients(clients);
                if sweep_selected {
                    swept(
                        "creature_sweep",
                        creature_sweep::run(&sweep, world, &generation.rewards).await,
                    );
                }
                if interaction_selected {
                    swept(
                        "interaction_sweep",
                        interaction_sweep::run(&sweep, world, &bytes).await,
                    );
                }
                if item_selected {
                    swept("item_sweep", item_sweep::run(&sweep, world).await);
                }
                if npc_selected {
                    swept("npc_sweep", npc_sweep::run(&sweep, world).await);
                }
                if quest_selected {
                    swept(
                        "quest_sweep",
                        quest_sweep::run(&sweep, world, &metadata.npcs).await,
                    );
                }
                if mp_selected {
                    mp::run(
                        &mp_first.clients(clients),
                        &mp_second.clients(clients),
                        world,
                        &metadata.manifest.subareas,
                    )
                    .await;
                }
            }
        }
    }
    // The core/profile pair has not inherited packet movement, loot or death.
    if !groups.runs("corerows") {
        evidence("e2e_groups core=skipped");
        return packets_released.and(sweeps);
    }
    // `corerows` alone leaves out the long map walk; `core` always runs both.
    let profile_result = if groups.runs("core") {
        profile_journey(clients, world, &bytes, &metadata.spawns).await
    } else {
        evidence("e2e_groups core-profile=skipped");
        Ok(())
    };
    if let Err(error) = &profile_result {
        evidence(&format!("world_profile state=failed error={error}"));
        // The profile peer can still occupy the cell used by core's saved-position check.
        wait_character_released(clients, 0).await?;
        // An aborted journey leaves the character where it stood, or at the default home when it
        // died there; neither need have a walking route to town. The failure is already recorded.
        place_released_in_town(clients, 0).await?;
        // The movement journey inside it drives the core Character. One it dropped mid-fight
        // dies and respawns at its home temple, which has no walking route to this town.
        let town = ActorPosition {
            x: i32::from(TOWN.x),
            y: i32::from(TOWN.y),
            floor: -i16::from(TOWN.floor),
        };
        reset_core_fixture_position(clients, town).await?;
    }
    // The core character starts with one quest, so its journal check compares stored state.
    let started_quest = match quest_sweep::seed_started_quest(clients, 1, CORE_QUEST).await {
        Ok(index) => Some(index),
        Err(error) => {
            evidence(&format!(
                "world_fixture role=core phase=seed_quest error={error}"
            ));
            None
        }
    };
    let mut client = connect_world(clients, 0x71).await?;
    for capability in [17, 18, 151, 152, 153, 179, 230] {
        if !client.selected_capabilities().contains(&capability) {
            return Err(
                format!("qualified World did not offer journey capability {capability}").into(),
            );
        }
    }
    let snapshot = client
        .session_mut()
        .gated_snapshot(oteryn_protocol_oteryn::world_map::STATE_DOMAIN_WORLD_MAP_VIEW)
        .ok_or("town join has no production bundle map snapshot")?;
    let map = oteryn_protocol_oteryn::world_map::decode_world_map_snapshot(&snapshot.payload)
        .map_err(|error| format!("town map snapshot: {error:?}"))?;
    if map.header.bundle_digest != world.base().digest() || map.tiles.is_empty() {
        return Err("town join served a different or empty World bundle".into());
    }
    // Resume from the profile journey's saved cell and travel normally to town.
    let from = tile(client.world_spatial().actor_position)?;
    evidence(&format!(
        "world_fixture role=core phase=return_to_town from={from:?} to={TOWN:?}"
    ));
    let back = route(world, from, |at| at == TOWN).ok_or_else(|| {
        format!("required core has no return route to town: from={from:?} to={TOWN:?}")
    })?;
    walk(&mut client, world, &back).await?;
    client = character_core(client, clients, world, started_quest).await?;
    client = include!("full_e2ef3_registration.rs");
    client = floor_journey(client, clients, world).await?;
    // The core mechanics are independent: a failing one is recorded and the rest still run.
    let mut results = client_dev_client::MechanicResults::default();
    let mut blocked_by = None;
    macro_rules! core_mechanic {
        ($mechanic:literal, $operation:expr) => {
            if blocked_by.is_some() {
                client_dev_client::keep_going(&mut results, $mechanic, blocked_by, Ok(()));
            } else {
                // The core has no watchdog, and probes keep resetting a read's deadline.
                let deadline = Duration::from_secs(600);
                let bounded = Box::pin(async {
                    let result: TestResult = $operation.await;
                    result
                });
                let (operation, cancelled): (TestResult, bool) =
                    match tokio::time::timeout(deadline, bounded).await {
                        Ok(result) => (result, false),
                        Err(_) => (Err("mechanic exceeded its 600s deadline".into()), true),
                    };
                let failed =
                    client_dev_client::keep_going(&mut results, $mechanic, None, operation);
                // A cancelled command may still answer on this session.
                if failed && (cancelled || !client.session_mut().is_usable()) {
                    blocked_by = Some($mechanic);
                }
            }
        };
    }
    core_mechanic!("guild", client_guild::guild(&mut client));
    core_mechanic!("party", client_party::party(&mut client));
    // The modules skip in the entry room, which offers none of these. The bundle
    // World offers them and the client supports them, so the core requires them.
    let offered = client.selected_capabilities().to_vec();
    let needs = |capability: u32| -> TestResult {
        if offered.contains(&capability) {
            return Ok(());
        }
        Err(format!("needed: capability {capability} selected on the bundle World").into())
    };
    core_mechanic!("vip", async {
        needs(43)?;
        let mut connection = sqlx::PgConnection::connect(clients.url).await?;
        let buddy: String = sqlx::query_scalar(
            "SELECT name FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid",
        )
        .bind(clients.characters[0].as_slice())
        .fetch_one(&mut connection)
        .await?;
        client_vip::add(&mut client, &buddy).await
    });
    core_mechanic!("player_trade", async {
        needs(60)?;
        client_player_trade::pair(&mut client, clients).await
    });
    core_mechanic!("prey", client_prey::prey(&mut client));
    core_mechanic!("task_board", async {
        needs(72)?;
        client_task_board::task_board(&mut client).await
    });
    core_mechanic!("imbue", async {
        needs(68)?;
        client_imbue::imbue(&mut client).await
    });
    core_mechanic!("hireling", async {
        needs(165)?;
        client_hireling::hireling(&mut client).await
    });
    core_mechanic!(
        "browse_field",
        client_browse_field::browse_field(&mut client)
    );
    core_mechanic!("daily_boost", client_daily_boost::daily_boost(&mut client));
    core_mechanic!("depot_search", async {
        let from = tile(client.world_spatial().actor_position)?;
        let path = route(world, from, |at| near_locker(world, at))
            .ok_or("town has no reachable authored depot locker")?;
        walk(&mut client, world, &path).await?;
        client_depot_search::depot_search(&mut client).await
    });
    core_mechanic!("stash", async {
        needs(62)?;
        client_stash::stash(&mut client).await
    });
    core_mechanic!("market", async {
        needs(63)?;
        client_market::market(&mut client).await
    });
    core_mechanic!(
        "npc_shop",
        shop_journey(&mut client, world, &metadata.npcs, clients)
    );
    core_mechanic!(
        "hotkey_equip",
        client_hotkey_equip::hotkey_equip(&mut client)
    );
    core_mechanic!("item_forge", client_item_forge::item_forge(&mut client));
    core_mechanic!("store", client_store::store(&mut client, clients.url, true));
    let core = if let Some(prerequisite) = blocked_by {
        for mechanic in ["disconnect_resume", "hunt", "death"] {
            client_dev_client::keep_going(&mut results, mechanic, Some(prerequisite), Ok(()));
        }
        client_dev_client::mechanics_failed(results)
    } else {
        core_combat(client, clients, world, &metadata.spawns, results).await
    };
    if let Err(error) = &core {
        evidence(&format!("e2e_groups core=failed error={error}"));
    }
    profile_result.and(core).and(packets_released).and(sweeps)
}

/// The end of the core: it replaces the connection, fights and dies, so it runs last.
async fn core_combat(
    client: oteryn_dev_client::DevClientSession,
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    spawns: &oteryn_world_bundle::spawn::Table,
    mut results: client_dev_client::MechanicResults,
) -> TestResult {
    let resumed = async {
        let after = destination(
            world,
            tile(client.world_spatial().actor_position)?,
            StepDirection::West,
        )
        .map(|at| ActorPosition {
            x: i32::from(at.x),
            y: i32::from(at.y),
            floor: -i16::from(at.floor),
        });
        client_disconnect_resume::recover(client, clients, after).await
    }
    .await;
    let mut client = match resumed {
        Ok(client) => client,
        Err(error) => {
            client_dev_client::keep_going(&mut results, "disconnect_resume", None, Err(error));
            for mechanic in ["hunt", "death"] {
                client_dev_client::keep_going(
                    &mut results,
                    mechanic,
                    Some("disconnect_resume"),
                    Ok(()),
                );
            }
            return client_dev_client::mechanics_failed(results);
        }
    };
    let hunt = async {
        travel_to_spawn(&mut client, world, spawns, "oteryn:creature.rat").await?;
        client_hunt::hunt(&mut client).await
    }
    .await;
    if client_dev_client::keep_going(&mut results, "hunt", None, hunt)
        && !client.session_mut().is_usable()
    {
        client_dev_client::keep_going(&mut results, "death", Some("hunt"), Ok(()));
        return client_dev_client::mechanics_failed(results);
    }
    let death = core_death(client, clients, world, spawns).await;
    client_dev_client::keep_going(&mut results, "death", None, death);
    client_dev_client::mechanics_failed(results)
}

async fn core_death(
    mut client: oteryn_dev_client::DevClientSession,
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    spawns: &oteryn_world_bundle::spawn::Table,
) -> TestResult {
    travel_to_spawn(&mut client, world, spawns, "oteryn:creature.poison_spider").await?;
    client_death::death(&mut client, clients).await?;
    let respawn = client.world_spatial().actor_position;
    let old_session = client.join_snapshot().game_session_id;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(70);
    loop {
        let logout = client.session_mut().logout().await?;
        if logout.result == Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted) {
            break;
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("death relog logout was not accepted: {logout:?}").into());
        }
        client.service_liveness(Duration::from_millis(100)).await?;
        client.take_events();
    }
    drop(client);
    client = connect_world(clients, 0x73).await?;
    if client.join_snapshot().game_session_id == old_session
        || client.world_spatial().actor_position != respawn
        || client
            .actor_vitals()
            .is_none_or(|vitals| vitals.health != vitals.max_health)
    {
        return Err("death relog did not retain the saved respawn position and full vitals".into());
    }
    evidence(&format!(
        "mechanic=death state=relogged position={respawn:?} health={}",
        client.actor_vitals().ok_or("death relog vitals")?.health
    ));
    Ok(())
}

/// Save the town start as the offline position of a released character.
async fn place_released_in_town(clients: &SeamClients<'_>, index: usize) -> TestResult {
    let mut db = sqlx::PgConnection::connect(clients.url).await?;
    let changed = sqlx::query(
        "UPDATE game_character_last_positions AS p
         SET tile_x=$3, tile_y=$4, tile_floor=$5, write_sequence=write_sequence+1
         WHERE p.character_id=encode($1,'hex')::uuid AND p.world_id=encode($2,'hex')::uuid
           AND NOT EXISTS (
               SELECT 1 FROM game_durability_reconnect_sessions AS s
               WHERE s.character_id=p.character_id AND s.world_id=p.world_id AND s.session_state<>3
           )",
    )
    .bind(clients.characters[index].as_slice())
    .bind(clients.world.as_slice())
    .bind(i32::from(TOWN.x))
    .bind(i32::from(TOWN.y))
    .bind(i32::from(-TOWN.floor))
    .execute(&mut db)
    .await?
    .rows_affected();
    let saved: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM game_character_last_positions
          WHERE character_id=encode($1,'hex')::uuid AND world_id=encode($2,'hex')::uuid)",
    )
    .bind(clients.characters[index].as_slice())
    .bind(clients.world.as_slice())
    .fetch_one(&mut db)
    .await?;
    db.close().await?;
    if !saved {
        // A journey refused at its first admission left no position: ordinary first entry places
        // the character in town.
        evidence("FIXTURE_PLACEMENT role=core cause=never-entered position=first-entry");
        return Ok(());
    }
    if changed != 1 {
        return Err(format!("core fixture placement changed {changed} saved positions").into());
    }
    evidence(&format!(
        "FIXTURE_PLACEMENT role=core cause=profile-journey-failed position={TOWN:?}"
    ));
    Ok(())
}

async fn profile_journey(
    clients: &SeamClients<'_>,
    world: &BundleWorld,
    bytes: &[u8],
    spawns: &oteryn_world_bundle::spawn::Table,
) -> TestResult {
    // Catalogue classification takes several seconds in a debug build. Prepare it
    // before admission so the peer can keep acknowledging probes during the journey.
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let model = map_journey::MapModel::load(world, bytes, &root)?;
    let samples = model.samples(TOWN, 1);
    // An earlier journey can leave the character dead at a temple far from the town.
    character_prep::place_released_character(clients, 0, "core", TOWN, "profile-start").await?;
    let client = connect_character(clients, 0x6e, 0).await?;
    let mut client = provisioning::provision(client, clients, 0).await?;
    let pz = if world
        .base()
        .tile(TOWN.x, TOWN.y, TOWN.floor)
        .is_some_and(|tile| tile.protection_zone())
    {
        client_spell_journey::protection_zone_probe(&mut client, true).await
    } else {
        Err("configured town start is not a bundle PZ".into())
    };
    let outside: TestResult = async {
        let path = route(world, TOWN, |at| {
            world
                .base()
                .tile(at.x, at.y, at.floor)
                .is_some_and(|tile| !tile.protection_zone())
        })
        .ok_or("no reachable outside-PZ comparison tile")?;
        walk(&mut client, world, &path).await?;
        client_spell_journey::protection_zone_probe(&mut client, false).await
    }
    .await;
    let pz = pz.and(outside);
    let back = route(world, tile(client.world_spatial().actor_position)?, |at| {
        at == TOWN
    })
    .ok_or("PZ comparison has no return route")?;
    walk(&mut client, world, &back).await?;
    let map = map_journey::run(&mut client, world, &model, samples).await;
    let combat = match travel_to_spawn(&mut client, world, spawns, "oteryn:creature.rat").await {
        Ok(()) => client_combat_journey::combat_journey(&mut client, world, spawns).await,
        Err(error) => Err(error),
    };
    let spells = client_spell_journey::spell_journey(&mut client, pz).await;
    // Leave the hunt before settling logout. A fresh creature hit refreshes
    // the fight lock even while the client is only servicing liveness.
    let from = tile(client.world_spatial().actor_position)?;
    let occupied = full_e2ef3::occupied_tiles(&client);
    // The way down to the rats can use a sewer grate, so the way out can need a ladder.
    let shelter = town_action_route_avoiding(
        world,
        from,
        |at| is_logout_rest_tile(world, at),
        true,
        |at| !occupied.contains(&at),
    )
    // Rats can fill the narrow way out. The walk then waits for them or fights its way through.
    .or_else(|| town_action_route(world, from, |at| is_logout_rest_tile(world, at), true))
    .ok_or_else(|| format!("profile combat has no route from {from:?} to a logout protection tile"))?;
    walk_town_actions(&mut client, world, &shelter).await?;
    if !is_logout_rest_tile(world, tile(client.world_spatial().actor_position)?) {
        return Err("profile combat route did not reach logout protection".into());
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(70);
    loop {
        let logout = client.session_mut().logout().await?;
        let delay = match logout.result {
            Some(LogoutResult::Accepted) => break,
            Some(LogoutResult::InFight { retry_after_ms }) => {
                Duration::from_millis(u64::from(retry_after_ms))
            }
            Some(LogoutResult::Busy) => Duration::from_millis(100),
            _ => return Err(format!("profile fixture logout refused: {logout:?}").into()),
        };
        if tokio::time::Instant::now() + delay >= deadline {
            return Err(
                format!("profile combat lock did not settle in protection: {logout:?}").into(),
            );
        }
        evidence(&format!(
            "FIXTURE_RETRY step=profile-combat-logout reply={:?}",
            logout.result
        ));
        client.service_liveness(delay).await?;
        client.take_events();
    }
    drop(client);
    client = connect_character(clients, 0x6f, 0).await?;
    // The protected tile can lie behind the sewer grate that led out of the hunt.
    let from = tile(client.world_spatial().actor_position)?;
    let back = town_action_route(world, from, |at| at == TOWN, true)
        .ok_or_else(|| format!("profile journey has no return route from {from:?}"))?;
    walk_town_actions(&mut client, world, &back).await?;
    let (result, logout, attempts, busy_timed_out) =
        fixture_logout_retrying_busy(&mut client).await?;
    if result != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted) {
        return Err(format!("profile journey logout refused: {logout}; attempts={attempts}; busy_timed_out={busy_timed_out}").into());
    }
    map?;
    combat?;
    spells
}

const C16C_CHARACTER: usize = 4;
const W10_CHARACTER: usize = 3;

async fn connect_world(
    clients: &SeamClients<'_>,
    tag: u8,
) -> TestResult<oteryn_dev_client::DevClientSession> {
    connect_character(clients, tag, 1).await
}

/// Wait for the expert fight modes a confirmed command `after` serves. A combat-state push can
/// reach the client first, so this observes applied events instead of the next frame.
async fn served_expert_modes(
    client: &mut oteryn_dev_client::DevClientSession,
    after: u64,
) -> TestResult<oteryn_protocol_oteryn::pvp_expert::ExpertFightModes> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    loop {
        let served = client.take_events().into_iter().rev().find_map(|event| {
            let oteryn_dev_client::SessionEvent::ExpertFightModes(delta) = event else {
                return None;
            };
            (delta.server_sequence > after).then_some(delta.value)
        });
        if let Some(served) = served {
            return Ok(served);
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("expert fight modes were confirmed but never served".into());
        }
        client.service_liveness(Duration::from_millis(50)).await?;
    }
}

/// Turns secure mode off, as a player must before harming an unmarked player.
async fn attack_unmarked_players(attacker: &mut oteryn_dev_client::DevClientSession) -> TestResult {
    use oteryn_protocol_oteryn::{attack, pvp_expert as wire};
    let modes = wire::ExpertFightModes {
        modes: attack::FightModes {
            fight_mode: attack::FightMode::Offensive,
            secure: false,
            ..attack::FightModes::DEFAULT
        },
        expert: wire::ExpertMode::RedFist,
    };
    let reply = character_prep::command_unless_busy(
        attacker,
        wire::CAPABILITY_PVP_EXPERT_V1,
        wire::COMMAND_TYPE_EXPERT_FIGHT_MODES_INTENT,
        &wire::encode_expert_fight_modes(&modes),
    )
    .await?;
    if reply.status != CommandStatus::Accepted
        || attack::decode_attack_intent_result(&reply.payload)
            .map_err(|error| format!("expert mode reply: {error:?}"))?
            != attack::AttackIntentDisposition::Ok
    {
        return Err(format!("PvP expert controls unavailable/refused: {reply:?}").into());
    }
    let actual = served_expert_modes(attacker, reply.server_sequence).await?;
    if actual != modes {
        return Err(format!(
            "PvP world prerequisite blocked: RedFist/secure-off not served: {actual:?}"
        )
        .into());
    }
    Ok(())
}

/// Stage the released core fixture at the starting position for its next journey.
async fn reset_core_fixture_position(
    clients: &SeamClients<'_>,
    position: ActorPosition,
) -> TestResult {
    reset_fixture_position(clients, 1, position).await
}

async fn reset_fixture_position(
    clients: &SeamClients<'_>,
    index: usize,
    position: ActorPosition,
) -> TestResult {
    wait_character_released(clients, index).await?;
    let mut database = sqlx::PgConnection::connect(clients.url).await?;
    let pending_respawn = sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS (SELECT 1 FROM game_character_pending_respawns
          WHERE character_id=encode($1,'hex')::uuid)",
    )
    .bind(clients.characters[index].as_slice())
    .fetch_one(&mut database)
    .await?;
    if pending_respawn {
        // A previous journey can die after losing its transport. Let ordinary
        // admission consume that respawn before resetting the released fixture.
        database.close().await?;
        let mut respawned = connect_character(clients, 0x7c, index).await?;
        let (result, detail, attempts, busy_timed_out) =
            logout_retrying_busy(&mut respawned).await?;
        if result != Some(oteryn_protocol_oteryn::logout::LogoutResult::Accepted) {
            return Err(format!(
                "fixture {index} respawn logout refused: {detail}; attempts={attempts}; busy_timed_out={busy_timed_out}"
            ).into());
        }
        drop(respawned);
        wait_character_released(clients, index).await?;
        database = sqlx::PgConnection::connect(clients.url).await?;
        evidence(&format!(
            "world_fixture role=row index={index} phase=respawn_released"
        ));
    }
    // Reset the disposable fixture's ordinary saved position. A missing row
    // follows normal first entry. A pending placement still belongs to its owner.
    let previous: Option<(i32, i32, i16)> = sqlx::query_as(
        "UPDATE game_character_last_positions AS p
         SET tile_x=$3, tile_y=$4, tile_floor=$5, write_sequence=p.write_sequence+1
         WHERE p.character_id=encode($1,'hex')::uuid AND p.world_id=encode($2,'hex')::uuid
           AND (p.tile_x,p.tile_y,p.tile_floor)<>($3,$4,$5)
           AND p.house_key IS NULL
           AND NOT EXISTS (SELECT 1 FROM game_durability_reconnect_sessions s
                WHERE s.world_id=p.world_id AND s.character_id=p.character_id AND s.session_state<>3)
           AND NOT EXISTS (SELECT 1 FROM game_character_pending_respawns r WHERE r.character_id=p.character_id)
           AND NOT EXISTS (SELECT 1 FROM game_character_pending_arrivals a WHERE a.character_id=p.character_id)
         RETURNING old.tile_x, old.tile_y, old.tile_floor",
    )
    .bind(clients.characters[index].as_slice())
    .bind(clients.world.as_slice())
    .bind(position.x)
    .bind(position.y)
    .bind(position.floor)
    .fetch_optional(&mut database)
    .await?;
    database.close().await?;
    evidence(&format!(
        "world_fixture role=row index={index} phase=position_reset previous={previous:?} position={position:?}"
    ));
    Ok(())
}

const CAST_PLAYER_CAPABILITIES: [u32; 3] = [
    oteryn_protocol_oteryn::cast::CAPABILITY_CAST_CONTROL_V1,
    oteryn_protocol_oteryn::cast::CAPABILITY_CAST_CHAT_V1,
    oteryn_protocol_oteryn::cast::CAPABILITY_CAST_CONSENT_V1,
];

async fn connect_world_with_capability(
    clients: &SeamClients<'_>,
    tag: u8,
    capability: u32,
) -> TestResult<oteryn_dev_client::DevClientSession> {
    let supported = world_join_capabilities(&[capability], &[]);
    connect_character_with_capabilities(clients, tag, 1, &supported).await
}

async fn connect_world_without_cast(
    clients: &SeamClients<'_>,
    tag: u8,
) -> TestResult<oteryn_dev_client::DevClientSession> {
    let supported = world_join_capabilities(&[], &CAST_PLAYER_CAPABILITIES);
    connect_character_with_capabilities(clients, tag, 1, &supported).await
}

fn world_join_capabilities(additional: &[u32], excluded: &[u32]) -> Vec<u32> {
    let mut supported = oteryn_dev_client::CLIENT_SUPPORTED_CAPABILITIES.to_vec();
    supported.extend_from_slice(additional);
    supported.retain(|id| !excluded.contains(id));
    supported.sort_unstable();
    supported.dedup();
    supported
}

#[test]
fn world_join_negotiates_optional_row_capabilities() -> TestResult {
    use oteryn_protocol_oteryn::{
        arena::CAPABILITY_ARENA_V1, boss_difficulty::CAPABILITY_BOSS_DIFFICULTY_V1,
        cyclopedia_tracker::CAPABILITY_CYCLOPEDIA_TRACKER_V1,
        player_report::CAPABILITY_PLAYER_REPORT_V1,
    };

    let mut missing = Vec::new();
    for capability in [
        CAPABILITY_PLAYER_REPORT_V1,
        CAPABILITY_ARENA_V1,
        CAPABILITY_CYCLOPEDIA_TRACKER_V1,
        CAPABILITY_BOSS_DIFFICULTY_V1,
    ] {
        let selected =
            select_world_join_capabilities(&world_join_capabilities(&[capability], &[]))?;
        if !selected.contains(&capability) {
            missing.push(capability);
        }
    }
    assert!(missing.is_empty(), "missing row capabilities: {missing:?}");
    Ok(())
}

#[test]
fn world_join_can_omit_cast_capabilities() -> TestResult {
    let baseline = select_world_join_capabilities(&world_join_capabilities(&[], &[]))?;
    let selected =
        select_world_join_capabilities(&world_join_capabilities(&[], &CAST_PLAYER_CAPABILITIES))?;
    assert!(
        CAST_PLAYER_CAPABILITIES
            .iter()
            .all(|id| baseline.contains(id))
    );
    let retained: Vec<_> = CAST_PLAYER_CAPABILITIES
        .into_iter()
        .filter(|id| selected.contains(id))
        .collect();
    assert!(
        retained.is_empty(),
        "unexpected cast capabilities: {retained:?}"
    );
    assert_eq!(
        selected,
        baseline
            .into_iter()
            .filter(|id| !CAST_PLAYER_CAPABILITIES.contains(id))
            .collect::<Vec<_>>(),
    );
    Ok(())
}

fn select_world_join_capabilities(supported: &[u32]) -> TestResult<Vec<u32>> {
    use crate::gameplay_transport::world_required_capabilities::{
        BoundRequiredCapabilities, offered_for_scope_with,
    };

    let required = BoundRequiredCapabilities::for_channel_boot(
        &[11, 18, 21, 30],
        RuntimeScopeRefV1::channel(
            WorldId::decode(&v7(0x71, 1))?,
            ChannelId::decode(&v7(0x72, 1))?,
        ),
        1,
        "node-boot-row-capabilities",
        offered_for_scope_with(true, None, false),
    )
    .map_err(|error| format!("bundle boot requirements: {error:?}"))?;
    let authenticated = required
        .authenticate_support(supported)
        .map_err(|error| format!("bundle capability selection: {error:?}"))?;
    Ok(authenticated.selected().to_vec())
}

fn fresh_grant_material(tag: u8) -> TestResult<([u8; 32], [u8; 16])> {
    let mut nonce = crate::node::operator_files::random_bytes::<32>()?;
    nonce[0] = tag;
    let mut attempt = crate::node::operator_files::uuid_v7()?;
    attempt[7] = tag;
    Ok((nonce, attempt))
}

pub(super) async fn connect_character(
    clients: &SeamClients<'_>,
    tag: u8,
    index: usize,
) -> TestResult<oteryn_dev_client::DevClientSession> {
    connect_character_with_capabilities(
        clients,
        tag,
        index,
        oteryn_dev_client::CLIENT_SUPPORTED_CAPABILITIES,
    )
    .await
}

async fn connect_character_with_capabilities(
    clients: &SeamClients<'_>,
    tag: u8,
    index: usize,
    supported_capabilities: &[u32],
) -> TestResult<oteryn_dev_client::DevClientSession> {
    connect_character_observed_with_capabilities(clients, tag, index, None, supported_capabilities)
        .await
}

async fn connect_character_observed(
    clients: &SeamClients<'_>,
    tag: u8,
    index: usize,
    capture: Option<oteryn_dev_client::WireCapture>,
) -> TestResult<oteryn_dev_client::DevClientSession> {
    connect_character_observed_with_capabilities(
        clients,
        tag,
        index,
        capture,
        oteryn_dev_client::CLIENT_SUPPORTED_CAPABILITIES,
    )
    .await
}

async fn connect_character_observed_with_capabilities(
    clients: &SeamClients<'_>,
    tag: u8,
    index: usize,
    capture: Option<oteryn_dev_client::WireCapture>,
    supported_capabilities: &[u32],
) -> TestResult<oteryn_dev_client::DevClientSession> {
    // A recording holds the bytes of exactly one connection.
    let attempts = if capture.is_some() { 1 } else { JOIN_ATTEMPTS };
    let mut attempt = 1;
    loop {
        wait_character_released(clients, index).await?;
        let token = character_admission_token(clients, tag, index).await?;
        let joined = oteryn_dev_client::connect_session_recording_with_capabilities(
            character_join_request(clients, index, &token)?,
            supported_capabilities,
            capture.clone(),
        )
        .await;
        match joined {
            Ok(client) => {
                verdict::Harness::global().progress("admission");
                return Ok(client);
            }
            Err(error) if attempt < attempts && join_was_unavailable(&error) => {
                evidence(&format!(
                    "join unavailable account={index} attempt={attempt} error={error}"
                ));
                attempt += 1;
                tokio::time::sleep(Duration::from_secs(3)).await;
            }
            Err(error) => return Err(error.into()),
        }
    }
}

const JOIN_ATTEMPTS: u32 = 5;

/// The server answered "unavailable, try again" (E1051) or closed before the join was complete. A
/// player presses the button again, so one such answer is recorded and does not fail the row. Every
/// other refusal is an answer.
fn join_was_unavailable(error: &oteryn_dev_client::DevClientError) -> bool {
    let code = oteryn_protocol_oteryn::FoundationProtocolError::SessionJoinUnavailable.code();
    let error = error.to_string();
    error.contains(&format!("E{code:04}")) || error.contains("in join_snapshot")
}

/// One admission attempt without waiting for the previous session to be released.
async fn connect_character_once(
    clients: &SeamClients<'_>,
    tag: u8,
    index: usize,
) -> TestResult<oteryn_dev_client::DevClientSession> {
    let token = character_admission_token(clients, tag, index).await?;
    let client =
        oteryn_dev_client::connect_session(character_join_request(clients, index, &token)?).await?;
    verdict::Harness::global().progress("admission");
    Ok(client)
}

async fn character_admission_token(
    clients: &SeamClients<'_>,
    tag: u8,
    index: usize,
) -> TestResult<String> {
    let platform = platform_admission_active();
    Ok(
        if platform || requires_platform_grant(&clients.accounts[index]) {
            platform_row_grant(clients, index).await?
        } else {
            let generation =
                platform_generation(clients.descriptor, &clients.accounts[index]).await?;
            let (nonce, attempt) = fresh_grant_material(tag)?;
            let grant = Grant {
                signing: clients.signing,
                key_id: clients.key_id,
                account_id: &clients.accounts[index],
                character_id: clients.characters[index],
                world_id: clients.world,
                channel_id: clients.channel,
                security_generation: generation,
                scope_generation: clients.scope_generation,
                nonce,
                attempt,
            };
            sign_grant(&grant, now_seconds()?)
        },
    )
}

fn character_join_request<'a>(
    clients: &'a SeamClients<'_>,
    index: usize,
    token: &'a str,
) -> TestResult<oteryn_dev_client::JoinRequest<'a>> {
    Ok(oteryn_dev_client::JoinRequest {
        address: clients.address,
        server_name: "localhost",
        root_certificate: clients.certificate,
        schema_revision: 1,
        character_id: crate::foundation::CharacterId::decode(&clients.characters[index])?,
        admission_material: token.as_bytes(),
        client_build_id: "oteryn-dev-client/world-qualification",
        deadline: Duration::from_secs(20),
    })
}

fn npc_talk_route(
    world: &BundleWorld,
    from: TilePos,
    placements: &[oteryn_world_bundle::npc::Placement],
    wander_radius: u32,
) -> Option<Vec<TownAction>> {
    use oteryn_protocol_oteryn::npc_service::TALK_RANGE_TILES;

    // Prefer a tile that stays in range through the full wander radius.
    // The caller still observes the live NPC in range before talking.
    (TALK_RANGE_TILES.saturating_sub(wander_radius)..=TALK_RANGE_TILES).find_map(|range| {
        rat_followup_route(world, from, |at| {
            placements.iter().any(|p| {
                p.floor == at.floor
                    && u32::from(at.x.abs_diff(p.x).max(at.y.abs_diff(p.y))) <= range
            })
        })
    })
}

fn hunt_approach_route(
    world: &BundleWorld,
    from: TilePos,
    creature: &str,
    goal: impl Fn(TilePos) -> bool,
) -> Option<Vec<TownAction>> {
    if creature == "oteryn:creature.rat" {
        town_action_route(world, from, goal, true)
    } else {
        route(world, from, &goal)
            .map(|path| path.into_iter().map(TownAction::Step).collect())
            .or_else(|| {
                // A previous rat hunt may have left the player beneath town.
                if from.floor == TOWN.floor - 1 {
                    rat_followup_route(world, from, goal)
                } else {
                    None
                }
            })
    }
}

fn rat_followup_route(
    world: &BundleWorld,
    from: TilePos,
    goal: impl Fn(TilePos) -> bool,
) -> Option<Vec<TownAction>> {
    town_action_route(world, from, goal, true)
}

fn authored_spawn_path(
    world: &BundleWorld,
    from: TilePos,
    spawns: &oteryn_world_bundle::spawn::Table,
    creature: &str,
) -> Option<Vec<TownAction>> {
    let points = full_row_p05::spawn_points(spawns, creature);
    let beside_spawn = |at: TilePos| {
        !world
            .base()
            .tile(at.x, at.y, at.floor)
            .is_none_or(|tile| tile.protection_zone())
            && points.iter().any(|(point, _)| {
                at.floor == point.floor && at.x.abs_diff(point.x).max(at.y.abs_diff(point.y)) == 1
            })
    };
    hunt_approach_route(world, from, creature, beside_spawn).or_else(|| {
        // Poison spiders near town live underground, past a sewer grate or a ladder.
        (creature == "oteryn:creature.poison_spider")
            .then(|| town_action_route(world, from, beside_spawn, true))
            .flatten()
    })
}

pub(super) async fn travel_to_spawn(
    client: &mut oteryn_dev_client::DevClientSession,
    world: &BundleWorld,
    spawns: &oteryn_world_bundle::spawn::Table,
    creature: &str,
) -> TestResult {
    let name = creature_sweep::display_name(creature)?;
    let from = tile(client.world_spatial().actor_position)?;
    let path = authored_spawn_path(world, from, spawns, creature)
        .ok_or_else(|| format!("no reachable {creature} spawn within town route budget"))?;
    walk_town_actions(client, world, &path).await?;
    // An earlier hunt may have killed the only one in view: its point fills again after the
    // authored minute. Only that species counts, whatever else is visible.
    let respawned = tokio::time::Instant::now() + Duration::from_secs(70);
    let mut steps = 0;
    while steps < 32 {
        let here = client.world_spatial().actor_position;
        let target = client
            .world_entities()
            .and_then(|entities| {
                entities
                    .iter()
                    .filter(|entry| {
                        entry.position.floor == here.floor
                            && creature_sweep::creature_named(entry, name)
                    })
                    .min_by_key(|entry| {
                        entry
                            .position
                            .x
                            .abs_diff(here.x)
                            .max(entry.position.y.abs_diff(here.y))
                    })
            })
            .copied();
        let Some(target) = target else {
            if tokio::time::Instant::now() >= respawned {
                return Err(format!("spawn route has no visible {creature}").into());
            }
            verdict::Harness::global().bounded_wait(respawned, "spawn-respawn");
            client.service_liveness(Duration::from_millis(250)).await?;
            continue;
        };
        steps += 1;
        let target = tile(target.position)?;
        let path = route(world, tile(here)?, |at| {
            at.floor == target.floor && at.x.abs_diff(target.x).max(at.y.abs_diff(target.y)) <= 1
        })
        .ok_or("visible creature unreachable")?;
        let Some(direction) = path.first() else {
            return Ok(());
        };
        walk(client, world, &[*direction]).await?;
    }
    Err("could not approach a live creature within the route budget".into())
}

pub(crate) fn smoke() -> TestResult {
    use oteryn_world_bundle_compiler::{bundle::BuildClass, compile, source};
    let started = std::time::Instant::now();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let project = source::project_regions(&root, &[(126, 125), (126, 126), (127, 127)])?;
    let (registry, palette) = source::registry(&root, &project)?;
    let identity = serde_json::from_slice(&std::fs::read(
        root.join("content/world/pins/oteryn.identity.json"),
    )?)?;
    let input = compile::Input {
        regions: &project.regions,
        palette: &palette,
        identity,
        world: source::world_extent(&root)?,
        build_class: BuildClass::NonProduction,
        draft_areas: oteryn_world_bundle_compiler::project::draft_areas(&project.index)?,
        families: &project.families,
    };
    let compiled = compile::compile(&input, &registry)?;
    compile::equivalence(&input, &registry, &compiled.bytes)?;
    let compiled_ms = started.elapsed().as_millis();
    let boot_started = std::time::Instant::now();
    let mut pin: serde_json::Value =
        serde_json::from_slice(&std::fs::read(root.join("content/world/pins/oteryn.json"))?)?;
    pin["digest"] = compiled
        .digest
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>()
        .into();
    let world = load_world(
        compiled.bytes,
        &pin,
        WorldId::decode(&v7(1, 2))?,
        ChannelId::decode(&v7(1, 3))?,
    )?;
    assert!(
        world
            .base()
            .tile(TOWN.x, TOWN.y, TOWN.floor)
            .is_some_and(|tile| tile.protection_zone()),
        "town temple must be a protection zone"
    );
    assert!(
        route(world, TOWN, |at| near_locker(world, at)).is_some(),
        "town depot must be reachable"
    );
    let floor_path = route(world, TOWN, |at| at.floor != TOWN.floor)
        .ok_or("town floor-change route must be reachable")?;
    let mut landing = TOWN;
    for direction in floor_path {
        landing = destination(world, landing, direction).ok_or("floor route landing")?;
    }
    assert_ne!(landing.floor, TOWN.floor);
    assert!(
        route(world, landing, |at| at == TOWN).is_some(),
        "town floor-change route must have a return path"
    );
    let rats: Vec<_> = project
        .families
        .spawns
        .iter()
        .flat_map(|source| &source.points)
        .filter(|point| point.creature == "oteryn:creature.rat")
        .map(|point| point.cell)
        .collect();
    assert!(
        route(world, TOWN, |at| rats.iter().any(|&(x, y, z)| i16::from(
            at.floor
        )
            == -i16::from(z)
            && at.x.abs_diff(x).max(at.y.abs_diff(y)) <= 1))
        .is_some(),
        "town hunt must reach an authored rat with an admitted corpse and loot table"
    );
    evidence(&format!(
        "world_loader_smoke state=booted compile_ms={compiled_ms} boot_ms={} duration_ms={}",
        boot_started.elapsed().as_millis(),
        started.elapsed().as_millis()
    ));
    Ok(())
}

async fn shop_journey(
    client: &mut oteryn_dev_client::DevClientSession,
    world: &BundleWorld,
    npcs: &oteryn_world_bundle::npc::Table,
    clients: &SeamClients<'_>,
) -> TestResult<()> {
    // Sam wanders, so his actor is matched within his authored radius, not on his placement.
    let sam = full_e2ef4::approach_sam(client, world, npcs).await?;
    client_npc_shop::transact(client, sam, clients).await
}

#[test]
fn qualification_walker_town_bundle() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| check_walker_town_bundle().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "town bundle route check panicked")??;
    Ok(())
}

fn compiled_town_bundle() -> TestResult<(
    BundleWorld,
    oteryn_world_bundle::bundle::Visited,
    BTreeMap<TilePos, u8>,
)> {
    use oteryn_world_bundle_compiler::{bundle::BuildClass, compile, source};

    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let regions = include_str!("../../../../../tools/qualification/node_boot/town-regions.txt")
        .trim()
        .split(';')
        .map(|region| -> TestResult<(u16, u16)> {
            let (x, y) = region.split_once(',').ok_or("invalid town region")?;
            Ok((x.parse()?, y.parse()?))
        })
        .collect::<TestResult<Vec<_>>>()?;
    let project = source::project_town_qualification(&root, &regions)?;
    let (registry, palette) = source::registry(&root, &project)?;
    let compiled = compile::compile(
        &compile::Input {
            regions: &project.regions,
            palette: &palette,
            identity: serde_json::from_slice(&std::fs::read(
                root.join("content/world/pins/oteryn.identity.json"),
            )?)?,
            world: source::world_extent(&root)?,
            build_class: BuildClass::NonProduction,
            draft_areas: oteryn_world_bundle_compiler::project::draft_areas(&project.index)?,
            families: &project.families,
        },
        &registry,
    )?;
    let mut pin: serde_json::Value =
        serde_json::from_slice(&std::fs::read(root.join("content/world/pins/oteryn.json"))?)?;
    pin["digest"] = compiled
        .digest
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>()
        .into();
    let manifest = oteryn_world_bundle::bundle::visit(&compiled.bytes, |_, _| Ok(()))?;
    let ovens = client_row_i11::oven_placements(&compiled.bytes)?;
    let world = boot_world(
        compiled.bytes,
        &pin,
        WorldId::decode(&v7(1, 2))?,
        ChannelId::decode(&v7(1, 3))?,
    )?
    .bundle;
    Ok((world, manifest, ovens))
}

#[test]
fn qualification_ordinary_rat_hunt_uses_the_sewer_from_sam() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> Result<(), String> {
            let (world, manifest, _) = compiled_town_bundle().map_err(|error| error.to_string())?;
            // The last position in C01 after the accepted club purchase.
            let from = TilePos {
                x: 32366,
                y: 32198,
                floor: TOWN.floor,
            };
            let path = authored_spawn_path(&world, from, &manifest.spawns, "oteryn:creature.rat")
                .ok_or("no authored Rat route from Sam")?;
            assert!(path.iter().any(|action| matches!(
                action,
                TownAction::ChangeFloor { landing, .. } if landing.floor < from.floor
            )));
            Ok(())
        })?
        .join()
        .map_err(|_| "C01 funding route check panicked")??;
    Ok(())
}

#[test]
fn qualification_c17b_full_sewer_routes() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| check_c17b_full_sewer_routes().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "C17b.full sewer route check panicked")??;
    Ok(())
}

fn check_c17b_full_sewer_routes() -> TestResult {
    use crate::map::floor::Ground;

    let (world, manifest, _) = compiled_town_bundle()?;
    let rats = full_row_p05::spawn_points(&manifest.spawns, "oteryn:creature.rat");
    let land = |start, actions: &[TownAction]| {
        actions.iter().try_fold(start, |at, action| {
            let next = match *action {
                TownAction::Step(direction) => destination(&world, at, direction)?,
                TownAction::OpenDoor { key, .. } => crate::map::view::placement_of(key)?.0,
                TownAction::ChangeFloor { landing, .. } => landing,
            };
            let ground = world.qualification_step_ground(next);
            (ground == Ground::Walkable
                || matches!(*action, TownAction::OpenDoor { .. })
                    && world.qualification_door_to_open(next).is_some())
            .then_some(next)
        })
    };
    let hunt = hunt_approach_route(&world, TOWN, "oteryn:creature.rat", |at| {
        at.floor == TOWN.floor - 1
            && rats
                .iter()
                .any(|&(rat, _)| full_row_w01b::distance(at, rat) == 1)
            && world
                .base()
                .tile(at.x, at.y, at.floor)
                .is_some_and(|cell| !cell.protection_zone())
    })
    .ok_or("C17b.full has no route to a sewer rat")?;
    let caster = land(TOWN, &hunt).ok_or("C17b.full caster route crosses a wall")?;
    let (step, meet) = full_row_c17b::observer_route(&world, TOWN, caster, |_| true)
        .ok_or("C17b.full observer cannot reach the caster in the sewer")?;
    let caster = match step {
        Some(step) => destination(&world, caster, step).ok_or("caster cannot clear the grate")?,
        None => caster,
    };
    assert!(meet.iter().any(|action| matches!(
        action,
        TownAction::ChangeFloor { landing, .. } if landing.floor == caster.floor
    )));
    let observer = land(TOWN, &meet).ok_or("C17b.full observer route crosses a wall")?;
    assert_eq!(full_row_w01b::distance(observer, caster), 1);

    for (role, start) in [("caster", caster), ("observer", observer)] {
        let home = full_row_c17b::cleanup_route(&world, start)
            .ok_or_else(|| format!("C17b.full {role} cannot return from the sewer"))?;
        assert!(home.iter().any(|action| matches!(
            action,
            TownAction::ChangeFloor { landing, .. } if landing.floor == TOWN.floor
        )));
        assert_eq!(land(start, &home), Some(TOWN), "C17b.full {role} cleanup");
    }
    Ok(())
}

fn check_walker_town_bundle() -> TestResult {
    let (world, manifest, ovens) = compiled_town_bundle()?;
    let rats = full_row_p05::spawn_points(&manifest.spawns, "oteryn:creature.rat");
    let hunt = hunt_approach_route(&world, TOWN, "oteryn:creature.rat", |at| {
        world
            .base()
            .tile(at.x, at.y, at.floor)
            .is_some_and(|cell| !cell.protection_zone())
            && rats.iter().any(|(rat, _)| {
                at.floor == rat.floor
                    && at != *rat
                    && at.x.abs_diff(rat.x).max(at.y.abs_diff(rat.y)) <= 1
            })
    })
    .ok_or("no route to an authored rat")?;
    assert!(hunt.iter().any(
        |action| matches!(action, TownAction::ChangeFloor { landing, .. } if landing.floor == -8)
    ));

    let land = |start, actions: &[TownAction]| {
        actions.iter().try_fold(start, |at, action| match *action {
            TownAction::Step(direction) => destination(&world, at, direction),
            TownAction::OpenDoor { key, .. } => {
                crate::map::view::placement_of(key).map(|(door, _)| door)
            }
            TownAction::ChangeFloor { landing, .. } => Some(landing),
        })
    };
    let grate = hunt
        .iter()
        .find_map(|action| match *action {
            TownAction::ChangeFloor { landing, .. } if landing.floor == -8 => Some(landing),
            _ => None,
        })
        .ok_or("rat route has no grate landing")?;
    let rat_position = land(TOWN, &hunt).ok_or("rat route has no predicted landing")?;
    assert_eq!(rat_position.floor, -8);
    let spawn = rats
        .iter()
        .map(|&(at, _)| at)
        .find(|&at| full_row_w01b::distance(rat_position, at) == 1)
        .ok_or("rat route did not approach an authored spawn")?;
    let mut missing = Vec::new();
    for start in [grate, rat_position] {
        if let Some((away, back)) =
            rat_followup_route(&world, start, |at| full_row_w01b::distance(at, spawn) >= 20)
                .and_then(|away| land(start, &away))
                .and_then(|away| {
                    rat_followup_route(&world, away, |at| full_row_w01b::distance(at, spawn) == 1)
                        .and_then(|back| land(away, &back))
                        .map(|back| (away, back))
                })
        {
            assert!(full_row_w01b::distance(away, spawn) >= 20);
            assert_eq!(full_row_w01b::distance(back, spawn), 1);
        } else {
            missing.push(("W01b.full and W01b.client leave interest and return", start));
        }
        if let Some(home) = rat_followup_route(&world, start, |at| at == TOWN) {
            assert_eq!(land(start, &home), Some(TOWN));
            assert!(home.iter().any(|action| matches!(action, TownAction::ChangeFloor { landing, .. } if landing.floor == -7)));
            let reobserve =
                rat_followup_route(&world, TOWN, |at| full_row_w01b::distance(at, spawn) <= 2)
                    .ok_or("W01a.full cannot reobserve the sewer rat from town")?;
            let observed =
                land(TOWN, &reobserve).ok_or("W01a.full reobserve route has no landing")?;
            let home = rat_followup_route(&world, observed, |at| at == TOWN)
                .ok_or("W01a.full cannot return after reobserving the rat")?;
            assert_eq!(land(observed, &home), Some(TOWN));
        } else {
            missing.push(("W01a.full return to town", start));
        }
    }
    for start in [grate, rat_position] {
        if let Some((step, observer)) =
            client_row_c17b::observer_route(&world, TOWN, start, |_| true)
        {
            let caster = match step {
                Some(step) => destination(&world, start, step)
                    .ok_or("C17b.client caster cannot clear the grate")?,
                None => start,
            };
            let observed =
                land(TOWN, &observer).ok_or("C17b.client observer route has no landing")?;
            assert_eq!(full_row_w01b::distance(observed, caster), 1);
            // Crystal collision opens a second sewer entrance (32368,32183), so the
            // observer may land there; it must still go down to the caster's floor.
            assert!(observer.iter().any(|action| matches!(action, TownAction::ChangeFloor { landing, .. } if landing.floor == caster.floor)));
        } else {
            missing.push(("C17b.client observer joins caster", start));
        }
    }
    assert!(
        missing.is_empty(),
        "unreachable sewer follow-up routes {missing:?}"
    );

    for key in ["oteryn:npc.frodo", "oteryn:npc.messenger_of_santa"] {
        let npc = manifest
            .npcs
            .npcs
            .iter()
            .find(|npc| npc.key == key)
            .ok_or_else(|| format!("missing {key}"))?;
        assert!(
            npc_talk_route(&world, TOWN, &npc.placements, 2).is_some(),
            "{key} is unreachable"
        );
    }

    let king = manifest
        .npcs
        .npcs
        .iter()
        .find(|npc| npc.key == "oteryn:npc.king_tibianus")
        .ok_or("missing the king")?;
    let court = town_action_route(
        &world,
        TOWN,
        |at| {
            king.placements
                .iter()
                .any(|p| p.floor == at.floor && at.x.abs_diff(p.x).max(at.y.abs_diff(p.y)) <= 3)
        },
        false,
    )
    .ok_or("no route to the king's upper floor")?;
    assert!(
        court
            .iter()
            .any(|action| matches!(action, TownAction::OpenDoor { .. }))
    );

    let from = TilePos {
        x: 32377,
        y: 32204,
        floor: -8,
    };
    let landing = |at, direction| destination(&world, at, direction);
    let blocked =
        landing(from, StepDirection::East).ok_or("P03 east tile missing from static route")?;
    assert_eq!(blocked, TilePos { x: 32378, ..from });
    let remaining = VecDeque::from([StepDirection::East]);
    let goal = landing(blocked, StepDirection::East).ok_or("P03 corridor continuation")?;
    let detour = route_around_blocker(
        from,
        from,
        blocked,
        &[blocked].into(),
        &remaining,
        |_| true,
        landing,
    )
    .ok_or("an observed occupant must allow a detour")?;
    let end = detour.into_iter().try_fold(from, |at, direction| {
        landing(at, direction).filter(|&next| next != blocked)
    });
    assert_eq!(end, Some(goal));

    let doors = client_row_m02::plain_doors(&world).collect();
    for x in [32368, 32369] {
        let start = TilePos {
            x,
            y: 32215,
            floor: -7,
        };
        assert!(
            route(&world, start, |at| at == TOWN).is_some(),
            "disconnected row start {start:?}"
        );
        assert!(
            world
                .base()
                .tile(start.x, start.y, start.floor)
                .is_some_and(|cell| !cell.protection_zone()),
            "row start must be outside PZ"
        );
        assert!(
            route_near_placement(&world, start, &doors, 3, 3).is_some(),
            "no eligible plain door from {start:?}"
        );
        assert!(
            route_near_placement(&world, start, &ovens, 0, 1).is_some(),
            "no authored oven within use range from {start:?}"
        );
        for floor in [-7, -6, -5] {
            let entrance = TilePos {
                x: 32377,
                y: 32256,
                floor,
            };
            assert!(
                town_action_route(&world, start, |at| at == entrance, false).is_some(),
                "no route from {start:?} to house entrance {entrance:?}"
            );
        }
    }
    Ok(())
}

#[cfg(test)]
#[test]
fn qualification_nbtown_checks_first_entry_before_mutating_packets() -> TestResult {
    let source = include_str!("world.rs");
    let (_, journey) = source
        .split_once("pub(super) async fn journeys(")
        .ok_or("missing world journey")?;
    let (journey, _) = journey
        .split_once("async fn profile_journey(")
        .ok_or("missing profile journey boundary")?;
    let entry_check = journey
        .find("if entered_at != TOWN {")
        .ok_or("missing strict Platform-created town assertion")?;
    for packet in [
        "include!(\"full_e2ef6_mount.rs\")",
        "full_e2ef5::run(clients",
        "include!(\"full_e2ef4_mount.rs\")",
        "profile_journey(clients",
    ] {
        let packet_start = journey.find(packet).ok_or("missing mutating packet")?;
        assert!(
            entry_check < packet_start,
            "town entry checked after {packet}"
        );
    }
    let mount = include_str!("full_e2ef6_mount.rs");
    let starter = mount
        .find("full_e2ef6::run_starter(clients)")
        .ok_or("missing pristine starter row")?;
    let packet = mount
        .find("full_e2ef7::run_packet(clients,")
        .ok_or("missing F7 packet")?;
    let remaining = mount
        .find("full_e2ef6::run(clients")
        .ok_or("missing remaining F6 rows")?;
    assert!(starter < packet && packet < remaining);
    Ok(())
}

#[test]
fn qualification_fresh_grants_do_not_repeat_in_new_processes() -> TestResult {
    const CHILD: &str = "OTERYN_TEST_FRESH_GRANT_CHILD";
    if std::env::var_os(CHILD).is_some() {
        println!("GRANT_MATERIAL={:?}", fresh_grant_material(0xe0)?);
        return Ok(());
    }
    let material = || -> TestResult<String> {
        let output = std::process::Command::new(std::env::current_exe()?)
            .args([
                "qualification_fresh_grants_do_not_repeat_in_new_processes",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .output()?;
        assert!(output.status.success());
        String::from_utf8(output.stdout)?
            .lines()
            .find_map(|line| {
                line.split_once("GRANT_MATERIAL=")
                    .map(|(_, material)| material)
            })
            .map(str::to_owned)
            .ok_or_else(|| "child did not issue a grant".into())
    };
    let first = material()?;
    let second = material()?;
    let first = first.split_once("], [").ok_or("malformed first grant")?;
    let second = second.split_once("], [").ok_or("malformed second grant")?;
    assert_ne!(first.0, second.0, "grant nonce reused across processes");
    assert_ne!(first.1, second.1, "attempt ID reused across processes");
    Ok(())
}

#[cfg(test)]
#[test]
fn qualification_nbfix_fresh_grants_for_reconnects_and_colliding_tags() -> TestResult {
    let mut nonces = std::collections::BTreeSet::new();
    let mut attempts = std::collections::BTreeSet::new();
    for tag in [0xe0, 0xa1, 0xa0, 0xe0, 0xa1, 0xa0] {
        let (nonce, attempt) = fresh_grant_material(tag)?;
        assert!(nonces.insert(nonce), "reused grant nonce for tag {tag}");
        assert!(attempts.insert(attempt), "reused attempt for tag {tag}");
        assert_eq!(nonce[0], tag);
        assert_eq!(attempt[7], tag);
        assert_eq!(attempt[6] >> 4, 7);
        assert_eq!(attempt[8] >> 6, 2);
    }
    Ok(())
}

#[cfg(test)]
#[test]
fn qualification_nbroute_retries_only_stationary_rejections_with_a_bound() {
    for attempt in 1..=6 {
        for disposition in [StepDisposition::Rejected, StepDisposition::TooEarly] {
            assert_eq!(
                town_route_retry_delay(disposition, true, attempt),
                (attempt <= 5).then_some(Duration::from_millis(500)),
            );
        }
        for disposition in [StepDisposition::Moved, StepDisposition::Blocked] {
            assert_eq!(town_route_retry_delay(disposition, true, attempt), None);
        }
        for disposition in [
            StepDisposition::Moved,
            StepDisposition::Blocked,
            StepDisposition::Rejected,
        ] {
            assert_eq!(town_route_retry_delay(disposition, false, attempt), None);
        }
    }
}

#[cfg(test)]
#[test]
fn qualification_town_route_detours_around_live_wolf() -> TestResult {
    use StepDirection::*;
    let from = TilePos {
        x: 32427,
        y: 32158,
        floor: -7,
    };
    let wolf = TilePos { x: 32428, ..from };
    let goal = TilePos { x: 32429, ..from };
    let landing = |pos: TilePos, direction: StepDirection| {
        let (dx, dy) = direction.delta();
        let x = pos.x.checked_add_signed(dx as i16)?;
        let y = pos.y.checked_add_signed(dy as i16)?;
        ((from.x..=goal.x).contains(&x) && (32157..=32158).contains(&y)).then_some(TilePos {
            x,
            y,
            ..pos
        })
    };
    assert_eq!(
        route_with_landings(from, |at| at == goal, |_| true, landing),
        Some(vec![East, East])
    );
    let remaining = VecDeque::from([East]);
    let elsewhere = TilePos { y: 32160, ..wolf };
    for visible in [Default::default(), [elsewhere].into()] {
        assert_eq!(
            route_around_blocker(from, from, wolf, &visible, &remaining, |_| true, landing),
            None,
            "a detour requires an occupant on the refused tile"
        );
    }
    let visible = [wolf].into();
    let detour = route_around_blocker(from, from, wolf, &visible, &remaining, |_| true, landing)
        .ok_or("missing wolf detour")?;
    assert_eq!(detour, [North, East, East, South]);
    assert!(
        route_around_blocker(
            from,
            from,
            wolf,
            &visible,
            &VecDeque::new(),
            |_| true,
            landing
        )
        .is_none()
    );
    Ok(())
}

fn qualification_npc_trade_window(
    payload: &[u8],
    selected: &[u32],
) -> Result<
    oteryn_protocol_oteryn::npc_service::NpcTradeWindow,
    oteryn_protocol_oteryn::npc_service::NpcServiceWireError,
> {
    oteryn_protocol_oteryn::npc_service::decode_npc_trade_window_selected(
        payload,
        selected.contains(&oteryn_protocol_oteryn::trade_details::CAPABILITY_TRADE_DETAILS_V1),
        selected.contains(&oteryn_protocol_oteryn::trade_details::CAPABILITY_NPC_PACKED_QUOTES_V1),
    )
}

#[test]
fn node_boot_codec_npc_window_decodes_negotiated_quotes() -> TestResult {
    use oteryn_protocol_oteryn::{npc_service as wire, trade_details};
    let window = wire::NpcTradeWindow {
        open: Some((
            oteryn_protocol_oteryn::world_spatial_entities::EntityRef {
                identity: [1; 16],
                generation: 1,
            },
            1,
        )),
        offers: vec![wire::NpcOffer {
            item_definition_ref: 3412,
            side: wire::NpcTradeSide::Buy,
            count: 1,
            unit_price: 20,
        }],
        details: vec![trade_details::NpcQuoteDetails {
            nested_sell_units: 0,
            name: "Shield".to_owned(),
            packed: None,
            maximum_quantity: 1,
        }],
    };
    let payload = wire::encode_npc_trade_window_for(&window, true).map_err(|e| format!("{e:?}"))?;
    assert!(qualification_npc_trade_window(&payload, &[]).is_err());
    assert_eq!(
        qualification_npc_trade_window(&payload, &[trade_details::CAPABILITY_TRADE_DETAILS_V1]),
        Ok(window.clone())
    );

    let mut packed_window = window;
    packed_window.details[0].packed = Some(trade_details::NpcPackedQuote {
        maximum_quantity: 40,
        stack_maximum: std::num::NonZeroU32::MIN,
    });
    let payload = wire::encode_npc_trade_window_selected(&packed_window, true, true)
        .map_err(|e| format!("{e:?}"))?;
    assert!(
        qualification_npc_trade_window(&payload, &[trade_details::CAPABILITY_TRADE_DETAILS_V1])
            .is_err()
    );
    let selected =
        select_world_join_capabilities(oteryn_dev_client::CLIENT_SUPPORTED_CAPABILITIES)?;
    assert!(selected.contains(&trade_details::CAPABILITY_NPC_PACKED_QUOTES_V1));
    assert_eq!(
        qualification_npc_trade_window(&payload, &selected),
        Ok(packed_window)
    );
    Ok(())
}

async fn platform_row_grant(clients: &SeamClients<'_>, index: usize) -> TestResult<String> {
    let work = required("NODE_BOOT_PLATFORM_GRANT_DIR")?;
    let account = clients.accounts[index].clone();
    let character = uuid_text(&clients.characters[index]);
    let world = uuid_text(&clients.world);
    let channel = uuid_text(&clients.channel);
    let address = clients.address.to_string();
    let started = std::time::Instant::now();
    let output = tokio::task::spawn_blocking(move || {
        std::process::Command::new("python3")
            .arg(
                Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("../../tools/qualification/node_boot/platform_grant.py"),
            )
            .args([work, account, character, world, channel, address])
            .output()
    })
    .await??;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let detail = stderr.trim();
        let detail = if detail.starts_with("platform_grant_issuance_failed ")
            && detail.len() <= 256
            && detail
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b' ' | b'_' | b'='))
        {
            detail
        } else {
            "platform_grant_issuance_failed"
        };
        return Err(format!(
            "Platform-issued row grant unavailable total_elapsed_ms={} {detail}",
            started.elapsed().as_millis()
        )
        .into());
    }
    Ok(String::from_utf8(output.stdout)?)
}

tokio::task_local! {
    /// Set while a journey must prove Platform-issued admission.
    static PLATFORM_ADMISSION: bool;
}

/// Runs `journey` with every admission issued by the Platform instead of the local signer.
/// An account the Platform cannot log in fails its admission; there is no fallback.
pub(super) async fn with_platform_admission<T>(journey: impl Future<Output = T>) -> T {
    PLATFORM_ADMISSION.scope(true, Box::pin(journey)).await
}

/// Inside a Platform-admitted family: admits declared seeded characters, whose accounts have no
/// Platform login, with the local signer. An account that needs a Platform grant still gets one.
pub(super) async fn with_local_admission<T>(journey: impl Future<Output = T>) -> T {
    PLATFORM_ADMISSION.scope(false, Box::pin(journey)).await
}

pub(super) fn platform_admission_active() -> bool {
    PLATFORM_ADMISSION
        .try_with(|active| *active)
        .unwrap_or(false)
}

pub(super) fn requires_platform_grant(account: &str) -> bool {
    std::env::var("NODE_BOOT_PLATFORM_GRANT_ACCOUNTS")
        .is_ok_and(|accounts| accounts.split(',').any(|required| required == account))
}

/// [`request_fixture_control`] against the control socket named by `socket_env`.
async fn request_fixture_control_at(
    socket_env: &str,
    session: String,
    operation: &'static str,
    argument: impl Into<Option<String>>,
) -> Result<String, String> {
    let argument = argument.into();
    let socket = required(socket_env).map_err(|error| error.to_string())?;
    let script = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tools/qualification/node_boot/provision.py");
    let output = tokio::task::spawn_blocking(move || {
        crate::qualification::provision_python()
            .arg(script)
            .args(["--socket", &socket, "--session", &session, operation])
            .args(argument)
            .output()
    })
    .await
    .map_err(|error| error.to_string())?
    .map_err(|error| error.to_string())?;
    if output.status.success() {
        return Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned());
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    Err(match stderr.split_once("reason=") {
        Some((_, rest)) => rest
            .chars()
            .take_while(|character| character.is_ascii_alphanumeric() || *character == '_')
            .collect(),
        None => format!(
            "status={};stderr_tail={}",
            output.status,
            stderr
                .replace('\n', " | ")
                .chars()
                .rev()
                .take(400)
                .collect::<String>()
                .chars()
                .rev()
                .collect::<String>()
        ),
    })
}
