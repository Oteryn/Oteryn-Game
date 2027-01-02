//! The live search field and the check box.
use super::*;
use crate::bevy_shell::ui::sheet;
use bevy::{
    input_focus::tab_navigation::TabIndex,
    text::{EditableText, TextCursorStyle},
    ui::{Checked, InteractionDisabled},
    ui_widgets::{Activate, TextInput},
};
use std::time::Duration;

#[derive(Clone, Copy, Debug)]
pub struct SearchSpec<'a> {
    pub text: &'a str,
    pub width: Val,
    pub max: usize,
    /// How long the typing must rest before the event: zero for a list the client holds,
    /// about 350 ms where each search asks the server.
    pub rest: Duration,
    /// Whether a button with a cross stands at the right end of `width` and empties the field.
    pub clear: bool,
    /// The grey words in the empty field.
    pub hint: &'a str,
}
impl Default for SearchSpec<'_> {
    fn default() -> Self {
        Self {
            text: "",
            width: percent(100.),
            max: 80,
            rest: Duration::ZERO,
            clear: false,
            hint: "",
        }
    }
}

/// The last text the window was told and the text that waits for its rest.
#[derive(Component)]
pub(super) struct Search {
    sent: String,
    draft: String,
    since: Duration,
    rest: Duration,
}

/// The look and behaviour shared by the parts' text fields.
pub fn field(skins: &Skins, text: &str, width: Val, max: usize) -> impl Bundle + use<> {
    let mut editor = EditableText::new(text);
    editor.max_characters = Some(max);
    (
        TextInput,
        editor,
        source::font(skins.font.clone(), false),
        TextColor(source::TEXT_COLOR),
        TextLayout::no_wrap(),
        TextCursorStyle::default(),
        TabIndex(0),
        sheet::styled("part.field", Node { width, ..default() }),
        source::frame(skins.inset.clone(), [1.; 4]),
    )
}

/// A search field; the text arrives as `ValueChange<String>` while the player types.
pub fn search(commands: &mut Commands, skins: &Skins, parent: Entity, spec: SearchSpec) -> Entity {
    let place = if spec.clear || !spec.hint.is_empty() {
        let line = sheet::styled(
            "part.field.line",
            Node {
                width: spec.width,
                ..default()
            },
        );
        commands.spawn((line, ChildOf(parent))).id()
    } else {
        parent
    };
    let entity = commands
        .spawn((
            field(skins, spec.text, spec.width, spec.max),
            Search {
                sent: spec.text.into(),
                draft: spec.text.into(),
                since: Duration::ZERO,
                rest: spec.rest,
            },
            ChildOf(place),
        ))
        .id();
    if !spec.hint.is_empty() {
        let words = commands
            .spawn((
                Hinted(entity),
                Pickable::IGNORE,
                sheet::named("part.field.hint"),
                ChildOf(place),
            ))
            .id();
        commands
            .spawn((
                source::text(spec.hint, source::font(skins.font.clone(), false)),
                ChildOf(words),
            ))
            .try_insert(sheet::text_color("part.field.hint"));
    }
    if spec.clear {
        commands
            .entity(entity)
            .entry::<Node>()
            .and_modify(|mut node| {
                node.width = Val::Auto;
                node.min_width = px(0.);
                node.flex_grow = 1.;
                node.flex_basis = px(0.);
            });
        clear_button(commands, skins, place, entity);
    }
    entity
}

/// The grey words of the field it names; they go as soon as the player writes.
#[derive(Component)]
pub struct Hinted(Entity);

pub(super) fn hints(mut words: Query<(&Hinted, &mut Visibility)>, fields: Query<&EditableText>) {
    for (hinted, mut seen) in &mut words {
        let empty = fields.get(hinted.0).is_ok_and(|field| field.value() == "");
        seen.set_if_neq(if empty {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        });
    }
}

/// Empties the text field it names.
#[derive(Component)]
struct Clear(Entity);

