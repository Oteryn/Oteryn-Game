use super::{
    super::hud_panes::tracker::{self as tracker_chrome, Tool},
    *,
};
use crate::bevy_shell::ui::sheet;
use oteryn_client_ui::{localization::Language, prey::prey::Slot};

/// The session, the language, the slots and the pictures the rows were last drawn from.
type Shown = (u64, Language, Vec<Slot>, u8);
#[derive(Component)]
pub(super) struct Contents;

#[allow(clippy::too_many_arguments)] // The offline preview flag comes on top of the panel's own state.
pub(super) fn project(
    mut commands: Commands,
    #[cfg(feature = "live-ui")] preview: Option<Res<crate::bevy_shell::preview_mode::Preview>>,
    owner: NonSend<HostOwner>,
    skins: Res<Skins>,
    mut tracker: ResMut<PreyTracker>,
    sidebar: Option<Res<super::super::Sidebar>>,
    contents: Query<Entity, With<Contents>>,
    mut seen: Local<Option<Shown>>,
    mut body: Local<Option<[Entity; 2]>>,
    mut restored: Local<Option<u64>>,
) {
    let generation = owner.play.as_ref().map(|_| owner.generation());
    if *restored != generation {
        *restored = generation;
        // The task tracker reads the prey for this one as soon as it is shown.
        if generation.is_some() && owner.recall("prey_tracker") == Some(true) {
            tracker.visible = generation;
        }
    } else if generation.is_some() && tracker.is_changed() {
        owner.remember("prey_tracker", &(tracker.visible == generation));
    }
    #[cfg(feature = "live-ui")]
    let offline = preview.is_some();
    #[cfg(not(feature = "live-ui"))]
    let offline = false;
    let Some(panel) = owner
        .play
        .as_ref()
        .filter(|_| tracker.visible == Some(owner.generation()))
        .map(|play| play.link.prey_panel())
        .filter(|p| p.selected || offline)
    else {
        if tracker.visible.is_some() && tracker.visible != generation {
            tracker.visible = None;
        }
        *seen = None;
        *body = None;
        for entity in &contents {
            commands.entity(entity).try_despawn();
        }
        return;
    };
    let (rows, cards) = panel
        .confirmed
        .map(|reply| (reply.slots, reply.wildcard_balance))
        .unwrap_or_default();
    let next = (
        owner.generation(),
        oteryn_client_ui::localization::current(),
        rows,
        cards,
    );
    if seen.as_ref() == Some(&next) && contents.single().is_ok() {
        return;
    }
    let root = if let Ok(entity) = contents.single() {
        entity
    } else {
        let entity = commands
            .spawn((
                Contents,
                Name::new("prey.tracker"),
                tracker_chrome::panel(&skins),
                Node {
                    width: percent(100.),
                    padding: UiRect::new(px(4.), px(4.), px(0.), px(4.)),
                    flex_direction: FlexDirection::Column,
                    flex_shrink: 0.,
                    ..default()
                },
            ))
            .id();
        #[cfg(feature = "live-ui")]
        if offline {
            commands
                .entity(entity)
                .try_insert(super::super::hud_panes::PreviewTracker);
        }
        if !offline && let Some(sidebar) = sidebar {
            commands.entity(sidebar.right_widgets).add_child(entity);
        }
        entity
    };
    // Only the content column is replaced. The nine frame pieces belong to the root.
    for old in body.take().into_iter().flatten() {
        commands.entity(old).try_despawn();
    }
    let bar = title_bar(&mut commands, &skins, root);
    let column = commands
        .spawn((
            ChildOf(root),
            sheet::styled(
                "prey.tracker.rows",
                Node {
                    width: percent(100.),
                    flex_direction: FlexDirection::Column,
                    ..default()
                },
            ),
        ))
        .id();
    *body = Some([bar, column]);
    // A locked slot has no row, as in OTClient's tracker.
    let open = next.2.iter().filter(|slot| slot.state != 0);
    if open.clone().next().is_none() {
        let empty = label(
            &mut commands,
            &skins,
            column,
            local("No active prey", "Brak aktywnej zdobyczy"),
        );
        commands
            .entity(empty)
            .try_insert(Name::new("prey.tracker.empty"));
    }
    for slot in open {
        render_slot(&mut commands, &skins, column, slot, cards);
    }
    *seen = Some(next);
}

fn title_bar(commands: &mut Commands, skins: &Skins, root: Entity) -> Entity {
    let bar = tracker_chrome::bar(
        commands,
        skins,
        root,
        LocalPicture::whole("images/skin/classic/icon-preydialogue.png", 14, 13),
        local("Prey", "Ofiary"),
    );
    let open = Tool("widget-float", "»", local("Open Prey", "Otwórz ofiary"));
    let open = tracker_chrome::tool(commands, skins, bar, open, ());
    commands.entity(open).observe(open_prey);
    tracker_chrome::fold_tool(commands, skins, bar);
    let close = Tool("widget-close", "×", local("Close", "Zamknij"));
    let close = tracker_chrome::tool(
        commands,
        skins,
        bar,
        close,
        (
            Name::new("prey.tracker.close"),
            super::super::hud_panes::room::DockClose,
        ),
    );
    commands.entity(close).observe(close_tracker);
    bar
}

