//! The spell list in the sidebar and its expanded window on a real session, by the mouse.
use super::{full::Choice, *};
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, scenario},
    game_ui::live_client_tests::{
        Live,
        batch17_script::{Answer, Played, fault},
        texts,
    },
};
use bevy::ui::UiGlobalTransform;
use oteryn_protocol_oteryn::{
    cyclopedia_character::{
        COMMAND_TYPE_CYCLOPEDIA_CHARACTER_TAB as TAB, CharacterTab, GeneralStats, TabExtension,
        TabView, decode_tab_request,
    },
    skill_display::{COMMAND_TYPE_SKILL_DISPLAY_QUERY as SKILLS, SkillDisplay},
    skill_progress::{SkillProgress, SkillProgressSnapshot},
    spellbook_details::{
        COMMAND_TYPE_SPELLBOOK_QUERY as BOOK, DetailedSpell, PAGE_SIZE, Page, Query as BookQuery,
    },
};
use oteryn_session::test_support::wire::{
    DomainSnapshot, actor_spell, actor_spell_catalog as catalog, item_view, presentation,
};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

/// The spell list, its detail pages, the skill display and the vocation of the character tab.
const CAPABILITIES: [u32; 9] = [4, 6, 15, 23, 199, 287, 370, 449, 487];
const LEVEL: u16 = 20;
const MANA: u32 = 45;
/// The vocation id of a knight on the wire.
const KNIGHT: u8 = 6;

const BERSERK: u32 = 1;
const BRUTAL: u32 = 2;
const CURE: u32 = 3;
const HASTE: u32 = 4;
const LIGHT: u32 = 5;
/// The own spells by name, as the expanded list shows them.
const OWN: [u32; 5] = [BERSERK, BRUTAL, CURE, HASTE, LIGHT];

const KNIGHTS: u16 = 0b000_0110_0000;
const EVERY: u16 = 0b111_1111_1110;
const HEALERS: u16 = EVERY & !KNIGHTS;

/// `content/abilities/definitions/player-spells.json`: level, mana, group (1 attack, 2 healing,
/// 3 support), vocations and Premium. A knight below the level has not learned Berserk.
fn spells() -> Vec<DetailedSpell> {
    let spell = |cast_index: u32,
                 [name, words]: [&str; 2],
                 [level, mana, group]: [u32; 3],
                 vocations: u16| {
        let learned = vocations & KNIGHTS != 0 && level <= u32::from(LEVEL);
        DetailedSpell {
            spell: SpellCatalogEntry {
                cast_index,
                name: name.into(),
                words: words.into(),
                level,
                mana,
                mana_percent: false,
                soul: 0,
                learned,
                available: learned,
                cooldown_groups: vec![group],
                rune_item: None,
                needs_direction: None,
                target_or_direction: None,
            },
            vocations,
            premium: cast_index == BERSERK,
            magic_level: 0,
        }
    };
    vec![
        spell(BERSERK, ["Berserk", "exori"], [35, 125, 1], KNIGHTS),
        spell(BRUTAL, ["Brutal Strike", "exori ico"], [16, 30, 1], KNIGHTS),
        spell(CURE, ["Cure Poison", "exana pox"], [10, 30, 2], EVERY),
        spell(HASTE, ["Haste", "utani hur"], [14, 60, 3], EVERY),
        spell(LIGHT, ["Light", "utevo lux"], [8, 20, 3], EVERY),
        spell(6, ["Light Healing", "exura"], [8, 20, 2], HEALERS),
    ]
}

/// `page` (`dispatch`, `spellbook_details.rs`): the spells of every vocation that match.
fn book(payload: &[u8]) -> Result<Vec<u8>, String> {
    let query = BookQuery::decode(payload).ok_or("spellbook query")?;
    let entries: Vec<_> = spells()
        .into_iter()
        .filter(|entry| query.matches(entry))
        .collect();
    let page = Page {
        page: query.page,
        total: u16::try_from(entries.len()).map_err(fault)?,
        entries: entries
            .into_iter()
            .skip(usize::from(query.page) * PAGE_SIZE)
            .take(PAGE_SIZE)
            .collect(),
    };
    page.encode().ok_or_else(|| "spellbook page".into())
}