/// A button with a drawn cross that empties `field`.
pub fn clear_button(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    field: Entity,
) -> Entity {
    let entity = commands
        .spawn((
            source::button(skins.buttons.clone(), 20.),
            Name::new("Clear the search"),
            crate::bevy_shell::local_art::controls::CLEAR,
            Clear(field),
            ChildOf(parent),
        ))
        .try_insert(HoverText(
            oteryn_client_ui::tr!("Clear all text from the search field.").into(),
        ))
        .observe(cleared)
        .id();
    commands.entity(entity).try_remove::<TabIndex>();
    let cross = drawing(commands, entity, "part.clear.drawing");
    for step in 0..7 {
        for x in [step, 6 - step] {
            mark(
                commands,
                cross,
                sheet::styled(
                    "part.clear.mark",
                    Node {
                        left: px(5. + x as f32),
                        top: px(5. + step as f32),
                        ..default()
                    },
                ),
                Color::srgb_u8(210, 205, 193),
            );
        }
    }
    entity
}

fn cleared(
    event: On<Activate>,
    guard: ModalGuard,
    buttons: Query<&Clear>,
    mut fields: Query<&mut EditableText>,
) {
    if guard.allows(event.entity)
        && let Ok(Clear(field)) = buttons.get(event.entity)
        && let Ok(mut field) = fields.get_mut(*field)
    {
        field.editor_mut().set_text("");
    }
}

pub(super) fn changes(
    mut commands: Commands,
    mut fields: Query<(Entity, &EditableText, &mut Search)>,
    time: Res<Time<Real>>,
    guard: ModalGuard,
) {
    for (entity, editor, mut search) in &mut fields {
        if editor.is_composing() {
            continue;
        }
        let text = editor.value().to_string();
        if search.draft != text {
            search.draft = text;
            search.since = time.elapsed();
        }
        // Behind a menu or a question the window would refuse the text, so it waits here.
        if search.draft != search.sent
            && time.elapsed().saturating_sub(search.since) >= search.rest
            && guard.allows(entity)
        {
            search.sent = search.draft.clone();
            commands.trigger(ValueChange {
                source: entity,
                value: search.sent.clone(),
                is_final: false,
            });
        }
    }
}

#[derive(Component)]
pub(super) struct Mark {
    row: Entity,
    images: [Handle<Image>; 2],
}

/// A check box with its caption, which belongs to the click area. It changes at the click, as
/// OTClient's does, and sends `ValueChange<bool>`.
pub fn check_box(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    label: &str,
    checked: bool,
) -> Entity {
    let row = commands
        .spawn((
            source::checkbox(source::checkbox_row(false)),
            ChildOf(parent),
        ))
        .observe(toggled)
        .id();
    if checked {
        commands.entity(row).try_insert(Checked);
    }
    let images = [skins.unchecked.clone(), skins.checked.clone()];
    commands.spawn((
        source::checkbox_indicator(images[usize::from(checked)].clone()),
        Mark { row, images },
        ChildOf(row),
    ));
    commands.spawn((
        source::text(label, source::font(skins.font.clone(), false)),
        ChildOf(row),
    ));
    row
}

fn toggled(event: On<ValueChange<bool>>, guard: ModalGuard, mut commands: Commands) {
    if !guard.allows(event.source) {
        return;
    }
    let mut row = commands.entity(event.source);
    if event.value {
        row.try_insert(Checked);
    } else {
        row.try_remove::<Checked>();
    }
}

pub(super) fn marks(
    rows: Query<(Has<Checked>, Has<InteractionDisabled>, &Children)>,
    mut marks: Query<(&Mark, &mut ImageNode)>,
    mut texts: Query<&mut TextColor>,
) {
    for (mark, mut image) in &mut marks {
        let Ok((checked, disabled, children)) = rows.get(mark.row) else {
            continue;
        };
        let wanted = &mark.images[usize::from(checked)];
        if image.image != *wanted {
            image.image = wanted.clone();
        }
        let ink = if disabled {
            source::DISABLED_TEXT_COLOR
        } else {
            source::TEXT_COLOR
        };
        for child in children {
            if let Ok(mut color) = texts.get_mut(*child)
                && color.0 != ink
            {
                color.0 = ink;
            }
        }
    }
}
