//! A20: the desktop scene draws an equipped torch, the Perfect Shot label and a ridden mount's glow.

use super::full_row_a17::{Steps, leave_hunt, require, walk_beside, within};
use super::*;
use oteryn_client::play::Pushed;
use oteryn_dev_client::{DevClientSession, EntityRef, SessionEvent};
use oteryn_protocol_oteryn::{
    actor_motion, appearance,
    attack::AttackIntentDisposition,
    item_view::{EquipmentSlot, ItemMoveDestination, ItemMoveIntent, ItemMoveOutcome},
    presentation::{
        CAPABILITY_PERFECT_SHOT_PRESENTATION_V1, PresentationEventKind, PresentationValueKind,
    },
    world_object::{self, UseDisposition},
};
use std::collections::BTreeSet;

const ROW: &str = "A20.full";
const PLAYER: usize = 1;
/// The music box always tames the magma crawler (content/cosmetics/taming.json).
const MUSIC_BOX: u32 = 16_244;
const CRAWLER: &str = "oteryn:creature.magma_crawler";
const CRAWLER_MOUNT: &str = "oteryn:content.mount.magma_crawler";
/// Level and colour from content/cosmetics/mount-light.json and item-light.json. Neither colour
/// is the white of the glow that every player has at night.
const CRAWLER_LIGHT: (u8, u8) = (3, 198);
const TORCH: u32 = 2_920;
const LIT_TORCH: u32 = 2_921;
const TORCH_LIGHT: (u8, u8) = (7, 206);
/// 65 extra damage at exactly four tiles.
const WAND: u32 = 36_668;
const SHOT_RANGE: i16 = 4;
/// It stands still and outlives every shot.
const TARGET: &str = "oteryn:creature.training_machine";
const STEPS: &[&str] = &[
    "torch-light-drawn",
    "torch-off-dark",
    "perfect-shot-target",
    "perfect-shot-label",
    "glowing-mount-tamed",
    "mount-light-drawn",
    "player-logout",
    "rider-logout",
];

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let mut steps = Steps::new("A20");
    Box::pin(journey(&mut steps, clients)).await;
    steps.finish("torch-light-perfect-shot-label-mount-glow");
}

async fn journey(steps: &mut Steps, clients: &SeamClients<'_>) {
    let own = character_prep::dedicated_slots(clients, &[(PLAYER, "NODE_BOOT_C17B_ACCOUNT")]);
    let Some((accounts, characters)) = steps.check("own-character", 30, own).await else {
        steps.blocked(&["player-online"], "own-character");
        steps.blocked(STEPS, "own-character");
        return;
    };
    let clients = &SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    let Some((mut client, world)) = steps.check("player-online", 180, player(clients)).await else {
        steps.blocked(STEPS, "player-online");
        return;
    };
    let client = &mut client;
    steps
        .check("torch-light-drawn", 60, async {
            full_row_a04::torch_transition(client, TORCH, LIT_TORCH).await?;
            let lit = provisioning::item_reference(&provisioning::item_index()?, LIT_TORCH)?;
            full_row_c02::equip(client, lit, EquipmentSlot::Ammo).await?;
            glow(client, TORCH_LIGHT).await
        })
        .await;
    // The torch is brighter than the mount and would hide its glow.
    steps.check("torch-off-dark", 40, take_off(client)).await;
    match steps
        .check("perfect-shot-target", 90, shot_target(client, world))
        .await
    {
        Some(target) => {
            steps
                .check("perfect-shot-label", 60, async {
                    let hit = perfect_hit(client, target).await;
                    let stopped = full_row_a18::release(client).await;
                    let hit = hit?;
                    stopped?;
                    label(client, hit)
                })
                .await;
        }
        None => steps.blocked(&["perfect-shot-label"], "perfect-shot-target"),
    }
    steps
        .check("player-logout", 120, leave_hunt(client, world))
        .await;
    if steps
        .check("glowing-mount-tamed", 200, tame(clients, world))
        .await
        .is_none()
    {
        steps.blocked(
            &["mount-light-drawn", "rider-logout"],
            "glowing-mount-tamed",
        );
        return;
    }
    // Back at the town start: the glow is read under the night sky.
    let rider = async {
        let mut rider = connect_character(clients, 0xbb, PLAYER).await?;
        let state = full_row_s06::snapshot(&mut rider)?;
        ride(&mut rider, state).await?;
        glow(&mut rider, CRAWLER_LIGHT).await?;
        Ok(rider)
    };
    match steps.check("mount-light-drawn", 90, rider).await {
        Some(mut rider) => {
            steps
                .check("rider-logout", 120, leave_hunt(&mut rider, world))
                .await;
        }
        None => steps.blocked(&["rider-logout"], "mount-light-drawn"),
    }
}

