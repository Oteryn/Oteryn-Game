//! The Options window under the player's pointer and keyboard, and chords outside of it.
use super::{Client, TestResult};
use crate::{
    bevy_shell::{
        game_ui::modal::ModalGuard,
        input::{ChatComposer, belongs_to_window, route_keyboard},
        owner::HostOwner,
        ui::toolbar::grid::ControlButton,
    },
    play::feature_local_reference_preferences::settings::parse_action_chord,
};
use bevy::{
    ecs::system::RunSystemOnce,
    input::{
        ButtonState,
        keyboard::{Key, NativeKeyCode},
        mouse::{MouseScrollUnit, MouseWheel},
        touch::TouchPhase,
    },
    input_focus::InputFocus,
    picking::{hover::HoverMap, pointer::PointerId},
    prelude::*,
    text::EditableText,
    ui_widgets::ScrollArea,
    window::{PrimaryWindow, WindowEvent},
};
use oteryn_input_actions::{ButtonState as PhysicalState, NormalizedInputEvent};

/// The control of this name.
pub(in crate::bevy_shell) fn named(app: &mut App, name: &str) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Name)>()
        .iter(world)
        .find_map(|(entity, found)| (found.as_str() == name).then_some(entity))
}

/// What `input::route` decides for a key event; the window backend's own key event cannot be
/// built outside of it.
fn route_chord(
    In(event): In<NormalizedInputEvent>,
    mut owner: NonSendMut<HostOwner>,
    focus: Res<InputFocus>,
    editors: Query<Option<&ChatComposer>, With<EditableText>>,
    guard: ModalGuard,
) {
    let editor = focus
        .get()
        .and_then(|entity| editors.get(entity).ok())
        .map(|composer| composer.is_some());
    if belongs_to_window(&guard, &event, editor) {
        return;
    }
    route_keyboard(&mut owner, event, guard.locks_input(), editor);
}

impl Client {
    /// Clicks the Options button of the toolbar and then each of these controls.
    pub fn open_options(&mut self, path: &[&str]) -> TestResult {
        self.click("the Options button", |app| {
            let world = app.world_mut();
            world
                .query::<(Entity, &ControlButton)>()
                .iter(world)
                .find_map(|(entity, button)| {
                    matches!(button, ControlButton::Options).then_some(entity)
                })
        })?;
        for name in path {
            self.option_click(name)?;
        }
        Ok(())
    }

    /// Clicks the control of this name, after the wheel has brought it into view.
    pub fn option_click(&mut self, name: &str) -> TestResult {
        self.option_press(name, |app| named(app, name))
    }

    /// Clicks the control that `find` returns, after the wheel has brought it into view.
    pub fn option_press(
        &mut self,
        what: &str,
        find: impl Fn(&mut App) -> Option<Entity>,
    ) -> TestResult {
        self.wait(what, |app| find(app).is_some())?;
        // What already shows needs no wheel, and the frames that let a page come to rest.
        let shows = find(&mut self.app).is_some_and(|entity| self.place(entity).is_ok());
        if !shows || self.reach(what, &find).is_err() {
            self.option_reach(what, &find)?;
            self.reach(what, &find)?;
        }
        self.button(ButtonState::Pressed)?;
        self.button(ButtonState::Released)
    }

    /// Clicks OK and waits until the game has the keyboard and the pointer again.
    pub fn close_options(&mut self) -> TestResult {
        self.option_click("options.ok")?;
        self.wait("the Options window closed", |app| {
            !app.world().non_send::<HostOwner>().modal_active()
        })?;
        for _ in 0..3 {
            self.app.update();
        }
        Ok(())
    }

