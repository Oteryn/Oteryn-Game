use super::*;
use bevy::{
    prelude::*,
    ui_widgets::{Activate, ValueChange},
};
use oteryn_client_runtime::raw_feature::FeatureCommand;
use oteryn_session::GatedCommandResult;
use tokio::sync::mpsc::UnboundedReceiver;

#[path = "paging_sweep/outfit_source.rs"]
mod outfit_source;

struct Case {
    link: PlayLink,
    receiver: Arc<Mutex<UnboundedReceiver<PlayCommand>>>,
    outbox: Outbox,
}

impl Case {
    fn new() -> Self {
        let (link, receiver, outbox) = play_channel();
        link.use_shared_frontend();
        let receiver = Arc::new(Mutex::new(receiver));
        outbox.scope_receiver(&receiver);
        Self {
            link,
            receiver,
            outbox,
        }
    }

    fn app(&self, window: &str) -> Result<App, Error> {
        crate::bevy_shell::paging_sweep_app(
            PlayLink {
                owns_session: false,
                commands: self.link.commands.clone(),
                mailbox: self.link.mailbox.clone(),
            },
            window,
        )
    }

    fn command(&self) -> Result<PlayCommand, Error> {
        self.outbox
            .scope_command(&self.receiver)
            .map_err(Into::into)
    }

    fn feature(&self) -> Result<FeatureCommand, Error> {
        match self.command()? {
            PlayCommand::Feature(command) => Ok(command),
            marker => self
                .outbox
                .fixture_feature_command(marker)
                .ok_or("expected feature command".into()),
        }
    }

    fn idle(&self, step: &str) {
        let command = self.outbox.scope_command(&self.receiver);
        assert!(command.is_err(), "{step}: {command:?}");
    }

    fn before_init(&self, app: &mut App, control: Entity, deferred: bool) -> Result<(), Error> {
        self.before_init_with(app, |app| press(app, control, deferred))
    }

    fn before_init_with(&self, app: &mut App, act: impl FnOnce(&mut App)) -> Result<(), Error> {
        let mut destination = super::cyclopedia_lifecycle::destination(2);
        assert!(self.outbox.scope_publish(&mut destination));
        self.link.scope_presented(destination.scope.session);
        assert!(self.outbox.scope_needs_initialize());
        act(app);
        self.idle("paging before destination init");
        crate::play::session_initialize::initialize_scope(&destination, &self.outbox)?;
        self.idle("source paging replayed on destination");
        Ok(())
    }
}

fn control(app: &mut App, caption: &str) -> Result<Entity, Error> {
    app.world_mut()
        .query::<(&Text, &ChildOf)>()
        .iter(app.world())
        .find_map(|(text, parent)| (text.0 == caption).then_some(parent.parent()))
        .ok_or_else(|| format!("missing rendered {caption} control").into())
}

fn press(app: &mut App, entity: Entity, deferred: bool) {
    app.world_mut().trigger(Activate { entity });
    if deferred {
        app.world_mut().run_schedule(PostUpdate);
    }
}

/// Chooses an entry of a combo box or a list, as a click on it does.
fn choose(app: &mut App, name: &str, value: usize) -> Result<(), Error> {
    let source = app
        .world_mut()
        .query::<(Entity, &Name)>()
        .iter(app.world())
        .find_map(|(entity, found)| (found.as_str() == name).then_some(entity))
        .ok_or_else(|| format!("missing {name}"))?;
    app.world_mut().trigger(ValueChange {
        source,
        value,
        is_final: true,
    });
    Ok(())
}

fn response(accepted: bool, payload: Vec<u8>) -> GatedCommandResult {
    GatedCommandResult {
        command_id: 1,
        server_sequence: 1,
        status: if accepted {
            CommandStatus::Accepted
        } else {
            CommandStatus::Rejected
        },
        payload: if accepted { payload } else { Vec::new() },
    }
}

fn dbg_error(error: impl std::fmt::Debug) -> String {
    format!("{error:?}")
}