async fn player(clients: &SeamClients<'_>) -> TestResult<(DevClientSession, &'static BundleWorld)> {
    full_row_a13::require_clock_control()?;
    let world = full_e2ef7::qualification_world(clients)?;
    character_prep::declare_seeded(
        ROW,
        "level 300 sorcerer with a music box, a torch and an eldritch wand, a placed target, a start beside a wild crawler",
        "the drawing is under test, not the way to these items and creatures",
    );
    character_prep::prepare_build(clients, PLAYER, 300, "w09-aid-audit").await?;
    let mut supplied = connect_character(clients, 0xbe, PLAYER).await?;
    character_prep::grant_items(&supplied, &[(TORCH, 1), (MUSIC_BOX, 1), (WAND, 1)]).await?;
    harness_support::seed_logout(&mut supplied).await?;
    drop(supplied);
    wait_character_released(clients, PLAYER).await?;
    // 02:00 of the World clock: the night then lasts longer than this row.
    let hour = 3_600_000;
    full_row_a13::advance_to(full_row_a13::utc_ms()? / hour * hour + hour + 120 * 2500)?;
    let client = connect_character(clients, 0xbf, PLAYER).await?;
    let missing = [
        CAPABILITY_PERFECT_SHOT_PRESENTATION_V1,
        actor_motion::CAPABILITY_ACTOR_MOTION_V1,
    ]
    .into_iter()
    .find(|capability| !client.selected_capabilities().contains(capability));
    require(missing.is_none(), ("capability not selected", missing))?;
    Ok((client, world))
}

