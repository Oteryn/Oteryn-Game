//! The guild emblem beside a player, from the server's relation to the drawn pixels.
use super::*;
use oteryn_client_assets::tibia_graphics::ICON_PX;
use wire::guild_emblem::{CAPABILITY_GUILD_EMBLEM_V1, Emblem, GuildEmblem};

const WITH_EMBLEMS: &[u32] = &[
    entities::CAPABILITY_WORLD_SPATIAL_ENTITIES,
    world_spatial::CAPABILITY_PACED_MOVEMENT_V1,
    appearance::CAPABILITY_APPEARANCE_V1,
    wire::actor_motion::CAPABILITY_ACTOR_MOTION_V1,
    CAPABILITY_GUILD_EMBLEM_V1,
];
/// Tibia's emblems in a war: the place in its flag strip, and the colour where the graphics
/// bundle is missing (green ally, red enemy, blue neutral).
const WAR: [(Emblem, u8, [u8; 3]); 3] = [
    (Emblem::Ally, 1, [0, 255, 0]),
    (Emblem::Enemy, 2, [255, 0, 0]),
    (Emblem::Neutral, 3, [0, 102, 255]),
];
/// The shield drawn where the graphics bundle is missing, one bit for each dot.
const DOTS: [u8; 8] = [0x7e, 0x7e, 0x7e, 0x7e, 0x7e, 0x3c, 0x18, 0];
const DOT_PX: f32 = 1.5;

/// The colour a quad of one single colour shows.
fn texel(atlas: &AtlasImage, uv: [f32; 4]) -> [u8; 3] {
    let x = (uv[0] * atlas.width() as f32) as usize;
    let y = (uv[1] * atlas.height() as f32) as usize;
    let at = (y * atlas.width() as usize + x) * 4;
    [0, 1, 2].map(|channel| atlas.rgba()[at + channel])
}

impl Client {
    /// The war emblems drawn beside `remote`.
    fn batch8_emblems_at(&self, remote: &Remote) -> Vec<Emblem> {
        let scene = self.view.scene();
        let atlas = scene.atlas();
        // The emblem hangs below the skull.
        let [x, y] = self.bar_corner(remote);
        let at = [x + 27., y + 16.];
        let graphics = scene.hud_graphics().0;
        let quads = scene.sprites().instances();
        let from_bundle = |value| {
            let Some(icon) = graphics.as_ref().and_then(|bundle| bundle.guild(value)) else {
                return false;
            };
            quads
                .iter()
                .filter(|quad| quad.size == [32.; 2] && near(quad.position, at))
                .any(|quad| {
                    let cell = quad_rgba(atlas, quad.uv);
                    let mut lines = icon.chunks(ICON_PX * 4).zip(cell.chunks(32 * 4));
                    lines.all(|(line, drawn)| drawn[..line.len()] == *line)
                })
        };
        let from_dots = |colour: [u8; 3]| {
            DOTS.iter().enumerate().all(|(row, bits)| {
                (0..8)
                    .filter(|column| bits & (128 >> column) != 0)
                    .all(|column| {
                        let dot = [at[0] + column as f32 * DOT_PX, at[1] + row as f32 * DOT_PX];
                        quads.iter().any(|quad| {
                            quad.size == [DOT_PX; 2]
                                && near(quad.position, dot)
                                && texel(atlas, quad.uv) == colour
                        })
                    })
            })
        };
        WAR.iter()
            .filter(|(_, value, colour)| from_bundle(*value) || from_dots(*colour))
            .map(|(emblem, _, _)| *emblem)
            .collect()
    }

    /// The server replaces every emblem with `emblems`.
    async fn batch8_send_emblems(&mut self, emblems: Vec<GuildEmblem>) -> TestResult {
        let sidecar = entities::DeltaSidecar::GuildEmblems(emblems.clone());
        let payload = entities::encode_world_spatial_entities_sidecar_delta([1; 32], OWN, &sidecar)
            .map_err(|error| format!("visibility: {error:?}"))?;
        self.send_delta(
            world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
            entities::DELTA_TYPE_WORLD_SPATIAL_ENTITIES_V2,
            &payload,
        )
        .await?;
        self.tick_until(|view| view.guild_emblems == emblems)
            .await?;
        self.frame(Instant::now())
    }
}

#[test]
fn a_guild_emblem_follows_the_relation_the_server_sends() -> TestResult {
    async fn scenario(mut client: Client, [marked, other]: [Remote; 2]) -> TestResult {
        for emblem in [Emblem::Ally, Emblem::Enemy, Emblem::Neutral] {
            let entity = marked.entity.entity;
            client
                .batch8_send_emblems(vec![GuildEmblem { entity, emblem }])
                .await?;
            assert_eq!(client.batch8_emblems_at(&marked), [emblem]);
            assert!(client.batch8_emblems_at(&other).is_empty(), "{emblem:?}");
        }
        client.batch8_send_emblems(Vec::new()).await?;
        assert!(client.batch8_emblems_at(&marked).is_empty(), "peace");
        Ok(())
    }
    let setup = Setup {
        caps: WITH_EMBLEMS,
        palette: &[[255; 3]],
        players: true,
        ..Setup::default()
    };
    run_with(setup, scenario)
}
