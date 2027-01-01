//! The last death report remains readable in the game HUD after acknowledgement.
use super::*;
use crate::bevy_shell::ui::sheet;
use bevy::{ui::ScrollPosition, ui_widgets::ScrollArea};

#[derive(Component, Default)]
pub struct ReportPanel {
    shown: Option<(u64, u64)>,
    dismissed: Option<(u64, u64)>,
}

#[derive(Component)]
pub enum ReportLine {
    Details,
    Feedback,
}

pub fn spawn(commands: &mut Commands, skins: &Skins, world: Entity) {
    let panel = commands
        .spawn((
            ReportPanel::default(),
            ScrollArea,
            ScrollPosition::default(),
            GlobalZIndex(6),
            sheet::styled(
                "death_report",
                Node {
                    position_type: PositionType::Absolute,
                    width: percent(55.),
                    max_height: percent(45.),
                    flex_direction: FlexDirection::Column,
                    overflow: Overflow::scroll_y(),
                    display: Display::None,
                    ..default()
                },
            ),
            BackgroundColor(Color::srgba(0.07, 0.07, 0.07, 0.94)),
        ))
        .id();
    let font = source::font(skins.font.clone(), false);
    for (kind, color) in [
        (ReportLine::Details, Color::WHITE),
        (ReportLine::Feedback, source::TEXT_COLOR),
    ] {
        let line = commands
            .spawn((
                kind,
                source::text("", font.clone()),
                sheet::styled(
                    "death_report.line",
                    Node {
                        flex_shrink: 0.,
                        ..default()
                    },
                ),
            ))
            .try_insert((TextColor(color), TextLayout::default()))
            .id();
        commands.entity(panel).add_child(line);
    }
    let dismiss = commands
        .spawn((
            Name::new("death_report.dismiss"),
            source::button(skins.buttons.clone(), 80.),
        ))
        .observe(
            |event: On<bevy::ui_widgets::Activate>,
             mut panels: Query<&mut ReportPanel>,
             focus: Option<ResMut<bevy::input_focus::InputFocus>>| {
                for mut panel in &mut panels {
                    panel.dismissed = panel.shown;
                }
                // The hidden button must not keep Enter away from the chat.
                if let Some(mut focus) = focus
                    && focus.get() == Some(event.entity)
                {
                    focus.clear();
                }
            },
        )
        .id();
    let caption = commands
        .spawn(source::button_caption(tr!("Dismiss"), skins.font.clone()))
        .id();
    commands.entity(dismiss).add_child(caption);
    commands.entity(panel).add_child(dismiss);
    commands.entity(world).add_child(panel);
}