fn skills() -> Result<Vec<u8>, String> {
    let progress = SkillProgress {
        level: 10,
        progress: 0,
        required: 100,
        percent: 0,
    };
    SkillDisplay {
        trained: SkillProgressSnapshot {
            skills: [progress; 8],
        },
        level: u32::from(LEVEL),
        experience: 98_800,
        level_percent: 0,
        loyalty_bonus_percent: 0,
        loyalty_levels: [10; 8],
        current_levels: Some([10; 8]),
    }
    .encode()
    .ok_or_else(|| "skill display".into())
}

/// The character tab of the server (`dispatch-progression`, `cyclopedia_character.rs`).
fn character(payload: &[u8]) -> Result<Answer, String> {
    if decode_tab_request(payload).map_err(fault)?.tab != CharacterTab::GeneralStats {
        return Ok(Answer::reject(Vec::new()));
    }
    TabView::GeneralStats(GeneralStats {
        experience: 98_800,
        level: u32::from(LEVEL),
        magic_level: 10,
        skills: [10; 7],
        stamina_minutes: 2_520,
        offline_training_minutes: 720,
        last_vitals: None,
    })
    .encode_extended(&TabExtension {
        vocation_id: Some(KNIGHT),
        deaths: None,
    })
    .map(Answer::accept)
    .map_err(fault)
}

/// A knight in the game; the server refuses the detail pages while `refuses` holds, as it does
/// when it cannot read the known spells (`spellbook_details_page` without a catalogue).
fn join(size: [u32; 2], refuses: Arc<AtomicBool>) -> TestResult<Played> {
    let vitals = actor_spell::encode_actor_vitals(&oteryn_session::ActorVitals {
        health: 185,
        max_health: 185,
        mana: MANA,
        max_mana: 90,
        soul: 100,
        ..default()
    })
    .map_err(fault)?;
    let inventory =
        item_view::encode_character_inventory(&item_view::CharacterInventory::default())
            .map_err(fault)?;
    let container =
        item_view::encode_open_container(&item_view::OpenContainer::default()).map_err(fault)?;
    let batches = presentation::encode_presentation_snapshot();
    let cooldowns = presentation::encode_actor_cooldowns(&oteryn_session::ActorCooldowns {
        server_now_ms: 1_000,
        rtt_ms: None,
        entries: Vec::new(),
    })
    .map_err(fault)?;
    // `catalog_with_visibility` (`dispatch-combat`): the spells of the own vocation only.
    let own: Vec<_> = spells()
        .into_iter()
        .filter(|entry| entry.vocations & KNIGHTS != 0)
        .map(|entry| entry.spell)
        .collect();
    let own = catalog::encode_catalog(&own).map_err(fault)?;
    let domains = [
        (3, &vitals),
        (9, &inventory),
        (11, &container),
        (19, &batches),
        (20, &cooldowns),
        (100, &own),
    ]
    .map(|(domain_id, payload)| DomainSnapshot {
        domain_id,
        revision: 1,
        snapshot_type: 1,
        payload,
    });
    let mut played = Played::new(
        size,
        &CAPABILITIES,
        &domains,
        move |kind, payload| match kind {
            BOOK if refuses.load(Ordering::SeqCst) => Ok(Answer::reject(Vec::new())),
            BOOK => book(payload).map(Answer::accept),
            SKILLS => skills().map(Answer::accept),
            TAB => character(payload),
            _ => Ok(Answer::reject(Vec::new())),
        },
    )?;
    played.client.wait("the level and the spells", |app| {
        Live::play(app).is_some_and(|play| {
            play.link.spellbook_state().selected
                && play.link.spellbook_actor_level() == Some(u32::from(LEVEL))
                && play.link.spell_catalog_panel().catalog.entries().len() == OWN.len()
        })
    })?;
    Ok(played)
}

