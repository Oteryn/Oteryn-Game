//! The frame of the window: the tabs, the line with the server's word and the footer.
use super::{
    parts::{HoverText, TabsSpec, picture as picture_of, tabs},
    *,
};
use crate::bevy_shell::gameplay_dialogs::popup::context_caption as words;
use crate::bevy_shell::local_art::{
    controls::{self, ButtonArt},
    skin::ButtonColor,
};
use crate::bevy_shell::ui::sheet;
use bevy::{
    input_focus::tab_navigation::{TabGroup, TabIndex},
    ui::InteractionDisabled,
    ui_widgets::ValueChange,
};
use oteryn_client_ui_bevy as source;

const STORE: ButtonArt = ButtonArt::new(
    [
        "images/button-storeicon-up.png",
        "images/button-storeicon-down.png",
    ],
    26,
    22,
);
/// The height of the row of tabs and the width of one of the three.
const TABS: f32 = 36.;
const TAB: f32 = 322.;
pub(super) const DIM: Color = Color::srgb_u8(112, 112, 112);
pub(super) const SHORT: Color = Color::srgb_u8(211, 60, 60);

enum Body {
    Wheel(Box<perks::View>),
    Gems(Box<atelier::View>),
    Workshop(Box<workshop::View>),
}

#[derive(PartialEq)]
struct Status {
    text: String,
    retry: bool,
}
#[derive(PartialEq)]
struct Funds {
    gold: Option<u64>,
    fragments: [Option<u64>; 2],
    preset: String,
    /// Points wait for a save, so the window stays open.
    changed: bool,
}
#[derive(PartialEq)]
struct Buttons {
    changed: bool,
    /// OK or Apply waits for the server.
    saving: bool,
    reset: bool,
}

pub struct Window {
    pub root: Entity,
    main: Entity,
    tabs: Region<usize>,
    body: Option<Body>,
    status: Region<Status>,
    funds: Region<Funds>,
    buttons: Region<Buttons>,
}

/// A plain row or column.
pub(super) fn group(commands: &mut Commands, parent: Entity, node: impl Bundle) -> Entity {
    commands.spawn((node, ChildOf(parent))).id()
}

pub fn build(commands: &mut Commands, skins: &Skins) -> Window {
    let root = commands
        .spawn((
            GameModal,
            crate::bevy_shell::ui::window_layout::WindowLayer("wheel"),
            GlobalZIndex(165),
            TabGroup {
                order: 2,
                modal: true,
            },
            sheet::named("wheel.overlay"),
        ))
        .id();
    let panel = commands
        .spawn((
            crate::bevy_shell::window_drag::DraggableDialog,
            crate::bevy_shell::game_ui::dialog::dialog_frame(skins.frame.clone()),
            sheet::styled(
                "wheel.window",
                Node {
                    width: px(super::super::otui::WHEEL[0]),
                    height: px(super::super::otui::WHEEL[1]),
                    ..default()
                },
            ),
            ChildOf(root),
        ))
        .id();
    source::dialog_caption(
        commands,
        panel,
        oteryn_client_ui::tr!("Wheel of Destiny"),
        skins.font.clone(),
    );
    let row = |commands: &mut Commands, name: &'static str, height: f32| {
        group(
            commands,
            panel,
            sheet::styled(
                name,
                Node {
                    width: percent(100.),
                    height: px(height),
                    flex_shrink: 0.,
                    align_items: AlignItems::Center,
                    ..default()
                },
            ),
        )
    };
    let tabs = row(commands, "wheel.tabs", TABS);
    // A window made smaller by the player scrolls its main area.
    let main = commands
        .spawn((
            bevy::ui_widgets::ScrollArea,
            sheet::named("wheel.page"),
            ChildOf(panel),
        ))
        .id();
    let status = row(commands, "wheel.status", 17.);
    let footer = row(commands, "wheel.footer", 20.);
    let funds = group(commands, footer, sheet::named("wheel.funds"));
    let buttons = group(commands, footer, sheet::named("wheel.buttons"));
    Window {
        root,
        main,
        tabs: Region::new(tabs),
        body: None,
        status: Region::new(status),
        funds: Region::new(funds),
        buttons: Region::new(buttons),
    }
}

