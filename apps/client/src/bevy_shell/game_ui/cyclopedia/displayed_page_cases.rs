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
            Self::Deaths => TabView::RecentDeaths(vec![(1234, marker); 20])
                .encode_extended(&TabExtension {
                    vocation_id: None,
                    deaths: Some(vec![
                        DeathDetails {
                            level: 80,
                            killer: "Rat".into(),
                            most_damage: "Rat".into(),
                            unjustified: false,
                        };
                        20
                    ]),
                })
                .map_err(|e| format!("{e:?}"))?,
            Self::Pvp => TabView::RecentPvpKills(vec![
                (
                    1234,
                    oteryn_client_runtime::cyclopedia_character::KillStatus::Unjustified,
                    marker,
                );
                20
            ])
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
                let rows = texts(app);
                if matches!(surface, Surface::Gallery) {
                    let label = format!("Outfit: Server Page {offset} 0");
                    rows.iter().any(|row| row == &label)
                } else {
                    rows.iter()
                        .any(|row| row.contains(&format!("server-page-{offset}")))
                }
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
            // The window shows the last four bytes of a number.
            Self::KillCredits => format!(
                "Victim {}",
                credit_victim(page, 0)[12..]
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

#[test]
fn cyclo3_repeated_character_page_clicks_share_the_in_flight_request() -> TestResult {
    for (surface, tab) in [
        (Surface::Holdings, Tab::Items),
        (Surface::Gallery, Surface::Gallery.tab()),
        (Surface::Gallery, Tab::Familiars),
        (Surface::Deaths, Surface::Deaths.tab()),
        (Surface::Pvp, Surface::Pvp.tab()),
    ] {
        let (mut app, mut commands, outbox) = fixture()?;
        command(&outbox, &mut commands)?;
        response(&outbox, vec![]);
        app.update();
        click(&mut app, Kind::Tab(tab))?;
        assert_eq!(command(&outbox, &mut commands)?.payload, surface.query(0));
        response(&outbox, surface.page(0)?);
        app.update();

        click(&mut app, Kind::Next)?;
        let request = command(&outbox, &mut commands)?;
        assert_eq!(request.payload, surface.query(surface.step()));
        assert!(outbox.bevy_start_cyclopedia_exchange(&request));
        click(&mut app, Kind::Next)?;
        response(&outbox, surface.page(surface.step())?);
        assert!(
            outbox.poll_cyclopedia_command(&mut commands).is_err(),
            "{surface:?} queued a duplicate page"
        );
    }
    Ok(())
}

#[test]
fn cyclo3_history_controls_stop_at_first_and_empty_terminal_pages() -> TestResult {
    use bevy::ui::InteractionDisabled;

    for surface in [Surface::Deaths, Surface::Pvp] {
        let (mut app, mut commands, outbox) = fixture()?;
        command(&outbox, &mut commands)?;
        response(&outbox, vec![]);
        app.update();
        click(&mut app, Kind::Tab(surface.tab()))?;
        command(&outbox, &mut commands)?;
        response(&outbox, surface.page(0)?);
        app.update();

        let previous = super::parent_of_caption(&mut app, "Previous").ok_or("Previous")?;
        assert!(app.world().get::<InteractionDisabled>(previous).is_some());
        click(&mut app, Kind::Next)?;
        assert_eq!(
            command(&outbox, &mut commands)?.payload,
            surface.query(surface.step())
        );
        let empty = match surface {
            Surface::Deaths => TabView::RecentDeaths(vec![]).encode_extended(&TabExtension {
                vocation_id: None,
                deaths: Some(vec![]),
            }),
            Surface::Pvp => TabView::RecentPvpKills(vec![]).encode(),
            _ => return Err("expected history tab".into()),
        };
        response(&outbox, empty.map_err(|error| format!("{error:?}"))?);
        app.update();
        let next = super::parent_of_caption(&mut app, "Next").ok_or("Next")?;
        assert!(app.world().get::<InteractionDisabled>(next).is_some());
        click(&mut app, Kind::Previous)?;
        assert_eq!(command(&outbox, &mut commands)?.payload, surface.query(0));
    }
    Ok(())
}

#[test]
fn cyclo3_refusal_is_rendered_only_on_the_requesting_tab() -> TestResult {
    for switch_tabs in [false, true] {
        let (mut app, mut commands, outbox) = fixture()?;
        command(&outbox, &mut commands)?;
        response(&outbox, vec![]);
        app.update();
        outbox.bevy_journal_view_other_character();
        app.update();
        select(&mut app, CharacterTab::Inspection)?;
        let request = command(&outbox, &mut commands)?;
        assert!(outbox.bevy_start_cyclopedia_exchange(&request));
        if switch_tabs {
            // Familiars has a normal feedback area but cannot query another character.
            click(&mut app, Kind::Tab(Tab::Familiars))?;
            assert!(
                app.world_mut()
                    .query_filtered::<&Control, With<bevy::ui::Checked>>()
                    .iter(app.world())
                    .any(|control| control.kind == Kind::Tab(Tab::Familiars))
            );
        }
        outbox.bevy_cyclopedia_result(&GatedCommandResult {
            command_id: 2,
            server_sequence: 2,
            status: CommandStatus::Rejected,
            payload: vec![],
        });
        app.update();
        assert_eq!(
            texts(&mut app)
                .iter()
                .any(|text| text == "The server refused the profile query"),
            !switch_tabs
        );
    }
    Ok(())
}

#[test]
fn cyclo3_stale_holdings_page_click_cannot_restore_the_previous_filter() -> TestResult {
    use oteryn_client_runtime::cyclopedia_character::items::filtered;

    let (mut app, mut commands, outbox) = fixture()?;
    outbox.bevy_holdings_initialize();
    command(&outbox, &mut commands)?;
    response(&outbox, vec![]);
    app.update();
    click(&mut app, Kind::Tab(Tab::Items))?;
    let first = command(&outbox, &mut commands)?;
    assert!(
        filtered::Query::decode(&first.payload)
            .map_err(|e| format!("{e:?}"))?
            .search
            .is_empty()
    );
    let holdings =
        items::Page::decode(&Surface::Holdings.page(0)?).map_err(|e| format!("{e:?}"))?;
    let page = filtered::Page {
        names: vec!["New result".into(); holdings.rows.len()],
        holdings,
    }
    .encode()
    .map_err(|e| format!("{e:?}"))?;
    response(&outbox, page.clone());
    app.update();

    super::set_holdings_search(&mut app, "new")?;
    app.update();
    let changed = command(&outbox, &mut commands)?;
    assert_eq!(
        filtered::Query::decode(&changed.payload)
            .map_err(|e| format!("{e:?}"))?
            .search,
        "new"
    );
    let next = super::parent_of_caption(&mut app, "Next").ok_or("Next")?;
    response(&outbox, page);
    app.world_mut().trigger(Activate { entity: next });
    let stale = outbox.poll_cyclopedia_command(&mut commands);
    assert!(
        stale.is_err(),
        "old Next restored the previous query: {stale:?}"
    );
    Ok(())
}

#[test]
fn cyclopedia_familiar_page_is_reachable_and_distinguishes_catalogue_from_unlocks() -> TestResult {
    use oteryn_client_runtime::cyclopedia_character::gallery;
    let (mut app, mut commands, outbox) = fixture()?;
    command(&outbox, &mut commands)?;
    response(&outbox, vec![]);
    app.update();
    click(&mut app, Kind::Group(cyclopedia::Group::Appearances))?;
    let caption = app
        .world_mut()
        .query::<(Entity, &Text)>()
        .iter(app.world())
        .find_map(|(entity, text)| (text.0 == "Familiars").then_some(entity))
        .ok_or("Familiars tab absent")?;
    let button = app
        .world()
        .get::<ChildOf>(caption)
        .ok_or("tab parent")?
        .parent();
    app.world_mut().trigger(Activate { entity: button });
    app.update();
    assert_eq!(
        command(&outbox, &mut commands)?.payload,
        gallery::request(0)
    );
    response(
        &outbox,
        gallery::Page {
            offset: 0,
            total: 2,
            entries: vec![
                gallery::Entry {
                    kind: gallery::Kind::Mount,
                    key: "oteryn:mount/bear".into(),
                    look_type: 12,
                },
                gallery::Entry {
                    kind: gallery::Kind::Familiar,
                    key: "oteryn:familiar/sorcerer".into(),
                    look_type: 13,
                },
            ],
        }
        .encode()
        .map_err(|_| "gallery encode")?,
    );
    app.update();
    let rows = texts(&mut app);
    assert!(rows.iter().any(|row| row == "Familiar: Sorcerer"));
    assert!(
        !rows
            .iter()
            .any(|row| row == "Mount: Bear" || row.contains("oteryn:mount/bear"))
    );
    assert!(rows.iter().any(|row| row.contains("not account unlocks")));
    click(&mut app, Kind::Refresh)?;
    assert_eq!(
        command(&outbox, &mut commands)?.payload,
        gallery::request(0)
    );
    Ok(())
}
