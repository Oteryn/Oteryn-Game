//! Light in the dark: of a creature, of an item, and none at all under the ground.
//! The numbers follow the reference: a light has its full colour up to five tiles inside its
//! reach and loses a fifth of it with every tile after that. The World light is the lower bound.
use super::{
    batch8_floors::underground,
    batch8_join::{Join, NIGHT, NOON, joined},
    *,
};
use wire::{
    world_clock::CAPABILITY_WORLD_LIGHT_V1,
    world_spatial_entities::{EntityLight, EntityLights},
};

const WITH_LIGHT: &[u32] = &[
    entities::CAPABILITY_WORLD_SPATIAL_ENTITIES,
    world_spatial::CAPABILITY_PACED_MOVEMENT_V1,
    CAPABILITY_WORLD_LIGHT_V1,
    appearance::CAPABILITY_APPEARANCE_V1,
    wire::actor_motion::CAPABILITY_ACTOR_MOTION_V1,
];
const WITH_LIGHT_AND_MAP: &[u32] = &[
    item_view::CAPABILITY_ITEM_VIEW_MOVE_V1,
    entities::CAPABILITY_WORLD_SPATIAL_ENTITIES,
    world_spatial::CAPABILITY_PACED_MOVEMENT_V1,
    world_map::CAPABILITY_WORLD_MAP_VIEW_V1,
    CAPABILITY_WORLD_LIGHT_V1,
    appearance::CAPABILITY_APPEARANCE_V1,
    wire::actor_motion::CAPABILITY_ACTOR_MOTION_V1,
];
/// The colour of torch light, entry 206 of the palette: 5, 4 and 2 of 5 steps.
const TORCH_COLOUR: u8 = 206;
/// Gives light of this colour, seven tiles far.
const LIT_TORCH: u16 = 2_921;
const TORCH: u16 = 2_920;
const DARK: [u8; 3] = [40; 3];

impl Client {
    /// The server sends the light of `remote`, or that it has none any more.
    async fn batch8_send_creature_light(
        &mut self,
        remote: &Remote,
        light: Option<EntityLight>,
    ) -> TestResult {
        let actor = remote.entity.entity;
        let lights: EntityLights = light.map(|light| (actor.identity, light)).into_iter().collect();
        let payload = entities::encode_world_spatial_entities_delta_with_fields(
            &WorldSpatialEntitiesDelta {
                content_generation: [1; 32],
                actor_position: OWN,
                enter: Vec::new(),
                update: vec![remote.entity],
                leave: Vec::new(),
            },
            entities::EntityFields::selected(self.caps),
            &lights,
        )
        .map_err(|error| format!("visibility: {error:?}"))?;
        self.send_delta(
            world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
            entities::DELTA_TYPE_WORLD_SPATIAL_ENTITIES_V2,
            &payload,
        )
        .await?;
        let expected = light.map(|light| (light.level, light.color));
        self.until(|view| {
            view.appearances
                .iter()
                .any(|entry| entry.entity.entity == actor && entry.light == expected)
        })
        .await?;
        self.view.advance_presentation(Instant::now())?;
        Ok(())
    }
}

#[test]
fn a_creature_that_lights_up_brightens_the_tiles_near_it() -> TestResult {
    async fn scenario(mut client: Client, [rat, _]: [Remote; 2]) -> TestResult {
        // On the creature's tile, three tiles from it and eight tiles from it.
        let (under, near, far) = ((96, 101), (93, 101), (104, 101));
        client.view.advance_presentation(Instant::now())?;
        for place in [under, near, far] {
            client.batch8_assert_light(place, DARK, "before")?;
        }
        let light = EntityLight {
            level: 5,
            color: TORCH_COLOUR,
        };
        client.batch8_send_creature_light(&rat, Some(light)).await?;
        client.batch8_assert_light(under, [255, 204, 102], "under the creature")?;
        client.batch8_assert_light(near, [102, 81, 40], "near the creature")?;
        client.batch8_assert_light(far, DARK, "far from the creature")?;

        client.batch8_send_creature_light(&rat, None).await?;
        for place in [under, near, far] {
            client.batch8_assert_light(place, DARK, "after its light went out")?;
        }
        Ok(())
    }
    let join = Join {
        caps: WITH_LIGHT,
        own: OWN,
        others: true,
        map: None,
        clock: NIGHT,
    };
    joined(join, scenario)
}

#[test]
fn a_lit_torch_on_the_ground_brightens_the_tiles_beside_it() -> TestResult {
    async fn scenario(mut client: Client, _: [Remote; 2]) -> TestResult {
        client.view.advance_presentation(Instant::now())?;
        client.batch8_assert_light((95, 98), [255, 204, 102], "on the torch")?;
        client.batch8_assert_light((94, 98), [255, 204, 102], "beside the torch")?;
        client.batch8_assert_light((99, 98), [153, 122, 61], "four tiles from the torch")?;
        client.batch8_assert_light((104, 98), DARK, "at the torch that does not burn")
    }
    if in_child_with_artwork()? {
        return Ok(());
    }
    let at = |x| ActorPosition { x, y: 98, floor: 7 };
    let map = batch8_map(&[tile(at(95), &[LIT_TORCH]), tile(at(104), &[TORCH])]);
    batch8_sprites(&[], map.clone())?;
    let join = Join {
        caps: WITH_LIGHT_AND_MAP,
        own: OWN,
        others: false,
        map: Some(map),
        clock: NIGHT,
    };
    joined(join, scenario)
}

/// The player stands on floor 8, where nothing gives light, at the hour of `clock`.
fn in_a_cave<T>(
    clock: wire::world_clock::WorldClock,
    scenario: impl FnOnce(Client, [Remote; 2]) -> T + Send + 'static,
) -> TestResult
where
    T: Future<Output = TestResult> + 'static,
{
    if in_child_with_artwork()? {
        return Ok(());
    }
    let map = underground(&[], &[]);
    let own = map.header.origin;
    batch8_sprites(&[], map.clone())?;
    let join = Join {
        caps: WITH_LIGHT_AND_MAP,
        own,
        others: false,
        map: Some(map),
        clock,
    };
    joined(join, scenario)
}

/// The player always sees its own tile, at two fifths of the full light.
#[test]
fn in_a_cave_without_a_light_only_the_players_tile_is_seen() -> TestResult {
    async fn scenario(mut client: Client, _: [Remote; 2]) -> TestResult {
        client.view.advance_presentation(Instant::now())?;
        client.batch8_assert_light((100, 100), [102; 3], "under the player")?;
        for (x, y) in [(94, 97), (106, 97), (94, 104), (100, 104)] {
            let light = client.batch8_light(TileCoord::new(x, y))?;
            let dark = light.iter().all(|light| *light <= 40);
            assert!(dark, "{light:?} at {x},{y}");
        }
        Ok(())
    }
    in_a_cave(NIGHT, scenario)
}

/// The hour of the day does not reach under the ground.
#[test]
fn a_cave_is_dark_at_noon() -> TestResult {
    async fn scenario(mut client: Client, _: [Remote; 2]) -> TestResult {
        client.view.advance_presentation(Instant::now())?;
        for place in [(94, 97), (106, 97), (94, 104), (100, 104)] {
            client.batch8_assert_light(place, [0; 3], "in a cave at noon")?;
        }
        client.batch8_assert_light((100, 100), [102; 3], "under the player")
    }
    in_a_cave(NOON, scenario)
}
