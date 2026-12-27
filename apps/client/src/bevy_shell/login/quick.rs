use super::*;
#[derive(Clone, Copy, PartialEq, Eq)]
enum View {
    Interface,
    Sound,
    Illustrations,
    Help,
    How,
    Window,
    About,
}
#[derive(Clone, Copy)]
struct Draft {
    art: usize,
    extras: bool,
    portraits: bool,
    volume: u8,
    music: bool,
}
#[derive(Resource, Default)]
pub(in crate::bevy_shell::login) struct Popup {
    open: Option<(View, Draft)>,
    root: Option<Entity>,
    origin: Option<Entity>,
}
#[derive(Component, Clone, Copy)]
enum Action {
    Show(View),
    Art(usize),
    Extras,
    Portraits,
    Volume(i16),
    Music,
    Default,
    Cancel,
    Apply,
    Advanced,
    Legacy,
    History,
    Register,
    Preview,
}
pub(in crate::bevy_shell::login) fn settings(
    e: On<Activate>,
    guard: ModalGuard,
    mut pop: ResMut<Popup>,
    owner: NonSend<HostOwner>,
    scene: Query<&Scene>,
    art: Res<EntryArt>,
) {
    if !guard.allows(e.entity) {
        return;
    }
    let a = owner.settings.preferences.audio;
    pop.origin = Some(e.entity);
    pop.open = Some((
        View::Interface,
        Draft {
            art: scene.single().map_or(0, |x| x.0),
            extras: art.extras,
            portraits: art.portraits,
            volume: a.channel_volumes[0],
            music: a.anthem,
        },
    ));
}
pub(in crate::bevy_shell::login) fn help(
    e: On<Activate>,
    guard: ModalGuard,
    mut pop: ResMut<Popup>,
) {
    if guard.allows(e.entity) {
        pop.origin = Some(e.entity);
        pop.open = Some((
            View::Help,
            Draft {
                art: 0,
                volume: 0,
                extras: true,
                portraits: true,
                music: false,
            },
        ));
    }
}
fn back(pop: &mut Popup) {
    if let Some((v, d)) = pop.open {
        pop.open = match v {
            View::Illustrations => Some((View::Interface, d)),
            View::How | View::Window | View::About => Some((View::Help, d)),
            _ => None,
        };
    }
}
fn escape(mut pop: ResMut<Popup>, keys: Option<Res<ButtonInput<KeyCode>>>) {
    if pop.open.is_some() && keys.is_some_and(|k| k.just_pressed(KeyCode::Escape)) {
        back(&mut pop)
    }
}
fn click(
    e: On<Activate>,
    guard: ModalGuard,
    actions: Query<&Action>,
    mut pop: ResMut<Popup>,
    mut owner: NonSendMut<HostOwner>,
    mut art: ResMut<EntryArt>,
    gallery: Res<Gallery>,
    mut scenes: Query<(&mut Scene, &mut ImageNode)>,
    mut captions: Query<&mut Text, With<SceneTitle>>,
    mut commands: Commands,
    menus: Query<Entity, With<super::super::help::HelpMenu>>,
    names: Query<(Entity, &Name)>,
) {
    if !guard.allows(e.entity) {
        return;
    }
    let (Some((mut view, mut draft)), Ok(&a)) = (pop.open, actions.get(e.entity)) else {
        return;
    };
    match a {
        Action::Cancel => {
            back(&mut pop);
            return;
        }
        Action::Show(v) => view = v,
        Action::Art(i) => {
            draft.art = i;
            view = View::Interface
        }
        Action::Extras => draft.extras = !draft.extras,
        Action::Portraits => draft.portraits = !draft.portraits,
        Action::Music => draft.music = !draft.music,
        Action::Volume(delta) => draft.volume = (draft.volume as i16 + delta).clamp(0, 100) as u8,
        Action::Default => {
            draft = Draft {
                art: 0,
                extras: true,
                portraits: true,
                volume: 35,
                music: false,
            }
        }
        _ => {
            pop.open = None;
            match a {
                Action::Apply => {
                    if let Ok((mut state, mut pic)) = scenes.single_mut() {
                        state.0 = draft.art;
                        pic.image = gallery.0[draft.art].clone();
                        art.brook = pic.image.clone();
                    }
                    for mut txt in &mut captions {
                        txt.0 = TITLES[draft.art].into();
                    }
                    art.extras = draft.extras;
                    art.portraits = draft.portraits;
                    let mut prefs = owner.settings.preferences.clone();
                    if prefs.audio.channel_volumes[0] != draft.volume
                        || prefs.audio.anthem != draft.music
                    {
                        prefs.audio.channel_volumes[0] = draft.volume;
                        prefs.audio.anthem = draft.music;
                        owner.settings.apply(prefs);
                    }
                }
                Action::Advanced => owner.open_entry_options(),
                Action::Legacy => {
                    for menu in &menus {
                        super::super::masthead::toggle_menu(&mut commands, menu);
                    }
                }
                Action::Register => owner.open_web_link(crate::web_links::WebLink::Register),
                Action::Preview => crate::bevy_shell::preview_selection::open(&mut owner),
                Action::History => {
                    if let Some((entity, _)) = names
                        .iter()
                        .find(|(_, name)| name.as_str() == "Historia zmian")
                    {
                        commands.trigger(Activate { entity });
                    }
                }
                _ => {}
            }
            return;
        }
    }
    pop.open = Some((view, draft));
}
fn btn(
    c: &mut Commands,
    p: Entity,
    font: &Handle<Font>,
    name: &str,
    a: Action,
    w: f32,
    h: f32,
    selected: bool,
) -> Entity {
    let b = control(c, p, px(w), h, 1);
    c.entity(b).insert(a).observe(click);
    let primary = matches!(a, Action::Apply);
    if selected || primary {
        c.entity(b).insert((
            BackgroundColor(if primary {
                Color::srgb_u8(115, 76, 53)
            } else {
                Color::srgb_u8(80, 71, 55)
            }),
            BorderColor::all(Color::srgb_u8(177, 154, 101)),
        ));
    }
    c.spawn((
        weighted(
            name,
            font,
            12.,
            if selected || primary {
                Color::srgb_u8(255, 223, 154)
            } else {
                Color::srgb_u8(232, 233, 238)
            },
            650,
        ),
        ChildOf(b),
    ));
    b
}
fn line(c: &mut Commands, p: Entity, h: f32) -> Entity {
    c.spawn((
        Node {
            justify_content: JustifyContent::SpaceBetween,
            ..row(percent(100.), h)
        },
        ChildOf(p),
    ))
    .id()
}
fn render(
    mut c: Commands,
    mut pop: ResMut<Popup>,
    art: Option<Res<EntryArt>>,
    mut focus: ResMut<InputFocus>,
    owner: NonSend<HostOwner>,
) {
    if pop.open.is_some()
        && !(owner.login.visible
            || owner.selection.pending().is_some()
            || owner.selection.topology_pending().is_some())
    {
        pop.open = None
    }
    if !pop.is_changed() {
        return;
    }
    if let Some(id) = pop.root.take() {
        c.entity(id).despawn();
    }
    let (Some((view, d)), Some(art)) = (pop.open, art) else {
        if let Some(id) = pop.origin.take() {
            focus.set(id, FocusCause::Navigated)
        }
        return;
    };
    let f = &art.sans;
    let root = c
        .spawn((
            GameModal,
            GlobalZIndex(280),
            TabGroup {
                order: 10,
                modal: true,
            },
            Node {
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                ..full()
            },
            BackgroundColor(Color::srgba_u8(6, 7, 17, 159)),
        ))
        .id();
    pop.root = Some(root);
    let panel = c
        .spawn((
            Node {
                width: px(360.),
                max_height: percent(97.),
                overflow: Overflow::scroll_y(),
                flex_direction: FlexDirection::Column,
                padding: UiRect::all(px(4.)),
                border: UiRect::all(px(1.)),
                ..default()
            },
            bevy::ui_widgets::ScrollArea,
            surface(),
            ChildOf(root),
        ))
        .id();
    let name = match view {
        View::Interface | View::Sound => "Ustawienia",
        View::Illustrations => "Ilustracja",
        View::Help => "Pomoc i konto",
        View::How => "Jak wejść do gry",
        View::Window => "Sterowanie oknem",
        View::About => "O kliencie",
    };
    title(&mut c, panel, name, f);
    let close = btn(&mut c, panel, f, "×", Action::Cancel, 32., 28., false);
    c.entity(close).insert(Node {
        position_type: PositionType::Absolute,
        top: px(0.),
        right: px(0.),
        border: UiRect::all(px(1.)),
        ..row(px(32.), 28.)
    });
    focus.set(close, FocusCause::Navigated);
    let body = c
        .spawn((
            Node {
                flex_direction: FlexDirection::Column,
                padding: UiRect::all(px(12.)),
                row_gap: px(4.),
                ..default()
            },
            ChildOf(panel),
        ))
        .id();
    if view == View::Help {
        for (name, a) in [
            ("Jak wejść do gry", Action::Show(View::How)),
            ("Utwórz konto", Action::Register),
            ("Historia zmian", Action::History),
            ("Sterowanie oknem", Action::Show(View::Window)),
            ("O kliencie", Action::Show(View::About)),
        ] {
            let b = btn(&mut c, body, f, name, a, 326., 33., false);
            c.entity(b).insert(Node {
                padding: UiRect::horizontal(px(10.)),
                justify_content: JustifyContent::SpaceBetween,
                border: UiRect::all(px(1.)),
                ..row(percent(100.), 33.)
            });
            c.spawn((label(">", f, 13., Color::WHITE), ChildOf(b)));
        }
    } else if view == View::Illustrations {
        for (i, t) in TITLES.iter().enumerate() {
            btn(&mut c, body, f, t, Action::Art(i), 326., 32., i == d.art);
        }
    } else if matches!(view, View::Interface | View::Sound) {
        let tabs = line(&mut c, body, 35.);
        btn(
            &mut c,
            tabs,
            f,
            "Interfejs",
            Action::Show(View::Interface),
            160.,
            29.,
            view == View::Interface,
        );
        btn(
            &mut c,
            tabs,
            f,
            "Dźwięk",
            Action::Show(View::Sound),
            160.,
            29.,
            view == View::Sound,
        );
        if view == View::Interface {
            let r = line(&mut c, body, 37.);
            c.spawn((label("Ilustracja", f, 12., Color::WHITE), ChildOf(r)));
            btn(
                &mut c,
                r,
                f,
                &format!("{}  ▾", TITLES[d.art]),
                Action::Show(View::Illustrations),
                158.,
                30.,
                false,
            );
            for (t, a, checked) in [
                ("Pokaż dolny panel", Action::Extras, d.extras),
                ("Pokaż portrety", Action::Portraits, d.portraits),
            ] {
                let r = line(&mut c, body, 32.);
                c.spawn((label(t, f, 12., Color::WHITE), ChildOf(r)));
                btn(
                    &mut c,
                    r,
                    f,
                    if checked { "×" } else { "" },
                    a,
                    17.,
                    17.,
                    checked,
                );
            }
        } else {
            let r = line(&mut c, body, 36.);
            c.spawn((label("Głośność", f, 12., Color::WHITE), ChildOf(r)));
            btn(&mut c, r, f, "-", Action::Volume(-5), 30., 27., false);
            c.spawn((
                label(&format!("{}%", d.volume), f, 12., Color::WHITE),
                ChildOf(r),
            ));
            btn(&mut c, r, f, "+", Action::Volume(5), 30., 27., false);
            let r = line(&mut c, body, 36.);
            c.spawn((label("Most na szlaku", f, 12., Color::WHITE), ChildOf(r)));
            btn(
                &mut c,
                r,
                f,
                if d.music { "Włączona" } else { "Wyciszona" },
                Action::Music,
                98.,
                29.,
                d.music,
            );
        }
        let r = line(&mut c, body, 42.);
        for (t, a, w) in [
            ("Domyślne", Action::Default, 72.),
            ("Więcej", Action::Advanced, 62.),
            ("Anuluj", Action::Cancel, 61.),
            ("Zastosuj", Action::Apply, 79.),
        ] {
            btn(&mut c, r, f, t, a, w, 29., false);
        }
    } else {
        let msg = match view {
            View::How => {
                "Zaloguj się przez Oteryn. Wybierz świat i kanał, a następnie postać. Podgląd korzysta z danych przykładowych."
            }
            View::Window => {
                "Przeciągnij górny pasek, aby przesunąć okno. Przeciągnij prawy dolny róg, aby zmienić rozmiar. Esc zamyka okno dialogowe."
            }
            _ => "Oteryn • Klient gry\nKonto, światy i postacie w jednym oknie.",
        };
        c.spawn((
            label(msg, f, 13., Color::WHITE),
            Node {
                width: px(323.),
                margin: UiRect::vertical(px(10.)),
                ..default()
            },
            ChildOf(body),
        ));
        if view == View::How {
            btn(
                &mut c,
                body,
                f,
                "Podgląd światów",
                Action::Preview,
                326.,
                30.,
                false,
            );
        }
        if view == View::About {
            btn(
                &mut c,
                body,
                f,
                "Pomoc techniczna i konto",
                Action::Legacy,
                326.,
                30.,
                false,
            );
        }
    }
}
pub(super) fn install(app: &mut App) {
    app.init_resource::<Popup>().add_systems(
        PostUpdate,
        (escape, render)
            .chain()
            .before(bevy::ui::UiSystems::Prepare),
    );
}
