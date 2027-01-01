//! The mana shield in the mana bar: OTClient `game_interface/widgets/statsbar.lua`,
//! `StatsBar.reloadCurrentStatsBarQuickInfo`. While the shield holds, the mana bar gives its
//! lower half to the shield. The large bar writes the shield there; the small one writes it
//! after the mana.
use super::{HostOwner, Skins, source, top_bar::VITAL_HEIGHT};
use crate::bevy_shell::ui::sheet;
use bevy::prelude::*;

const MANA_SHIELD: crate::bevy_shell::local_art::Art =
    crate::bevy_shell::local_art::Art::new("images/progressbar-manashield-small.png", 1, 11);

#[derive(Component)]
pub struct Shield;
#[derive(Component)]
pub struct ShieldFill;
#[derive(Component)]
pub struct ShieldText;

/// What is left of the shield and its size. The server sends only what is left, so the
/// highest amount seen is the size.
#[derive(Resource, Default, Clone, Copy, PartialEq, Eq)]
pub struct ManaShield {
    generation: u64,
    pub left: u32,
    pub size: u32,
}

impl ManaShield {
    /// The mana text of the small bar, `MANA_SHIELD_TEXT_FORMAT`.
    pub(super) fn after_mana(self, mana: String) -> String {
        if self.left == 0 {
            mana
        } else {
            format!("{mana} ({}/{})", self.left, self.size)
        }
    }
}

/// The style whose mana bar is high enough for two lines.
pub(super) fn large(owner: &HostOwner) -> bool {
    owner.settings.preferences.status_bar_style == 2
}

pub fn spawn(commands: &mut Commands, skins: &Skins) -> Entity {
    let fill = commands
        .spawn((
            ShieldFill,
            sheet::styled(
                "status_bar.shield.fill",
                Node {
                    position_type: PositionType::Absolute,
                    left: px(0.),
                    top: px(0.),
                    bottom: px(0.),
                    width: percent(0.),
                    ..default()
                },
            ),
            sheet::background("status_bar.shield.fill"),
            crate::bevy_shell::local_art::skin::Dress::Back(MANA_SHIELD),
            Pickable::IGNORE,
        ))
        .id();
    let text = commands
        .spawn((
            ShieldText,
            source::text("", source::font(skins.font.clone(), true)),
        ))
        .try_insert(TextColor(Color::WHITE))
        .id();
    commands
        .spawn((
            Shield,
            sheet::styled(
                "Status bar mana shield",
                Node {
                    display: Display::None,
                    position_type: PositionType::Absolute,
                    height: percent(50.),
                    justify_content: JustifyContent::Center,
                    align_items: AlignItems::Center,
                    ..default()
                },
            ),
            sheet::background("Status bar mana shield"),
            Pickable::IGNORE,
        ))
        .add_children(&[fill, text])
        .id()
}

pub(super) fn observe(owner: NonSend<HostOwner>, mut shield: ResMut<ManaShield>) {
    let left = owner
        .play
        .as_ref()
        .and_then(|play| play.link.actor_live_state().shield_capacity())
        .unwrap_or(0);
    let generation = owner.generation();
    let seen = if left == 0 || shield.generation != generation {
        0
    } else {
        shield.size
    };
    shield.set_if_neq(ManaShield {
        generation,
        left,
        size: left.max(seen),
    });
}

// The strip, its fill and the texts are disjoint by their markers.
#[allow(clippy::type_complexity)]
pub fn project(
    owner: NonSend<HostOwner>,
    shield: Res<ManaShield>,
    mut strips: Query<&mut Node, (With<Shield>, Without<ShieldFill>)>,
    mut fills: Query<&mut Node, (With<ShieldFill>, Without<Shield>)>,
    mut texts: Query<&mut Text, With<ShieldText>>,
    mut mana: Query<(&super::top_bar::BarText, &mut Node), (Without<Shield>, Without<ShieldFill>)>,
) {
    let held = shield.left > 0;
    for mut node in &mut strips {
        let display = if held { Display::Flex } else { Display::None };
        if node.display != display {
            node.display = display;
        }
    }
    let width = percent(shield.left as f32 / shield.size.max(1) as f32 * 100.);
    for mut node in &mut fills {
        if node.width != width {
            node.width = width;
        }
    }
    let large = large(&owner);
    let next = if held && large {
        format!("{}/{}", shield.left, shield.size)
    } else {
        String::new()
    };
    for mut text in &mut texts {
        if text.0 != next {
            text.0.clone_from(&next);
        }
    }
    // The mana number moves into the upper half of the large bar.
    let margin = px(if held && large { VITAL_HEIGHT } else { 0. });
    for (text, mut node) in &mut mana {
        if text.is_mana() && node.margin.bottom != margin {
            node.margin.bottom = margin;
        }
    }
}