fn cooldown_page(prefix: &str) -> Result<Vec<u8>, Error> {
    use oteryn_client_runtime::boss_encounter as wire;
    let rows = (0..wire::COOLDOWN_PAGE_SIZE)
        .map(|i| wire::BossCooldownEntry {
            boss_key: format!("boss:{prefix}{i:03}"),
            available_at_unix_ms: 0,
        })
        .collect::<Vec<_>>();
    Ok(wire::encode_cooldown_list(20, &rows, true).map_err(dbg_error)?)
}

#[test]
fn sweep_analyser_cooldowns_honor_the_rendered_cursor() -> Result<(), Error> {
    use oteryn_client_runtime::boss_encounter as wire;
    let mut premature = Vec::new();
    for accepted in [false, true] {
        let case = Case::new();
        case.outbox.boss_encounter_initialize(true);
        case.link
            .analyser_select(oteryn_client_ui::analyser::Tool::Bosses.key());
        case.link.analyser_open();
        lock(&case.link.mailbox).analyser.selected = true;
        let mut app = case.app("analyser")?;
        assert_eq!(
            case.feature()?,
            wire::query_taints("").ok_or("initial query")?
        );
        case.outbox
            .boss_encounter_result(&response(true, cooldown_page("first")?));
        app.update();
        let next = control(&mut app, "Next cooldowns")?;
        let rewards = control(&mut app, "Refresh rewards")?;
        press(&mut app, rewards, false);
        let _ = case.feature()?;
        case.outbox.boss_encounter_result(&response(
            true,
            wire::encode_reward_chest(20, &[]).map_err(dbg_error)?,
        ));
        press(&mut app, next, false);
        let first = wire::query_taints(&format!("boss:first{:03}", wire::COOLDOWN_PAGE_SIZE - 1))
            .ok_or("cooldown cursor")?;
        assert_eq!(
            case.feature()?,
            first,
            "rewards reply must not swallow cooldown paging"
        );
        press(&mut app, next, false);
        case.idle("in-flight cooldown click");
        case.outbox
            .boss_encounter_result(&response(accepted, cooldown_page("next")?));
        if accepted {
            press(&mut app, next, false);
            if let Ok(command) = case.outbox.scope_command(&case.receiver) {
                premature.push(command);
            }
        }
        case.before_init(&mut app, next, false)?;
    }
    assert!(
        premature.is_empty(),
        "accepted cooldown reply before projection skipped a page: {premature:?}"
    );
    Ok(())
}

#[test]
fn sweep_cooldown_tracker_uses_the_rendered_page() -> Result<(), Error> {
    use oteryn_client_runtime::boss_encounter as wire;
    use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent};
    for accepted in [false, true] {
        let case = Case::new();
        case.outbox.boss_encounter_initialize(true);
        let open = NormalizedInputEvent::Key {
            code: KeyCode::new(13)?,
            state: ButtonState::Pressed,
            modifiers: Modifiers::NONE
                .with(Modifier::Control)
                .with(Modifier::Alt)
                .with(Modifier::Shift),
            repeat: false,
        };
        assert!(case.link.boss_encounter_input(&[open]));
        assert_eq!(
            case.feature()?,
            wire::query_taints("").ok_or("initial query")?
        );
        case.outbox
            .boss_encounter_result(&response(true, cooldown_page("first")?));
        let mut app = case.app("boss-cooldowns")?;
        let next = control(&mut app, "Next page")?;
        press(&mut app, next, true);
        assert_eq!(
            case.feature()?,
            wire::query_taints(&format!("boss:first{:03}", wire::COOLDOWN_PAGE_SIZE - 1))
                .ok_or("displayed cursor")?
        );
        press(&mut app, next, true);
        case.idle("in-flight tracker click");
        case.outbox
            .boss_encounter_result(&response(accepted, cooldown_page("next")?));
        let premature = if accepted {
            press(&mut app, next, true);
            case.outbox.scope_command(&case.receiver).ok()
        } else {
            None
        };
        case.before_init(&mut app, next, true)?;
        assert!(
            premature.is_none(),
            "tracker Next before projection paged from the unseen cursor: {premature:?}"
        );
    }
    Ok(())
}