/// Use the music box on a wild crawler until its mount is in the list of the player. A crawler
/// placed by the fixture would not do: the server lets nobody tame a creature of the operator.
async fn tame(clients: &SeamClients<'_>, world: &BundleWorld) -> TestResult {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let spawns = oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?.spawns;
    // A crawler of its own: every other creature would keep the fight going after the tame.
    let neighbours = |at: TilePos| {
        spawns
            .sources
            .iter()
            .filter(|source| source.floor == at.floor)
            .flat_map(|source| &source.points)
            .filter(|point| point.x.abs_diff(at.x).max(point.y.abs_diff(at.y)) <= 9)
            .count()
    };
    let start = (1..12)
        .find_map(|most| {
            character_prep::spawn_start(world, &spawns, CRAWLER, |at| neighbours(at) <= most)
        })
        .ok_or("no wild crawler that can be reached")?;
    let name = creature_sweep::display_name(CRAWLER)?;
    let music_box = provisioning::item_reference(&provisioning::item_index()?, MUSIC_BOX)?;
    character_prep::place_released_character(clients, PLAYER, ROW, start, "wild-crawler").await?;
    let admitted = connect_character(clients, 0xba, PLAYER).await;
    character_prep::owe_town_start(clients, PLAYER);
    let client = &mut admitted?;
    let mut state = full_row_s06::snapshot(client)?;
    let crawler = character_prep::await_state(client, "wild crawler in view", |client, _| {
        client
            .world_entities()?
            .iter()
            .find(|entry| {
                entry.kind == oteryn_dev_client::EntityKind::Creature
                    && entry.display_name.is_some_and(|label| {
                        label
                            .as_str()
                            .is_ok_and(|shown| shown.eq_ignore_ascii_case(name))
                    })
            })
            .map(|entry| entry.entity)
    })
    .await?;
    let payload = world_object::encode_item_use_intent(&world_object::UseIntent {
        target: world_object::UseTarget::ItemByDefinition(music_box),
        use_with: Some(crawler),
        use_with_map_item: None,
        use_with_position: None,
    })
    .map_err(|error| format!("music box USE: {error:?}"))?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(40);
    loop {
        let here = tile(client.world_spatial().actor_position)?;
        // The crawler moves too, so a lost way is tried again.
        if let Some(at) = full_row_a18::position_of(client, crawler)
            && !within(here, at, 1)
            && let Err(error) = walk_beside(client, world, at).await
        {
            evidence(&format!("A20 follow crawler: {error}"));
        }
        client.service_liveness(Duration::from_millis(100)).await?;
        let (_, answer) = full_e2ef3::use_unless_busy(client, &payload).await?;
        if answer == UseDisposition::Committed {
            break;
        }
        // It can also turn invisible for a while, and is then no target.
        let again = matches!(answer, UseDisposition::TooFar | UseDisposition::NoTarget);
        require(again && tokio::time::Instant::now() < deadline, answer)?;
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        apply(&mut state, client.take_events());
        let tamed = state
            .catalogue
            .mounts
            .iter()
            .any(|key| key == CRAWLER_MOUNT);
        if tamed && full_row_a18::position_of(client, crawler).is_none() {
            break;
        }
        require(tokio::time::Instant::now() < deadline, (tamed, crawler))?;
        client.service_liveness(Duration::from_millis(50)).await?;
    }
    full_row_p05::logout_after_combat(client).await
}

fn apply(state: &mut appearance::Snapshot, events: Vec<SessionEvent>) {
    for event in events {
        if let SessionEvent::Appearance(delta) = event {
            full_row_s06::apply_appearance(state, delta.value);
        }
    }
}

/// Choose the mount in the outfit window, then mount up.
async fn ride(client: &mut DevClientSession, mut state: appearance::Snapshot) -> TestResult {
    let mut selection = match &state.catalogue.selected {
        Some(selected) => selected.selection.clone(),
        None => appearance::Selection {
            outfit_key: state
                .catalogue
                .outfits
                .first()
                .ok_or("no outfit to choose")?
                .key
                .clone(),
            colours: [1, 2, 3, 4],
            addons: 0,
            mount_key: None,
        },
    };
    selection.mount_key = Some(CRAWLER_MOUNT.to_owned());
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    let committed = loop {
        apply(&mut state, client.take_events());
        let request = appearance::Change {
            context: state.catalogue.context,
            expected_root_revision: state.catalogue.root_revision,
            prior: state.catalogue.selected.clone(),
            selection: selection.clone(),
            content_revision: full_row_s06::content_revision()?,
        };
        match full_row_s06::change(client, &request).await? {
            (CommandStatus::Accepted, appearance::ChangeResult::Committed(revision), _) => {
                break revision;
            }
            // Something else saved the character in between; its new revision arrives by itself.
            other => require(tokio::time::Instant::now() < deadline, other)?,
        }
        client.service_liveness(Duration::from_millis(250)).await?;
    };
    full_row_s06::wait_for_selection(client, &mut state, committed, &selection).await?;
    let reply = character_prep::command_unless_busy(
        client,
        actor_motion::CAPABILITY_ACTOR_MOTION_V1,
        actor_motion::COMMAND_TYPE_MOUNT,
        &actor_motion::encode_mount(true),
    )
    .await?;
    require(reply.status == CommandStatus::Accepted, reply)
}

