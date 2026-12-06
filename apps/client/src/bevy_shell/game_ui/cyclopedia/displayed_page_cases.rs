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

#[derive(Clone, Copy, Debug)]
enum ReceiptPage {
    SpellModifiers,
    KillCredits,
}

impl ReceiptPage {
    fn tab(self) -> Tab {
        match self {
            Self::SpellModifiers => Tab::Character(CharacterTab::Offence),
            Self::KillCredits => Tab::KillCredits,
        }
    }

    fn confirmed_marker(self, page: u8) -> String {
        match self {
            Self::SpellModifiers => format!(
                "Spell {:03}",
                usize::from(page) * oteryn_client_runtime::cyclopedia_character::offence::PAGE_SIZE
            ),
            Self::KillCredits => format!(
                "Victim {}",
                credit_victim(page, 0)
                    .iter()
                    .map(|byte| format!("{byte:02x}"))
                    .collect::<String>(),
            ),
        }
    }

    fn target(self, request: &PlayCommand) -> Result<u16, Box<dyn std::error::Error>> {
        use oteryn_client_runtime::cyclopedia_character::{kill_credits, offence::Query};
        let PlayCommand::Feature(request) = request else {
            return Err("expected feature query".into());
        };
        match self {
            Self::SpellModifiers => {
                assert_eq!((request.capability, request.kind), (199, 388));
                Ok(u16::from(
                    Query::decode(&request.payload)
                        .map_err(|_| "modifier query")?
                        .page,
                ))
            }
            Self::KillCredits => {
                assert_eq!((request.capability, request.kind), (595, 6354));
                let page = kill_credits::decode_request(&request.payload).ok_or("credit query")?;
                Ok(page.offset / u16::from(page.limit))
            }
        }
    }

    fn payload(self, page: u8) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
        use oteryn_client_runtime::cyclopedia_character::{
            kill_credits::{self, PlayerKillCredit},
            offence::{Augment, Effect, PAGE_SIZE, Page, Query, Snapshot, Source, SourceKind},
        };
        match self {
            Self::SpellModifiers => {
                let facts = Snapshot {
                    known_sources: SourceKind::Wheel.bit(),
                    sources: vec![Source {
                        kind: SourceKind::Wheel,
                        slot: 0,
                        key: "Wheel".into(),
                    }],
                    rows: (0..3 * PAGE_SIZE)
                        .map(|i| Augment {
                            source: 0,
                            spell: format!("Spell {i:03}"),
                            effect: Effect::Cooldown,
                            value: 4000,
                        })
                        .collect(),
                };
                let stats =
                    CombatStats::new(CharacterTab::Offence, 1, 1, 1).map_err(|_| "stats")?;
                Ok(Page::from_snapshot(
                    receipt_id(1),
                    Query {
                        page,
                        ..Default::default()
                    },
                    stats,
                    Some(facts),
                )
                .and_then(|page| page.encode())
                .map_err(|_| "modifier page")?)
            }
            Self::KillCredits => {
                let credits: Vec<_> = (0..20_u8)
                    .map(|row| {
                        let identifier = 20 * page + row + 1;
                        PlayerKillCredit {
                            occurrence: receipt_id(identifier),
                            victim: credit_victim(page, row),
                            at_unix_ms: 1_700_000_000_000 - i64::from(identifier),
                            final_blow: true,
                        }
                    })
                    .collect();
                kill_credits::encode_reply(&credits).ok_or_else(|| "credit reply".into())
            }
        }
    }
}

fn credit_victim(page: u8, row: u8) -> [u8; 16] {
    receipt_id(81 + 20 * page + row)
}

fn receipt_id(mark: u8) -> [u8; 16] {
    let mut id = [mark; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    id
}

#[test]
fn cyclopedia_receipt_paging_model_binds_controls_to_visible_page() -> TestResult {
    let mut failures = Vec::new();
    for surface in [ReceiptPage::SpellModifiers, ReceiptPage::KillCredits] {
        for (direction, status) in [Kind::Next, Kind::Previous]
            .into_iter()
            .flat_map(|direction| {
                [CommandStatus::Accepted, CommandStatus::Rejected].map(|status| (direction, status))
            })
        {
            let (mut app, mut commands, outbox) = fixture()?;
            outbox.bevy_kill_credits_initialize();
            command(&outbox, &mut commands)?;
            response(&outbox, vec![]);
            app.update();
            click(&mut app, Kind::Tab(surface.tab()))?;
            if matches!(surface, ReceiptPage::SpellModifiers) {
                command(&outbox, &mut commands)?;
                response(&outbox, vec![]);
                app.update();
                click(&mut app, Kind::SpellModifiers)?;
            }

            let shown = if direction == Kind::Next { 0 } else { 2 };
            for page in 0..=shown {
                if page != 0 {
                    click(&mut app, Kind::Next)?;
                }
                assert_eq!(
                    surface.target(&outbox.poll_cyclopedia_command(&mut commands)?)?,
                    u16::from(page)
                );
                response(&outbox, surface.payload(page)?);
                app.update();
            }
            let control = app
                .world_mut()
                .query::<(Entity, &Control)>()
                .iter(app.world())
                .find_map(|(entity, control)| (control.kind == direction).then_some(entity))
                .ok_or("paging control absent")?;
            app.world_mut().trigger(Activate { entity: control });
            let request = outbox.poll_cyclopedia_command(&mut commands)?;
            assert_eq!(surface.target(&request)?, 1);
            let PlayCommand::Feature(request) = request else {
                return Err("expected a Cyclopedia command".into());
            };
            assert!(outbox.bevy_start_cyclopedia_exchange(&request));
            app.world_mut().trigger(Activate { entity: control });
            outbox.bevy_cyclopedia_result(&GatedCommandResult {
                command_id: 9,
                server_sequence: 9,
                status,
                payload: surface.payload(1)?,
            });

            let label = if direction == Kind::Next {
                "Next"
            } else {
                "Previous"
            };
            if let Ok(duplicate) = outbox.poll_cyclopedia_command(&mut commands) {
                failures.push(format!(
                    "{surface:?}: show page {shown}, {label} twice during one exchange, {status:?} => duplicate page {:?}",
                    surface.target(&duplicate)
                ));
                continue;
            }

            // The original revision of the control is still on screen.
            let marker = surface.confirmed_marker(shown);
            let rendered = texts(&mut app);
            assert!(
                rendered.iter().any(|line| line.contains(&marker)),
                "{marker}: {rendered:?}"
            );
            app.world_mut().trigger(Activate { entity: control });
            let target = outbox
                .poll_cyclopedia_command(&mut commands)
                .map_err(|error| error.into())
                .and_then(|request| surface.target(&request));
            if !matches!(target, Ok(1)) {
                failures.push(format!("{surface:?}: show page {shown}, {label}, {status:?}, {label} before projection => {target:?}"));
            }
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
    Ok(())
}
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