#[test]
fn sweep_bosstiary_hazard_does_not_swallow_catalogue_paging() -> Result<(), Error> {
    use oteryn_client_runtime::boss_encounter::catalogue::{Page, Query};
    use oteryn_client_ui::boss_encounter::Intent;
    for accepted in [false, true] {
        let case = Case::new();
        case.outbox.boss_encounter_initialize(true);
        lock(&case.link.mailbox).boss_encounter.gallery_open = true;
        case.link.boss_encounter_request(Intent::Catalogue);
        let _ = case.feature()?;
        let reply = |next| {
            Page {
                next: Some(next),
                points: 0,
                entries: vec![],
            }
            .encode()
            .ok_or("catalogue page")
        };
        case.outbox
            .boss_encounter_result(&response(true, reply(10)?));
        let mut app = case.app("bosstiary")?;
        let next = control(&mut app, "Next page")?;
        case.link.boss_encounter_request(Intent::HazardQuery);
        let _ = case.feature()?;
        case.outbox
            .boss_encounter_result(&response(true, vec![2, 1]));
        press(&mut app, next, false);
        assert_eq!(
            Query::decode(&case.feature()?.payload)
                .ok_or("catalogue query")?
                .after,
            10
        );
        press(&mut app, next, false);
        case.idle("in-flight Bosstiary click");
        case.outbox
            .boss_encounter_result(&response(accepted, reply(20)?));
        if accepted {
            press(&mut app, next, false);
            let premature = case.outbox.scope_command(&case.receiver);
            case.before_init(&mut app, next, false)?;
            assert!(
                premature.is_err(),
                "accepted Bosstiary reply before projection skipped a page: {premature:?}"
            );
        } else {
            case.before_init(&mut app, next, false)?;
        }
    }
    Ok(())
}

#[test]
fn sweep_journal_paging_preserves_newer_spellbook_filters() -> Result<(), Error> {
    use crate::play::feature_0287_actor_spell_catalog::view::SpellbookFilter;
    use oteryn_client_runtime::spell_catalog::spellbook_details::{
        DetailedSpell, PAGE_SIZE, Page, Query,
    };
    let mut unexpected = Vec::new();
    for accepted in [false, true] {
        let case = Case::new();
        case.outbox.bevy_journal_spellbook_select();
        assert!(case.link.spellbook_open());
        let _ = case.feature()?;
        let reply = |page| {
            Page {
                page,
                total: (PAGE_SIZE * 3) as u16,
                entries: (1..=PAGE_SIZE)
                    .map(|index| DetailedSpell {
                        spell: spell(index as u32),
                        vocations: 1,
                        premium: false,
                        magic_level: 0,
                    })
                    .collect(),
            }
            .encode()
            .ok_or("spellbook page")
        };
        case.outbox
            .bevy_journal_spellbook_result(&response(true, reply(0)?));
        let mut app = case.app("journal")?;
        let next = control(&mut app, "Next")?;
        press(&mut app, next, false);
        assert_eq!(
            Query::decode(&case.feature()?.payload)
                .ok_or("page query")?
                .page,
            1
        );
        press(&mut app, next, false);
        case.idle("in-flight spellbook paging");
        case.outbox
            .bevy_journal_spellbook_result(&response(accepted, reply(1)?));
        app.update();
        let next = control(&mut app, "Next")?;
        let filter = SpellbookFilter {
            search: "heal".into(),
            ..Default::default()
        };
        assert!(case.link.spellbook_request(filter.clone(), 0));
        let _ = case.feature()?;
        case.outbox
            .bevy_journal_spellbook_result(&response(accepted, reply(0)?));
        press(&mut app, next, false);
        if let Ok(command) = case.outbox.scope_command(&case.receiver) {
            unexpected.push(format!("{accepted}: {command:?}"));
        }
        assert_eq!(
            case.link.spellbook_state().filter,
            filter,
            "stale Next changed the newer search"
        );
        case.before_init(&mut app, next, false)?;
    }
    assert!(
        unexpected.is_empty(),
        "stale Next after filtered reply: {unexpected:?}"
    );
    Ok(())
}

fn catalogue(count: u32) -> Result<Vec<u8>, Error> {
    use oteryn_session::spell_catalog::encode_catalog;
    let entries = (1..=count).map(spell).collect::<Vec<_>>();
    encode_catalog(&entries).map_err(|error| dbg_error(error).into())
}

