//! The quantity slider and step buttons edit the same amount field used by Buy and Sell.
use super::*;
use crate::bevy_shell::ui::sheet;
use bevy::{
    input_focus::tab_navigation::TabIndex,
    ui::InteractionDisabled,
    ui_widgets::{Slider, SliderRange, SliderThumb, SliderValue, ValueChange},
};

#[derive(Clone, Copy)]
pub struct Widgets {
    slider: Entity,
    thumb: Entity,
    steps: [Entity; 2],
}

#[derive(Component)]
struct Step(bool);

pub fn build(commands: &mut Commands, skin: &Skins, parent: Entity) -> Widgets {
    let row = commands
        .spawn(sheet::styled(
            "npc-shop.amount",
            Node {
                width: percent(100.),
                flex_shrink: 0.,
                align_items: AlignItems::Center,
                ..default()
            },
        ))
        .id();
    let steps = [false, true].map(|up| {
        let button = commands
            .spawn((
                source::button(skin.buttons.clone(), 12.),
                Step(up),
                crate::bevy_shell::local_art::controls::STEPS[usize::from(up)],
                Name::new(if up {
                    "npc-shop.quantity-increase"
                } else {
                    "npc-shop.quantity-decrease"
                }),
                InteractionDisabled,
            ))
            .observe(step)
            .id();
        commands
            .entity(button)
            .entry::<Node>()
            .and_modify(|mut node| node.height = px(12.));
        commands
            .entity(button)
            .entry::<bevy::a11y::AccessibilityNode>()
            .and_modify(move |mut node| {
                node.set_label(if up {
                    "Increase amount"
                } else {
                    "Decrease amount"
                });
            });
        let caption = commands
            .spawn(source::button_caption(
                if up { "+" } else { "−" },
                skin.font.clone(),
            ))
            .id();
        commands.entity(button).add_child(caption);
        button
    });
    let slider = commands
        .spawn((
            Slider::default(),
            SliderRange::new(1., 1.),
            SliderValue(1.),
            InteractionDisabled,
            TabIndex(0),
            source::frame(skin.inset.clone(), [1.; 4]),
            sheet::styled(
                "npc-shop.quantity-slider",
                Node {
                    flex_grow: 1.,
                    ..default()
                },
            ),
        ))
        .observe(slide)
        .id();
    commands
        .entity(slider)
        .entry::<bevy::a11y::AccessibilityNode>()
        .and_modify(|mut node| {
            node.set_label("Trade amount");
        });
    let travel = commands
        .spawn((
            Pickable::IGNORE,
            sheet::styled(
                "npc-shop.quantity-travel",
                Node {
                    position_type: PositionType::Absolute,
                    left: px(0.),
                    height: percent(100.),
                    ..default()
                },
            ),
        ))
        .id();
    let thumb = commands
        .spawn((
            SliderThumb,
            source::frame(skin.buttons.up.clone(), [1.; 4]),
            sheet::styled(
                "npc-shop.quantity-thumb",
                Node {
                    position_type: PositionType::Absolute,
                    height: percent(100.),
                    ..default()
                },
            ),
        ))
        .id();
    commands.entity(travel).add_child(thumb);
    commands.entity(slider).add_child(travel);
    commands
        .entity(row)
        .add_children(&[steps[0], slider, steps[1]]);
    commands.entity(parent).add_child(row);
    Widgets {
        slider,
        thumb,
        steps,
    }
}

pub(super) fn limit(
    owner: &HostOwner,
    state: &State,
    panel: &oteryn_client_ui::npc_shop::NpcShopPanel,
) -> Option<u32> {
    if state.generation != Some(owner.generation())
        || owner.input_locked()
        || state.pending.is_some()
        || !panel.live.selected
        || panel.pending
        || panel.live.pending
    {
        return None;
    }
    let quote = state.selection?;
    let mut limit = panel.live.maximum_amount(quote);
    if quote.side == NpcTradeSide::Sell && panel.live.inventory.is_some() {
        // A sale stops at the carried count (OTClient npc_trader.lua `getSellQuantity`).
        // A closed bag may hold more, and the server sells from it too.
        if !hides_stock(owner, &panel.live) {
            let carried = panel.live.backpack_owned(quote.item) / u64::from(quote.count.max(1));
            limit = limit.min(u32::try_from(carried).unwrap_or(u32::MAX));
        }
    }
    if quote.side == NpcTradeSide::Buy && limit > 0 {
        // A purchase stops at the money and the free capacity (`updateAmount`).
        limit = panel.live.purchase_limit(quote, goods::funds(&panel.live));
    }
    (limit > 0).then_some(limit)
}

/// Whether the backpack holds a bag the player has not opened or sees only one page of.
pub(super) fn hides_stock(owner: &HostOwner, shop: &LiveShop) -> bool {
    use oteryn_client_ui::world_interaction::menu::Action;
    owner.play.as_ref().is_some_and(|play| {
        let scene = play.view.scene();
        let open = play.link.container_panel();
        shop.has_closed_bag(
            |appearance| scene.smart_item_action(appearance) == Some(Action::Open),
            |view| open.has_all_contents(view),
        )
    })
}