fn control(app: &mut App, wanted: fn(&Action) -> bool) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Action)>()
        .iter(world)
        .find_map(|(entity, action)| wanted(action).then_some(entity))
}

/// Clicks the control of the sidebar.
fn press(played: &mut Played, what: &str, wanted: fn(&Action) -> bool) -> TestResult {
    let find = |app: &mut App| control(app, wanted);
    played.client.scroll_sidebar_to(what, find)?;
    played.client.click(what, find)
}

/// The sidebar shows this spell at this place of the list.
fn card(played: &mut Played, title: &str, place: &str) -> TestResult {
    let mut shown = String::new();
    played
        .client
        .wait(title, |app| {
            let world = app.world_mut();
            let root = world
                .query_filtered::<Entity, With<Results>>()
                .iter(world)
                .next();
            shown = root.map_or_else(String::new, |root| texts(app.world(), root));
            [title, place]
                .iter()
                .all(|part| shown.lines().any(|line| line == *part))
        })
        .map_err(|error| format!("{error} at {place}: {shown:?}").into())
}

fn asked(played: &mut Played) -> TestResult {
    let query = BookQuery::decode(&played.sent(BOOK)?).ok_or("spellbook query")?;
    assert_eq!(query, BookQuery::default());
    Ok(())
}

fn exists<C: Component>(app: &mut App) -> bool {
    let world = app.world_mut();
    world.query::<&C>().iter(world).next().is_some()
}

#[test]
fn the_sidebar_list_is_searched_limited_to_the_level_folded_and_closed() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut played = join(size, Arc::default())?;
            played.open("shell.spells")?;
            asked(&mut played)?;
            card(&mut played, "Light", "1 / 5")?;
            for name in ["Light", "Cure Poison", "Haste", "Brutal Strike", "Berserk"] {
                card(&mut played, name, "1 / 5")?;
            }
            press(&mut played, "the second spell", |action| {
                matches!(action, Action::Pick(1))
            })?;
            card(&mut played, "Cure Poison", "2 / 5")?;
            card(&mut played, "30 / 0", "10")?;
            press(&mut played, "the first spell", |action| {
                matches!(action, Action::Pick(0))
            })?;
            card(&mut played, "Light", "1 / 5")?;

            // The words of the two attack spells; one of them is above the own level.
            let search = |app: &mut App| {
                let world = app.world_mut();
                world
                    .query_filtered::<Entity, With<Search>>()
                    .iter(world)
                    .next()
            };
            played.client.scroll_sidebar_to("the search", search)?;
            played.client.option_type("the search", search, "exori")?;
            card(&mut played, "Brutal Strike", "1 / 2")?;
            press(&mut played, "the second spell", |action| {
                matches!(action, Action::Pick(1))
            })?;
            card(&mut played, "Berserk", "2 / 2")?;
            press(&mut played, "the level", |action| {
                matches!(action, Action::Level)
            })?;
            card(&mut played, "Brutal Strike", "1 / 1")?;
            press(&mut played, "clear", |action| {
                matches!(action, Action::Clear)
            })?;
            card(&mut played, "Light", "1 / 4")?;
            press(&mut played, "the level", |action| {
                matches!(action, Action::Level)
            })?;
            card(&mut played, "Light", "1 / 5")?;

            let fold = |action: &Action| matches!(action, Action::Minimise);
            press(&mut played, "fold", fold)?;
            played.texts("the folded list", |texts| {
                texts.iter().all(|text| text != "1 / 5")
            })?;
            press(&mut played, "unfold", fold)?;
            played.texts("the list again", |texts| {
                texts.iter().any(|text| text == "1 / 5")
            })?;
            assert!(played.unread(BOOK).is_empty(), "a filter asked the server");

            // The list answers beside the open options too.
            let app = &mut played.client.app;
            app.world_mut()
                .non_send_mut::<crate::bevy_shell::owner::HostOwner>()
                .open_graphics();
            app.update();
            let entity = control(app, fold).ok_or("the fold button")?;
            app.world_mut()
                .trigger(bevy::ui_widgets::Activate { entity });
            played.texts("folded beside the options", |texts| {
                texts.iter().all(|text| text != "1 / 5")
            })?;
            let app = &mut played.client.app;
            app.world_mut()
                .non_send_mut::<crate::bevy_shell::owner::HostOwner>()
                .cancel();
            app.update();
            press(&mut played, "unfold after the options", fold)?;

            press(&mut played, "close", |action| {
                matches!(action, Action::Close)
            })?;
            played
                .client
                .wait("the list closed", |app| !exists::<Root>(app))?;
            played.open("shell.spells")?;
            asked(&mut played)?;
            card(&mut played, "Light", "1 / 5")?;
            press(&mut played, "the spellbook", |action| {
                matches!(action, Action::Journal)
            })?;
            asked(&mut played)?;
            played.client.wait("the spellbook window", |app| {
                Live::play(app).is_some_and(|play| play.link.spellbook_window_open())
            })?;
        }
        Ok(())
    })
}