fn spell(cast_index: u32) -> oteryn_session::spell_catalog::SpellCatalogEntry {
    oteryn_session::spell_catalog::SpellCatalogEntry {
        cast_index,
        name: format!("Heal {cast_index}"),
        words: format!("test {cast_index}"),
        level: 1,
        mana: 0,
        mana_percent: false,
        soul: 0,
        learned: true,
        available: true,
        cooldown_groups: Vec::new(),
        rune_item: None,
        needs_direction: None,
        target_or_direction: None,
    }
}

fn replace_catalogue(case: &Case, count: u32) -> Result<(), Error> {
    case.outbox.push(vec![SessionEvent::GatedSnapshotReplaced(
        oteryn_session::AppliedDelta {
            server_sequence: 2,
            base_revision: 1,
            new_revision: 2,
            value: oteryn_session::GatedSnapshot {
                domain_id: 100,
                snapshot_type: 1,
                revision: 2,
                payload: catalogue(count)?,
            },
        },
    )]);
    assert_eq!(
        case.link.spell_catalog_panel().catalog.entries().len(),
        count as usize
    );
    Ok(())
}

#[test]
fn sweep_fallback_spell_catalogue_replacement_waits_for_projection() -> Result<(), Error> {
    let case = Case::new();
    case.outbox
        .spell_catalog_initialize(true, Some(catalogue(1)?))?;
    case.link.spell_catalog_open();
    let mut app = case.app("journal")?;
    let next = control(&mut app, "Next")?;
    press(&mut app, next, false);
    assert_eq!(case.link.spell_catalog_panel().page, 0);
    replace_catalogue(&case, 33)?;
    press(&mut app, next, false);
    let premature = case.link.spell_catalog_panel().page;
    app.update();
    let rendered_replacement = app
        .world_mut()
        .query::<&Text>()
        .iter(app.world())
        .any(|text| text.0.contains("33 matching spells · Page 1 / 3"));
    let next = control(&mut app, "Next")?;
    case.before_init(&mut app, next, false)?;
    assert_eq!(
        premature, 0,
        "old fallback Next advanced the unseen catalogue"
    );
    assert!(
        rendered_replacement,
        "the replacement did not render on its first page"
    );
    Ok(())
}

#[test]
fn sweep_stash_paging_ignores_unrelated_feedback() -> Result<(), Error> {
    use oteryn_client_runtime::stash::{StashResponse, stash};
    for accepted in [false, true] {
        let case = Case::new();
        case.outbox.stash_initialize(true);
        case.link.open_stash();
        let _ = case.command()?;
        let reply = |status, page| StashResponse {
            status,
            reply: stash::StashReply {
                outcome: stash::StashOutcome::Opened,
                stowed_quantity: 0,
                transaction: None,
                page,
                has_more: true,
                rows: vec![],
            },
        };
        case.outbox.stash_result(&reply(CommandStatus::Accepted, 0));
        let mut app = case.app("stash")?;
        let next = control(&mut app, "Next")?;
        lock(&case.link.mailbox).stash.feedback = Some("Row prices updated".into());
        press(&mut app, next, false);
        let request = case.outbox.scope_command(&case.receiver);
        let stash = request
            .as_ref()
            .ok()
            .cloned()
            .and_then(|marker| case.outbox.stash_fixture_request(marker));
        if let Some(request) = &stash {
            assert_eq!(request.intent.page, 1);
            press(&mut app, next, false);
            case.idle("in-flight stash paging");
            case.outbox.stash_result(&reply(
                if accepted {
                    CommandStatus::Accepted
                } else {
                    CommandStatus::Rejected
                },
                1,
            ));
        }
        case.before_init(&mut app, next, false)?;
        assert!(
            stash.is_some(),
            "stash feedback swallowed Next: {request:?}"
        );
    }
    Ok(())
}

