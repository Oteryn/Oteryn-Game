//! The skull over a player, from the server's icon list to the drawn pixels.
use super::*;
use oteryn_client_assets::tibia_graphics::ICON_PX;
use oteryn_session::read_frame;
use wire::party_skull::{self, PartyIcon};

const WITH_SKULLS: &[u32] = &[
    entities::CAPABILITY_WORLD_SPATIAL_ENTITIES,
    world_spatial::CAPABILITY_PACED_MOVEMENT_V1,
    wire::appearance::CAPABILITY_APPEARANCE_V1,
    party_skull::CAPABILITY_PARTY_SKULL_V1,
    wire::actor_motion::CAPABILITY_ACTOR_MOTION_V1,
];
const WHITE: u8 = 3;
const RED: u8 = 4;
/// Every skull the server can send, and its colour where the graphics bundle is missing.
const SKULLS: [(u8, [u8; 3]); 6] = [
    (1, [255, 255, 0]),
    (2, [102, 255, 102]),
    (WHITE, [255; 3]),
    (RED, [255, 0, 0]),
    (5, [0; 3]),
    (6, [255, 153, 0]),
];
/// The picture of a skull where the graphics bundle is missing, one bit for each dot.
const DOTS: [u8; 8] = [0x3c, 0x7e, 0xdb, 0xdb, 0xff, 0x66, 0x3c, 0x24];
const DOT_PX: f32 = 1.5;

impl Client {
    /// The skulls drawn beside the bar of `remote`.
    fn skulls_over(&self, remote: &Remote) -> Vec<u8> {
        let scene = self.view.scene();
        let atlas = scene.atlas();
        // Right of the bar.
        let [x, y] = self.bar_corner(remote);
        let at = [x + 27., y + 5.];
        let graphics = scene.hud_graphics().0;
        let quads = scene.sprites().instances();
        let from_bundle = |skull| {
            let Some(icon) = graphics.as_ref().and_then(|bundle| bundle.skull(skull)) else {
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
        SKULLS
            .iter()
            .filter(|(skull, colour)| from_bundle(*skull) || from_dots(*colour))
            .map(|(skull, _)| *skull)
            .collect()
    }

    /// The server marks the players with `icons` and says the same whenever the client asks.
    async fn show_icons(&mut self, icons: Vec<PartyIcon>) -> TestResult {
        let answer = party_skull::encode_party_icons(&icons)
            .map_err(|error| format!("party icons: {error:?}"))?;
        let sidecar = entities::DeltaSidecar::PartyIcons(icons.clone());
        let payload = entities::encode_world_spatial_entities_sidecar_delta([1; 32], OWN, &sidecar)
            .map_err(|error| format!("visibility: {error:?}"))?;
        self.send_delta(
            world_spatial::STATE_DOMAIN_WORLD_SPATIAL_VISIBILITY,
            entities::DELTA_TYPE_WORLD_SPATIAL_ENTITIES_V2,
            &payload,
        )
        .await?;
        loop {
            self.tick()?;
            let panel = self.link.party_skull_panel();
            if panel.pending {
                let sent = read_frame(&mut self.peer).await?;
                let command = wire::decode_wire_envelope(&sent)?.client_command(1)?;
                assert_eq!(
                    command.command_type,
                    party_skull::COMMAND_TYPE_PARTY_SKULL_QUERY
                );
                self.sequence += 1;
                let reply = wire::encode_command_result(
                    1,
                    self.sequence,
                    command.command_id,
                    wire::CommandStatus::Accepted,
                    &answer,
                )?;
                write_frame(&mut self.peer, &reply).await?;
                while self.link.party_skull_panel().pending {
                    tokio::task::yield_now().await;
                }
            } else if panel.icons == icons {
                break;
            }
            tokio::task::yield_now().await;
        }
        self.frame(Instant::now())
    }
}

/// The colour a quad of one single colour shows.
fn texel(atlas: &AtlasImage, uv: [f32; 4]) -> [u8; 3] {
    let x = (uv[0] * atlas.width() as f32) as usize;
    let y = (uv[1] * atlas.height() as f32) as usize;
    let at = (y * atlas.width() as usize + x) * 4;
    [0, 1, 2].map(|channel| atlas.rgba()[at + channel])
}

#[test]
fn a_skull_changes_colour_and_disappears_with_the_server() -> TestResult {
    async fn scenario(mut client: Client, [marked, other]: [Remote; 2]) -> TestResult {
        let icon = |skull| PartyIcon {
            entity: marked.entity.entity,
            shield: 0,
            skull,
        };
        for (icons, expected) in [
            (vec![icon(WHITE)], vec![WHITE]),
            (vec![icon(RED)], vec![RED]),
            (vec![icon(0)], vec![]),
            (vec![icon(WHITE)], vec![WHITE]),
            (vec![], vec![]),
        ] {
            client.show_icons(icons.clone()).await?;
            assert_eq!(client.skulls_over(&marked), expected, "after {icons:?}");
            assert!(client.skulls_over(&other).is_empty(), "after {icons:?}");
        }
        Ok(())
    }
    let setup = Setup {
        caps: WITH_SKULLS,
        palette: &[[255; 3]],
        players: true,
        ..Setup::default()
    };
    run_with(setup, scenario)
}