/// The server's words about the Atelier in the player's language.
fn atelier_words(text: &'static str) -> &'static str {
    use crate::bevy_shell::gameplay_dialogs::popup::context_caption as caption;
    match text {
        "Atelier is unavailable for this character. Check level, promotion and Premium." => {
            caption(
                "Atelier is unavailable for this character. Check level, promotion and Premium.",
                "Pracownia jest niedostępna dla tej postaci. Sprawdź poziom, promocję i Premium.",
            )
        }
        "The server refused the Atelier refresh" => caption(
            "The server refused the Atelier refresh",
            "Serwer nie pokazał pracowni",
        ),
        "The Atelier refresh outcome is unavailable. Refresh again." => caption(
            "The Atelier refresh outcome is unavailable. Refresh again.",
            "Nie wiadomo, co jest w pracowni. Odśwież ponownie.",
        ),
        "The server returned an invalid Atelier view" => caption(
            "The server returned an invalid Atelier view",
            "Serwer wysłał nieprawidłowy stan pracowni",
        ),
        _ => text,
    }
}

/// The word the player needs: what the server said last, or what stands in the way.
fn status(panel: &WheelPanel) -> String {
    if panel.reshape_offer.is_some() {
        return tr!("Choose one of the two mods of your paid reshape in the Gem Atelier.").into();
    }
    if panel.pending.is_some() && panel.feedback.is_none() {
        return oteryn_client_ui::tr!("Waiting for the server…").into();
    }
    if !panel.selected || !panel.diagram.selected {
        return oteryn_client_ui::tr!("Wheel allocation is unavailable in this session.").into();
    }
    // The write of a preset says only that it worked; the list shows that.
    let written = oteryn_client_ui::tr!(
        "Preset updated. Loaded points are proposals; Save Wheel submits them."
    );
    let preset = Some(panel.preset_feedback.as_str()).filter(|text| *text != written);
    let reason = diagram::current(panel)
        .filter(|reply| !reply.draft_valid && panel.dirty())
        .map(|reply| reply.reason.as_str());
    // A refused request and the refused view of the gems are two answers; both are shown.
    let server = match (panel.feedback, panel.atelier_feedback.map(atelier_words)) {
        (Some(request), Some(view)) => Some(format!("{request} {view}")),
        (request, view) => request.or(view).map(str::to_owned),
    };
    // That a read worked is no news beside a refused preview.
    let confirmed = oteryn_client_ui::tr!("The server confirmed the request");
    let news = server.as_deref().filter(|text| *text != confirmed);
    [
        reason,
        preset,
        panel.gems.feedback.as_deref(),
        news,
        Some(panel.diagram.feedback.as_str()),
        server.as_deref(),
    ]
    .into_iter()
    .flatten()
    .find(|text| !text.is_empty())
    .unwrap_or_default()
    .to_owned()
}

impl Window {
    pub fn rebuild(&mut self) {
        self.body = None;
    }
    pub fn show(
        &mut self,
        commands: &mut Commands,
        draw: &Draw,
        images: &mut Assets<Image>,
        lists: &mut Query<&mut List>,
    ) {
        let (skins, panel, state) = (draw.skins, draw.panel, draw.state);
        let bar = self.tabs.entity;
        self.tabs.show(commands, state.tab, |commands, tab| {
            let entries = [
                tr!("Wheel of Destiny"),
                tr!("Gem Atelier"),
                tr!("Fragment Workshop"),
            ]
            .map(|caption| (Picture::None, caption));
            let spec = TabsSpec {
                selected: *tab,
                width: TAB,
                height: TABS,
                icon: 32.,
            };
            let row = tabs(commands, skins, bar, &entries, spec);
            commands
                .entity(row)
                .observe(opened)
                .entry::<Node>()
                .and_modify(|mut node| node.column_gap = px(1.));
            // The pictures stand at the left end, so each caption stays in the middle of its tab.
            let mut left = 3.;
            for picture in [art::WHEEL_TAB, art::GEMS_TAB, art::WORKSHOP_TAB] {
                art::put(commands, skins, bar, picture, [left, 2., 32.]);
                left += TAB + 1.;
            }
        });
        let fits = matches!(
            (&self.body, state.tab),
            (Some(Body::Wheel(_)), WHEEL)
                | (Some(Body::Gems(_)), GEMS)
                | (Some(Body::Workshop(_)), WORKSHOP)
        );
        if !fits {
            commands.entity(self.main).despawn_children();
            let page = group(commands, self.main, sheet::named("wheel.body"));
            self.body = Some(match state.tab {
                GEMS => Body::Gems(Box::new(atelier::build(commands, draw, page))),
                WORKSHOP => Body::Workshop(Box::new(workshop::build(commands, draw, page))),
                _ => Body::Wheel(Box::new(perks::build(commands, skins, page))),
            });
        }
        match &mut self.body {
            Some(Body::Wheel(view)) => view.show(commands, draw, images),
            Some(Body::Gems(view)) => view.show(commands, draw, lists),
            Some(Body::Workshop(view)) => view.show(commands, draw, lists),
            None => {}
        }
        let line = self.status.entity;
        let next = Status {
            text: status(panel),
            retry: panel.retry.is_some() && panel.pending.is_none(),
        };
        self.status.show(commands, next, |commands, status| {
            if !status.text.is_empty() {
                let text = label(commands, skins, line, status.text.clone(), None);
                commands
                    .entity(text)
                    .try_insert((
                        TextLayout::no_wrap(),
                        HoverText(status.text.clone()),
                        Pickable::default(),
                    ))
                    .entry::<Node>()
                    .and_modify(|mut node| {
                        node.min_width = px(0.);
                        node.margin = UiRect::right(px(5.));
                        node.overflow = Overflow::clip();
                    });
            }
            if status.retry {
                let retry = button(
                    commands,
                    skins,
                    line,
                    Kind::Retry,
                    oteryn_client_ui::tr!("Retry"),
                    64.,
                    true,
                );
                commands
                    .entity(retry)
                    .entry::<Node>()
                    .and_modify(|mut node| {
                        node.height = px(17.);
                        node.margin = UiRect::right(px(5.));
                    });
            }
            // The groove above the footer goes on where the server's word ends.
            commands.spawn((
                crate::bevy_shell::local_art::skin::Dress::Groove,
                sheet::named("wheel.separator"),
                sheet::border_color("wheel.separator"),
                sheet::background("wheel.separator"),
                ChildOf(line),
            ));
        });
        self.footer(commands, draw);
    }

    fn footer(&mut self, commands: &mut Commands, draw: &Draw) {
        let (skins, panel) = (draw.skins, draw.panel);
        let funds = self.funds.entity;
        let next = Funds {
            gold: wording::gold(panel),
            fragments: [wording::fragments(panel, 0), wording::fragments(panel, 1)],
            preset: panel.preset_fields[0].clone(),
            changed: panel.dirty() || draw.state.saving.is_some(),
        };
        self.funds.show(commands, next, |commands, shown| {
            let store = button(
                commands,
                skins,
                funds,
                Kind::Store,
                tr!("Store"),
                40.,
                !shown.changed,
            );
            let hint = if shown.changed {
                words(
                    "Save or cancel your changes before you open the Store.",
                    "Zapisz albo anuluj zmiany, zanim otworzysz sklep.",
                )
            } else {
                tr!("Store")
            };
            commands
                .entity(store)
                .try_insert((HoverText(hint.into()), STORE, ButtonColor::Blue));
            for (picture, amount, hint) in [
                (
                    art::GOLD,
                    shown.gold,
                    tr!("Your gold in the bank and carried"),
                ),
                (
                    art::FRAGMENTS[0],
                    shown.fragments[0],
                    tr!("Lesser fragments, carried and in the Supply Stash"),
                ),
                (
                    art::FRAGMENTS[1],
                    shown.fragments[1],
                    tr!("Greater fragments, carried and in the Supply Stash"),
                ),
            ] {
                let amount = amount.map_or("-".into(), wording::grouped);
                let field = art::priced(commands, skins, funds, picture, (amount, false, 130.));
                explained(commands, field, hint);
            }
            let manage = button(commands, skins, funds, Kind::Presets, "", 20., true);
            commands
                .entity(manage)
                .try_insert(HoverText(tr!("Manage Presets").into()));
            let letter = Picture::Letters("P".into(), source::TEXT_COLOR);
            let icon = Picture::Local(art::PRESETS_TAB, Box::new(letter));
            picture_of(commands, skins, manage, &icon, 16.);
            let preset = if shown.preset.is_empty() {
                tr!("none")
            } else {
                shown.preset.as_str()
            };
            label(
                commands,
                skins,
                funds,
                lfmt!("Current Preset: {preset}", preset = preset),
                None,
            );
        });
        let holder = self.buttons.entity;
        let editable =
            changeable(panel, draw.state) && diagram::metadata(panel).is_some_and(|r| r.eligible);
        let next = Buttons {
            changed: panel.dirty(),
            saving: draw.state.saving.is_some(),
            reset: editable && diagram::metadata(panel).is_some_and(|r| r.removal_permitted),
        };
        self.buttons.show(commands, next, |commands, shown| {
            let close = if shown.changed {
                tr!("Cancel")
            } else {
                tr!("Close")
            };
            for (kind, caption, enabled) in [
                (Kind::Ok, tr!("Ok"), shown.changed && !shown.saving),
                (Kind::Apply, tr!("Apply"), shown.changed && !shown.saving),
                (Kind::Reset, oteryn_client_ui::tr!("Reset"), shown.reset),
                (Kind::Close, close, true),
            ] {
                button(commands, skins, holder, kind, caption, 43., enabled);
            }
        });
    }
}

fn opened(event: On<ValueChange<usize>>, guard: ModalGuard, mut state: ResMut<State>) {
    if guard.allows(event.source) {
        state.show_tab(event.value);
    }
}

/// A wrapped text; `color` replaces the usual grey.
pub fn label(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    value: impl Into<String>,
    color: Option<Color>,
) -> Entity {
    let entity = commands
        .spawn((
            source::text(value, source::font(skins.font.clone(), false)),
            ChildOf(parent),
        ))
        .try_insert(TextLayout::default())
        .id();
    if let Some(color) = color {
        commands.entity(entity).try_insert(TextColor(color));
    }
    entity
}

pub fn button(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    kind: Kind,
    caption: &str,
    width: f32,
    enabled: bool,
) -> Entity {
    let entity = commands
        .spawn((
            source::button(skins.buttons.clone(), width),
            Control(kind),
            ChildOf(parent),
        ))
        .observe(activate)
        .id();
    // Enter belongs to the window, so a button of it never takes the focus.
    commands.entity(entity).try_remove::<TabIndex>();
    if !enabled {
        commands.entity(entity).try_insert(InteractionDisabled);
    }
    commands.spawn((
        source::button_caption(caption, skins.font.clone()),
        ChildOf(entity),
    ));
    entity
}

/// Shows `help` beside the pointer while it rests on the node; no help, no change.
pub(super) fn explained(commands: &mut Commands, entity: Entity, help: &str) {
    if !help.is_empty() {
        commands
            .entity(entity)
            .try_insert((HoverText(help.to_owned()), Pickable::default()));
    }
}

/// The round sign in `place`, a node of its own; it tells `help`.
pub(super) fn help_sign(commands: &mut Commands, place: Entity, help: &str) {
    let sign = super::parts::help_sign(commands, Val::ZERO);
    explained(commands, sign, help);
    commands.entity(place).add_child(sign);
}

/// The arrows that turn the pages, with `text` between them.
pub(super) fn pager(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    (page, pages): (usize, usize),
    text: String,
    help: &str,
) {
    let (before, after) = (page.saturating_sub(1), page + 1);
    let back = button(
        commands,
        skins,
        parent,
        Kind::Page(before),
        "<",
        20.,
        page > 0,
    );
    commands.entity(back).try_insert(controls::LEFT);
    let line = label(commands, skins, parent, text, None);
    commands.entity(line).try_insert(TextLayout::no_wrap());
    explained(commands, line, help);
    let next = button(
        commands,
        skins,
        parent,
        Kind::Page(after),
        ">",
        20.,
        after < pages,
    );
    commands.entity(next).try_insert(controls::RIGHT);
}

/// OTClient's MiniPanel: a framed box with its title on top. Returns the inner column.
pub(super) fn boxed(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    title: &str,
    size: Vec2,
) -> Entity {
    explained_box(commands, skins, parent, title, size, ("", false))
}

/// A box whose title tells what it holds while the pointer rests on it; the flag adds the sign.
pub(super) fn explained_box(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    title: &str,
    size: Vec2,
    (help, signed): (&str, bool),
) -> Entity {
    let frame = commands
        .spawn((
            source::frame(skins.inset.clone(), [1.; 4]),
            sheet::styled(
                "wheel.box",
                Node {
                    width: px(size.x),
                    height: px(size.y),
                    ..default()
                },
            ),
            ChildOf(parent),
        ))
        .id();
    let head = commands
        .spawn((
            sheet::named("wheel.box.title"),
            sheet::background("wheel.box.title"),
            ChildOf(frame),
        ))
        .id();
    let ink = sheet::text_color("wheel.box.title").0;
    label(commands, skins, head, title, Some(ink));
    explained(commands, head, help);
    if signed {
        let place = group(commands, head, sheet::named("wheel.box.sign"));
        help_sign(commands, place, help);
    }
    group(commands, frame, sheet::named("wheel.box.body"))
}

/// A column that scrolls when its text is longer than the box.
pub(super) fn scrolling(commands: &mut Commands, parent: Entity) -> Entity {
    let row = group(commands, parent, sheet::named("wheel.scroll.row"));
    let area = commands
        .spawn((
            bevy::ui_widgets::ScrollArea,
            sheet::named("wheel.scroll"),
            ChildOf(row),
        ))
        .id();
    super::parts::scrollbar_when_needed(commands, row, area);
    area
}
