//! Action Bars page: "Clear ... Action Bars: Bar 1 / Bar 2 / Bar 3" buttons per side.
use super::*;
use crate::bevy_shell::game_ui::shared::ROW_SLOTS;
use crate::bevy_shell::ui::sheet;
use crate::play::feature_0287_actor_spell_catalog::view::ArchiveBindings;
use bevy::ui_widgets::Activate;

/// The bar rows of each side, in the order Tibia numbers them.
pub(super) const SIDES: [(&str, [usize; 3]); 3] = [
    ("Bottom", [0, 3, 4]),
    ("Left", [1, 5, 6]),
    ("Right", [2, 7, 8]),
];

/// Clears one bar row, or all of them.
#[derive(Component, Clone, Copy)]
pub(super) enum ClearBar {
    Row(usize),
    All,
}

pub fn build(commands: &mut Commands, parent: Entity, skins: &Skins) {
    let block = widgets::block(commands, parent, skins, false);
    for (side, rows) in SIDES {
        let bar = commands
            .spawn((
                sheet::styled(
                    "options.clear.row",
                    Node {
                        align_items: AlignItems::Center,
                        flex_shrink: 0.,
                        ..default()
                    },
                ),
                ChildOf(block),
            ))
            .id();
        commands.spawn((
            source::text(
                format!("Clear {side} Action Bars:"),
                source::font(skins.font.clone(), false),
            ),
            sheet::styled(
                "options.clear.caption",
                Node {
                    flex_shrink: 0.,
                    ..default()
                },
            ),
            ChildOf(bar),
        ));
        for (number, row) in rows.into_iter().enumerate() {
            let button = section::action(
                commands,
                bar,
                skins,
                &format!("Bar {}", number + 1),
                43.,
                &format!("action_bars.clear_{}_{}", side.to_lowercase(), number + 1),
                false,
            );
            commands
                .entity(button)
                .try_insert(ClearBar::Row(row))
                .observe(clear);
        }
    }
    // `resetActionBars` of OTClient's `game_actionbar.lua`.
    let all = section::action(
        commands,
        block,
        skins,
        keys::localized("Clear All Action Bars", "Wyczyść wszystkie paski"),
        160.,
        "action_bars.clear_all",
        false,
    );
    commands
        .entity(all)
        .try_insert(ClearBar::All)
        .observe(clear);
}

fn clear(
    event: On<Activate>,
    bars: Query<&ClearBar>,
    mut owner: NonSendMut<HostOwner>,
    state: Res<OptionsState>,
    guard: ModalGuard,
) {
    if !section::editable(&owner, &state, &guard, event.entity, Page::ActionBars) {
        return;
    }
    let Ok(&target) = bars.get(event.entity) else {
        return;
    };
    let Ok(empty) = serde_json::from_str::<ArchiveBindings>(r#"{"slots":[{"kind":"Empty"}]}"#)
    else {
        return;
    };
    let slots = match target {
        ClearBar::Row(row) => row * ROW_SLOTS..(row + 1) * ROW_SLOTS,
        ClearBar::All => 0..SIDES.len() * SIDES[0].1.len() * ROW_SLOTS,
    };
    owner.edit_preferences(|draft| {
        for slot in &mut draft.archive_bindings.slots[slots.clone()] {
            slot.clone_from(&empty.slots[0]);
        }
        draft.bar_actions.0.retain(|slot, _| !slots.contains(slot));
    });
}
