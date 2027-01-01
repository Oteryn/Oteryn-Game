use super::*;
use crate::bevy_shell::ui::sheet;
use model::task_board::full::WeeklyResults;

#[derive(Component, Clone, PartialEq, Eq)]
pub struct Dialog {
    generation: u64,
    results: WeeklyResults,
}

impl Dialog {
    pub(super) fn dismiss(&self, owner: &HostOwner) {
        if self.generation == owner.generation()
            && let Some(play) = &owner.play
        {
            play.link.task_board_dismiss_results(self.results.period);
        }
    }
}

pub(super) fn project(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    skins: Res<Skins>,
    roots: Query<(Entity, &Dialog)>,
) {
    let due = owner
        .play
        .as_ref()
        .and_then(|play| play.link.task_board_due_results())
        .map(|results| Dialog {
            generation: owner.generation(),
            results,
        });
    for (entity, dialog) in &roots {
        if due.as_ref() == Some(dialog) {
            return;
        }
        commands.entity(entity).despawn();
    }
    let Some(dialog) = due.filter(|_| !owner.input_locked()) else {
        return;
    };
    let root = commands
        .spawn((
            dialog.clone(),
            GameModal,
            crate::bevy_shell::ui::window_layout::WindowLayer("weekly_results"),
            GlobalZIndex(160),
            sheet::styled(
                "weekly_results.overlay",
                Node {
                    position_type: PositionType::Absolute,
                    width: percent(100.),
                    height: percent(100.),
                    align_items: AlignItems::Center,
                    justify_content: JustifyContent::Center,
                    ..default()
                },
            ),
        ))
        .id();
    let frame = commands
        .spawn((
            bevy::input_focus::tab_navigation::TabGroup {
                order: 3,
                modal: true,
            },
            crate::bevy_shell::game_ui::dialog::dialog_frame(skins.frame.clone()),
            sheet::styled(
                "task_board.results",
                Node {
                    max_width: percent(96.),
                    flex_direction: FlexDirection::Column,
                    ..default()
                },
            ),
            ChildOf(root),
        ))
        .id();
    source::dialog_caption(
        &mut commands,
        frame,
        tr!("Weekly Results"),
        skins.font.clone(),
    );
    let banner = super::super::parts::exact(&mut commands, &skins, frame, pictures::RESULTS);
    commands
        .entity(banner)
        .entry::<Node>()
        .and_modify(|mut node| node.align_self = AlignSelf::Center);
    commands
        .spawn((
            source::text(
                summary(&dialog.results),
                source::font(skins.font.clone(), false),
            ),
            ChildOf(frame),
        ))
        .try_insert(TextLayout::default());
    commands
        .spawn((source::button(skins.buttons.clone(), 108.), ChildOf(frame)))
        .with_child(source::button_caption(tr!("Close"), skins.font.clone()))
        .observe(
            move |event: On<Activate>, owner: NonSend<HostOwner>, guard: ModalGuard| {
                if !owner.input_locked() && guard.allows(event.entity) {
                    dialog.dismiss(&owner);
                }
            },
        );
}

pub(super) fn summary(results: &WeeklyResults) -> String {
    lfmt!(
        "Week {} rewards already paid: {} points, {} soulseals",
        results.period,
        results.points,
        results.soulseals
    )
}
