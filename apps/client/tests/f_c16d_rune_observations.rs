use oteryn_session::{
    Admission, AppearanceItemDictionary, CharacterId, EntityDetail, EntityKind, Look, Session,
    VisibleAppearance, read_frame, write_frame,
};
use std::time::Duration;
use tokio::io::DuplexStream;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error + Send + Sync>>;
const CAPABILITIES: &[u32] = &[4, 6, 25];
const DEADLINE: Duration = Duration::from_secs(2);
const PLAYER_OUTFIT: Look = Look::Outfit {
    look_type: 128,
    colours: [0; 4],
    addons: 0,
};

// Frozen protocol encoder output. The recording contains admission and one
// snapshot chunk, followed by the item look, the expiry outfit and the leave
// delta for the 100-arrow stack. The adjacent seven-item stack stays visible.
const FRAMES: &[&[u8]] = &[
    &[
        8, 2, 34, 72, 10, 16, 1, 147, 79, 16, 124, 0, 112, 2, 128, 91, 59, 17, 34, 51, 68, 2, 18,
        16, 1, 147, 79, 16, 124, 0, 112, 3, 128, 91, 59, 17, 34, 51, 68, 3, 26, 16, 1, 147, 79, 16,
        124, 0, 112, 4, 128, 91, 59, 17, 34, 51, 68, 4, 32, 1, 40, 1, 48, 1, 56, 1, 64, 1, 72, 1,
        80, 4, 80, 6, 80, 25,
    ],
    &[8, 11, 16, 1, 34, 9, 8, 1, 16, 1, 24, 182, 3, 32, 1],
    &[
        8, 12, 16, 1, 34, 187, 3, 8, 1, 26, 182, 3, 10, 179, 1, 8, 1, 16, 1, 24, 2, 34, 170, 1, 10,
        32, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1,
        1, 1, 1, 18, 6, 8, 200, 1, 16, 144, 3, 26, 16, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3,
        3, 34, 36, 8, 1, 18, 16, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 24, 1, 34, 6, 8,
        200, 1, 16, 144, 3, 40, 3, 48, 1, 56, 100, 34, 34, 8, 4, 18, 16, 1, 147, 79, 16, 124, 0,
        112, 8, 128, 91, 59, 17, 34, 51, 68, 8, 34, 6, 8, 202, 1, 16, 144, 3, 64, 8, 72, 100, 80,
        8, 34, 34, 8, 4, 18, 16, 1, 147, 79, 16, 124, 0, 112, 9, 128, 91, 59, 17, 34, 51, 68, 9,
        34, 6, 8, 204, 1, 16, 144, 3, 64, 9, 72, 7, 80, 9, 10, 8, 8, 2, 16, 1, 24, 1, 34, 0, 10,
        243, 1, 8, 21, 16, 1, 24, 1, 34, 234, 1, 10, 111, 10, 32, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1,
        1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 18, 32, 2, 2, 2, 2, 2, 2, 2,
        2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 24, 1, 42, 9, 0,
        0, 0, 0, 0, 0, 0, 0, 0, 50, 28, 10, 21, 111, 116, 101, 114, 121, 110, 58, 111, 117, 116,
        102, 105, 116, 46, 99, 105, 116, 105, 122, 101, 110, 16, 128, 1, 24, 0, 18, 117, 10, 32, 1,
        1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1,
        1, 18, 32, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2,
        2, 2, 2, 2, 2, 24, 1, 34, 20, 10, 16, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 16,
        1, 40, 1, 48, 0, 56, 0, 66, 17, 8, 1, 16, 128, 1, 26, 8, 0, 0, 0, 0, 0, 0, 0, 0, 32, 0, 24,
        1,
    ],
    &[8, 13, 16, 1, 34, 2, 8, 1],
    &[
        8, 9, 16, 1, 24, 2, 34, 185, 1, 8, 21, 16, 1, 24, 2, 32, 1, 42, 174, 1, 10, 32, 1, 1, 1, 1,
        1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 18, 32,
        2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2,
        2, 2, 26, 104, 10, 32, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1,
        1, 1, 1, 1, 1, 1, 1, 1, 1, 18, 32, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2,
        2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 24, 1, 34, 20, 10, 16, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3,
        3, 3, 3, 3, 3, 3, 16, 1, 40, 2, 48, 1, 56, 1, 66, 4, 8, 2, 40, 8,
    ],
    &[
        8, 9, 16, 1, 24, 3, 34, 201, 1, 8, 21, 16, 2, 24, 3, 32, 1, 42, 190, 1, 10, 32, 1, 1, 1, 1,
        1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 18, 32,
        2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2,
        2, 2, 26, 120, 10, 32, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1,
        1, 1, 1, 1, 1, 1, 1, 1, 1, 18, 32, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2,
        2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 24, 1, 34, 20, 10, 16, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3,
        3, 3, 3, 3, 3, 3, 16, 1, 40, 3, 48, 2, 56, 129, 132, 175, 95, 66, 17, 8, 1, 16, 128, 1, 26,
        8, 0, 0, 0, 0, 0, 0, 0, 0, 32, 0,
    ],
    &[
        8, 9, 16, 1, 24, 4, 34, 72, 8, 1, 16, 1, 24, 2, 32, 2, 42, 62, 10, 32, 1, 1, 1, 1, 1, 1, 1,
        1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 18, 6, 8, 200,
        1, 16, 144, 3, 42, 18, 10, 16, 1, 147, 79, 16, 124, 0, 112, 8, 128, 91, 59, 17, 34, 51, 68,
        8,
    ],
];

