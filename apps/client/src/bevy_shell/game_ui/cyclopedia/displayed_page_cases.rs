use super::*;
use oteryn_client_runtime::cyclopedia_character::{
    combat::{CombatStat, CombatStats},
    gallery, items,
};

fn select(app: &mut App, tab: CharacterTab) -> TestResult {
    click(app, Kind::Tab(Tab::Character(tab)))
}

#[test]
fn cyclopedia_render_model_never_shows_previous_tab_rows_under_selection() -> TestResult {
    let mut failures = Vec::new();
    for status in [CommandStatus::Accepted, CommandStatus::Rejected] {
        let (mut app, mut commands, outbox) = fixture()?;
        command(&outbox, &mut commands)?;
        response(
            &outbox,
            TabView::GeneralStats(GeneralStats::default())
                .encode()
                .map_err(|e| format!("{e:?}"))?,
        );
        app.update();
        select(&mut app, CharacterTab::Offence)?;
        command(&outbox, &mut commands)?;
        let mut stats =
            CombatStats::new(CharacterTab::Offence, 1, 1, 1).map_err(|e| format!("{e:?}"))?;
        stats
            .set(CombatStat::CriticalChance, 123_000)
            .map_err(|e| format!("{e:?}"))?;
        let offence = TabView::Combat(stats)
            .encode()
            .map_err(|e| format!("{e:?}"))?;
        response(&outbox, offence.clone());
        app.update();
        let offence_visible = |app: &mut App| {
            texts(app)
                .iter()
                .any(|row| row.contains("Critical Chance: 12.3000%"))
        };
        assert!(offence_visible(&mut app));
        click(&mut app, Kind::Refresh)?;
        command(&outbox, &mut commands)?;
        select(&mut app, CharacterTab::Defence)?;
        assert!(
            app.world_mut()
                .query_filtered::<&Control, With<bevy::ui::Checked>>()
                .iter(app.world())
                .any(|control| control.kind == Kind::Tab(Tab::Character(CharacterTab::Defence)))
        );
        if offence_visible(&mut app) {
            failures.push(format!(
                "Offence accepted, refresh, select Defence before {status:?}: Offence rows visible"
            ));
        }
        outbox.bevy_cyclopedia_result(&GatedCommandResult {
            command_id: 3,
            server_sequence: 3,
            status,
            payload: offence,
        });
        command(&outbox, &mut commands)?;
        let defence =
            CombatStats::new(CharacterTab::Defence, 1, 1, 1).map_err(|e| format!("{e:?}"))?;
        response(
            &outbox,
            TabView::Combat(defence)
                .encode()
                .map_err(|e| format!("{e:?}"))?,
        );
        app.update();
        assert!(!offence_visible(&mut app));
    }
    assert!(failures.is_empty(), "{failures:#?}");
    Ok(())
}

#[derive(Clone, Copy, Debug)]
enum Surface {
    Holdings,
    Gallery,
    Deaths,
    Pvp,
}

impl Surface {
    fn tab(self) -> Tab {
        match self {
            Self::Holdings => Tab::Items,
            Self::Gallery => Tab::Character(CharacterTab::Appearances),
            Self::Deaths => Tab::Character(CharacterTab::RecentDeaths),
            Self::Pvp => Tab::Character(CharacterTab::RecentPvpKills),
        }
    }

    fn query(self, offset: u16) -> Vec<u8> {
        match self {
            Self::Holdings => items::request(offset),
            Self::Gallery => gallery::request(offset),
            Self::Deaths | Self::Pvp => {
                let [lo, hi] = offset.to_le_bytes();
                vec![if matches!(self, Self::Deaths) { 2 } else { 3 }, lo, hi, 20]
            }
        }
    }

