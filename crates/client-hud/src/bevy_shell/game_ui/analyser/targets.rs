use super::super::GameModal;
use super::*;
use crate::bevy_shell::ui::sheet;
use bevy::{
    input::keyboard::KeyboardInput,
    input_focus::{
        FocusCause,
        tab_navigation::{TabGroup, TabIndex},
    },
    text::EditableText,
    ui_widgets::TextInput,
};
use oteryn_client_ui_bevy as source;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Goal {
    Rate(Rate),
    Drops,
}
impl Goal {
    pub fn label(self) -> &'static str {
        use Rate::*;
        let (en, pl) = match self {
            Self::Rate(Dps) => ("Set DPS target", "Ustaw cel DPS"),
            Self::Rate(Hps) => ("Set HPS target", "Ustaw cel HPS"),
            Self::Rate(Loot) => ("Set Loot Per Hour Target", "Ustaw cel łupów na godzinę"),
            Self::Rate(Supply) => ("Set Supply Per Hour Target", "Ustaw cel kosztów na godzinę"),
            Self::Rate(Xp) => ("Set XP Per Hour Target", "Ustaw cel PD na godzinę"),
            Self::Drops => ("Drop Tracker Configuration", "Ustaw próg śledzenia łupów"),
        };
        if labels::polish() { pl } else { en }
    }
    /// The rule of the dialog in the look sheet.
    fn rule(self) -> &'static str {
        match self {
            Self::Rate(Rate::Dps | Rate::Hps) => "analyser.target.impact",
            Self::Rate(Rate::Loot) => "analyser.target.loot",
            Self::Rate(Rate::Supply) => "analyser.target.supply",
            Self::Rate(Rate::Xp) => "analyser.target.xp",
            Self::Drops => "analyser.target.drops",
        }
    }
    fn hint(self) -> &'static str {
        let (en, pl) = match self {
            Self::Rate(Rate::Dps) => (
                "Set your damage per second target to compare with your current DPS. Enter 0 to remove the target.",
                "Podaj cel obrażeń na sekundę, aby porównać go z bieżącym DPS. Wpisz 0, aby usunąć cel.",
            ),
            Self::Rate(Rate::Hps) => (
                "Set your healing per second target to compare with your current HPS. Enter 0 to remove the target.",
                "Podaj cel leczenia na sekundę, aby porównać go z bieżącym HPS. Wpisz 0, aby usunąć cel.",
            ),
            Self::Rate(Rate::Loot) => (
                "Enter your target loot value per hour in gold coins. Enter 0 to remove the target.",
                "Podaj wartość łupów na godzinę w złotych monetach. Wpisz 0, aby usunąć cel.",
            ),
            Self::Rate(Rate::Supply) => (
                "Enter your target supply cost per hour in gold coins. Enter 0 to remove the target.",
                "Podaj koszt zapasów na godzinę w złotych monetach. Wpisz 0, aby usunąć cel.",
            ),
            Self::Rate(Rate::Xp) => (
                "Enter your experience target per hour. Enter 0 to remove the target.",
                "Podaj liczbę punktów doświadczenia na godzinę. Wpisz 0, aby usunąć cel.",
            ),
            Self::Drops => (
                "Enter a minimum item value in gold coins for automatic tracking.\n\nEnter 0 to turn off automatic tracking. Items can still be tracked manually.",
                "Podaj minimalną wartość przedmiotu w złotych monetach, od której ma być automatycznie śledzony.\n\nWpisz 0, aby wyłączyć tę funkcję. Nadal możesz śledzić przedmioty ręcznie.",
            ),
        };
        if labels::polish() { pl } else { en }
    }
    fn valid(s: &str) -> bool {
        s.bytes().all(|c| c.is_ascii_digit()) && s.parse::<u64>().is_ok()
    }
}

#[derive(Component, Clone, Copy)]
pub struct Launch {
    pub generation: u64,
    pub tool: Tool,
    pub goal: Goal,
}
#[derive(Component)]
struct Dialog {
    source: Launch,
    field: Entity,
    hint: Entity,
    submit: bool,
    cancel: bool,
}
#[derive(Component)]
struct Answer(Entity, bool);