/// Put the torch back into the backpack: the character gives no light any more.
pub(super) async fn take_off(client: &mut DevClientSession) -> TestResult {
    let worn = client.inventory().and_then(|view| {
        view.equipment
            .iter()
            .find(|entry| entry.slot == EquipmentSlot::Ammo)
            .map(|entry| entry.item.handle)
    });
    let (moved, _, _) = character_prep::move_item_unless_busy(
        client,
        &ItemMoveIntent {
            source: worn.ok_or("no torch is worn")?,
            destination: ItemMoveDestination::MainBackpack,
        },
    )
    .await?;
    require(moved.outcome == ItemMoveOutcome::Moved, &moved)?;
    let own = full_row_a07::own_actor(client)?;
    character_prep::await_state(client, "own light gone", |client, _| {
        client
            .session_mut()
            .visible_appearances()
            .iter()
            .any(|entry| entry.entity.entity == own && entry.light.is_none())
            .then_some(())
    })
    .await
}

/// The server names the light of the own character, and the night scene draws it around him.
async fn glow(client: &mut DevClientSession, (level, color): (u8, u8)) -> TestResult {
    let own = full_row_a07::own_actor(client)?;
    character_prep::await_state(client, "own light", |client, _| {
        client
            .session_mut()
            .visible_appearances()
            .iter()
            .any(|entry| entry.entity.entity == own && entry.light == Some((level, color)))
            .then_some(())
    })
    .await?;
    let view = full_row_a13::view(client)?;
    let scene = view.scene();
    let tile = scene.view().tile_px() as f32;
    let [x, y] = scene.view().tile_to_screen(view.own());
    let at = [x + tile / 2., y + tile / 2.];
    // The indexed colour is a 6 x 6 x 6 cube.
    let rgb = [color / 36 % 6, color / 6 % 6, color % 6].map(|channel| channel * 51);
    let lighting = &scene.sprites().lighting;
    let drawn = lighting.sources.iter().any(|light| {
        light.radius == f32::from(level) * tile
            && light.color == rgb
            && light
                .position
                .into_iter()
                .zip(at)
                .all(|(a, b)| (a - b).abs() <= 1.)
    });
    // Red is the full channel of both colours. One light level is one fifth of the full strength
    // at the source, and the night alone (40 of 255) is far below even the mount's three levels.
    let red = lighting.sample(at)[0];
    let expected = (f32::from(level) * 0.2).min(1.);
    require(
        lighting.ambient == [40; 3] && drawn && (red - expected).abs() <= 0.03,
        (lighting.ambient, rgb, at, red, &lighting.sources),
    )
}

/// A training machine four tiles from the player, with a free line between them.
async fn shot_target(client: &mut DevClientSession, world: &BundleWorld) -> TestResult<EntityRef> {
    let taken: BTreeSet<TilePos> = visible_blocking_tiles(client);
    let from = tile(client.world_spatial().actor_position)?;
    let site = full_row_a18::site(world, from, &taken, |steps, free| {
        steps == SHOT_RANGE && free
    })?;
    let wand = provisioning::item_reference(&provisioning::item_index()?, WAND)?;
    full_row_a18::wield(client, wand).await?;
    full_row_a18::walk_to(client, world, site.near).await?;
    let target = full_row_a18::place(client, TARGET, site.target).await?;
    full_row_a18::walk_to(client, world, site.refused).await?;
    Ok(target)
}

