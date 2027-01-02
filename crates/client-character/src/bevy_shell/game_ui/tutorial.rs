//! Server tutorial steps projected onto the gameplay HUD.
#[path = "tutorial/cards.rs"]
pub mod cards;
#[path = "tutorial/popup.rs"]
pub mod popup;
#[path = "tutorial/vocation.rs"]
pub mod vocation;
use self::popup::{LEVELS, Popup, WELCOME};
use super::{GameRegions, modal::ModalGuard};
use crate::bevy_shell::ui::sheet;
use crate::bevy_shell::{owner::HostOwner, ui::Skins};
use bevy::{input_focus::InputFocus, prelude::*, text::EditableText, ui_widgets::Activate};
use oteryn_client_ui::tutorial_notices::{NoticePanel, hint_text};
use oteryn_client_ui_bevy as source;
use std::collections::VecDeque;

#[derive(Default)]
struct TutorialSteps {
    generation: u64,
    revision: u64,
    /// The number and the line of every hint; a line without a picture has the number 0.
    seen: VecDeque<(u8, String)>,
    cursor: usize,
}
impl TutorialSteps {
    fn sync(&mut self, generation: u64, panel: Option<&NoticePanel>) {
        if self.generation != generation {
            self.generation = generation;
            self.seen.clear();
            self.cursor = 0;
            self.revision = self.revision.saturating_add(1);
        }
        let lines: Vec<(u8, &str)> = panel
            .filter(|panel| panel.tutorial_selected)
            .map(|panel| panel.hints().collect())
            .unwrap_or_default();
        let seen: Vec<(u8, &str)> = self
            .seen
            .iter()
            .map(|(id, line)| (*id, line.as_str()))
            .collect();
        if seen == lines {
            return;
        }
        // The retained notice log evicts its oldest entry at 32 lines. Preserve
        // the current/dismissed position across that rolling window.
        let overlap = (0..=seen.len().min(lines.len()))
            .rev()
            .find(|&count| {
                seen.iter()
                    .skip(seen.len() - count)
                    .eq(lines.iter().take(count))
            })
            .unwrap_or(0);
        self.cursor = self.cursor.saturating_sub(seen.len() - overlap);
        self.seen = lines
            .into_iter()
            .map(|(id, line)| (id, line.to_owned()))
            .collect();
        self.revision = self.revision.saturating_add(1);
    }
    fn current(&self) -> Option<(u8, &str)> {
        self.seen
            .get(self.cursor)
            .map(|(id, line)| (*id, line.as_str()))
    }
    fn next(&mut self) {
        self.cursor = self.cursor.saturating_add(1).min(self.seen.len());
        self.revision = self.revision.saturating_add(1);
    }
    fn close(&mut self) {
        self.cursor = self.seen.len();
        self.revision = self.revision.saturating_add(1);
    }
    fn key(&self) -> (u64, u64) {
        (self.generation, self.revision)
    }
}
/// The levels whose picture the character has seen, in its remembered values.
const SEEN_LEVELS: &str = "tutorial_levels";

/// The pictures of the levels that the character reaches while it plays.
#[derive(Default)]
struct LevelNews {
    generation: u64,
    level: Option<u32>,
    told: Vec<u8>,
    open: VecDeque<u8>,
}
impl LevelNews {
    /// A character that enters the world with a level has passed it already.
    fn sync(&mut self, owner: &HostOwner) {
        if self.generation != owner.generation() || owner.play.is_none() {
            *self = Self {
                generation: owner.generation(),
                ..default()
            };
        }
        let Some(now) = owner
            .play
            .as_ref()
            .and_then(|play| play.link.spellbook_actor_level())
        else {
            return;
        };
        let Some(before) = self.level.replace(now).filter(|before| *before < now) else {
            return;
        };
        for level in LEVELS {
            let reached = before < u32::from(level) && u32::from(level) <= now;
            if !reached || self.told.contains(&level) {
                continue;
            }
            self.told.push(level);
            let mut seen: Vec<u8> = owner.recall(SEEN_LEVELS).unwrap_or_default();
            if !seen.contains(&level) {
                seen.push(level);
                owner.remember(SEEN_LEVELS, &seen);
                self.open.push_back(level);
            }
        }
    }
}