#[test]
fn sweep_store_browse_paging_ignores_unrelated_feedback() -> Result<(), Error> {
    use oteryn_client_runtime::{cui3::store::browse, server_mechanic};
    for accepted in [false, true] {
        let case = Case::new();
        case.outbox.store_initialize(true, false);
        case.link.store_set_open(true);
        let _ = case.command()?;
        let reply = |accepted, next: &str| -> Result<(), Error> {
            case.outbox
                .store_result(&server_mechanic::ServerMechanicResponse {
                    command_id: 1,
                    server_sequence: 1,
                    status: if accepted {
                        server_mechanic::CommandStatus::Accepted
                    } else {
                        server_mechanic::CommandStatus::Rejected
                    },
                    payload: browse::Page {
                        categories: vec![],
                        products: vec![],
                        next: next.into(),
                        total: 0,
                        transferable: 0,
                        transferable_known: true,
                    }
                    .encode()
                    .map_err(dbg_error)?,
                });
            Ok(())
        };
        reply(true, "page-two")?;
        let mut app = case.app("store")?;
        let next = control(&mut app, "Next page")?;
        lock(&case.link.mailbox).store.feedback = Some("Balance updated".into());
        press(&mut app, next, false);
        let request = case.outbox.scope_command(&case.receiver);
        if let Ok(PlayCommand::ServerMechanic(request)) = &request {
            assert_eq!(
                browse::Query::decode(&request.payload)
                    .map_err(dbg_error)?
                    .cursor,
                "page-two"
            );
            press(&mut app, next, false);
            case.idle("in-flight store paging");
            reply(accepted, "page-three")?;
        }
        case.before_init(&mut app, next, false)?;
        assert!(
            matches!(request, Ok(PlayCommand::ServerMechanic(_))),
            "unrelated Store feedback swallowed Next: {request:?}"
        );
    }
    Ok(())
}

#[test]
fn cyclo4_store_refused_next_leaves_previous_pointing_to_page_one() -> Result<(), Error> {
    use oteryn_client_runtime::{cui3::store::browse, server_mechanic};

    let case = Case::new();
    let cursor = || -> Result<String, Error> {
        let PlayCommand::ServerMechanic(request) = case.command()? else {
            return Err("expected Store browse command".into());
        };
        assert_eq!(request.command_type, browse::COMMAND_TYPE);
        Ok(browse::Query::decode(&request.payload)
            .map_err(dbg_error)?
            .cursor)
    };
    let reply = |status, next: &str| -> Result<(), Error> {
        case.outbox
            .store_result(&server_mechanic::ServerMechanicResponse {
                command_id: 1,
                server_sequence: 1,
                status,
                payload: if status == server_mechanic::CommandStatus::Accepted {
                    browse::Page {
                        categories: vec![],
                        products: vec![],
                        next: next.into(),
                        total: 0,
                        transferable: 0,
                        transferable_known: true,
                    }
                    .encode()
                    .map_err(dbg_error)?
                } else {
                    Vec::new()
                },
            });
        Ok(())
    };

    case.outbox.store_initialize(true, false);
    case.link.store_set_open(true);
    assert_eq!(cursor()?, "");
    reply(server_mechanic::CommandStatus::Accepted, "page-two")?;
    let first = case.link.store_panel().browser;
    let mut app = case.app("store")?;
    let next = control(&mut app, "Next page")?;
    press(&mut app, next, false);
    assert_eq!(cursor()?, "page-two");
    reply(server_mechanic::CommandStatus::Rejected, "")?;
    let refused = case.link.store_panel().browser;
    assert_eq!(refused.page, first.page);
    app.update();
    let retry = control(&mut app, "Next page")?;
    press(&mut app, retry, false);
    assert_eq!(cursor()?, "page-two");
    reply(server_mechanic::CommandStatus::Accepted, "")?;
    app.update();
    let previous = control(&mut app, "Previous page")?;
    press(&mut app, previous, false);
    assert_eq!(
        cursor()?,
        "",
        "Previous must request page one after the retry"
    );
    reply(server_mechanic::CommandStatus::Accepted, "page-two")?;
    assert_eq!(case.link.store_panel().browser.page, first.page);
    assert_eq!(refused.cursors, first.cursors);
    assert_eq!(case.link.store_panel().browser.cursors, first.cursors);
    Ok(())
}