#[allow(clippy::too_many_arguments)] // The observer needs the modal guard, the report frame and the open dialogs.
fn launch(
    event: On<Activate>,
    triggers: Query<&Launch>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    skins: Res<Skins>,
    frame: Option<Res<ReportFrame>>,
    mut commands: Commands,
    dialogs: Query<&Dialog>,
) {
    let Ok(&source) = triggers.get(event.entity) else {
        return;
    };
    if !dialogs.is_empty()
        || owner.generation() != source.generation
        || owner.input_locked()
        || !guard.allows(event.entity)
    {
        return;
    }
    let Some(panel) = owner
        .play
        .as_ref()
        .and_then(|play| play.link.open_analyser_panel())
    else {
        return;
    };
    if !panel.open_tools.contains(&source.tool) {
        return;
    }
    let goal = source.goal;
    let value = match goal {
        Goal::Rate(rate) => panel.display.targets.get(&rate).copied().unwrap_or(0),
        Goal::Drops => panel.auto_track_value,
    };
    let size = sheet::scaled(goal.rule());
    let (w, h) = (
        size.width.unwrap_or_default(),
        size.height.unwrap_or_default(),
    );
    let layer = commands
        .spawn((
            GameModal,
            crate::bevy_shell::ui::window_layout::WindowLayer("analyser_target"),
            GlobalZIndex(220),
            TabGroup {
                order: 0,
                modal: true,
            },
            sheet::styled(
                "analyser.target.layer",
                Node {
                    position_type: PositionType::Absolute,
                    width: percent(100.),
                    height: percent(100.),
                    align_items: AlignItems::Center,
                    justify_content: JustifyContent::Center,
                    ..default()
                },
            ),
            sheet::background("analyser.target.layer"),
        ))
        .id();
    let window = commands
        .spawn((
            Name::new("Analyser target"),
            source::frame(
                frame
                    .as_ref()
                    .map_or_else(|| skins.frame.clone(), |f| f.0.clone()),
                [4., 17., 4., 4.],
            ),
            sheet::styled_as(
                goal.rule(),
                Node {
                    max_width: percent(100.),
                    ..default()
                },
            ),
            ChildOf(layer),
        ))
        .id();
    let at = |x: f32, y: f32, width: f32, height: f32| Node {
        position_type: PositionType::Absolute,
        left: px(x),
        top: px(y),
        width: px(width),
        height: px(height),
        ..default()
    };
    let font = || source::font(skins.font.clone(), false);
    let mut title = at(2., 1., w - 4., 15.);
    title.justify_content = JustifyContent::Center;
    commands
        .spawn((source::text(goal.label(), font()), title, ChildOf(window)))
        .try_insert(TextLayout::justify(Justify::Center));
    let hint = commands
        .spawn((
            source::text(goal.hint(), font()),
            at(17., 31., w - 34., h - 110.),
            ChildOf(window),
        ))
        .try_insert(TextLayout::linebreak(
            bevy::text::LineBreak::WordOrCharacter,
        ))
        .id();
    let mut text = EditableText::new(value.to_string());
    text.max_characters = Some(21);
    let mut field_node = at(16., h - 74., w - 32., 16.);
    field_node.overflow = Overflow::clip();
    field_node.border = UiRect::all(px(1.));
    field_node.padding = UiRect::horizontal(px(3.));
    let field = commands
        .spawn((
            TextInput,
            text,
            bevy::text::TextCursorStyle::default(),
            font(),
            TextColor(source::TEXT_COLOR),
            TabIndex(0),
            field_node,
            BackgroundColor(Color::srgb_u8(46, 46, 46)),
            BorderColor::all(Color::srgb_u8(23, 23, 23)),
            ChildOf(window),
        ))
        .id();
    commands.spawn((
        at(16., h - 48., w - 32., 2.),
        BackgroundColor(Color::srgb_u8(36, 36, 36)),
        ChildOf(window),
    ));
    for (yes, x, caption) in [
        (true, w - 111., "OK"),
        (
            false,
            w - 59.,
            if labels::polish() { "Anuluj" } else { "Cancel" },
        ),
    ] {
        let btn = commands
            .spawn((
                source::button(skins.buttons.clone(), 43.),
                Answer(layer, yes),
                ChildOf(window),
            ))
            .id();
        commands
            .entity(btn)
            .entry::<Node>()
            .and_modify(move |mut n| {
                n.position_type = PositionType::Absolute;
                n.left = px(x);
                n.top = px(h - 36.);
            });
        commands.spawn((
            source::button_caption(caption, skins.font.clone()),
            ChildOf(btn),
        ));
    }
    commands.entity(layer).try_insert(Dialog {
        source,
        field,
        hint,
        submit: false,
        cancel: false,
    });
}
fn answer(
    event: On<Activate>,
    buttons: Query<&Answer>,
    mut dialogs: Query<&mut Dialog>,
    guard: ModalGuard,
) {
    if guard.allows(event.entity)
        && let Ok(&Answer(root, yes)) = buttons.get(event.entity)
        && let Ok(mut d) = dialogs.get_mut(root)
    {
        d.submit = yes;
        d.cancel = !yes;
    }
}