/// What stands on the screen: a step, or the picture of a level.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Shown {
    Step((u64, u64)),
    Level(u64, u8),
}

#[derive(Resource, Default)]
struct State {
    steps: TutorialSteps,
    levels: LevelNews,
    panel: Option<Entity>,
    rendered: Option<Shown>,
}
impl State {
    fn shown(&self) -> Option<Shown> {
        if self.steps.current().is_some() {
            return Some(Shown::Step(self.steps.key()));
        }
        let level = self.levels.open.front()?;
        Some(Shown::Level(self.levels.generation, *level))
    }
    /// Whether the welcome window, which comes before the choice of a vocation, is open.
    fn welcomes(&self) -> bool {
        self.steps.current().is_some_and(|(id, _)| id == WELCOME)
    }
    /// Goes on from `shown`; a control of an earlier window does nothing.
    fn advance(&mut self, shown: Shown, next: bool) {
        if self.shown() != Some(shown) {
            return;
        }
        match shown {
            Shown::Step(_) if next => self.steps.next(),
            Shown::Step(_) => self.steps.close(),
            Shown::Level(..) => {
                self.levels.open.pop_front();
            }
        }
    }
}
#[derive(Component)]
struct Action {
    shown: Shown,
    next: bool,
}
/// The picture windows that Enter and Escape close.
#[derive(Component)]
struct ClosedByKeys;