fn choice(app: &mut App, wanted: Choice) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Action)>()
        .iter(world)
        .find_map(|(entity, action)| {
            matches!(action, Action::Expanded(choice) if *choice == wanted).then_some(entity)
        })
}

fn choose(played: &mut Played, wanted: Choice) -> TestResult {
    played
        .client
        .option_press("a choice of the spell list", |app| choice(app, wanted))
}

/// The rows of the expanded list from top to bottom.
fn rows(app: &mut App) -> Vec<u32> {
    let world = app.world_mut();
    let mut rows: Vec<_> = world
        .query::<(&Action, &UiGlobalTransform)>()
        .iter(world)
        .filter_map(|(action, place)| match action {
            Action::Expanded(Choice::Select(id)) => Some((place.translation.y, *id)),
            _ => None,
        })
        .collect();
    rows.sort_by(|a, b| a.0.total_cmp(&b.0));
    rows.into_iter().map(|(_, id)| id).collect()
}

fn lists(played: &mut Played, wanted: &[u32]) -> TestResult {
    let mut shown = Vec::new();
    played
        .client
        .wait("the listed spells", |app| {
            shown = rows(app);
            shown == wanted
        })
        .map_err(|error| format!("{error}: {shown:?}, not {wanted:?}").into())
}

/// Opens the sidebar list and expands it.
fn expand(played: &mut Played) -> TestResult {
    played.open("shell.spells")?;
    asked(played)?;
    card(played, "Light", "1 / 5")?;
    press(played, "Show More", |action| matches!(action, Action::More))?;
    lists(played, &OWN)
}