/// The next page of a town follows by itself, once, whatever else the catalogue says.
#[test]
fn sweep_house_catalogue_paging_preserves_drafts() -> Result<(), Error> {
    use oteryn_session::property_services::house;
    const TOWN: &str = "cyclopedia.houses.town";
    /// Thais, after "Own Houses" and fifteen other towns.
    const THAIS: usize = 16;
    let cursor = |request: &FeatureCommand| -> Result<Option<String>, Error> {
        assert_eq!(request.kind, house::COMMAND_TYPE_HOUSE_QUERY);
        Ok(house::decode_house_query(&request.payload)
            .map_err(dbg_error)?
            .cursor)
    };
    for accepted in [false, true] {
        let case = Case::new();
        case.link.bevy_house_browser_fixture();
        let mut app = case.app("houses")?;
        let own = case.feature()?;
        assert_eq!(own.kind, oteryn_client_runtime::house::house_sale::COMMAND);
        case.outbox
            .properties_result(&own, &response(false, Vec::new()));
        // The refusal of the own houses is no reason to ask for them again.
        app.update();
        case.idle("refused own houses");
        choose(&mut app, TOWN, THAIS)?;
        app.update();
        let first = case.feature()?;
        assert_eq!(cursor(&first)?, None);
        let page = house::encode_house_page(
            &[house::HouseSummary {
                details: None,
                house: "oteryn:house.test".into(),
                kind: house::HouseKind::PrivateHouse,
                state: 3,
                rent: 1_000,
                revision: 1,
                acl_revision: 1,
                owned: false,
                move_out_ms: None,
                price: 0,
                ends_ms: None,
                own_maximum: None,
            }],
            Some("oteryn:house.test"),
            false,
        )
        .map_err(dbg_error)?;
        case.outbox.properties_result(&first, &response(true, page));
        lock(&case.link.mailbox).properties.house.model.feedback =
            "Entrance metadata updated".into();
        app.update();
        let next = case.feature()?;
        assert_eq!(cursor(&next)?.as_deref(), Some("oteryn:house.test"));
        app.update();
        case.idle("in-flight house catalogue paging");
        case.outbox
            .properties_result(&next, &response(accepted, vec![8, 1]));
        case.before_init_with(&mut app, |app| {
            let _ = choose(app, TOWN, THAIS);
        })?;
    }
    Ok(())
}

#[test]
fn sweep_house_ownership_controls_do_not_skip_unprojected_pages() -> Result<(), Error> {
    use oteryn_client_runtime::house::house_sale as wire;
    let case = Case::new();
    case.link.bevy_house_list_fixture();
    lock(&case.link.mailbox)
        .properties
        .house
        .ownership
        .model
        .admitted(&[wire::CAPABILITY]);
    // The tab opens with the player's own houses.
    let mut app = case.app("houses")?;
    let initial = case.feature()?;
    let reply = |key: &str| {
        wire::encode_reply(&wire::HouseSaleReply {
            now_unix_ms: 1,
            has_more: true,
            rows: vec![wire::HouseSaleRow {
                house: key.into(),
                name: "A house".into(),
                revision: 1,
                owner: String::new(),
                recipient: String::new(),
                transfer_state: 0,
                due_at_unix_ms: 0,
                price: 0,
                rent: 0,
                allowed: 0,
                move_out_state: 0,
            }],
        })
        .map_err(dbg_error)
    };
    case.outbox.properties_result(
        &initial,
        &response(true, reply("oteryn:content.house.first")?),
    );
    app.update();
    // The line below the only house turns the page.
    let turn = |app: &mut App| choose(app, "cyclopedia.houses.list", 1);
    turn(&mut app)?;
    let request = case.feature()?;
    turn(&mut app)?;
    case.idle("in-flight ownership paging");
    case.outbox
        .properties_result(&request, &response(false, vec![]));
    turn(&mut app)?;
    case.idle("ownership refusal invalidated the old cursor");
    case.link.house_ownership_open();
    let reset = case.feature()?;
    case.outbox.properties_result(
        &reset,
        &response(true, reply("oteryn:content.house.first")?),
    );
    app.update();
    lock(&case.link.mailbox)
        .properties
        .house
        .ownership
        .model
        .feedback = "Ownership notice updated".into();
    turn(&mut app)?;
    let request = case.feature()?;
    case.outbox.properties_result(
        &request,
        &response(true, reply("oteryn:content.house.second")?),
    );
    turn(&mut app)?;
    case.idle("ownership Next after the accepted reply before projection");
    case.before_init_with(&mut app, |app| {
        let _ = turn(app);
    })
}

