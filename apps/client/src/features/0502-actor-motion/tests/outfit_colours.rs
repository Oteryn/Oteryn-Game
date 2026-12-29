//! An outfit in four colours with both addons, from the server's delta to the drawn pixels.
use super::*;
use wire::appearance;

/// White leaves the artwork as it is; the four after it colour head, body, legs and feet.
const PALETTE: &[[u8; 3]] = &[
    [255; 3],
    [255, 128, 0],
    [0, 200, 255],
    [120, 255, 60],
    [255, 0, 200],
];
/// What marks head, body, legs and feet in the mask of an outfit.
const PARTS: [[u8; 3]; 4] = [[255, 255, 0], [255, 0, 0], [0, 255, 0], [0, 0, 255]];

/// The standing frames of the mage with its first `addons`, each part in its palette colour.
/// Also returns how many pixels each part has in the frames of each layer.
fn coloured(addons: u32) -> Result<(Vec<Art>, [[usize; 4]; 3]), Failure> {
    let (index, mut sheets) = assets()?;
    let look = index.outfit_preview(MAGE, false).ok_or("outfit artwork")?;
    assert_eq!(
        (look.pattern_width, look.pattern_height, look.layers),
        (4, 3, 2)
    );
    let mut counts = [[0; 4]; 3];
    let mut art = Vec::new();
    for phase in 0..look.phases {
        for direction in 0..4 {
            let mut cells = Vec::new();
            for addon in 0..=addons {
                let row = phase * look.pattern_depth * look.pattern_height + addon;
                let at = usize::try_from((row * look.pattern_width + direction) * look.layers)?;
                let sprite = *look.sprite_ids.get(at).ok_or("outfit sprite")?;
                let mask = *look.sprite_ids.get(at + 1).ok_or("outfit mask")?;
                assert_ne!(sprite, 0, "the outfit has no addon {addon}");
                let (width, height) = sheets.layout(sprite)?.cells();
                for y in 0..height {
                    for x in 0..width {
                        let mut rgba = sheets.cell_rgba(sprite, x, y)?;
                        let marks = if mask == 0 {
                            vec![0; rgba.len()]
                        } else {
                            sheets.cell_rgba(mask, x, y)?
                        };
                        for (pixel, mark) in rgba
                            .as_chunks_mut::<4>()
                            .0
                            .iter_mut()
                            .zip(marks.as_chunks::<4>().0)
                        {
                            let part = PARTS.iter().position(|part| mark[..3] == part[..]);
                            if let Some(part) = part.filter(|_| mark[3] != 0) {
                                counts[usize::try_from(addon)?][part] += 1;
                                for (channel, colour) in pixel.iter_mut().zip(PALETTE[part + 1]) {
                                    let tinted = u16::from(*channel) * u16::from(colour) / 255;
                                    *channel = u8::try_from(tinted)?;
                                }
                            }
                        }
                        cells.push((
                            [
                                (x as i32 + 1 - width as i32) * 32 - look.displacement_x as i32,
                                (y as i32 + 1 - height as i32) * 32 - look.displacement_y as i32,
                            ],
                            rgba,
                        ));
                    }
                }
            }
            art.push(Art {
                direction,
                displacement: [look.displacement_x as i32, look.displacement_y as i32],
                cells,
            });
        }
    }
    Ok((art, counts))
}

#[test]
fn an_outfit_shows_its_four_colours_and_both_addons() -> TestResult {
    async fn scenario(
        mut client: Client,
        plain: Remote,
        [bare, full]: [Vec<Art>; 2],
    ) -> TestResult {
        let context = appearance::Context {
            content_generation: [1; 32],
            cosmetics_digest: [2; 32],
        };
        let tile = client.tile(&plain);
        client.tick()?;
        client.frame(Instant::now())?;
        client.assert_drawn(&plain, StepDirection::East, tile, "in white")?;
        for (revision, addons, art) in [(2, 0, bare), (3, 3, full)] {
            let look = appearance::Look::Outfit {
                look_type: MAGE,
                colours: [1, 2, 3, 4],
                addons,
            };
            let mappings = appearance::Mappings {
                context,
                upserts: vec![appearance::Binding {
                    context,
                    appearance_ref: 3,
                    entity: plain.entity.entity,
                    root_revision: revision,
                    condition_revision: 1,
                    owner_time_us: 1,
                    look: look.clone(),
                    selection_revision: None,
                    forge_stacks: None,
                }],
                forgets: Vec::new(),
            }
            .encode()
            .map_err(|error| format!("appearance: {error:?}"))?;
            client
                .send_delta(
                    appearance::STATE_DOMAIN_APPEARANCE,
                    appearance::DELTA_TYPE_APPEARANCE_MAPPINGS,
                    &mappings,
                )
                .await?;
            client
                .tick_until(|view| {
                    view.appearances
                        .iter()
                        .any(|entry| entry.look.as_ref() == Some(&look))
                })
                .await?;
            client.frame(Instant::now())?;
            let dressed = Remote {
                entity: plain.entity,
                look_type: MAGE,
                art,
            };
            let when = format!("in four colours with addons {addons}");
            client.assert_drawn(&dressed, StepDirection::East, tile, &when)?;
            assert!(plain.sightings(&client.view)?.is_empty(), "still in white");
        }
        Ok(())
    }
    let (bare, full) = std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> Result<_, Failure> {
            let (bare, _) = coloured(0)?;
            let (full, counts) = coloured(2)?;
            assert!(
                !counts[0].contains(&0),
                "a part to colour is missing: {counts:?}"
            );
            assert_ne!(counts[2], [0; 4], "the second addon has nothing to colour");
            Ok((bare, full))
        })?
        .join()
        .map_err(|_| "outfit artwork thread panicked")??;
    let setup = Setup {
        palette: PALETTE,
        ..Setup::default()
    };
    run_with(setup, move |client, [_, mage]| {
        scenario(client, mage, [bare, full])
    })
}