#[test]
fn the_expanded_list_keeps_the_spells_of_every_filter_and_shows_the_chosen_one() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut played = join(size, Arc::default())?;
            expand(&mut played)?;
            // The box of the own vocation is chosen, as OTClient's `selectDefaultVocation` does.
            played.client.wait("the own vocation", |app| {
                let world = app.world_mut();
                world
                    .query_filtered::<&Action, With<bevy::ui::Checked>>()
                    .iter(world)
                    .any(|action| matches!(action, Action::Expanded(Choice::Family(KNIGHT))))
            })?;
            // The list starts at the spell of the sidebar, which is the last one by name.
            let start = played
                .client
                .app
                .world()
                .resource::<crate::bevy_shell::game_ui::spell_dock_state::Dock>()
                .expanded
                .as_ref()
                .and_then(|list| list.selection);
            assert_eq!(start, Some(LIGHT));
            for (filter, wanted) in [
                (Choice::Level, "Hide spells for higher exp. levels"),
                (Choice::Mine, "Hide spells for other vocations"),
            ] {
                let button = choice(&mut played.client.app, filter).ok_or("filter")?;
                let hint = played
                    .client
                    .app
                    .world()
                    .get::<crate::bevy_shell::hints::Hint>(button);
                assert_eq!(hint.map(|hint| hint.0.as_str()), Some(wanted));
            }
            choose(&mut played, Choice::Select(BRUTAL))?;
            played.texts("the chosen spell", |texts| {
                texts.iter().any(|text| text == "Knight")
                    && texts.iter().any(|text| text == "30 / 0")
            })?;

            let steps: [(Choice, &[u32]); 12] = [
                (Choice::Family(2), &[CURE, HASTE, LIGHT]),
                (Choice::Group(3), &[HASTE, LIGHT]),
                (Choice::Family(0), &[HASTE, LIGHT]),
                (Choice::Group(1), &[BERSERK, BRUTAL]),
                (Choice::Premium(Some(true)), &[BERSERK]),
                (Choice::Premium(Some(false)), &[BRUTAL]),
                (Choice::Clear, &OWN),
                // 45 mana: enough for all of the own level but Haste.
                (Choice::Available, &[BRUTAL, CURE, LIGHT]),
                (Choice::Available, &OWN),
                (Choice::Mine, &OWN),
                (Choice::Level, &[BRUTAL, CURE, HASTE, LIGHT]),
                (Choice::Premium(Some(true)), &[]),
            ];
            for (choice, left) in steps {
                choose(&mut played, choice)?;
                lists(&mut played, left)?;
            }
            played.texts("no spell is left", |texts| {
                texts.iter().any(|text| text == "No matches")
            })?;
            choose(&mut played, Choice::Clear)?;
            lists(&mut played, &OWN)?;
            assert!(played.unread(BOOK).is_empty(), "a filter asked the server");

            choose(&mut played, Choice::Back)?;
            played
                .client
                .wait("the expanded list closed", |app| !exists::<full::List>(app))?;
            card(&mut played, "Light", "1 / 5")?;
        }
        Ok(())
    })
}

#[test]
fn refused_details_are_loaded_by_the_button() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let refuses = Arc::new(AtomicBool::new(true));
            let mut played = join(size, Arc::clone(&refuses))?;
            expand(&mut played)?;
            asked(&mut played)?;
            played.texts("the refusal", |texts| {
                texts
                    .iter()
                    .any(|text| text.contains("Details unavailable"))
            })?;
            assert!(played.unread(BOOK).is_empty(), "asked again by itself");

            refuses.store(false, Ordering::SeqCst);
            choose(&mut played, Choice::Retry)?;
            asked(&mut played)?;
            // Retry clears the refusal before the reply arrives. Wait for Light's
            // confirmed Premium value as well as the "No" filter button so that
            // the list is no longer being rebuilt when we press the filter.
            played.texts("Light's Premium detail after retry", |texts| {
                texts.iter().filter(|text| text.as_str() == "No").count() >= 2
                    && !texts.iter().any(|text| {
                        text.contains("Details unavailable") || text.contains("Loading...")
                    })
            })?;
            choose(&mut played, Choice::Premium(Some(true)))?;
            lists(&mut played, &[BERSERK])?;
        }
        Ok(())
    })
}