/// The first own hit that the server marks as a perfect shot.
async fn perfect_hit(
    client: &mut DevClientSession,
    victim: EntityRef,
) -> TestResult<PresentationEventKind> {
    let own = full_row_a07::own_actor(client)?;
    client.take_events();
    let answer = full_row_a18::attack(client, Some(&victim)).await?;
    require(answer == AttackIntentDisposition::Ok, answer)?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    loop {
        for event in client.take_events() {
            let SessionEvent::Presentation(delta) = event else {
                continue;
            };
            let hit = delta.value.iter().find(|event| {
                matches!(
                    event.kind,
                    PresentationEventKind::ValueText {
                        kind: PresentationValueKind::DamageDealt,
                        target,
                        attacker: Some(by),
                        perfect_shot: true,
                        ..
                    } if target == victim && by == own
                )
            });
            if let Some(hit) = hit {
                return Ok(hit.kind);
            }
        }
        require(
            tokio::time::Instant::now() < deadline,
            "no marked hit at four tiles",
        )?;
        client.service_liveness(Duration::from_millis(50)).await?;
    }
}

/// Draw the hit with and without its mark: the same number, and "Perfect Shot" above it in the
/// same colour.
fn label(client: &mut DevClientSession, hit: PresentationEventKind) -> TestResult {
    let mut plain = hit;
    let PresentationEventKind::ValueText {
        perfect_shot,
        position,
        secondary,
        ..
    } = &mut plain
    else {
        return Err("the hit is not a value".into());
    };
    *perfect_shot = false;
    let (position, lines) = (*position, 1 + u8::from(secondary.is_some()));
    let quiet = full_row_a13::view(client)?;
    let draw = |kind| -> TestResult<_> {
        let mut drawn = quiet.clone();
        drawn.apply_pushed(&Pushed {
            visuals: vec![kind],
            ..Pushed::default()
        })?;
        Ok(drawn)
    };
    let (plain, marked) = (draw(plain)?, draw(hit)?);
    let base = quiet.scene().sprites().instances();
    let number = plain
        .scene()
        .sprites()
        .instances()
        .strip_prefix(base)
        .ok_or("the number changed the base scene")?;
    let both = marked
        .scene()
        .sprites()
        .instances()
        .strip_prefix(base)
        .ok_or("the marked number changed the base scene")?;
    let (Some(first), Some(moved)) = (number.first(), both.first()) else {
        return Err("the hit drew no number".into());
    };
    // Both rise with their age, so heights are read against the first drawn pixel of the number.
    let same_number = both.len() > number.len()
        && number.iter().zip(both).all(|(a, b)| {
            a.uv == b.uv
                && a.size == b.size
                && a.position[0] == b.position[0]
                && ((a.position[1] - first.position[1]) - (b.position[1] - moved.position[1])).abs()
                    < 0.01
        });
    require(same_number, (number.len(), both.len()))?;

    let label = &both[number.len()..];
    let mut own_tile = marked.own();
    own_tile.x = position.x;
    own_tile.y = position.y;
    let view = marked.scene().view();
    let [x, _] = view.tile_to_screen(own_tile);
    // Letters are 6 pixels apart and 5 wide, centred over the tile, one 12-pixel line above the values.
    let text = "Perfect Shot";
    let left = x + view.tile_px() as f32 / 2. - text.len() as f32 * 3.;
    let mut letters = vec![BTreeSet::new(); text.len()];
    for quad in label {
        let (dx, dy) = (
            (quad.position[0] - left).round() as i32,
            (quad.position[1] - moved.position[1] + 12. * f32::from(lines)).round() as i32,
        );
        let letter = usize::try_from(dx.div_euclid(6))
            .ok()
            .and_then(|index| letters.get_mut(index))
            .ok_or_else(|| format!("label pixel at {:?}", quad.position))?;
        require(
            quad.uv == moved.uv && quad.size == [1.; 2] && (0..7).contains(&dy),
            (quad.uv, moved.uv, quad.size, dy),
        )?;
        letter.insert((dx.rem_euclid(6), dy));
    }
    // Every letter has ink, the space has none, and a letter looks the same wherever it returns.
    let words = text.char_indices().all(|(index, character)| {
        letters[index].is_empty() == (character == ' ')
            && text
                .char_indices()
                .all(|(other, same)| (letters[index] == letters[other]) == (character == same))
    });
    require(words, &letters)
}
