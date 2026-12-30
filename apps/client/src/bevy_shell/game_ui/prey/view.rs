use super::*;
use crate::bevy_shell::game_ui::window_focus::DefaultButton;

pub(super) fn project(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    skin: Res<Skins>,
    #[cfg(feature = "live-ui")] preview: Option<Res<crate::bevy_shell::hud_preview::Preview>>,
    mut state: ResMut<State>,
    clock: Res<RerollClock>,
) {
    let panel = owner
        .play
        .as_ref()
        .map(|play| play.link.prey_panel())
        .filter(|panel| panel.open);
    let Some(panel) = panel else {
        if let Some(root) = state.root.take() {
            commands.entity(root).despawn();
        }
        *state = State::default();
        return;
    };
    let generation = owner.generation();
    if state
        .seen
        .as_ref()
        .is_some_and(|(old, old_panel, ..)| *old != generation || old_panel != &panel)
    {
        state.confirmation = None;
        state.wildcard = None;
        let offers = |panel: &PreyPanel, id| {
            let slot = panel.slot(id).filter(|slot| slot.state == 1);
            slot.map(|slot| slot.creatures.clone())
        };
        let old = state.seen.as_ref().filter(|seen| seen.0 == generation);
        let old = old.map(|seen| seen.1.clone());
        if state.candidate.is_some_and(|(id, _)| {
            let now = offers(&panel, id);
            now.is_none() || old.as_ref().is_none_or(|old| offers(old, id) != now)
        }) {
            state.candidate = None;
        }
        if old.is_none() || state.picker.is_some_and(|id| offers(&panel, id).is_none()) {
            state.close_picker();
        }
    }
    let play = owner.play.as_ref();
    let server_time = play.and_then(|play| clock.server_time(&play.link));
    let reroll_price = state.confirmation.and_then(|slot| {
        play.map(|play| RerollPrice::for_slot(&panel, slot, &play.link, server_time))
    });
    let seen = (
        generation,
        panel.clone(),
        state.confirmation,
        state.wildcard.clone(),
        state.candidate,
        reroll_price,
        polish(),
        state.picker,
    );
    if state.seen.as_ref() == Some(&seen) {
        return;
    }
    if let Some(root) = state.root.take() {
        commands.entity(root).despawn();
    }
    let overlay = commands
        .spawn((
            GameModal,
            crate::bevy_shell::ui::window_layout::WindowLayer("prey"),
            GlobalZIndex(158),
            Node {
                position_type: PositionType::Absolute,
                width: percent(100.),
                height: percent(100.),
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                ..default()
            },
        ))
        .id();
    let frame = commands
        .spawn((
            Name::new("prey.frame"),
            crate::bevy_shell::window_drag::DraggableDialog,
            crate::bevy_shell::game_ui::install::dialog_frame(skin.frame.clone()),
            Node {
                width: px(super::super::otui::PREY[0]),
                height: px(super::super::otui::PREY[1]),
                max_width: percent(96.),
                max_height: percent(94.),
                padding: UiRect {
                    top: px(30.),
                    bottom: px(20.),
                    left: px(20.),
                    right: px(20.),
                },
                flex_direction: FlexDirection::Column,
                row_gap: px(10.),
                ..default()
            },
        ))
        .id();
    commands.entity(overlay).add_child(frame);
    source::dialog_caption(
        &mut commands,
        frame,
        local("Prey Creatures", "Zdobycz"),
        skin.font.clone(),
    );
    let root = commands
        .spawn((
            Node {
                width: percent(100.),
                flex_grow: 1.,
                min_height: px(0.),
                overflow: Overflow::scroll_y(),
                flex_direction: FlexDirection::Column,
                row_gap: px(9.),
                ..default()
            },
            bevy::ui_widgets::ScrollArea,
            crate::bevy_shell::game_ui::install::RememberScroll("prey", 0),
        ))
        .id();
    let footer = commands
        .spawn((
            Name::new("prey.footer"),
            Node {
                width: percent(100.),
                flex_shrink: 0.,
                column_gap: px(6.),
                row_gap: px(3.),
                flex_wrap: FlexWrap::Wrap,
                align_items: AlignItems::Center,
                padding: UiRect::top(px(8.)),
                border: UiRect::top(px(1.)),
                ..default()
            },
            BorderColor::all(Color::srgb_u8(33, 33, 33)),
        ))
        .id();
    commands.entity(frame).add_children(&[root, footer]);
    let details = commands
        .spawn((
            Name::new("prey.details"),
            source::frame(skin.inset.clone(), [1.; 4]),
            Node {
                min_height: px(100.),
                width: percent(100.),
                flex_shrink: 0.,
                padding: px(7.).all(),
                flex_direction: FlexDirection::Column,
                row_gap: px(4.),
                ..default()
            },
        ))
        .id();
    let hint = label(&mut commands, &skin, details, hint_text());
    commands
        .entity(hint)
        .try_insert((HoverHint, TextColor(Color::srgb_u8(229, 193, 118))));
    #[cfg(feature = "live-ui")]
    let offline = preview.is_some();
    #[cfg(not(feature = "live-ui"))]
    let offline = false;
    if panel.selected || offline {
        let toggle = button(
            &mut commands,
            &skin,
            footer,
            generation,
            &panel,
            Kind::ToggleTracker,
            local("Toggle prey tracker", "Panel zdobyczy"),
        );
        commands
            .entity(toggle)
            .try_insert(Name::new("prey.tracker.toggle"));
    }
    if let Some(reply) = &panel.confirmed {
        label(
            &mut commands,
            &skin,
            details,
            &format!(
                "{}: {} / 52",
                local("Prey Wildcards", "Karty zdobyczy"),
                reply.wildcard_balance
            ),
        );
        label(
            &mut commands,
            &skin,
            details,
            &format!(
                "{}: {} · {} {}",
                local("Creature list", "Lista stworzeń"),
                reply.list_size,
                local("Expansion", "Rozszerzenie"),
                if reply.expansion_owned {
                    local("owned", "aktywne")
                } else {
                    local("not owned", "nieaktywne")
                }
            ),
        );
        label(
            &mut commands,
            &skin,
            details,
            local(
                "Controls requiring more Wildcards than your balance are disabled.",
                "Opcje wymagające większej liczby kart są niedostępne.",
            ),
        );
        button(
            &mut commands,
            &skin,
            footer,
            generation,
            &panel,
            Kind::Store,
            local("Get Wildcards in Store", "Kup karty w sklepie"),
        );
    }
    if let Some(feedback) = panel.feedback {
        label(&mut commands, &skin, details, feedback);
    }
    if panel.pending.is_some() {
        label(
            &mut commands,
            &skin,
            root,
            oteryn_client_ui::tr!("Waiting for the server…"),
        );
    } else if panel.selected {
        button(
            &mut commands,
            &skin,
            footer,
            generation,
            &panel,
            Kind::Refresh,
            local("Refresh", "Odśwież"),
        );
        if let Some(quote) = &panel.confirmation {
            let prompt = if polish() {
                format!(
                    "Zapłacić {} szt. złota za ponowny wybór {} na miejscu {}?",
                    quote.price_gold,
                    creature_label(&quote.creature),
                    quote.slot
                )
            } else {
                format!(
                    "Pay {} gold to pick {} again in slot {}?",
                    quote.price_gold,
                    creature_label(&quote.creature),
                    quote.slot
                )
            };
            label(&mut commands, &skin, root, &prompt);
            for (kind, text) in [
                (
                    Kind::Send(Intent::ConfirmPickAgain(quote.clone())),
                    local("Confirm pick again", "Potwierdź ponowny wybór"),
                ),
                (Kind::Cancel, local("Cancel", "Anuluj")),
            ] {
                let answers = matches!(kind, Kind::Send(_));
                let answer = button(&mut commands, &skin, root, generation, &panel, kind, text);
                if answers {
                    commands.entity(answer).try_insert(DefaultButton);
                }
            }
        } else if let Some(intent) = &state.wildcard {
            let prompt = match intent {
                Intent::SelectAny { .. } => {
                    let left = panel.confirmed.as_ref().map_or(0, |r| r.wildcard_balance);
                    if polish() {
                        format!("Czy na pewno użyć 5 z pozostałych {left} kart zdobyczy?")
                    } else {
                        format!(
                            "Are you sure you want to use 5 of your remaining {left} Prey Wildcards?"
                        )
                    }
                }
                Intent::BonusReroll { slot } => {
                    if polish() {
                        format!("Wylosować premię na miejscu {slot} za 1 kartę?")
                    } else {
                        format!("Reroll bonus in slot {slot} for 1 Wildcard?")
                    }
                }
                Intent::SetOption { slot, option } if polish() => {
                    if *option == 1 {
                        format!(
                            "Włączyć automatyczne losowanie premii na miejscu {slot}? Każde odnowienie kosztuje 1 kartę."
                        )
                    } else {
                        format!(
                            "Zachować premię na miejscu {slot}? Każde odnowienie kosztuje 5 kart."
                        )
                    }
                }
                Intent::SetOption { slot, option } => format!(
                    "Enable {} in slot {slot}? Costs {} Wildcards per renewal.",
                    if *option == 1 {
                        "automatic bonus reroll"
                    } else {
                        "locked bonus"
                    },
                    if *option == 1 { 1 } else { 5 }
                ),
                _ => String::new(),
            };
            label(&mut commands, &skin, root, &prompt);
            let confirm = button(
                &mut commands,
                &skin,
                root,
                generation,
                &panel,
                Kind::ConfirmAny(intent.clone()),
                local("Confirm wildcard selection", "Potwierdź użycie kart"),
            );
            commands
                .entity(confirm)
                .try_insert((Name::new("prey.wildcard.confirm"), DefaultButton));
            button(
                &mut commands,
                &skin,
                root,
                generation,
                &panel,
                Kind::Cancel,
                local("Cancel", "Anuluj"),
            );
        } else if let (Some(slot), Some(price)) = (state.confirmation, reroll_price) {
            let price = match price {
                RerollPrice::Free => local(
                    "Free list reroll available.",
                    "Dostępne jest darmowe losowanie.",
                )
                .into(),
                RerollPrice::Paid(level) if polish() => format!(
                    "Na poziomie {level} serwer może pobrać {} szt. złota.",
                    u64::from(level) * 200
                ),
                RerollPrice::Paid(level) => format!(
                    "The server may charge {} gold at level {level}.",
                    u64::from(level) * 200
                ),
                RerollPrice::Unknown => local(
                    "The server may charge gold; the gold price is not provided.",
                    "Serwer może pobrać złoto. Cena nie jest znana.",
                )
                .into(),
            };
            label(
                &mut commands,
                &skin,
                root,
                &if polish() {
                    format!(
                        "Wylosować nową listę stworzeń na miejscu {slot}? {price} Utracisz obecny wybór i premię."
                    )
                } else {
                    format!(
                        "Reroll the creature list in slot {slot}? {price} Rerolling replaces the current selection and bonus."
                    )
                },
            );
            let confirm = button(
                &mut commands,
                &skin,
                root,
                generation,
                &panel,
                Kind::Confirm,
                local("Confirm reroll", "Potwierdź losowanie"),
            );
            commands.entity(confirm).try_insert(DefaultButton);
            button(
                &mut commands,
                &skin,
                root,
                generation,
                &panel,
                Kind::Cancel,
                local("Cancel", "Anuluj"),
            );
        } else if panel.confirmed.is_some() {
            let slots = commands
                .spawn(Node {
                    width: percent(100.),
                    column_gap: px(9.),
                    flex_shrink: 0.,
                    ..default()
                })
                .id();
            commands.entity(root).add_child(slots);
            for id in 1..=3 {
                let Some(slot) = panel.slot(id) else {
                    continue;
                };
                let card = commands
                    .spawn((
                        Name::new(format!("prey.slot.{id}")),
                        source::frame(skin.inset.clone(), [1.; 4]),
                        Node {
                            flex_direction: FlexDirection::Column,
                            width: px(210.),
                            flex_grow: 1.,
                            min_width: px(0.),
                            height: px(320.),
                            row_gap: px(4.),
                            padding: UiRect::axes(px(7.), px(5.)),
                            ..default()
                        },
                    ))
                    .id();
                commands.entity(slots).add_child(card);
                let picking = slot.state == 1 && state.picker == Some(id);
                let chosen = state
                    .candidate
                    .filter(|(chosen, _)| slot.state == 1 && !picking && *chosen == id)
                    .map(|(_, index)| index);
                let chosen_name = chosen
                    .and_then(|index| slot.creatures.get(usize::from(index).checked_sub(1)?))
                    .map(|key| creature_label(key));
                let title = label(
                    &mut commands,
                    &skin,
                    card,
                    &format!(
                        "{} {id} · {}",
                        local("Slot", "Miejsce"),
                        chosen_name.as_deref().unwrap_or(slot_title(slot.state))
                    ),
                );
                if picking {
                    commands
                        .entity(title)
                        .try_insert(catalogue::Shown::Title(id));
                }

                commands
                    .entity(title)
                    .try_insert(TextLayout::justify(Justify::Center));
                let face = commands
                    .spawn((
                        Name::new(format!("prey.face.{id}")),
                        BackgroundColor(Color::srgb_u8(59, 59, 59)),
                        BorderColor::all(Color::srgb_u8(29, 29, 29)),
                        Node {
                            width: px(195.),
                            max_width: percent(100.),
                            height: px(195.),
                            flex_shrink: 0.,
                            border: px(1.).all(),
                            padding: px(3.).all(),
                            flex_direction: FlexDirection::Column,
                            align_items: AlignItems::Center,
                            justify_content: JustifyContent::Center,
                            row_gap: px(5.),
                            ..default()
                        },
                    ))
                    .id();
                let root = commands
                    .spawn((
                        Name::new(format!("prey.actions.{id}")),
                        bevy::ui_widgets::ScrollArea,
                        Node {
                            width: percent(100.),
                            flex_grow: 1.,
                            min_height: px(0.),
                            overflow: Overflow::scroll_y(),
                            flex_direction: FlexDirection::Column,
                            row_gap: px(3.),
                            ..default()
                        },
                    ))
                    .id();
                commands.entity(card).add_children(&[face, root]);
                if slot.state != 0 {
                    let availability = label(
                        &mut commands,
                        &skin,
                        root,
                        &reroll_time(slot.free_reroll_at, server_time),
                    );
                    commands
                        .entity(availability)
                        .try_insert(FreeReroll(slot.free_reroll_at));
                }
                // One below the other as long as each is as wide as the card.
                let choices = commands
                    .spawn((
                        Node {
                            width: percent(100.),
                            flex_shrink: 0.,
                            flex_wrap: FlexWrap::Wrap,
                            row_gap: px(3.),
                            column_gap: px(3.),
                            ..default()
                        },
                        ChildOf(root),
                    ))
                    .id();
                if slot.state == 0 && id >= 2 {
                    label(
                        &mut commands,
                        &skin,
                        face,
                        if id == 2 {
                            local(
                                "Slot 2: Premium access or a permanent Store unlock.",
                                "Miejsce 2 wymaga konta Premium lub odblokowania w sklepie.",
                            )
                        } else {
                            local(
                                "Slot 3: permanent Store unlock.",
                                "Miejsce 3 można odblokować w sklepie.",
                            )
                        },
                    );
                    let unlock = button(
                        &mut commands,
                        &skin,
                        face,
                        generation,
                        &panel,
                        Kind::Store,
                        &if polish() {
                            format!("Odblokuj w sklepie · {id}")
                        } else {
                            format!("Unlock slot {id} in Store")
                        },
                    );
                    commands.entity(unlock).try_insert(Symbol {
                        pictures: [Art::new("images/prey-unlock-permanently.png", 154, 16); 2],
                        size: [178., 24.],
                        hover: local(
                            "Unlock permanently in the Store",
                            "Odblokuj na stałe w sklepie",
                        )
                        .to_owned(),
                    });
                    label(
                        &mut commands,
                        &skin,
                        face,
                        local(
                            "After a purchase, reopen Prey and Refresh to check access.",
                            "Po zakupie otwórz ponownie okno i odśwież dane.",
                        ),
                    );
                }
                if slot.state == 2 {
                    let bonus = bonus_name(slot.bonus);
                    let creature = commands
                        .spawn((
                            Node {
                                align_items: AlignItems::Center,
                                ..default()
                            },
                            ChildOf(face),
                        ))
                        .id();
                    let portrait = commands
                        .spawn(Node {
                            width: px(100.),
                            height: px(100.),
                            align_items: AlignItems::Center,
                            justify_content: JustifyContent::Center,
                            ..default()
                        })
                        .id();
                    commands.entity(creature).add_child(portrait);
                    portraits::attach_sized(&mut commands, portrait, &slot.selected, 100.);
                    let banner = bonus_banner(slot.bonus);
                    let banner = parts::icon(&mut commands, &skin, creature, banner, 92.);
                    commands
                        .entity(banner)
                        .entry::<Node>()
                        .and_modify(|mut node| node.width = px(44.));
                    let summary = label(
                        &mut commands,
                        &skin,
                        face,
                        &format!(
                            "{} · {bonus} +{}% · {}/10 · {:02}:{:02}",
                            creature_label(&slot.selected),
                            slot.percent,
                            slot.grade,
                            slot.hunting_seconds / 3600,
                            (slot.hunting_seconds / 60) % 60
                        ),
                    );
                    commands
                        .entity(summary)
                        .try_insert(TextLayout::justify(Justify::Center));
                    let track = commands
                        .spawn((
                            Node {
                                width: px(160.),
                                height: px(5.),
                                ..default()
                            },
                            BackgroundColor(Color::srgb_u8(19, 19, 19)),
                        ))
                        .id();
                    let progress = commands
                        .spawn((
                            Node {
                                width: percent(f32::from(slot.grade.min(10)) * 10.),
                                height: percent(100.),
                                ..default()
                            },
                            BackgroundColor(Color::srgb_u8(212, 164, 58)),
                            crate::bevy_shell::local_art::skin::Dress::Progress,
                        ))
                        .id();
                    commands.entity(track).add_child(progress);
                    commands.entity(face).add_child(track);
                }
                if picking {
                    catalogue::attach(&mut commands, &skin, face, id, &state.search);
                    let send = button(
                        &mut commands,
                        &skin,
                        choices,
                        generation,
                        &panel,
                        Kind::Pick(id),
                        local("Choose", "Wybierz"),
                    );
                    commands.entity(send).try_insert((
                        Name::new(format!("prey.choose.{id}")),
                        catalogue::Shown::Send,
                        InteractionDisabled,
                    ));
                } else if slot.state == 1 {
                    let choose = button(
                        &mut commands,
                        &skin,
                        choices,
                        generation,
                        &panel,
                        Kind::Choose(id, chosen.unwrap_or(0)),
                        local("Choose", "Wybierz"),
                    );
                    commands
                        .entity(choose)
                        .try_insert(Name::new(format!("prey.choose.{id}")));
                    if chosen.is_none() {
                        commands.entity(choose).try_insert(InteractionDisabled);
                    }
                    let grid = commands
                        .spawn((
                            Name::new(format!("prey.grid.{id}")),
                            bevy::ui_widgets::ScrollArea,
                            Node {
                                width: percent(100.),
                                height: percent(100.),
                                overflow: Overflow::scroll_y(),
                                flex_wrap: FlexWrap::Wrap,
                                align_content: AlignContent::FlexStart,
                                row_gap: px(3.),
                                column_gap: px(3.),
                                ..default()
                            },
                        ))
                        .id();
                    commands.entity(face).add_child(grid);
                    for (index, creature) in slot.creatures.iter().enumerate() {
                        if let Ok(index) = u8::try_from(index + 1) {
                            let name = creature_label(creature);
                            let candidate = commands
                                .spawn((
                                    Name::new(format!("prey.candidate.{id}.{index}")),
                                    Candidate(format!("{} · {}", local("Select", "Wybierz"), name)),
                                    source::button(skin.buttons.clone(), 60.),
                                    Action {
                                        generation,
                                        panel: panel.clone(),
                                        kind: Kind::Select(id, index),
                                    },
                                ))
                                .try_insert(Node {
                                    width: px(60.),
                                    height: px(60.),
                                    flex_shrink: 0.,
                                    flex_direction: FlexDirection::Column,
                                    align_items: AlignItems::Center,
                                    justify_content: JustifyContent::Center,
                                    overflow: Overflow::clip(),
                                    ..default()
                                })
                                .observe(activate)
                                .id();
                            if chosen == Some(index) {
                                let mark = Color::srgb_u8(212, 164, 58);
                                commands.entity(candidate).try_insert(Outline::new(
                                    px(1.),
                                    Val::ZERO,
                                    mark,
                                ));
                            }
                            portraits::attach_sized(&mut commands, candidate, creature, 43.);
                            let short = if name.chars().count() > 7 {
                                format!("{}…", name.chars().take(6).collect::<String>())
                            } else {
                                name
                            };
                            let caption = label(&mut commands, &skin, candidate, &short);
                            commands.entity(caption).try_insert((
                                Pickable::IGNORE,
                                source::ButtonCaption,
                                TextLayout::no_wrap(),
                            ));
                            commands.entity(grid).add_child(candidate);
                        }
                    }
                }
                for kind in slot_actions(slot.state) {
                    let (kind, text) = match kind {
                        Kind::Reroll(_) => (
                            Kind::Reroll(id),
                            local("List reroll", "Losuj listę").to_owned(),
                        ),
                        Kind::Send(Intent::BonusReroll { .. }) => (
                            Kind::Send(Intent::BonusReroll { slot: id }),
                            local("Bonus reroll · 1 Wildcard", "Losuj premię · 1 karta").to_owned(),
                        ),
                        Kind::Send(Intent::SetOption { option, .. }) => {
                            let text = format!(
                                "{} {}",
                                if slot.option == option { "[x]" } else { "[ ]" },
                                if option == 1 {
                                    local(
                                        "Auto-reroll · 1 Wildcard per renewal",
                                        "Automatyczne losowanie · 1 karta za odnowienie",
                                    )
                                } else {
                                    local(
                                        "Lock bonus · 5 Wildcards per renewal",
                                        "Zachowaj premię · 5 kart za odnowienie",
                                    )
                                }
                            );
                            (
                                Kind::Send(Intent::SetOption {
                                    slot: id,
                                    option: if slot.option == option { 0 } else { option },
                                }),
                                text,
                            )
                        }
                        _ => continue,
                    };
                    let place = if symbol(&kind, &text).is_some() {
                        choices
                    } else {
                        root
                    };
                    button(&mut commands, &skin, place, generation, &panel, kind, &text);
                }
                if slot.state != 0 {
                    offered_today(&mut commands, &skin, root, generation, &panel, id);
                    label(
                        &mut commands,
                        &skin,
                        root,
                        &format!(
                            "{}: {}",
                            local("Current difficulty", "Poziom trudności"),
                            slot.chosen_tier
                        ),
                    );
                    for tier in (1..=slot.allowed_tier).filter(|tier| *tier != slot.chosen_tier) {
                        button(
                            &mut commands,
                            &skin,
                            root,
                            generation,
                            &panel,
                            Kind::Send(Intent::SetTier { slot: id, tier }),
                            &format!("{} {tier}", local("Difficulty", "Trudność")),
                        );
                    }
                }
                if slot.state == 1 && !picking {
                    let choose = button(
                        &mut commands,
                        &skin,
                        root,
                        generation,
                        &panel,
                        Kind::ChooseAny(id),
                        local(
                            "Choose creature · 5 Wildcards",
                            "Wybierz dowolne stworzenie · 5 kart",
                        ),
                    );
                    commands
                        .entity(choose)
                        .try_insert(Name::new(format!("prey.wildcard.choose.{id}")));
                }
            }
        } else {
            label(
                &mut commands,
                &skin,
                root,
                local("Loading Prey…", "Wczytywanie zdobyczy…"),
            );
        }
    } else {
        label(
            &mut commands,
            &skin,
            root,
            local(
                "Prey is unavailable in this session.",
                "System zdobyczy jest niedostępny w tej sesji.",
            ),
        );
    }
    if !panel.selected {
        commands
            .entity(details)
            .entry::<Node>()
            .and_modify(|mut node| {
                node.display = Display::None;
            });
    }
    commands.entity(root).add_child(details);
    let spacer = commands
        .spawn(Node {
            flex_grow: 1.,
            ..default()
        })
        .id();
    commands.entity(footer).add_child(spacer);
    button(
        &mut commands,
        &skin,
        footer,
        generation,
        &panel,
        Kind::Close,
        local("Close", "Zamknij"),
    );
    state.root = Some(overlay);
    state.seen = Some(seen);
}