/// The next page of the area list follows by itself, once.
#[test]
fn sweep_atlas_geometry_paging_ignores_unrelated_reply_fields() -> Result<(), Error> {
    atlas_paging(true)
}
/// So does the next page of the atlas of all areas.
#[test]
fn sweep_cyclopedia_map_region_paging_ignores_unrelated_reply_fields() -> Result<(), Error> {
    atlas_paging(false)
}
fn atlas_paging(geometry_list: bool) -> Result<(), Error> {
    use oteryn_client_runtime::cyclopedia_map::{geometry, region_atlas};
    for accepted in [false, true] {
        let case = Case::new();
        case.outbox.bevy_cyclopedia_map_selected();
        {
            let mut mailbox = lock(&case.link.mailbox);
            let panel = &mut mailbox.properties.cyclopedia_map;
            panel.geometry.open = true;
            if geometry_list {
                panel.geometry.next_areas = Some(1);
                panel.geometry.areas = vec![geometry::Area {
                    id: 1,
                    parent: 0,
                    name: "Harbour".into(),
                }];
            }
            panel.region_atlas = Some(region_atlas::Page {
                next: Some(1),
                areas: vec![],
                runs: vec![],
            });
        }
        let mut app = case.app("atlas")?;
        if !geometry_list {
            let areas = control(&mut app, "Show every area")?;
            app.world_mut().trigger(ValueChange {
                source: areas,
                value: true,
                is_final: true,
            });
            app.update();
        }
        let request = case.feature()?;
        lock(&case.link.mailbox)
            .properties
            .cyclopedia_map
            .speed_bonus = Some(10);
        app.update();
        case.idle("in-flight atlas paging");
        let payload = if geometry_list {
            let asked = geometry::decode_request(&request.payload).map_err(dbg_error)?;
            assert_eq!(asked.after, 1);
            geometry::encode_reply(&geometry::Reply::Areas(geometry::AreaPage {
                parent: 0,
                after: 1,
                next: None,
                areas: vec![],
            }))
            .map_err(dbg_error)?
        } else {
            assert_eq!(
                request.payload,
                oteryn_client_runtime::cyclopedia_map::request(5, 1)
                    .map_err(dbg_error)?
                    .1
            );
            region_atlas::encode(&region_atlas::Page {
                next: None,
                areas: vec![],
                runs: vec![],
            })
            .map_err(dbg_error)?
        };
        case.outbox
            .bevy_cyclopedia_map_reply(&request, &response(accepted, payload));
        case.before_init_with(&mut app, |app| app.update())?;
    }
    Ok(())
}

#[test]
fn sweep_outfit_gallery_next_keeps_the_displayed_offset() -> Result<(), Error> {
    use oteryn_client_runtime::cyclopedia_character::gallery as wire;
    for accepted in [false, true] {
        let case = Case::new();
        case.outbox.cyclopedia_character_initialize(true);
        lock(&case.link.mailbox).properties.appearance.open = true;
        let page = |offset| wire::Page {
            offset,
            total: 80,
            entries: (0..wire::PAGE_SIZE)
                .map(|i| wire::Entry {
                    kind: wire::Kind::Familiar,
                    key: format!("familiar:{i:02}"),
                    look_type: 1 + i as u32,
                })
                .collect(),
        };
        lock(&case.link.mailbox).cyclopedia_character.gallery.page = Some(page(0));
        let mut app = case.app("outfit")?;
        let next = control(&mut app, "Next gallery page")?;
        press(&mut app, next, false);
        let request = case.feature()?;
        assert_eq!(request.payload, wire::request(wire::PAGE_SIZE as u16));
        let flight = case
            .outbox
            .start_cyclopedia_exchange(&request)
            .ok_or("outfit exchange")?;
        press(&mut app, next, false);
        case.idle("in-flight Outfit gallery paging");
        case.outbox.cyclopedia_reply(
            flight,
            &response(
                accepted,
                page(wire::PAGE_SIZE as u16).encode().map_err(dbg_error)?,
            ),
        );
        let duplicate = case.outbox.scope_command(&case.receiver);
        case.before_init(&mut app, next, false)?;
        assert!(
            duplicate.is_err(),
            "Outfit Next duplicated its rendered page: {duplicate:?}"
        );
    }
    Ok(())
}