fn close_tracker(
    event: On<Activate>,
    owner: NonSend<HostOwner>,
    guard: ModalGuard,
    mut tracker: ResMut<PreyTracker>,
) {
    if !owner.input_locked() && guard.allows(event.entity) {
        tracker.visible = None;
    }
}

/// What happens when the time of a slot ends, and whether the cards suffice for it.
fn renewal(option: u8, cards: u8) -> LocalPicture {
    let file = match (option, cards) {
        (1, 1..) => "images/prey-auto-reroll-enabled.png",
        (1, _) => "images/prey-auto-reroll-enabled-failing.png",
        (2, 5..) => "images/prey-lock-prey-enabled.png",
        (2, _) => "images/prey-lock-prey-enabled-failing.png",
        _ => "images/prey-auto-extend-disabled.png",
    };
    LocalPicture::whole(file, 6, 5)
}

fn render_slot(commands: &mut Commands, skins: &Skins, parent: Entity, slot: &Slot, cards: u8) {
    let name = format!("prey.tracker.slot.{}", slot.slot);
    let line = commands
        .spawn((
            ChildOf(parent),
            bevy::ui_widgets::Button,
            sheet::background(&name),
            sheet::styled(
                name,
                Node {
                    width: percent(100.),
                    align_items: AlignItems::Center,
                    ..default()
                },
            ),
        ))
        .observe(open_prey)
        .id();
    let text = if slot.state == 2 {
        portraits::attach_sized(commands, line, &slot.selected, 26.);
        format!(
            "{}\n{} +{}%\n{:02}:{:02}",
            creature_label(&slot.selected),
            bonus_name(slot.bonus),
            slot.percent,
            slot.hunting_seconds / 3600,
            (slot.hunting_seconds / 60) % 60
        )
    } else {
        let nobody = LocalPicture::whole("images/prey-noprey-small.png", 18, 18);
        parts::icon(commands, skins, line, nobody, 18.);
        slot_title(slot.state).to_owned()
    };
    let bonus = if slot.state == 2 { slot.bonus } else { 0 };
    picture(commands, skins, line, &bonus_picture(bonus), 15.);
    let value = label(commands, skins, line, &text);
    commands.entity(value).try_insert((
        Name::new(format!("prey.tracker.value.{}", slot.slot)),
        sheet::styled_as(
            "prey.tracker.value",
            Node {
                min_width: px(0.),
                flex_grow: 1.,
                flex_basis: px(0.),
                ..default()
            },
        ),
    ));
    parts::icon(commands, skins, line, renewal(slot.option, cards), 6.);
}

/// A click on a slot opens the Prey window.
fn open_prey(event: On<Activate>, owner: NonSend<HostOwner>, guard: ModalGuard) {
    if owner.input_locked() || !guard.allows(event.entity) {
        return;
    }
    if let Some(play) = &owner.play {
        play.link.open_prey();
    }
}

#[cfg(all(test, feature = "live-ui"))]
#[test]
fn offline_tracker_has_separate_text_and_survives_reopen() -> Result<(), Box<dyn std::error::Error>>
{
    use crate::bevy_shell::preview_mode::Preview;
    let mut owner = HostOwner::new(None)?;
    let (link, _commands, _events) = crate::play::play_channel();
    owner.preview_hud(link)?;
    let generation = owner.generation();
    let mut app = App::new();
    app.insert_non_send(owner)
        .insert_resource(Preview)
        .insert_resource(Skins {
            buttons: source::ButtonImages {
                up: Handle::default(),
                down: Handle::default(),
            },
            checked: Handle::default(),
            unchecked: Handle::default(),
            frame: Handle::default(),
            inset: Handle::default(),
            font: Handle::default(),
        })
        .init_resource::<PreyTracker>()
        .add_systems(Update, project);
    for _ in 0..2 {
        app.world_mut()
            .resource_mut::<PreyTracker>()
            .toggle(generation);
        app.update();
        let root = app
            .world_mut()
            .query_filtered::<Entity, With<Contents>>()
            .single(app.world())?;
        assert!(app.world().get::<source::Frame>(root).is_some());
        assert!(app.world().get::<Text>(root).is_none());
        let texts = app
            .world_mut()
            .query::<(Entity, &Text)>()
            .iter(app.world())
            .filter(|(_, t)| !t.0.is_empty())
            .map(|(id, _)| id)
            .collect::<Vec<_>>();
        // The title, the empty list and the three buttons of the title bar.
        assert_eq!(texts.len(), 5);
        app.update();
        assert!(
            texts
                .iter()
                .all(|id| app.world().get::<Text>(*id).is_some())
        );
        app.world_mut()
            .resource_mut::<PreyTracker>()
            .toggle(generation);
        app.update();
        assert!(
            texts
                .iter()
                .all(|id| app.world().get::<Text>(*id).is_none())
        );
    }
    Ok(())
}