    /// Turns the wheel over the page until the middle of the control shows. The pointer rests
    /// where the page itself scrolls: inside a list or a field, the wheel scrolls that one.
    pub fn option_reach(
        &mut self,
        what: &str,
        find: impl Fn(&mut App) -> Option<Entity>,
    ) -> TestResult {
        self.wait(what, |app| find(app).is_some())?;
        for _ in 0..40 {
            for _ in 0..3 {
                self.app.update();
            }
            let entity = find(&mut self.app).ok_or_else(|| format!("{what} vanished"))?;
            if self.place(entity).is_ok() {
                return Ok(());
            }
            let world = self.app.world();
            let page = self
                .above(entity)
                .into_iter()
                .rfind(|entity| world.get::<ScrollArea>(*entity).is_some())
                .ok_or_else(|| format!("{what} is not shown and in no page"))?;
            let area = self
                .place(page)
                .map_err(|fault| format!("{}: the page of {what} {fault}", self.size))?;
            let below = world
                .get::<bevy::ui::UiGlobalTransform>(entity)
                .is_some_and(|at| at.translation.y > area.center().y);
            let mut free = false;
            for step in 1..40_u8 {
                let y = area.min.y + area.height() * f32::from(step) / 40.;
                self.move_to(Vec2::new(area.min.x + 1., y).round())?;
                if self.wheel_target() == Some(page) {
                    free = true;
                    break;
                }
            }
            if !free {
                return Err(format!("{what}: no free place of the page for the wheel").into());
            }
            self.page_wheel(if below { -1. } else { 1. })?;
        }
        Err(format!("{}: the wheel does not reach {what}", self.size).into())
    }

    fn above(&self, entity: Entity) -> Vec<Entity> {
        let world = self.app.world();
        let mut path = Vec::new();
        let mut current = Some(entity);
        while let Some(entity) = current {
            path.push(entity);
            current = world.get::<ChildOf>(entity).map(ChildOf::parent);
        }
        path
    }

    /// The list, field or page that a wheel turn would scroll where the pointer is.
    pub(super) fn wheel_target(&self) -> Option<Entity> {
        let world = self.app.world();
        let front = world
            .resource::<HoverMap>()
            .get(&PointerId::Mouse)?
            .iter()
            .filter(|(entity, _)| world.get::<ComputedNode>(**entity).is_some())
            .min_by(|(_, a), (_, b)| a.depth.total_cmp(&b.depth))
            .map(|(entity, _)| *entity)?;
        self.above(front).into_iter().find(|entity| {
            world.get::<ScrollArea>(*entity).is_some()
                || world.get::<EditableText>(*entity).is_some()
        })
    }

    /// One wheel notch where the pointer is, as Bevy reports it.
    fn page_wheel(&mut self, notch: f32) -> TestResult {
        let world = self.app.world_mut();
        let input = MouseWheel {
            unit: MouseScrollUnit::Line,
            x: 0.,
            y: notch,
            window: world
                .query_filtered::<Entity, With<PrimaryWindow>>()
                .single(world)?,
            phase: TouchPhase::Moved,
        };
        world.write_message(WindowEvent::from(input));
        world.write_message(input);
        self.app.update();
        Ok(())
    }

    /// Drags the slider's thumb to the left by this share of the slider's length.
    pub fn option_slide(&mut self, name: &str, share: f32) -> TestResult {
        self.option_reach(name, |app| named(app, name))?;
        let (_, place) = self.shown(name, |app| named(app, name))?;
        let from = self.reach(name, |app| named(app, name))?;
        self.button(ButtonState::Pressed)?;
        for step in 1..=4_u8 {
            let left = place.width() * share * f32::from(step) / 4.;
            self.move_to((from - Vec2::new(left, 0.)).round())?;
        }
        self.button(ButtonState::Released)
    }

    /// The number beside the slider.
    pub fn option_number(&mut self, name: &str) -> TestResult<u8> {
        let slider = named(&mut self.app, name).ok_or_else(|| format!("no {name}"))?;
        let world = self.app.world();
        let row = world.get::<ChildOf>(slider).ok_or("the slider's row")?;
        let number = world
            .get::<Children>(row.parent())
            .and_then(|row| row.last())
            .and_then(|last| world.get::<Text>(*last))
            .ok_or_else(|| format!("no number beside {name}"))?;
        Ok(number.0.parse()?)
    }

