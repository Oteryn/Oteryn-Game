//! Offence, defence and misc stats under the skills, one row per value: the rows of
//! `modules/game_skills/skills.lua`, `setSkillValueWithTooltips`.
use super::super::*;
use crate::bevy_shell::hints::Hint;
use crate::play::CombatLine;
use std::time::Duration;

#[derive(Component)]
struct Group(usize);

pub(super) fn install(app: &mut App) {
    app.add_systems(Startup, setup.after(super::super::setup))
        .add_systems(Update, project);
}

fn setup(mut commands: Commands, regions: Res<crate::bevy_shell::game_ui::GameRegions>) {
    for (index, (_, name)) in crate::play::SKILLS_GROUPS.iter().enumerate() {
        let group = commands
            .spawn((
                Group(index),
                Name::new(*name),
                Node {
                    display: Display::None,
                    width: percent(100.),
                    flex_shrink: 0.,
                    flex_direction: FlexDirection::Column,
                    margin: UiRect::top(px(3.)),
                    padding: UiRect::axes(px(5.), px(2.)),
                    border: UiRect::top(px(1.)),
                    ..default()
                },
                BorderColor::all(Color::BLACK),
            ))
            .id();
        commands.entity(regions.skills).add_child(group);
    }
}

fn colour(line: &CombatLine) -> Color {
    if line.negative {
        Color::srgb_u8(255, 152, 84)
    } else if line.resistance {
        Color::srgb_u8(68, 173, 37)
    } else {
        source::TEXT_COLOR
    }
}

// The rows come from the server's answers and are drawn again when one changes.
#[allow(clippy::too_many_arguments)]
fn project(
    owner: NonSend<HostOwner>,
    time: Res<Time<Real>>,
    skins: Res<Skins>,
    headers: Query<&InheritedVisibility, With<Header>>,
    mut groups: Query<(Entity, &Group, &mut Node)>,
    mut asked: Local<[Option<(u64, Duration)>; 3]>,
    mut drawn: Local<[Vec<CombatLine>; 3]>,
    mut commands: Commands,
) {
    // A hidden widget asks the server for nothing.
    let visible = headers.iter().any(|header| header.get());
    for (entity, group, mut node) in &mut groups {
        let enabled = owner.settings.preferences.skills_layout.combat_groups & (1 << group.0) != 0;
        let lines = if let Some(play) = owner.play.as_ref().filter(|_| enabled) {
            let now = time.elapsed();
            let refresh = visible
                && asked[group.0].is_none_or(|(generation, at)| {
                    generation != owner.generation()
                        || now.saturating_sub(at) >= Duration::from_secs(10)
                })
                && play.link.quiet_read();
            if refresh {
                asked[group.0] = Some((owner.generation(), now));
            }
            play.link.skills_group(group.0, refresh).unwrap_or_default()
        } else {
            asked[group.0] = None;
            Vec::new()
        };
        let display = if lines.is_empty() {
            Display::None
        } else {
            Display::Flex
        };
        if node.display != display {
            node.display = display;
        }
        if drawn[group.0] == lines {
            continue;
        }
        commands.entity(entity).despawn_children();
        let mut font = source::font(skins.font.clone(), false);
        font.font_size = bevy::text::FontSize::Px(11.);
        font.font_smoothing = bevy::text::FontSmoothing::AntiAliased;
        for line in &lines {
            let row = row_line(&mut commands);
            commands
                .entity(row)
                .try_insert((Hovered::default(), Hint(line.hint.to_owned())));
            let label = commands
                .spawn(source::text(skill_caption(line.label), font.clone()))
                .id();
            let value = commands
                .spawn(source::text(line.value.clone(), font.clone()))
                .id();
            commands.entity(value).try_insert(TextColor(colour(line)));
            populate_line(&mut commands, row, label, value);
            commands.entity(entity).add_child(row);
        }
        drawn[group.0] = lines;
    }
}