pub fn project(
    owner: NonSend<HostOwner>,
    mut panel: Query<(&mut Node, &mut ScrollPosition, &mut ReportPanel)>,
    mut lines: Query<(&ReportLine, &mut Text, &mut Node), Without<ReportPanel>>,
    mut previous: Local<Option<(u64, u64)>>,
) {
    let Ok((mut panel, mut offset, mut report)) = panel.single_mut() else {
        return;
    };
    let notice = owner.play.as_ref().and_then(|play| {
        let text = play.view.death_hud_notice()?;
        Some(((owner.generation(), play.view.death_sequence()), text))
    });
    let (key, text) = notice.unzip();
    if key != *previous {
        *offset = ScrollPosition::default();
        *previous = key;
    }
    let (details, feedback) = text.unwrap_or_default();
    if report.shown != key {
        report.shown = key;
    }
    if key.is_none() && report.dismissed.is_some() {
        // The report is gone; a later one can carry the same number after an activity change.
        report.dismissed = None;
    }
    let display = if key.is_some() && key != report.dismissed {
        Display::Flex
    } else {
        Display::None
    };
    if panel.display != display {
        panel.display = display;
    }
    for (line, mut text, mut node) in &mut lines {
        let value = match line {
            ReportLine::Details => &details,
            ReportLine::Feedback => &feedback,
        };
        if text.0 != *value {
            text.0.clone_from(value);
        }
        let display = if value.is_empty() {
            Display::None
        } else {
            Display::Flex
        };
        if node.display != display {
            node.display = display;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{bevy_shell::owner::ActivePlay, combat_input::PlayCommand, play::PlayView};
    type TestResult = Result<(), Box<dyn std::error::Error>>;

    fn publish(
        app: &mut App,
        outbox: &crate::play::Outbox,
        sequence: u64,
        health: u32,
    ) -> TestResult {
        let mut occurrence = [1; 16];
        occurrence[6] = 0x70;
        occurrence[8] = 0x80;
        outbox.push(vec![oteryn_session::SessionEvent::ActorVitals(
            oteryn_session::AppliedDelta {
                server_sequence: sequence,
                base_revision: sequence - 1,
                new_revision: sequence,
                value: oteryn_session::ActorVitals {
                    health,
                    max_health: 100,
                    death_occurrence_id: (health == 0).then_some(occurrence),
                    ..default()
                },
            },
        )]);
        tick(app)
    }
    fn tick(app: &mut App) -> TestResult {
        let mut owner = app.world_mut().non_send_mut::<HostOwner>();
        let play = owner.play.as_mut().ok_or("play")?;
        play.view.tick(&play.link).map_err(|e| format!("{e:?}"))?;
        Ok(())
    }
    fn display(app: &mut App) -> Result<Display, Box<dyn std::error::Error>> {
        Ok(app
            .world_mut()
            .query_filtered::<&Node, With<ReportPanel>>()
            .single(app.world())?
            .display)
    }

    fn die_and_continue<E: std::error::Error + 'static>(
        app: &mut App,
        outbox: &crate::play::Outbox,
        next_query: impl FnOnce(&crate::play::Outbox) -> Result<PlayCommand, E>,
    ) -> TestResult {
        outbox.bevy_death_query_fixture(true);
        publish(app, outbox, 1, 0)?;
        publish(app, outbox, 2, 100)?;
        let PlayCommand::Feature(query) = next_query(outbox)? else {
            return Err("death report query".into());
        };
        outbox.bevy_death_query_reply(&query, vec![0]);
        tick(app)?;
        {
            let mut owner = app.world_mut().non_send_mut::<HostOwner>();
            let play = owner.play.as_mut().ok_or("play")?;
            assert!(play.view.acknowledge_death(&play.link));
        }
        app.update();
        Ok(())
    }

    #[test]
    fn dismiss_hides_the_kept_death_report() -> TestResult {
        let (link, mut receiver, outbox) = crate::play::play_channel();
        let mut owner = HostOwner::new(None)?;
        owner.play = Some(ActivePlay {
            view: PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 0, &[])?,
            link,
        });
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, bevy::asset::AssetPlugin::default()))
            .init_asset::<Image>()
            .init_asset::<Font>()
            .insert_non_send(owner)
            .add_systems(
                Startup,
                (
                    crate::bevy_shell::ui::setup,
                    |mut commands: Commands, skins: Res<Skins>| {
                        let world = commands.spawn(Node::default()).id();
                        spawn(&mut commands, &skins, world);
                    },
                )
                    .chain(),
            )
            .add_systems(Update, project);
        app.update();
        die_and_continue(&mut app, &outbox, |outbox| {
            outbox.bevy_next_death_query(&mut receiver)
        })?;
        assert_eq!(display(&mut app)?, Display::Flex);
        let dismiss = app
            .world_mut()
            .query::<(Entity, &Name)>()
            .iter(app.world())
            .find_map(|(entity, name)| (name.as_str() == "death_report.dismiss").then_some(entity))
            .ok_or("Dismiss button")?;
        let mut focus = bevy::input_focus::InputFocus::default();
        focus.set(dismiss, bevy::input_focus::FocusCause::Navigated);
        app.insert_resource(focus);
        app.world_mut()
            .trigger(bevy::ui_widgets::Activate { entity: dismiss });
        app.update();
        app.update();
        assert_eq!(display(&mut app)?, Display::None);
        let focused = app
            .world()
            .resource::<bevy::input_focus::InputFocus>()
            .get();
        assert_eq!(focused, None);

        // An activity starts the character's stream anew, so its next death is again the first.
        let (link, mut receiver, outbox) = crate::play::play_channel();
        app.world_mut().non_send_mut::<HostOwner>().play = Some(ActivePlay {
            view: PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 0, &[])?,
            link,
        });
        app.update();
        die_and_continue(&mut app, &outbox, |outbox| {
            outbox.bevy_next_death_query(&mut receiver)
        })?;
        assert_eq!(display(&mut app)?, Display::Flex);
        Ok(())
    }
}