/// The details arrive while the player holds a filter down. The list repaints them only after the
/// release, so the click still counts.
#[test]
fn a_filter_held_down_while_the_details_arrive_still_counts() -> TestResult {
    scenario(|| {
        let refuses = Arc::new(AtomicBool::new(true));
        let mut played = join(SIZES[0], Arc::clone(&refuses))?;
        expand(&mut played)?;
        asked(&mut played)?;
        played.texts("the refusal", |texts| {
            texts
                .iter()
                .any(|text| text.contains("Details unavailable"))
        })?;

        refuses.store(false, Ordering::SeqCst);
        played
            .client
            .hold_down("Premium", |app| choice(app, Choice::Premium(Some(true))))?;
        assert!(
            played
                .client
                .link()?
                .spellbook_request(Default::default(), 0)
        );
        asked(&mut played)?;
        played.client.wait("the details", |app| {
            Live::play(app).is_some_and(|play| play.link.spellbook_state().page.is_some())
        })?;
        // Two polls of the list.
        let arrived = std::time::Instant::now();
        played.client.wait("the next polls", |_| {
            arrived.elapsed() >= std::time::Duration::from_millis(600)
        })?;
        played.client.drop_held()?;
        lists(&mut played, &[BERSERK])
    })
}

#[test]
fn the_field_beside_the_expanded_list_keeps_the_keyboard_and_ctrl_arrows_choose_nothing()
-> TestResult {
    use bevy::input::{ButtonState, keyboard::Key};
    scenario(|| {
        let mut played = join(SIZES[1], Arc::default())?;
        expand(&mut played)?;
        choose(&mut played, Choice::Select(LIGHT))?;
        played.texts("the chosen spell", |texts| {
            texts.iter().all(|text| text != "30 / 0")
        })?;
        for state in [ButtonState::Pressed, ButtonState::Released] {
            if state == ButtonState::Pressed {
                played
                    .client
                    .key(KeyCode::ControlLeft, Key::Control, state)?;
            }
            played
                .client
                .key(KeyCode::ArrowDown, Key::ArrowDown, state)?;
        }
        played
            .client
            .key(KeyCode::ControlLeft, Key::Control, ButtonState::Released)?;
        // Cure Poison, the next row, costs 30 mana.
        played.texts("the same spell", |texts| {
            texts.iter().all(|text| text != "30 / 0")
        })?;

        let search = |app: &mut App| {
            let world = app.world_mut();
            world
                .query_filtered::<Entity, With<Search>>()
                .iter(world)
                .next()
        };
        played.client.scroll_sidebar_to("the search", search)?;
        played.client.option_type("the search", search, "ex")?;
        // Two polls of the list.
        let typed = std::time::Instant::now();
        played.client.wait("the next polls", |_| {
            typed.elapsed() >= std::time::Duration::from_millis(600)
        })?;
        let app = &mut played.client.app;
        let field = search(app);
        assert_eq!(
            app.world()
                .resource::<bevy::input_focus::InputFocus>()
                .get(),
            field
        );
        Ok(())
    })
}

/// The value column is half of the sidebar, so a long word for the kind of a spell was cut.
#[test]
fn the_kind_of_a_spell_fits_its_column_in_every_language() -> TestResult {
    use bevy::text::TextLayoutInfo;
    use oteryn_client_ui::localization::{Language, with_language};
    scenario(|| {
        for (language, kind) in [
            (Language::Pl, "Zaklęcie"),
            (Language::De, "Sofort"),
            (Language::Es, "Hechizo"),
            (Language::Pt, "Feitiço"),
            (Language::Sv, "Direkt"),
        ] {
            with_language(language, || -> TestResult {
                let mut played = join(SIZES[0], Arc::default())?;
                played.open("shell.spells")?;
                let mut seen = None;
                played.client.wait(kind, |app| {
                    let world = app.world_mut();
                    seen = world
                        .query::<(&Text, &TextLayoutInfo, &ComputedNode)>()
                        .iter(world)
                        .find(|(text, _, node)| text.0 == kind && node.size().x > 0.)
                        .map(|(_, drawn, node)| (drawn.size.x, node.size().x));
                    seen.is_some()
                })?;
                let (drawn, column) = seen.ok_or("kind")?;
                assert!(drawn <= column + 0.5, "{kind}: {drawn} in {column}");
                Ok(())
            })?;
        }
        Ok(())
    })
}