/// The amount the field takes on its own: a new choice starts at 1 to buy and at everything
/// carried to sell (`selectTradeItem`); an amount over the limit falls to it (`updateAmount`).
pub(super) fn settle(
    state: &mut State,
    shop: &LiveShop,
    limit: Option<u32>,
    editor: &mut Mut<EditableText>,
) {
    let Some(quote) = state.selection else {
        return;
    };
    let wanted = if std::mem::take(&mut state.reset_amount) {
        if quote.side == NpcTradeSide::Sell && shop.inventory.is_some() {
            let carried = shop.backpack_owned(quote.item) / u64::from(quote.count.max(1));
            u32::try_from(carried)
                .unwrap_or(u32::MAX)
                .min(shop.maximum_amount(quote))
                .max(1)
        } else {
            1
        }
    } else {
        let typed = oteryn_client_ui::npc_shop::parse_amount(&editor.value().to_string());
        match (typed, limit) {
            (Some(typed), Some(limit)) if typed > limit && !submission::editing(editor) => limit,
            _ => return,
        }
    };
    editor.pending_edits.clear();
    editor.pending_paste = None;
    editor.editor_mut().set_text(&wanted.to_string());
}

#[derive(bevy::ecs::system::SystemParam)]
pub struct Projection<'w, 's> {
    sliders: Query<'w, 's, (&'static SliderRange, &'static SliderValue)>,
    nodes: Query<'w, 's, &'static mut Node>,
    disabled: Query<'w, 's, Has<InteractionDisabled>>,
}

impl Projection<'_, '_> {
    pub(super) fn show(&mut self, part: Entity, shows: bool) {
        if let Ok(mut node) = self.nodes.get_mut(part) {
            frame::show(&mut node, shows);
        }
    }
    pub fn update(
        &mut self,
        commands: &mut Commands,
        widgets: Widgets,
        max: Option<u32>,
        amount: Option<u32>,
    ) {
        let Ok((old_range, value)) = self.sliders.get(widgets.slider) else {
            return;
        };
        let amount = amount.unwrap_or(1) as f32;
        let end = max.map_or_else(|| old_range.end().max(amount), |max| max as f32);
        let range = SliderRange::new(1., end);
        if *old_range != range {
            commands.entity(widgets.slider).try_insert(range);
        }
        let amount = range.clamp(amount);
        if value.0 != amount {
            commands
                .entity(widgets.slider)
                .try_insert(SliderValue(amount));
        }
        if let Ok(mut thumb) = self.nodes.get_mut(widgets.thumb) {
            let position = percent(100. * range.thumb_position(amount));
            if thumb.left != position {
                thumb.left = position;
            }
        }
        for entity in [widgets.slider, widgets.steps[0], widgets.steps[1]] {
            let disable = max.is_none_or(|max| max <= 1);
            if self
                .disabled
                .get(entity)
                .is_ok_and(|disabled| disabled != disable)
            {
                if disable {
                    commands.entity(entity).try_insert(InteractionDisabled);
                } else {
                    commands.entity(entity).remove::<InteractionDisabled>();
                }
            }
        }
    }
}

fn slide(
    event: On<ValueChange<f32>>,
    mut commands: Commands,
    owner: NonSend<HostOwner>,
    mut state: ResMut<State>,
    guard: ModalGuard,
    mut editors: submission::Editors,
) {
    if !event.value.is_finite()
        || !guard.allows(event.source)
        || !state
            .widgets
            .is_some_and(|widgets| widgets.amount.slider == event.source)
    {
        return;
    }
    update(&owner, &mut state, &mut editors, &mut commands, |_, max| {
        event.value.round().clamp(1., max as f32) as u32
    });
}

fn step(
    event: On<Activate>,
    (mut commands, mut editors): (Commands, submission::Editors),
    owner: NonSend<HostOwner>,
    mut state: ResMut<State>,
    guard: ModalGuard,
    steps: Query<&Step, Without<InteractionDisabled>>,
    keys: Option<Res<ButtonInput<KeyCode>>>,
) {
    let Ok(Step(up)) = steps.get(event.entity) else {
        return;
    };
    if !guard.allows(event.entity)
        || !state
            .widgets
            .is_some_and(|widgets| widgets.amount.steps.contains(&event.entity))
    {
        return;
    }
    let pressed = |pair| keys.as_ref().is_some_and(|keys| keys.any_pressed(pair));
    let increment = if pressed([KeyCode::ControlLeft, KeyCode::ControlRight]) {
        100
    } else if pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]) {
        10
    } else {
        1
    };
    update(
        &owner,
        &mut state,
        &mut editors,
        &mut commands,
        |amount, max| {
            if *up {
                amount.saturating_add(increment).min(max)
            } else {
                amount.saturating_sub(increment).max(1)
            }
        },
    );
}

fn update(
    owner: &HostOwner,
    state: &mut State,
    editors: &mut submission::Editors,
    commands: &mut Commands,
    quantity: impl FnOnce(u32, u32) -> u32,
) {
    let Some(play) = owner
        .play
        .as_ref()
        .filter(|play| play.link.npc_shop_is_open())
    else {
        return;
    };
    let Some(max) = limit(owner, state, &play.link.npc_shop_panel()) else {
        return;
    };
    if let Some((_, _, mut editor)) = editors
        .iter_mut()
        .find(|(_, field, _)| **field == Field::Amount)
    {
        let amount = oteryn_client_ui::npc_shop::parse_amount(&editor.value().to_string())
            .unwrap_or(1)
            .clamp(1, max);
        editor.pending_edits.clear();
        editor.pending_paste = None;
        let amount = quantity(amount, max);
        editor.editor_mut().set_text(&amount.to_string());
        // Bevy uses SliderValue as the starting point for the next focused key event.
        if let Some(widgets) = state.widgets {
            commands
                .entity(widgets.amount.slider)
                .try_insert(SliderValue(amount as f32));
        }
        state.feedback.clear();
    }
}
