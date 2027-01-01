use super::*;
use bevy::{
    input_focus::tab_navigation::TabGroup, ui::InteractionDisabled, ui_widgets::ScrollArea,
};
use oteryn_client_ui::item_forge::{self, reply::Reply, resource_dialog::Content};
use oteryn_client_ui_bevy as source;
use std::cmp::Reverse;

pub(super) struct Widgets {
    pub overlay: Entity,
    pub panel: Entity,
    pub content: Option<Entity>,
}
pub(super) fn build(commands: &mut Commands, skins: &Skins) -> Widgets {
    let overlay = commands
        .spawn((
            GameModal,
            crate::bevy_shell::ui::window_layout::WindowLayer("forge"),
            GlobalZIndex(165),
            TabGroup {
                order: 2,
                modal: true,
            },
            Node {
                position_type: PositionType::Absolute,
                width: percent(100.),
                height: percent(100.),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..default()
            },
        ))
        .id();
    let panel = commands
        .spawn((
            crate::bevy_shell::window_drag::DraggableDialog,
            crate::bevy_shell::game_ui::install::dialog_frame(skins.frame.clone()),
            Node {
                width: px(760.),
                max_width: percent(95.),
                max_height: percent(95.),
                padding: UiRect {
                    left: px(12.),
                    right: px(12.),
                    top: px(24.),
                    bottom: px(10.),
                },
                flex_direction: FlexDirection::Column,
                row_gap: px(8.),
                ..default()
            },
        ))
        .id();
    commands.entity(overlay).add_child(panel);
    source::dialog_caption(commands, panel, "Exaltation Forge", skins.font.clone());
    Widgets {
        overlay,
        panel,
        content: None,
    }
}
fn operation_label(operation: Operation) -> &'static str {
    match operation {
        Operation::Transfer => tr!("Transfer"),
        Operation::ConvergenceFusion => tr!("Convergence fusion"),
        Operation::ConvergenceTransfer => tr!("Convergence transfer"),
        _ => tr!("Fusion"),
    }
}
pub(super) fn render(
    commands: &mut Commands,
    skins: &Skins,
    widgets: &mut Widgets,
    key: Key,
    panel: &Panel,
) {
    if let Some(content) = widgets.content.take() {
        commands.entity(content).despawn();
    }
    let content = column(commands, widgets.panel);
    widgets.content = Some(content);
    let tabs = row(commands, content);
    for tab in Tab::ALL {
        let label = if key.tab == tab {
            format!("[{}]", tab.label())
        } else {
            tab.label().into()
        };
        button(
            commands,
            skins,
            tabs,
            key,
            Kind::Tab(tab),
            &label,
            panel.selected && !panel.pending,
        );
    }
    if let Some(Reply::CurrentDust { dust, limit }) = panel.decoded {
        text(commands, skins, content, format!("Dust: {dust} / {limit}"));
    }
    let body = commands
        .spawn((
            ScrollArea,
            crate::bevy_shell::game_ui::install::RememberScroll("forge", 0),
            Node {
                width: percent(100.),
                height: px(440.),
                min_height: px(0.),
                overflow: Overflow::scroll_y(),
                flex_direction: FlexDirection::Column,
                row_gap: px(6.),
                ..default()
            },
        ))
        .id();
    commands.entity(content).add_child(body);
    if !panel.selected {
        text(
            commands,
            skins,
            body,
            "This server has not enabled the Exaltation Forge.",
        );
    }
    match key.tab {
        Tab::Fusion | Tab::Transfer => pair(commands, skins, body, key, panel),
        Tab::Conversion => {
            for operation in [
                Operation::DustToSlivers,
                Operation::SliversToCores,
                Operation::DustLimit,
            ] {
                text(
                    commands,
                    skins,
                    body,
                    item_forge::resource_dialog::operation_name(operation),
                );
                button(
                    commands,
                    skins,
                    body,
                    key,
                    Kind::Convert(operation),
                    "Review conversion",
                    panel.editing() && panel.preview.pending.is_none(),
                );
            }
            dialog(commands, skins, body, key, panel);
        }
        Tab::History => {
            button(
                commands,
                skins,
                body,
                key,
                Kind::Convert(Operation::QueryHistory),
                "Refresh history",
                panel.selected && !panel.pending,
            );
            match &panel.decoded {
                Some(item_forge::reply::Reply::History(rows)) => {
                    if rows.is_empty() {
                        text(commands, skins, body, "No forge operations yet");
                    }
                    let last = history_last_page(panel);
                    if last > 0 {
                        button(
                            commands,
                            skins,
                            body,
                            key,
                            Kind::HistoryPage(key.history_page.saturating_sub(1)),
                            "Previous page",
                            !panel.pending && key.history_page > 0,
                        );
                        text(
                            commands,
                            skins,
                            body,
                            format!("Page {} of {}", key.history_page + 1, last + 1),
                        );
                        button(
                            commands,
                            skins,
                            body,
                            key,
                            Kind::HistoryPage(key.history_page + 1),
                            "Next page",
                            !panel.pending && key.history_page < last,
                        );
                    }
                    for (ordinal, receipt, date) in rows
                        .iter()
                        .skip(key.history_page * HISTORY_PAGE_SIZE)
                        .take(HISTORY_PAGE_SIZE)
                    {
                        text(
                            commands,
                            skins,
                            body,
                            format!(
                                "{}\n{}",
                                item_forge::reply::history_title(*ordinal, date.as_deref()),
                                item_forge::reply::render(receipt)
                            ),
                        );
                    }
                }
                _ => text(
                    commands,
                    skins,
                    body,
                    "Request forge history to view recorded operations.",
                ),
            }
        }
    }
    if panel.pending || panel.preview.pending.is_some() {
        text(commands, skins, content, "Waiting for server…");
    }
    if let Some(feedback) = &panel.feedback {
        text(commands, skins, content, feedback);
    }
    if let Some(feedback) = &panel.preview.feedback {
        text(commands, skins, content, feedback);
    }
    let footer = row(commands, content);
    button(
        commands,
        skins,
        footer,
        key,
        Kind::CurrentDust,
        "Check dust",
        panel.selected && !panel.pending && !panel.resource_dialog.confirming(),
    );
    button(
        commands,
        skins,
        footer,
        key,
        Kind::Refresh,
        "Refresh items",
        panel.editing() && panel.preview.selected,
    );
    button(
        commands,
        skins,
        footer,
        key,
        Kind::Next,
        "More items",
        panel.editing()
            && panel.preview.pending.is_none()
            && panel
                .preview
                .page
                .as_ref()
                .is_some_and(|page| page.next.is_some()),
    );
    if panel.retry.is_some() {
        button(
            commands,
            skins,
            footer,
            key,
            Kind::Retry,
            "Retry",
            forge_retry_enabled(panel),
        );
    }
    button(commands, skins, footer, key, Kind::Close, "Close", true);
}
fn pair(commands: &mut Commands, skins: &Skins, parent: Entity, key: Key, panel: &Panel) {
    let resources = panel
        .preview
        .quote
        .as_ref()
        .map(|quote| &quote.resources)
        .or_else(|| panel.preview.page.as_ref().map(|page| &page.resources));
    if let Some(resources) = resources {
        let bank_availability = if resources.bank_spendable {
            ""
        } else {
            " (unavailable)"
        };
        text(
            commands,
            skins,
            parent,
            format!(
                "Available: {} carried gold; {} bank gold{bank_availability}; {} / {} dust; {} cores; {} slivers",
                resources.carried_gold,
                resources.bank_gold,
                resources.dust,
                resources.dust_limit,
                resources.cores,
                resources.slivers,
            ),
        );
    }
    let convergence = matches!(
        panel.operation,
        Operation::ConvergenceFusion | Operation::ConvergenceTransfer
    );
    button(
        commands,
        skins,
        parent,
        key,
        Kind::Convergence,
        if convergence {
            "Convergence: on"
        } else {
            "Convergence: off"
        },
        panel.editing(),
    );
    let mut items: Vec<_> = panel
        .preview
        .items
        .iter()
        .filter(|item| !item.container)
        .collect();
    // OTClient handleFusionItems: tier descending, item id ascending. Handles break ties only.
    items.sort_by_key(|item| (Reverse(item.tier), item.definition_ref, item.handle));
    let (instructions, source_role, select_source, source_selected) = if key.tab == Tab::Transfer {
        (
            "Choose the receiving item and the tier donor.",
            "Tier donor",
            "Select tier donor",
            "Tier donor selected",
        )
    } else {
        (
            "Choose the receiving item and the source item.",
            "Source",
            "Select source",
            "Source selected",
        )
    };
    text(commands, skins, parent, instructions);
    for item in items {
        let entry = column(commands, parent);
        text(
            commands,
            skins,
            entry,
            format!(
                "{} — tier {}, item {}",
                item.name, item.tier, item.definition_ref
            ),
        );
        let choices = row(commands, entry);
        let id = item.handle.get();
        button(
            commands,
            skins,
            choices,
            key,
            Kind::First(id),
            if panel.first_item == id {
                "Receiver selected"
            } else {
                "Select receiver"
            },
            panel.editing() && panel.slot_compatible(true, id),
        );
        button(
            commands,
            skins,
            choices,
            key,
            Kind::Second(id),
            if panel.second_item == id {
                source_selected
            } else {
                select_source
            },
            panel.editing() && panel.slot_compatible(false, id),
        );
    }
    if !panel.preview.selected {
        text(
            commands,
            skins,
            parent,
            "Pair costs and tiers are unavailable on this server. A current quote is required to forge.",
        );
        for item in &panel.preview.live {
            text(
                commands,
                skins,
                parent,
                format!("Item {} × {}", item.item_definition_ref, item.count),
            );
        }
    }
    if panel.operation == Operation::Fusion {
        let cores = row(commands, parent);
        button(
            commands,
            skins,
            cores,
            key,
            Kind::Boost,
            if panel.boost {
                "Boost: on"
            } else {
                "Boost: off"
            },
            panel.editing(),
        );
        button(
            commands,
            skins,
            cores,
            key,
            Kind::Protect,
            if panel.protect {
                "Protect: on"
            } else {
                "Protect: off"
            },
            panel.editing(),
        );
    }
    let name = |handle| {
        panel
            .preview
            .item(handle)
            .map_or("Not selected", |item| item.name.as_str())
    };
    text(
        commands,
        skins,
        parent,
        format!(
            "Receiver: {}\n{source_role}: {}",
            name(panel.first_item),
            name(panel.second_item)
        ),
    );
    if let Some(quote) = &panel.preview.quote {
        text(
            commands,
            skins,
            parent,
            format!(
                "{}\nCost: {} gold, {} dust, {} cores\nTarget tier: {}; success: {}%; protection: {}%",
                operation_label(panel.operation),
                quote.cost.gold,
                quote.cost.dust,
                quote.cost.cores,
                quote.target_tier,
                quote.success_percent,
                quote.protection_percent,
            ),
        );
    } else if panel.preview.selected {
        if let Some(page) = &panel.preview.page {
            let resources = page.resources;
            let bank_availability = if resources.bank_spendable {
                ""
            } else {
                " (unavailable)"
            };
            text(
                commands,
                skins,
                parent,
                format!(
                    "Available: {} carried gold; {} bank gold{bank_availability}",
                    resources.carried_gold, resources.bank_gold
                ),
            );
        }
        text(
            commands,
            skins,
            parent,
            "Choose two different items, then request a current quote.",
        );
    }
    let actions = row(commands, parent);
    let pair_valid = panel.first_item != panel.second_item && panel.selection().is_some();
    button(
        commands,
        skins,
        actions,
        key,
        Kind::Quote,
        "Request quote",
        panel.editing()
            && panel.preview.selected
            && panel.preview.pending.is_none()
            && pair_valid
            && key.tab.wanted(panel.operation).is_none(),
    );
    button(
        commands,
        skins,
        actions,
        key,
        Kind::Submit,
        "Forge selected pair",
        forge_action_enabled(panel) && key.tab.wanted(panel.operation).is_none(),
    );
    if panel.preview.selected && panel.preview.item(panel.first_item).is_some() {
        let button = commands
            .spawn((
                source::button(skins.buttons.clone(), 150.),
                EffectsControl(key),
            ))
            .observe(activate_effects)
            .id();
        if !panel.editing() || panel.preview.pending.is_some() {
            commands.entity(button).try_insert(InteractionDisabled);
        }
        let caption = commands
            .spawn(source::button_caption(
                tr!("Tier effects"),
                skins.font.clone(),
            ))
            .id();
        commands.entity(button).add_child(caption);
        commands.entity(actions).add_child(button);
    }
    dialog(commands, skins, parent, key, panel);
}
#[derive(Component)]
struct EffectsControl(Key);

