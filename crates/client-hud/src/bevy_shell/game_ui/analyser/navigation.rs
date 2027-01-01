//! Expanded analyser navigation. All offsets are logical UI pixels.
use super::*;
use crate::bevy_shell::ui::sheet;

#[derive(Clone, Copy)]
enum Target {
    Report,
    Options,
    Previous,
    Next,
}

#[derive(Component)]
struct Go {
    target: Target,
    body: Entity,
    report: Entity,
}

fn offset(target: Target, current: f32, page: f32, content: f32, report: f32) -> f32 {
    let step = (page - 19.).max(1.);
    let requested = match target {
        Target::Report => 0.,
        Target::Options => report + 3.,
        Target::Previous => current - step,
        Target::Next => current + step,
    };
    requested.clamp(0., (content - page).max(0.))
}

fn navigate(
    event: On<Activate>,
    buttons: Query<&Go>,
    guard: ModalGuard,
    sizes: Query<&ComputedNode>,
    mut positions: Query<&mut ScrollPosition>,
) {
    let Ok(button) = buttons.get(event.entity) else {
        return;
    };
    if !guard.allows(event.entity) {
        return;
    }
    let (Ok(body), Ok(report), Ok(mut pos)) = (
        sizes.get(button.body),
        sizes.get(button.report),
        positions.get_mut(button.body),
    ) else {
        return;
    };
    let unit = body.inverse_scale_factor;
    pos.y = offset(
        button.target,
        pos.y,
        body.size().y * unit,
        body.content_size().y * unit,
        report.size().y * unit,
    );
}

pub fn spawn(commands: &mut Commands, skins: &Skins, body: Entity, report: Entity) -> Entity {
    let nav = commands
        .spawn((
            sheet::styled(
                "Analyser navigation",
                Node {
                    display: Display::None,
                    flex_shrink: 0.,
                    ..default()
                },
            ),
            sheet::background("Analyser navigation"),
        ))
        .id();
    for (target, key, width) in [
        (Target::Report, "Report", 58.),
        (Target::Options, "Options", 58.),
        (Target::Previous, "^", 22.),
        (Target::Next, "v", 22.),
    ] {
        let button = commands
            .spawn((
                oteryn_client_ui_bevy::button(skins.buttons.clone(), width),
                Go {
                    body,
                    report,
                    target,
                },
            ))
            .observe(navigate)
            .id();
        let step = match target {
            Target::Previous => Some(0),
            Target::Next => Some(1),
            Target::Report | Target::Options => None,
        };
        if let Some(step) = step {
            commands
                .entity(button)
                .try_insert(crate::bevy_shell::local_art::controls::MOVE[step]);
        }
        let label = commands
            .spawn((
                oteryn_client_ui_bevy::button_caption(labels::translate(key), skins.font.clone()),
                labels::Label(key),
            ))
            .id();
        commands.entity(button).add_child(label);
        commands.entity(nav).add_child(button);
    }
    nav
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn page_controls_reach_options_and_clamp_at_both_ends() {
        assert_eq!(offset(Target::Report, 670., 288., 1000., 650.), 0.);
        assert_eq!(offset(Target::Options, 0., 288., 1000., 650.), 653.);
        assert_eq!(offset(Target::Previous, 2., 288., 1000., 650.), 0.);
        assert_eq!(offset(Target::Next, 680., 288., 1000., 650.), 712.);
        assert_eq!(offset(Target::Next, 0., 288., 140., 110.), 0.);
    }
}

// The outer sidebar is itself a scroll container. Reveal the selected report
// once after a change of height, without undoing later manual scrolling.
#[derive(Component)]
pub(super) struct Reveal;
pub(super) fn reveal(
    mut commands: Commands,
    panels: Query<Entity, With<Reveal>>,
    parents: Query<&ChildOf>,
    layout: Query<(&ComputedNode, &bevy::ui::UiGlobalTransform)>,
    mut panes: Query<&mut ScrollPosition, With<bevy::ui_widgets::ScrollArea>>,
) {
    for entity in &panels {
        commands.entity(entity).remove::<Reveal>();
        let Ok((node, at)) = layout.get(entity) else {
            continue;
        };
        let mut current = entity;
        while let Ok(parent) = parents.get(current) {
            current = parent.parent();
            let Ok(mut pos) = panes.get_mut(current) else {
                continue;
            };
            let Ok((pane, view)) = layout.get(current) else {
                break;
            };
            let top =
                at.translation.y - node.size().y * 0.5 - (view.translation.y - pane.size().y * 0.5);
            let bottom = top + node.size().y - pane.size().y;
            let shift = if top < 0. || node.size().y > pane.size().y {
                top
            } else {
                bottom.max(0.)
            };
            if shift.abs() > 0.5 {
                pos.y = (pos.y + shift * pane.inverse_scale_factor).max(0.);
            }
            break;
        }
    }
}