pub fn install(app: &mut App) {
    vocation::install(app);
    app.init_resource::<State>().add_systems(
        Update,
        (
            (sync, keys, render).chain().before(vocation::project),
            popup::place.after(render).after(vocation::project),
            highlight.after(render),
        )
            .after(super::project),
    );
}
fn sync(owner: NonSend<HostOwner>, mut state: ResMut<State>) {
    let panel = owner.play.as_ref().map(|play| play.link.notices_panel());
    state.steps.sync(owner.generation(), panel.as_ref());
    state.levels.sync(&owner);
    if state.welcomes()
        && owner.play.as_ref().is_some_and(|play| {
            play.link
                .tutorial_vocation_panel()
                .observation
                .is_some_and(|observation| observation.chosen != 0)
        })
    {
        state.steps.next();
    }
}
/// Enter stays with a text field that holds a text, as a message that the player types.
fn keys(
    owner: NonSend<HostOwner>,
    pressed: Option<Res<ButtonInput<KeyCode>>>,
    focus: Option<Res<InputFocus>>,
    texts: Query<&EditableText>,
    windows: Query<(), With<ClosedByKeys>>,
    guard: ModalGuard,
    mut state: ResMut<State>,
) {
    let Some(pressed) = pressed else {
        return;
    };
    let typing = || {
        focus
            .as_ref()
            .and_then(|focus| focus.get())
            .and_then(|field| texts.get(field).ok())
            .is_some_and(|text| !text.value().to_string().is_empty())
    };
    let enter = pressed.any_just_pressed([KeyCode::Enter, KeyCode::NumpadEnter]);
    if !(pressed.just_pressed(KeyCode::Escape) || enter && !typing()) || owner.input_locked() {
        return;
    }
    if let (Some(window), Some(shown)) = (state.panel, state.rendered)
        && windows.contains(window)
        && guard.allows(window)
    {
        state.advance(shown, true);
    }
}
fn render(mut commands: Commands, skins: Res<Skins>, mut state: ResMut<State>) {
    let shown = state.shown();
    if state.rendered == shown {
        return;
    }
    if let Some(panel) = state.panel.take() {
        commands.entity(panel).despawn();
    }
    state.rendered = shown;
    let Some(shown) = shown else {
        return;
    };
    let (popup, text) = match (shown, state.steps.current()) {
        (Shown::Level(_, level), _) => (
            Popup::of_level(level),
            tr!("New adventures are waiting for you.").to_owned(),
        ),
        (Shown::Step(_), Some((id, line))) => (Popup::of_hint(id), hint_text(line)),
        (Shown::Step(_), None) => return,
    };
    let Some(popup) = popup else {
        state.panel = Some(text_box(&mut commands, &skins, &state.steps, shown, &text));
        return;
    };
    let [window, button] = popup.spawn(&mut commands, &skins, &text);
    commands
        .entity(button)
        .try_insert(Action { shown, next: true })
        .observe(activate);
    if popup.button.is_none() {
        commands.entity(window).try_insert(ClosedByKeys);
    }
    state.panel = Some(window);
}
/// The words of a hint that has no picture.
fn text_box(
    commands: &mut Commands,
    skins: &Skins,
    steps: &TutorialSteps,
    shown: Shown,
    hint: &str,
) -> Entity {
    let panel = commands
        .spawn((
            crate::bevy_shell::game_ui::dialog::dialog_frame(skins.frame.clone()),
            sheet::named("tutorial.window"),
            GlobalZIndex(100),
        ))
        .id();
    let text = commands
        .spawn(source::text(
            &format!(
                "{}\n\n{}",
                lfmt!(
                    "Tutorial — Step {} of {}",
                    steps.cursor + 1,
                    steps.seen.len()
                ),
                hint
            ),
            source::font(skins.font.clone(), false),
        ))
        .id();
    commands.entity(panel).add_child(text);
    let controls = commands
        .spawn(sheet::styled("tutorial.controls", Node::default()))
        .id();
    commands.entity(panel).add_child(controls);
    for (caption, next) in [(tr!("Next"), true), (tr!("Close"), false)] {
        let button = commands
            .spawn((
                source::button(skins.buttons.clone(), 80.),
                Action { shown, next },
            ))
            .observe(activate)
            .id();
        let text = commands
            .spawn(source::button_caption(caption, skins.font.clone()))
            .id();
        commands.entity(button).add_child(text);
        commands.entity(controls).add_child(button);
    }
    panel
}
fn activate(
    event: On<Activate>,
    actions: Query<&Action>,
    mut state: ResMut<State>,
    guard: ModalGuard,
) {
    if !guard.allows(event.entity) {
        return;
    }
    let Ok(action) = actions.get(event.entity) else {
        return;
    };
    state.advance(action.shown, action.next);
}
fn target(text: &str, regions: &GameRegions) -> Option<Entity> {
    text.to_lowercase()
        .split(|ch: char| !ch.is_alphanumeric())
        .find_map(|word| match word {
            "health" | "mana" | "vitals" => Some(regions.vitals),
            "minimap" => Some(regions.minimap),
            "inventory" | "equipment" => Some(regions.equipment),
            "backpack" | "containers" => Some(regions.containers),
            "battle" => Some(regions.battle),
            "skills" => Some(regions.skills),
            "vip" => Some(regions.vip),
            "analyzers" => Some(regions.analyzers),
            "chat" | "console" => Some(regions.chat),
            "hotbar" | "hotbars" => Some(regions.bars),
            "map" | "viewport" => Some(regions.world),
            _ => None,
        })
}
fn highlight(
    mut commands: Commands,
    state: Res<State>,
    regions: Res<GameRegions>,
    outlines: Query<&Outline>,
    mut previous: Local<Option<(Entity, Option<Outline>)>>,
) {
    let target = state
        .steps
        .current()
        // A picture explains itself.
        .filter(|(id, _)| Popup::of_hint(*id).is_none())
        .and_then(|(_, text)| target(text, &regions));
    if previous.as_ref().map(|(entity, _)| *entity) == target {
        return;
    }
    if let Some((entity, outline)) = previous.take()
        && let Ok(mut entity) = commands.get_entity(entity)
    {
        if let Some(outline) = outline {
            entity.try_insert(outline);
        } else {
            entity.remove::<Outline>();
        }
    }
    if let Some(entity) = target {
        *previous = Some((entity, outlines.get(entity).ok().cloned()));
        commands.entity(entity).try_insert(Outline::new(
            px(3.),
            px(-3.),
            Color::srgb(1., 0.85, 0.15),
        ));
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tutorial_highlight_target() {
        let mut app = App::new();
        let ids: Vec<_> = (0..11)
            .map(|_| app.world_mut().spawn(Node::default()).id())
            .collect();
        app.insert_resource(GameRegions {
            vitals: ids[0],
            minimap: ids[1],
            equipment: ids[2],
            containers: ids[3],
            battle: ids[4],
            skills: ids[5],
            vip: ids[6],
            analyzers: ids[7],
            chat: ids[8],
            bars: ids[9],
            world: ids[10],
        });
        app.world_mut()
            .entity_mut(ids[2])
            .insert(Outline::new(px(1.), px(1.), Color::WHITE));
        app.init_resource::<State>();
        app.add_systems(Update, highlight);
        app.world_mut().resource_mut::<State>().steps.sync(
            1,
            Some(&oteryn_client_ui::tutorial_notices::NoticePanel {
                tutorial_selected: true,
                tutorial: [
                    "Open your inventory.".into(),
                    "Read the skills panel.".into(),
                ]
                .into(),
                ..default()
            }),
        );
        app.update();
        assert_eq!(
            app.world()
                .get::<Outline>(ids[2])
                .map(|outline| (outline.width, outline.offset)),
            Some((px(3.), px(-3.)))
        );
        assert!(app.world().get::<Outline>(ids[5]).is_none());
        app.world_mut().resource_mut::<State>().steps.next();
        app.update();
        assert_eq!(
            app.world()
                .get::<Outline>(ids[2])
                .map(|outline| (outline.width, outline.offset)),
            Some((px(1.), px(1.)))
        );
        assert!(app.world().get::<Outline>(ids[5]).is_some());
        app.world_mut().resource_mut::<State>().steps.close();
        app.update();
        assert!(app.world().get::<Outline>(ids[5]).is_none());
    }
}

#[cfg(test)]
mod step_tests {
    use super::*;
    use oteryn_client_runtime::tutorial_notices::{Notice, TutorialNotice, tutorial};
    use oteryn_client_ui::tutorial_notices::NoticePanel;

    #[test]
    fn tutorial_retained_step_flow() {
        let mut panel = NoticePanel {
            tutorial_selected: true,
            ..Default::default()
        };
        panel.apply(tutorial(TutorialNotice::Hint(1)));
        panel.apply(Notice::Tutorial("Open your inventory.".into()));
        let mut steps = TutorialSteps::default();
        steps.sync(1, Some(&panel));
        assert_eq!(steps.current(), panel.hints().next());
        steps.next();
        assert_eq!(steps.current(), Some((0, "Open your inventory.")));
        steps.close();
        steps.sync(1, Some(&panel));
        assert_eq!(steps.current(), None);
        panel.apply(Notice::Tutorial("Read the skills panel.".into()));
        steps.sync(1, Some(&panel));
        assert_eq!(steps.current(), Some((0, "Read the skills panel.")));
        steps.next();
        assert_eq!(steps.current(), None);
        steps.sync(2, Some(&panel));
        assert_eq!(steps.current(), panel.hints().next());
        steps.sync(2, None);
        assert_eq!(steps.current(), None);
        let mut panel = NoticePanel {
            tutorial_selected: true,
            ..Default::default()
        };
        for id in 0..32 {
            panel.apply(Notice::Tutorial(format!("Hint {id}")));
        }
        steps.sync(3, Some(&panel));
        steps.close();
        panel.apply(Notice::Tutorial("New hint after rollover".into()));
        steps.sync(3, Some(&panel));
        assert_eq!(steps.current(), Some((0, "New hint after rollover")));
    }
}

#[cfg(test)]
mod widget_tests {
    use super::popup::TutorialPicture;
    use super::*;

    #[test]
    fn a_hint_with_a_picture_opens_it_with_one_button() {
        let mut app = App::new();
        app.init_resource::<State>();
        app.insert_resource(Skins {
            buttons: source::ButtonImages {
                up: default(),
                down: default(),
            },
            checked: default(),
            unchecked: default(),
            frame: default(),
            inset: default(),
            font: default(),
        });
        app.add_systems(Update, render);
        let mut panel = NoticePanel {
            tutorial_selected: true,
            ..default()
        };
        let hints = [1, 2, 3, 4, 5, 6, 7, 11, 13, 14];
        for id in hints {
            panel.hint(id, format!("Hint {id}"));
        }
        app.world_mut()
            .resource_mut::<State>()
            .steps
            .sync(1, Some(&panel));
        for id in hints {
            app.update();
            let world = app.world_mut();
            let shown: Vec<_> = world
                .query::<&TutorialPicture>()
                .iter(world)
                .map(|picture| picture.0)
                .collect();
            let wanted: Vec<_> = Popup::of_hint(id)
                .map(|popup| popup.picture)
                .into_iter()
                .collect();
            assert_eq!(shown, wanted, "{id}");
            let words = format!("Hint {id}");
            assert!(
                world
                    .query::<&Text>()
                    .iter(world)
                    .any(|text| text.0 == words),
                "the words stand in the place of an absent picture"
            );
            let shown: Vec<_> = world
                .query::<&Action>()
                .iter(world)
                .map(|action| action.shown)
                .collect();
            assert_eq!(shown.len(), 1, "{id}");
            let mut state = world.resource_mut::<State>();
            for shown in shown {
                state.advance(shown, true);
                // The same button again is too late for the next hint.
                state.advance(shown, true);
            }
        }
        app.update();
        let world = app.world_mut();
        assert_eq!(world.query::<&TutorialPicture>().iter(world).count(), 0);
    }

    /// The character enters the world once more.
    fn enter(app: &mut App) -> Result<crate::play::Outbox, Box<dyn std::error::Error>> {
        let (link, _commands, outbox) = crate::play::play_channel();
        let mut owner = app.world_mut().non_send_mut::<HostOwner>();
        owner.enter_character(Some([1; 16]));
        owner.play = Some(crate::bevy_shell::owner::ActivePlay {
            view: crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?,
            link,
        });
        Ok(outbox)
    }
    /// The picture that stands on the screen after the server has told this level.
    fn picture_at(
        app: &mut App,
        outbox: &crate::play::Outbox,
        level: u32,
    ) -> Result<Option<&'static str>, Box<dyn std::error::Error>> {
        let told = oteryn_session::skill_display::SkillDisplay { level, ..default() };
        outbox.bevy_skill_display_fixture(&told.encode().ok_or("skills")?);
        app.update();
        let world = app.world_mut();
        let mut pictures = world.query::<&TutorialPicture>();
        Ok(pictures.iter(world).next().map(|picture| picture.0.file))
    }

    #[test]
    fn a_level_opens_its_picture_once_and_only_when_it_is_reached() -> Result<(), String> {
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(|| level_flow().map_err(|error| error.to_string()))
            .map_err(|error| error.to_string())?
            .join()
            .map_err(|_| "tutorial level thread failed")?
    }

    fn level_flow() -> Result<(), Box<dyn std::error::Error>> {
        let mut app = App::new();
        app.init_resource::<State>();
        app.insert_resource(Skins {
            buttons: source::ButtonImages {
                up: default(),
                down: default(),
            },
            checked: default(),
            unchecked: default(),
            frame: default(),
            inset: default(),
            font: default(),
        });
        app.insert_non_send(HostOwner::new(None)?);
        app.add_systems(Update, (sync, render).chain());
        let ten = Some("images/tutorial/backdrop_popup_level10.png");
        let twenty = Some("images/tutorial/backdrop_popup_level20.png");
        let close = |app: &mut App| {
            let mut state = app.world_mut().resource_mut::<State>();
            if let Some(shown) = state.rendered {
                state.advance(shown, true);
            }
        };

        let outbox = enter(&mut app)?;
        assert_eq!(picture_at(&mut app, &outbox, 9)?, None);
        assert_eq!(picture_at(&mut app, &outbox, 10)?, ten);
        close(&mut app);
        assert_eq!(picture_at(&mut app, &outbox, 10)?, None);
        // Lost by a death and reached again.
        assert_eq!(picture_at(&mut app, &outbox, 9)?, None);
        assert_eq!(picture_at(&mut app, &outbox, 10)?, None);

        // The next login remembers it, and a login at level 20 has passed that one.
        let outbox = enter(&mut app)?;
        assert_eq!(picture_at(&mut app, &outbox, 9)?, None);
        assert_eq!(picture_at(&mut app, &outbox, 10)?, None);
        let outbox = enter(&mut app)?;
        assert_eq!(picture_at(&mut app, &outbox, 20)?, None);
        let outbox = enter(&mut app)?;
        assert_eq!(picture_at(&mut app, &outbox, 19)?, None);
        assert_eq!(picture_at(&mut app, &outbox, 21)?, twenty);
        Ok(())
    }

    #[test]
    fn tutorial_step_flow() -> Result<(), Box<dyn std::error::Error>> {
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(|| step_flow().map_err(|error| error.to_string()))?
            .join()
            .map_err(|_| "tutorial test thread failed")??;
        Ok(())
    }

    fn step_flow() -> Result<(), Box<dyn std::error::Error>> {
        let mut app = App::new();
        app.init_resource::<State>();
        app.insert_resource(Skins {
            buttons: source::ButtonImages {
                up: default(),
                down: default(),
            },
            checked: default(),
            unchecked: default(),
            frame: default(),
            inset: default(),
            font: default(),
        });
        let (link, _commands, outbox) = crate::play::play_channel();
        outbox.tutorial_test_selected();
        let mut owner = HostOwner::new(None)?;
        owner.play = Some(crate::bevy_shell::owner::ActivePlay {
            view: crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?,
            link,
        });
        app.insert_non_send(owner);
        app.add_systems(Update, (sync, render).chain());
        for (sequence, hint) in [(1, 40), (2, 41)] {
            outbox.push(vec![oteryn_session::SessionEvent::TutorialNotice(
                oteryn_session::AppliedDelta {
                    server_sequence: sequence,
                    base_revision: sequence - 1,
                    new_revision: sequence,
                    value: oteryn_client_runtime::tutorial_notices::TutorialNotice::Hint(hint),
                },
            )]);
        }
        app.update();
        let button = |app: &mut App, next: bool| -> Result<Entity, Box<dyn std::error::Error>> {
            app.world_mut()
                .query::<(Entity, &Action)>()
                .iter(app.world())
                .find_map(|(entity, action)| (action.next == next).then_some(entity))
                .ok_or("tutorial control missing".into())
        };
        assert!(
            app.world_mut()
                .query::<&Text>()
                .iter(app.world())
                .any(|text| text.0.contains("Tutorial hint 40"))
        );
        let next = button(&mut app, true)?;
        app.world_mut().trigger(Activate { entity: next });
        app.update();
        assert!(
            app.world_mut()
                .query::<&Text>()
                .iter(app.world())
                .any(|text| text.0.contains("Tutorial hint 41"))
        );
        let close = button(&mut app, false)?;
        app.world_mut().trigger(Activate { entity: close });
        app.update();
        assert_eq!(
            app.world_mut().query::<&Action>().iter(app.world()).count(),
            0
        );
        Ok(())
    }

    #[test]
    fn a_polish_player_reads_the_tutorial_box_in_polish() {
        use oteryn_client_runtime::tutorial_notices::{TutorialNotice, tutorial};
        use oteryn_client_ui::localization::{Language, with_language};
        let mut app = App::new();
        app.init_resource::<State>();
        app.insert_resource(Skins {
            buttons: source::ButtonImages {
                up: default(),
                down: default(),
            },
            checked: default(),
            unchecked: default(),
            frame: default(),
            inset: default(),
            font: default(),
        });
        app.add_systems(Update, render);
        app.edit_schedule(Update, |schedule| {
            schedule.set_executor(bevy::ecs::schedule::SingleThreadedExecutor::new());
        });
        let mut panel = NoticePanel {
            tutorial_selected: true,
            ..default()
        };
        panel.apply(tutorial(TutorialNotice::Hint(40)));
        app.world_mut()
            .resource_mut::<State>()
            .steps
            .sync(1, Some(&panel));
        with_language(Language::Pl, || app.update());
        let mut texts = app.world_mut().query::<&Text>();
        let shown: Vec<_> = texts
            .iter(app.world())
            .map(|text| text.0.as_str())
            .collect();
        let step = with_language(Language::Pl, || {
            hint_text("Tutorial hint 40: follow the tutorial path.")
        });
        let step = format!("Samouczek — krok 1 z 1\n\n{step}");
        for expected in [step.as_str(), "Dalej", "Zamknij"] {
            assert!(shown.contains(&expected), "{expected}: {shown:?}");
        }
    }
}