    /// Clicks the field and types over all of its text.
    pub fn option_type(
        &mut self,
        what: &str,
        find: impl Fn(&mut App) -> Option<Entity>,
        text: &str,
    ) -> TestResult {
        self.option_reach(what, &find)?;
        self.click(what, &find)?;
        self.wait("the field has the focus", |app| {
            let field = find(app);
            field.is_some() && app.world().resource::<InputFocus>().get() == field
        })?;
        self.key(KeyCode::ControlLeft, Key::Control, ButtonState::Pressed)?;
        self.type_text(&[(KeyCode::KeyA, "a")])?;
        self.key(KeyCode::ControlLeft, Key::Control, ButtonState::Released)?;
        for part in text.chars() {
            let mut bytes = [0; 4];
            // The field reads the logical key.
            let code = KeyCode::Unidentified(NativeKeyCode::Unidentified);
            self.type_text(&[(code, &*part.encode_utf8(&mut bytes))])?;
        }
        self.wait("the typed text", |app| {
            find(app)
                .and_then(|field| app.world().get::<EditableText>(field))
                .is_some_and(|field| field.value() == text)
        })
    }

    /// Waits until the window shows a text with this part. The toolbar's own options dialog
    /// repeats the feedback in a text without a size while the Options window is in use.
    pub fn option_reads(&mut self, part: &str) -> TestResult {
        self.option_reach(part, |app| {
            let world = app.world_mut();
            world
                .query::<(Entity, &Text, &ComputedNode, &InheritedVisibility)>()
                .iter(world)
                .find_map(|(entity, text, node, visibility)| {
                    (text.0.contains(part)
                        && visibility.get()
                        && node.size().cmpgt(Vec2::ZERO).all())
                    .then_some(entity)
                })
        })
        .map_err(|error| format!("{error}; {}", self.option_state()).into())
    }

    /// The feedback of the settings, and each text that repeats it or that belongs to the custom
    /// hotkey editor, whose text also tells whether the key capture is on.
    fn option_state(&mut self) -> String {
        let world = self.app.world_mut();
        let feedback = world.non_send::<HostOwner>().settings.feedback.clone();
        let texts: Vec<_> = world
            .query::<(&Text, &ComputedNode, &InheritedVisibility)>()
            .iter(world)
            .filter(|(text, ..)| {
                !feedback.is_empty() && text.0 == feedback
                    || text.0.contains("| Send automatically:")
            })
            .map(|(text, node, visibility)| (text.0.clone(), node.size(), visibility.get()))
            .collect();
        format!("feedback {feedback:?}, texts with size and visibility {texts:?}")
    }

    /// Presses and releases the chord for the game, which acts before the next frame.
    pub fn press_chord(&mut self, chord: &str) -> TestResult {
        let (code, modifiers) =
            parse_action_chord(chord).ok_or_else(|| format!("{chord} is no chord"))?;
        for state in [PhysicalState::Pressed, PhysicalState::Released] {
            let event = NormalizedInputEvent::Key {
                code,
                state,
                modifiers,
                repeat: false,
            };
            self.app
                .world_mut()
                .run_system_once_with(route_chord, event)
                .map_err(|error| format!("{error:?}"))?;
        }
        Ok(())
    }

    /// Gives this window a key in both chat modes, as the hotkey page does, and presses it.
    pub fn press_own_key(&mut self, id: &str) -> TestResult {
        const OWN: &str = "CTRL+SHIFT+F9";
        {
            let mut owner = self.app.world_mut().non_send_mut::<HostOwner>();
            let preferences = &mut owner.settings.preferences;
            let chat = preferences.hotkey_contexts.chat_on;
            for mode in [!chat, chat] {
                preferences.select_hotkey_context(mode)?;
                preferences.rebind(id, OWN)?;
            }
        }
        self.press_chord(OWN)
    }
}