#[test]
fn chameleon_recording_projects_the_item_look_and_restores_the_outfit() -> TestResult {
    run(async {
        let (mut session, mut peer) = admit().await?;
        assert_eq!(player_look(&session.visible_appearances())?, &PLAYER_OUTFIT);
        apply_frame(&mut session, &mut peer, 4).await?;
        assert_eq!(
            player_look(&session.visible_appearances())?,
            &Look::Item { definition_ref: 8 }
        );
        apply_frame(&mut session, &mut peer, 5).await?;
        assert_eq!(player_look(&session.visible_appearances())?, &PLAYER_OUTFIT);
        Ok(())
    })
}

#[test]
fn disintegrate_recording_removes_the_target_stack_and_keeps_the_adjacent_stack() -> TestResult {
    run(async {
        let (mut session, mut peer) = admit().await?;
        assert_eq!(
            ground(&session.visible_appearances()),
            [(101, 8, 100), (102, 9, 7)]
        );
        for index in 4..=6 {
            apply_frame(&mut session, &mut peer, index).await?;
        }
        assert_eq!(ground(&session.visible_appearances()), [(102, 9, 7)]);
        Ok(())
    })
}

#[test]
fn chameleon_recorded_item_look_draws_item_pixels_instead_of_the_actor_marker() -> TestResult {
    run(async {
        use oteryn_client::{input::StepDir, map::World, scene::Scene};
        use oteryn_renderer::TileCoord;
        use std::sync::Arc;

        let (mut session, mut peer) = admit().await?;
        let player = |session: &Session<DuplexStream>| {
            session
                .visible_appearances()
                .into_iter()
                .find(|entry| entry.entity.kind == EntityKind::Player)
                .ok_or("missing player")
        };
        let initial = player(&session)?;
        let tile = TileCoord::new(initial.entity.position.x, initial.entity.position.y);
        let mut scene =
            Scene::centered_on(Arc::new(World::builtin()?), None, tile, StepDir::South, &[])?;
        let mut marker = initial.clone();
        marker.look = None;
        scene.set_presentations(&[marker], 0)?;
        let marker = sprite_pixels(&scene);

        scene.set_presentations(&[initial], 0)?;
        let outfit = sprite_pixels(&scene);
        assert_ne!(outfit, marker, "the test must load the outfit assets");
        apply_frame(&mut session, &mut peer, 4).await?;
        scene.set_presentations(&[player(&session)?], 0)?;
        assert_ne!(sprite_pixels(&scene), marker, "mimic must draw the item");
        assert_ne!(sprite_pixels(&scene), outfit);
        apply_frame(&mut session, &mut peer, 5).await?;
        scene.set_presentations(&[player(&session)?], 0)?;
        assert_eq!(sprite_pixels(&scene), outfit);
        Ok(())
    })
}