fn offered_today(
    commands: &mut Commands,
    skin: &Skins,
    root: Entity,
    generation: u64,
    panel: &PreyPanel,
    slot: u8,
) {
    button(
        commands,
        skin,
        root,
        generation,
        panel,
        Kind::Send(Intent::OfferedToday {
            slot,
            after: String::new(),
        }),
        &if polish() {
            format!("Dziś w ofercie · {slot}")
        } else {
            format!("Offered today · Slot {slot}")
        },
    );
    if panel.offered_slot != Some(slot) {
        return;
    }
    if panel.offered_today.is_empty() {
        label(
            commands,
            skin,
            root,
            local(
                "No creatures have been offered today.",
                "Dziś nie oferowano żadnych stworzeń.",
            ),
        );
        return;
    }
    for (index, offer) in panel.offered_today.iter().enumerate() {
        let creature = creature_label(&offer.creature);
        if offer.occupied_slot == 0 || offer.occupied_slot == slot {
            button(
                commands,
                skin,
                root,
                generation,
                panel,
                Kind::Offer(index),
                &if polish() {
                    format!("Ponownie: {creature} · {} szt. złota", offer.price_gold)
                } else {
                    format!("Pick {creature} again · {} gold", offer.price_gold)
                },
            );
        } else {
            label(
                commands,
                skin,
                root,
                &if polish() {
                    format!("{creature} zajmuje już miejsce {}", offer.occupied_slot)
                } else {
                    format!("{creature} is already in slot {}", offer.occupied_slot)
                },
            );
        }
    }
    if !panel.offered_next.is_empty() {
        button(
            commands,
            skin,
            root,
            generation,
            panel,
            Kind::Send(Intent::OfferedToday {
                slot,
                after: panel.offered_next.clone(),
            }),
            local("More offered creatures", "Więcej ofert"),
        );
    }
}

#[derive(Component)]
#[require(bevy::picking::hover::Hovered)]
pub(super) struct Candidate(String);
#[derive(Component)]
pub(super) struct HoverHint;

fn hint_text() -> &'static str {
    local(
        "Select a creature to preview it before confirming.",
        "Wybierz stworzenie, aby sprawdzić je przed zatwierdzeniem.",
    )
}
pub(super) fn hover_details(
    candidates: Query<(&Candidate, &bevy::picking::hover::Hovered)>,
    mut hints: Query<&mut Text, With<HoverHint>>,
) {
    let Some(mut hint) = hints.iter_mut().next() else {
        return;
    };
    let next = candidates
        .iter()
        .find(|(_, state)| state.get())
        .map(|(candidate, _)| candidate.0.as_str())
        .unwrap_or_else(|| hint_text());
    if hint.0 != next {
        hint.0 = next.to_owned();
    }
}