    fn page(self, offset: u16) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
        let marker = format!("server-page-{offset}");
        Ok(match self {
            Self::Holdings => items::Page {
                offset,
                total: 100,
                rows: (0..items::PAGE_SIZE)
                    .map(|index| items::Row {
                        definition: format!("{marker}-{index:02}"),
                        quantities: [1, 0, 0, 0],
                    })
                    .collect(),
            }
            .encode()
            .map_err(|e| format!("{e:?}"))?,
            Self::Gallery => gallery::Page {
                offset,
                total: 100,
                entries: (0..gallery::PAGE_SIZE)
                    .map(|index| gallery::Entry {
                        kind: gallery::Kind::Outfit,
                        key: format!("{marker}-{index}"),
                        look_type: (128 + index) as u32,
                    })
                    .collect(),
            }
            .encode()
            .map_err(|e| format!("{e:?}"))?,
            Self::Deaths => TabView::RecentDeaths(vec![(1234, marker)])
                .encode_extended(&TabExtension {
                    vocation_id: None,
                    deaths: Some(vec![DeathDetails {
                        level: 80,
                        killer: "Rat".into(),
                        most_damage: "Rat".into(),
                        unjustified: false,
                    }]),
                })
                .map_err(|e| format!("{e:?}"))?,
            Self::Pvp => TabView::RecentPvpKills(vec![(
                1234,
                oteryn_client_runtime::cyclopedia_character::KillStatus::Unjustified,
                marker,
            )])
            .encode()
            .map_err(|e| format!("{e:?}"))?,
        })
    }

    fn step(self) -> u16 {
        match self {
            Self::Holdings | Self::Gallery => 24,
            Self::Deaths | Self::Pvp => 20,
        }
    }
}

#[test]
fn cyclopedia_paging_model_uses_displayed_page_between_replies_and_projection() -> TestResult {
    let mut failures = Vec::new();
    for surface in [
        Surface::Holdings,
        Surface::Gallery,
        Surface::Deaths,
        Surface::Pvp,
    ] {
        for (direction, status) in [Kind::Next, Kind::Previous]
            .into_iter()
            .flat_map(|direction| {
                [CommandStatus::Accepted, CommandStatus::Rejected].map(|status| (direction, status))
            })
        {
            let (mut app, mut commands, outbox) = fixture()?;
            command(&outbox, &mut commands)?;
            response(&outbox, vec![]);
            app.update();
            click(&mut app, Kind::Tab(surface.tab()))?;
            let step = surface.step();
            let shown = if direction == Kind::Next { 0 } else { 2 * step };
            for offset in (0..=shown).step_by(usize::from(step)) {
                if offset != 0 {
                    click(&mut app, Kind::Next)?;
                }
                assert_eq!(
                    command(&outbox, &mut commands)?.payload,
                    surface.query(offset)
                );
                response(&outbox, surface.page(offset)?);
                app.update();
            }
            let page_visible = |app: &mut App, offset| {
                texts(app)
                    .iter()
                    .any(|row| row.contains(&format!("server-page-{offset}")))
            };
            assert!(page_visible(&mut app, shown));

            click(&mut app, direction)?;
            // From page one, Next targets page two. From page three, Previous does too.
            assert_eq!(
                command(&outbox, &mut commands)?.payload,
                surface.query(step)
            );
            app.update();
            assert!(page_visible(&mut app, shown));
            let control = app
                .world_mut()
                .query::<(Entity, &Control)>()
                .iter(app.world())
                .find_map(|(entity, control)| (control.kind == direction).then_some(entity))
                .ok_or("paging control absent")?;
            outbox.bevy_cyclopedia_result(&GatedCommandResult {
                command_id: 5,
                server_sequence: 5,
                status,
                payload: surface.page(step)?,
            });
            // The activated entity still belongs to the page on screen.
            assert!(page_visible(&mut app, shown));
            app.world_mut().trigger(Activate { entity: control });
            let sent = command(&outbox, &mut commands).map(|c| c.payload);
            let button = if direction == Kind::Next {
                "Next"
            } else {
                "Previous"
            };
            if !matches!(&sent, Ok(payload) if *payload == surface.query(step)) {
                failures.push(format!("{surface:?}: render offset {shown}, {button}, reply {status:?}, {button} before projection: {sent:?}"));
            }
            app.update();
            let confirmed = if status == CommandStatus::Accepted {
                step
            } else {
                shown
            };
            if !page_visible(&mut app, confirmed) {
                failures.push(format!(
                    "{surface:?}: {status:?} did not project offset {confirmed}"
                ));
            }
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
    Ok(())
}
