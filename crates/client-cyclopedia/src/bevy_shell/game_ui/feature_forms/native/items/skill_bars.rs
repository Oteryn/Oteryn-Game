//! The six skills of `offlinetraining1524.lua`: the level of each and the way to the next one.
use super::*;
use crate::bevy_shell::game_ui::parts::Progress;
use oteryn_client_ui::training::Intent;

/// The bar of one skill, counted as the server counts them.
#[derive(Component)]
pub struct SkillBar(usize);

const SKILLS: [&str; 6] = ["Magic", "Fist", "Club", "Sword", "Axe", "Distance"];

fn name(skill: usize) -> &'static str {
    SKILLS
        .get(skill)
        .copied()
        .map_or("", oteryn_client_ui::localization::tr)
}

/// The row of the skill that this button trains.
pub(super) fn place(rows: &[Entity], button: &str) -> Option<Entity> {
    let skill = button.strip_prefix("Train ")?;
    let skill = SKILLS.iter().position(|name| *name == skill)?;
    rows.get(skill).copied()
}

/// Gives the row of each skill, with its bar in it.
pub(super) fn build(body: &mut Body, parent: Entity, width: f32) -> Vec<Entity> {
    let mut rows = Vec::with_capacity(SKILLS.len());
    let sides = body.row(parent, 5.);
    for side in [[0, 1, 2], [3, 4, 5]] {
        let column = body.column(sides, width, 0.);
        for skill in side {
            let row = body.row(column, 5.);
            let place = body.column(row, 112., 0.);
            let bar = parts::progress(
                body.commands,
                body.skin,
                place,
                (0, 100),
                name(skill),
                Color::srgb_u8(0x9b, 0x26, 0x26),
            );
            body.commands.entity(bar).try_insert(SkillBar(skill));
            rows.push(row);
        }
    }
    rows
}

/// Asks for the skills once for each opening of the window and keeps the bars up to date.
pub fn update(
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    mut bars: Query<(Entity, &SkillBar, &mut Progress)>,
    mut asked: Local<bool>,
) {
    if bars.is_empty() {
        *asked = false;
        return;
    }
    let Some(play) = &owner.play else {
        return;
    };
    let panel = play.link.training_panel();
    if !*asked && !panel.pending && panel.choice_selected {
        *asked = true;
        play.link.training_request(Intent::CompareSkills);
    }
    let progress = play.link.skill_progress_panel().snapshot;
    for (entity, bar, mut shown) in &mut bars {
        let own = progress.and_then(|progress| progress.skills.get(bar.0).copied());
        let level = panel
            .skills
            .and_then(|skills| skills.levels.get(bar.0).copied())
            .map(|level| level.to_string())
            .or_else(|| own.map(|own| own.level.to_string()));
        let text = format!("{} {}", name(bar.0), level.as_deref().unwrap_or("—"));
        let value = own.map_or(0, |own| u64::from(own.percent.min(10_000) / 100));
        if shown.text == text && shown.value == value {
            continue;
        }
        shown.text = text;
        shown.value = value;
        if own.is_some() {
            let left = 100_u64.saturating_sub(value);
            let hint = local("You have {} percent to go", "Pozostało {}%")
                .replace("{}", &left.to_string());
            commands.entity(entity).try_insert(HoverText(hint));
        }
    }
}