#[allow(clippy::too_many_arguments)] // Dialog, editor, labels, keyboard and focus are separate ECS sources.
fn update(
    mut dialogs: Query<(Entity, &mut Dialog)>,
    mut fields: Query<&mut EditableText>,
    mut labels: Query<(&mut Text, &mut TextColor)>,
    mut events: MessageReader<KeyboardInput>,
    mut focus: ResMut<InputFocus>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    mut commands: Commands,
    failed: Option<Res<pending_text::FailedPastes>>,
) {
    let mut enter = false;
    let mut esc = false;
    for event in events
        .read()
        .filter(|e| e.state == bevy::input::ButtonState::Pressed && !e.repeat)
    {
        enter |= matches!(event.key_code, KeyCode::Enter | KeyCode::NumpadEnter);
        esc |= event.key_code == KeyCode::Escape;
    }
    for (root, mut d) in &mut dialogs {
        let valid = owner.generation() == d.source.generation
            && !owner.input_locked()
            && owner
                .play
                .as_ref()
                .and_then(|play| play.link.open_analyser_panel())
                .is_some_and(|p| p.open_tools.contains(&d.source.tool));
        if valid && !guard.allows(root) {
            continue;
        }
        if valid && !esc && !d.cancel {
            if d.is_added() {
                focus.set(d.field, FocusCause::Navigated);
                continue;
            }
            if enter && focus.get() == Some(d.field) {
                d.submit = true;
            }
            if !d.submit {
                continue;
            }
            let Ok(field) = fields.get_mut(d.field) else {
                continue;
            };
            if field.pending_paste.is_some() || !field.pending_edits.is_empty() {
                continue;
            }
            if failed
                .as_ref()
                .is_some_and(|failed| failed.contains(d.field))
            {
                d.submit = false;
                if let Some(play) = &owner.play {
                    pending_text::paste_failed(&play.link);
                }
                continue;
            }
            let raw = field.value().to_string();
            if !Goal::valid(&raw) {
                d.submit = false;
                if let Ok((mut hint, mut color)) = labels.get_mut(d.hint) {
                    hint.0 = if labels::polish() {
                        "Wpisz liczbę całkowitą od 0."
                    } else {
                        "Enter a nonnegative whole number."
                    }
                    .into();
                    color.0 = Color::srgb_u8(255, 155, 125);
                }
                focus.set(d.field, FocusCause::Navigated);
                continue;
            }
            if let Some(play) = &owner.play {
                match d.source.goal {
                    Goal::Rate(rate) => play.link.analyser_target(rate, &raw),
                    Goal::Drops => play.link.analyser_auto_value(&raw),
                }
            }
        }
        if focus.get().is_some_and(|id| guard.allows(id)) {
            focus.clear();
        }
        commands.entity(root).try_despawn();
    }
}
pub fn install(app: &mut App) {
    app.add_observer(launch)
        .add_observer(answer)
        .add_systems(PostUpdate, update.after(bevy::text::EditableTextSystems));
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn zero_removes_a_target_and_only_whole_numbers_set_one() {
        assert!(Goal::valid("0"));
        assert!(Goal::valid("1000"));
        for bad in ["", "-2", "+3", " 5", "5.5", "18446744073709551616"] {
            assert!(!Goal::valid(bad));
        }
    }
}