fn sprite_pixels(scene: &oteryn_client::scene::Scene) -> Vec<Vec<u8>> {
    let atlas = scene.atlas();
    scene
        .sprites()
        .instances()
        .iter()
        .map(|quad| {
            let [u0, v0, u1, v1] = quad.uv;
            let (x0, x1) = (
                (u0 * atlas.width() as f32).round() as usize,
                (u1 * atlas.width() as f32).round() as usize,
            );
            let (y0, y1) = (
                (v0 * atlas.height() as f32).round() as usize,
                (v1 * atlas.height() as f32).round() as usize,
            );
            let row_bytes = atlas.width() as usize * 4;
            let mut pixels = Vec::new();
            for y in y0..y1 {
                pixels.extend_from_slice(
                    &atlas.rgba()[y * row_bytes + x0 * 4..y * row_bytes + x1 * 4],
                );
            }
            pixels
        })
        .collect()
}

fn run(future: impl Future<Output = TestResult> + Send + 'static) -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(future)
        })?
        .join()
        .map_err(|_| "C16d client test thread panicked")?
}

async fn admit() -> TestResult<(Session<DuplexStream>, DuplexStream)> {
    let (client, mut peer) = tokio::io::duplex(64 * 1024);
    let sending = async {
        read_frame(&mut peer).await?;
        for frame in &FRAMES[..4] {
            write_frame(&mut peer, frame).await?;
        }
        Ok::<_, Box<dyn std::error::Error + Send + Sync>>(peer)
    };
    let admission = Admission {
        appearance_items: Some(AppearanceItemDictionary {
            content_generation: [1; 32],
            definition_refs: &[8, 9],
        }),
        schema_revision: 1,
        character_id: CharacterId::decode(&[
            1, 0x93, 0x4f, 0x10, 0x7c, 0, 0x70, 4, 0x80, 0x5b, 0x3b, 0x11, 0x22, 0x33, 0x44, 4,
        ])?,
        admission_material: b"c16d-runes",
        client_build_id: "c16d-observations",
        supported_capabilities: CAPABILITIES,
        deadline: DEADLINE,
    };
    let (session, peer) = tokio::join!(Session::admit(client, admission), sending);
    Ok((session?, peer?))
}

async fn apply_frame(
    session: &mut Session<DuplexStream>,
    peer: &mut DuplexStream,
    index: usize,
) -> TestResult {
    let sequence = session.last_server_sequence() + 1;
    write_frame(peer, FRAMES[index]).await?;
    tokio::time::timeout(DEADLINE, async {
        while session.last_server_sequence() < sequence {
            session.wait_for_events(DEADLINE).await?;
        }
        Ok::<_, oteryn_session::SessionError>(())
    })
    .await??;
    assert_eq!(session.last_server_sequence(), sequence);
    Ok(())
}

fn player_look(entries: &[VisibleAppearance]) -> TestResult<&Look> {
    entries
        .iter()
        .find(|entry| entry.entity.kind == EntityKind::Player)
        .and_then(|entry| entry.look.as_ref())
        .ok_or_else(|| "missing player appearance".into())
}

fn ground(entries: &[VisibleAppearance]) -> Vec<(i32, u32, u32)> {
    let mut stacks: Vec<_> = entries
        .iter()
        .filter_map(|entry| {
            let EntityDetail::Object {
                item_definition_ref,
                quantity,
                ..
            } = entry.entity.detail
            else {
                return None;
            };
            Some((entry.entity.position.x, item_definition_ref, quantity))
        })
        .collect();
    stacks.sort_unstable();
    stacks
}