#[test]
fn cyclo4_outfit_replays_the_in_flight_gallery_offset_once_after_init() -> Result<(), Error> {
    use oteryn_client_runtime::cyclopedia_character::gallery as wire;

    let case = Case::new();
    case.outbox.cyclopedia_character_initialize(true);
    let offset = wire::PAGE_SIZE as u16;
    {
        let mut mailbox = lock(&case.link.mailbox);
        mailbox.properties.appearance.open = true;
        mailbox.cyclopedia_character.gallery.page = Some(wire::Page {
            offset: 0,
            total: offset + 1,
            entries: vec![],
        });
    }
    let mut app = case.app("outfit")?;
    let next = control(&mut app, "Next gallery page")?;
    press(&mut app, next, false);
    let source = case.feature()?;
    assert_eq!(source.payload, wire::request(offset));
    let _source_exchange = case
        .outbox
        .start_cyclopedia_exchange(&source)
        .ok_or("source exchange")?;

    let mut destination = super::cyclopedia_lifecycle::destination(2);
    super::cyclopedia_lifecycle::queue_scope_replacement(&mut destination)?;
    assert!(case.outbox.scope_publish(&mut destination));
    case.link.scope_presented(destination.scope.session);
    case.idle("Outfit replay before destination initialization");
    crate::play::session_initialize::initialize_scope(&destination, &case.outbox)?;
    let replay = case
        .feature()
        .map_err(|_| "missing Outfit gallery replay")?;
    assert_eq!(replay, source);
    let exchange = case
        .outbox
        .start_cyclopedia_exchange(&replay)
        .ok_or("destination exchange")?;
    case.outbox.cyclopedia_reply(
        exchange,
        &response(
            true,
            wire::Page {
                offset,
                total: offset + 1,
                entries: vec![wire::Entry {
                    kind: wire::Kind::Familiar,
                    key: "destination-familiar".into(),
                    look_type: 1,
                }],
            }
            .encode()
            .map_err(dbg_error)?,
        ),
    );
    assert_eq!(
        case.link
            .outfit_gallery()
            .0
            .page
            .ok_or("destination page")?
            .offset,
        offset
    );
    case.idle("Outfit replay must run once");
    Ok(())
}

#[test]
fn sweep_journal_quest_pages_advance_one_visible_page() -> Result<(), Error> {
    use oteryn_client_runtime::quest_log::{QuestListEntry, QuestState};
    let case = Case::new();
    case.outbox.quest_initialize(QuestState {
        selected: true,
        revision: Some(1),
        list: (1..=100)
            .map(|quest_index| QuestListEntry {
                quest_index,
                completed: false,
            })
            .collect(),
        ..Default::default()
    });
    case.link.quest_set_open(true);
    let mut app = case.app("journal")?;
    let next = control(&mut app, "Next")?;
    press(&mut app, next, false);
    press(&mut app, next, false);
    case.idle("local quest paging");
    app.update();
    let correct = app
        .world_mut()
        .query::<&Text>()
        .iter(app.world())
        .any(|text| text.0.contains("Page 2 / 4"));
    case.before_init(&mut app, next, false)?;
    assert!(
        correct,
        "two clicks on the same rendered quest page skipped page 2"
    );
    Ok(())
}

#[test]
fn pr3822_quest_next_cannot_jump_after_a_list_shrinks_and_grows() -> Result<(), Error> {
    use oteryn_client_runtime::quest_log::{QuestListEntry, QuestState};
    let case = Case::new();
    let state = |count, revision| QuestState {
        selected: true,
        revision: Some(revision),
        list: (1..=count)
            .map(|quest_index| QuestListEntry {
                quest_index,
                completed: false,
            })
            .collect(),
        ..Default::default()
    };
    case.outbox.quest_initialize(state(33, 1));
    case.link.quest_set_open(true);
    let mut app = case.app("journal")?;
    let next = control(&mut app, "Next")?;
    case.outbox.quest_initialize(state(32, 2));
    press(&mut app, next, false);
    app.update();
    case.outbox.quest_initialize(state(33, 3));
    app.update();
    assert!(
        app.world_mut()
            .query::<&Text>()
            .iter(app.world())
            .any(|text| text.0.contains("Page 1 / 2")),
        "the list growing again advanced the page"
    );
    Ok(())
}