fn activate_effects(
    event: On<Activate>,
    controls: Query<(&EffectsControl, Has<InteractionDisabled>)>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    state: Res<State>,
) {
    if let Ok((control, false)) = controls.get(event.entity)
        && let Some((key, panel)) = &state.snapshot
        && *key == control.0
        && key.generation == owner.generation()
        && !owner.modal_active()
        && guard.allows(event.entity)
        && let Some(play) = &owner.play
        && !play.view.gameplay_input_blocked(&play.link)
    {
        play.link.forge_dispatch_bound(panel, Intent::Effects);
    }
}

fn dialog(commands: &mut Commands, skins: &Skins, parent: Entity, key: Key, panel: &Panel) {
    if let Some(content) = &panel.resource_dialog.content
        && !matches!(content, Content::Result(Reply::CurrentDust { .. }))
    {
        text(
            commands,
            skins,
            parent,
            item_forge::resource_dialog::dialog_text(content, 0),
        );
        let actions = row(commands, parent);
        if matches!(content, Content::Confirm { .. }) {
            button(
                commands,
                skins,
                actions,
                key,
                Kind::Confirm(panel.resource_dialog.serial),
                "Confirm conversion",
                panel.selected
                    && !panel.pending
                    && panel.preview.pending.is_none()
                    && panel.retry.is_none(),
            );
        }
        button(
            commands,
            skins,
            actions,
            key,
            Kind::Dismiss(panel.resource_dialog.serial),
            "Dismiss",
            !panel.pending,
        );
    }
}
fn column(commands: &mut Commands, parent: Entity) -> Entity {
    let entity = commands
        .spawn(Node {
            width: percent(100.),
            flex_direction: FlexDirection::Column,
            row_gap: px(5.),
            min_height: px(0.),
            flex_shrink: 0.,
            ..default()
        })
        .id();
    commands.entity(parent).add_child(entity);
    entity
}
fn row(commands: &mut Commands, parent: Entity) -> Entity {
    let entity = commands
        .spawn(Node {
            width: percent(100.),
            column_gap: px(6.),
            flex_shrink: 0.,
            flex_wrap: FlexWrap::Wrap,
            ..default()
        })
        .id();
    commands.entity(parent).add_child(entity);
    entity
}
fn text(commands: &mut Commands, skins: &Skins, parent: Entity, value: impl Into<String>) {
    let entity = commands
        .spawn(source::text(value, source::font(skins.font.clone(), false)))
        .try_insert((
            TextLayout::default(),
            Node {
                max_width: percent(100.),
                flex_shrink: 0.,
                ..default()
            },
        ))
        .id();
    commands.entity(parent).add_child(entity);
}
fn button(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    key: Key,
    kind: Kind,
    label: &str,
    enabled: bool,
) {
    let mut entity = commands.spawn((
        source::button(skins.buttons.clone(), 150.),
        Control { key, kind },
    ));
    if !enabled {
        entity.try_insert(InteractionDisabled);
    }
    let entity = entity.observe(activate).id();
    let caption = commands
        .spawn(source::button_caption(label, skins.font.clone()))
        .id();
    commands.entity(entity).add_child(caption);
    commands.entity(parent).add_child(entity);
}
