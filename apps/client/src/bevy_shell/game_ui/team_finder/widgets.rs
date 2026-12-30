use super::*;
use bevy::{
    input_focus::tab_navigation::{TabGroup, TabIndex},
    text::TextCursorStyle,
    ui::{InteractionDisabled, ScrollPosition},
    ui_widgets::{ScrollArea, TextInput},
};
use oteryn_client_ui::team_finder::{MemberStatus, TeamFinderResult};
use oteryn_client_ui::team_finder_leader::{LeaderListing, TeamTarget};
use oteryn_client_ui_bevy as source;

mod controls;
use controls::{
    active_tab, button, buttons, caption, groove, input, label, note, pane, right_caption, row,
    tab_bar,
};

pub(super) const LISTING_FIELDS: usize = 9;

/// The leader listing editor captions, in the field order the session parses.
fn listing_captions() -> [fn() -> &'static str; LISTING_FIELDS] {
    [
        || tr!("Minimum level"),
        || tr!("Maximum level"),
        || tr!("Vocation mask (1-255, at least one vocation)"),
        || tr!("Team size"),
        || tr!("Free slots"),
        || tr!("Party members join (0 or 1)"),
        || tr!("Activity (1 boss, 2 hunt, 3 quest)"),
        || tr!("Boss, hunt or quest id"),
        || tr!("Hunting area (hunts only)"),
    ]
}

#[derive(Component)]
pub(super) struct Caption(fn() -> &'static str);

#[derive(Component, Clone, Copy, PartialEq, Eq)]
pub(super) enum Tab {
    Join,
    Manage,
}

impl Tab {
    pub(super) fn for_panel(panel: &Panel) -> Self {
        if panel.applicants {
            Self::Manage
        } else {
            Self::Join
        }
    }
}

struct Button {
    entity: Entity,
    text: Entity,
}

impl Button {
    fn project(&self, commands: &mut Commands, key: Key, kind: Kind, value: &str, enabled: bool) {
        let mut entity = commands.entity(self.entity);
        entity.try_insert((
            Control { key, kind },
            Name::new(format!("Team Finder: {value}")),
        ));
        if enabled {
            entity.remove::<InteractionDisabled>();
        } else {
            entity.try_insert(InteractionDisabled);
        }
        commands.entity(self.text).try_insert(Text::new(value));
    }
}

struct Page {
    entity: Entity,
    /// This page's buttons in the row at the foot of the window.
    footer: Entity,
    list: Entity,
    status: Entity,
    rows: Vec<Button>,
    listing_handles: Vec<u64>,
    feedback: Entity,
    buttons: [Button; 8],
}

pub(super) struct Widgets {
    header: Entity,
    join: Page,
    manage: Page,
    leader_feedback: Entity,
    close: Button,
}

pub(super) fn build(
    commands: &mut Commands,
    skins: &Skins,
    search: [&str; 2],
    listing: &[String; LISTING_FIELDS],
) -> (Entity, Widgets) {
    let root = commands
        .spawn((
            GameModal,
            crate::bevy_shell::ui::window_layout::WindowLayer("team_finder"),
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
    let dialog = commands
        .spawn((
            crate::bevy_shell::window_drag::DraggableDialog,
            Name::new("team_finder.window"),
            crate::bevy_shell::game_ui::install::dialog_frame(skins.frame.clone()),
            Node {
                width: px(753.),
                height: px(543.),
                max_width: percent(95.),
                max_height: percent(95.),
                padding: UiRect {
                    top: px(29.),
                    ..px(16.).all()
                },
                flex_direction: FlexDirection::Column,
                ..default()
            },
        ))
        .id();
    commands.entity(root).add_child(dialog);

    let header = source::dialog_caption(commands, dialog, "", skins.font.clone());
    let join_body = page_root(commands, dialog, Tab::Join, "team_finder.join");
    let manage_body = page_root(commands, dialog, Tab::Manage, "team_finder.manage");
    groove(commands, dialog);
    let footer = row(commands, dialog);
    commands
        .entity(footer)
        .try_insert(Name::new("team_finder.footer"));
    let join = join_page(commands, skins, join_body, footer, search);
    let (manage, leader_feedback) = manage_page(commands, skins, manage_body, footer, listing);
    let close = button(commands, skins, footer, Some(43.));
    (
        root,
        Widgets {
            header,
            join,
            manage,
            leader_feedback,
            close,
        },
    )
}

/// The search fields over the list of teams, as on Tibia's own page.
fn join_page(
    commands: &mut Commands,
    skins: &Skins,
    page: Entity,
    footer: Entity,
    search: [&str; 2],
) -> Page {
    let tabs = tab_bar(commands, page);
    active_tab(commands, skins, tabs, || tr!("Join Team"));
    let switch = button(commands, skins, tabs, Some(128.));
    let filter = pane(commands, skins, page, || tr!("Filters"));
    commands
        .entity(filter)
        .try_insert(Name::new("team_finder.filter"))
        .entry::<Node>()
        .and_modify(|mut node| {
            node.flex_shrink = 0.;
            // Ten pixels lie between the filters and the list, five below the tabs.
            node.margin = UiRect::bottom(px(5.));
        });
    // The keyboard reaches the name first; Tibia draws the level left of it.
    let fields = commands
        .spawn((
            Node {
                flex_direction: FlexDirection::RowReverse,
                justify_content: JustifyContent::SpaceBetween,
                flex_wrap: FlexWrap::Wrap,
                column_gap: px(10.),
                row_gap: px(5.),
                ..default()
            },
            ChildOf(filter),
        ))
        .id();
    let [name, level] = search;
    for (field, value, width) in [(Field::Name, name, 260.), (Field::Level, level, 50.)] {
        let caption: fn() -> &'static str = match field {
            Field::Level => || tr!("Level"),
            _ => || tr!("Name"),
        };
        let line = row(commands, fields);
        right_caption(commands, skins, line, caption, 90.);
        input(commands, skins, line, field, value.to_owned(), width);
    }
    let filters = row(commands, filter);
    let [search, capacity, activity] = buttons(commands, skins, filters, 128.);
    caption(commands, skins, filter, || {
        tr!(
            "Search this page by leader name and level (blank = any level). Filters apply to each page."
        )
    });
    let (list, status) = result_list(commands, skins, page, "team_finder.teams");
    let feedback = note(commands, skins, page);
    let footer = footer_part(commands, footer);
    let [apply, cancel] = buttons(commands, skins, footer, 86.);
    space(commands, footer);
    let [refresh, next] = buttons(commands, skins, footer, 43.);
    Page {
        entity: page,
        footer,
        list,
        status,
        feedback,
        rows: Vec::new(),
        listing_handles: Vec::new(),
        buttons: [
            switch, search, capacity, activity, refresh, next, apply, cancel,
        ],
    }
}

/// The listing on the left half and the members on the right half, as on Tibia's own page.
fn manage_page(
    commands: &mut Commands,
    skins: &Skins,
    page: Entity,
    footer: Entity,
    listing: &[String; LISTING_FIELDS],
) -> (Page, Entity) {
    let tabs = tab_bar(commands, page);
    let switch = button(commands, skins, tabs, Some(128.));
    active_tab(commands, skins, tabs, || tr!("Manage Team"));
    let halves = commands
        .spawn((
            Node {
                flex_grow: 1.,
                flex_basis: px(0.),
                min_height: px(0.),
                column_gap: px(5.),
                ..default()
            },
            ChildOf(page),
        ))
        .id();
    let [left, right] = std::array::from_fn(|_| {
        commands
            .spawn((
                Node {
                    flex_grow: 1.,
                    flex_basis: px(0.),
                    min_width: px(0.),
                    min_height: px(0.),
                    flex_direction: FlexDirection::Column,
                    row_gap: px(5.),
                    ..default()
                },
                ChildOf(halves),
            ))
            .id()
    });

    let form = pane(commands, skins, left, || tr!("Your team listing"));
    grow(commands, form, "team_finder.listing");
    let fields = commands
        .spawn((
            ScrollArea,
            Node {
                flex_grow: 1.,
                flex_basis: px(0.),
                min_height: px(0.),
                overflow: Overflow::scroll_y(),
                flex_direction: FlexDirection::Column,
                row_gap: px(5.),
                ..default()
            },
            ChildOf(form),
        ))
        .id();
    for (index, (value, text)) in listing_captions().into_iter().zip(listing).enumerate() {
        let line = row(commands, fields);
        commands
            .entity(line)
            .entry::<Node>()
            .and_modify(|mut node| {
                node.flex_wrap = FlexWrap::NoWrap;
                node.align_items = AlignItems::Center;
            });
        right_caption(commands, skins, line, value, 235.);
        // The two ids are longer numbers than the others.
        let width = if index < 7 { 50. } else { 86. };
        input(
            commands,
            skins,
            line,
            Field::Listing(index),
            text.clone(),
            width,
        );
    }
    let leader_feedback = note(commands, skins, fields);
    let actions = row(commands, form);
    commands
        .entity(actions)
        .entry::<Node>()
        .and_modify(|mut node| node.justify_content = JustifyContent::FlexEnd);
    let [publish, withdraw] = buttons(commands, skins, actions, 128.);
    let hint = pane(commands, skins, left, || tr!("Information"));
    commands
        .entity(hint)
        .entry::<Node>()
        .and_modify(|mut node| node.flex_shrink = 0.);
    caption(commands, skins, hint, || {
        tr!("Players who applied to or were invited to your team. Select one to decide.")
    });

    let members = pane(commands, skins, right, || tr!("Members"));
    grow(commands, members, "team_finder.members");
    let (list, status) = result_list(commands, skins, members, "team_finder.applicants");
    let feedback = note(commands, skins, members);
    let decisions = row(commands, members);
    let [invite, accept, decline] = buttons(commands, skins, decisions, 86.);

    let footer = footer_part(commands, footer);
    space(commands, footer);
    let [refresh, next] = buttons(commands, skins, footer, 43.);
    (
        Page {
            entity: page,
            footer,
            list,
            status,
            feedback,
            rows: Vec::new(),
            listing_handles: Vec::new(),
            buttons: [
                switch, refresh, next, invite, accept, decline, publish, withdraw,
            ],
        },
        leader_feedback,
    )
}

/// Lets a part take the height that the others leave.
fn grow(commands: &mut Commands, part: Entity, name: &'static str) {
    commands
        .entity(part)
        .try_insert(Name::new(name))
        .entry::<Node>()
        .and_modify(|mut node| {
            node.flex_grow = 1.;
            node.flex_basis = px(0.);
        });
}

/// The buttons of one page in the foot of the window, left of the Close button.
fn footer_part(commands: &mut Commands, footer: Entity) -> Entity {
    let part = row(commands, footer);
    commands
        .entity(part)
        .entry::<Node>()
        .and_modify(|mut node| {
            node.flex_grow = 1.;
            node.flex_basis = px(0.);
            node.min_width = px(0.);
        });
    part
}

fn space(commands: &mut Commands, parent: Entity) {
    commands.spawn((
        Node {
            flex_grow: 1.,
            ..default()
        },
        ChildOf(parent),
    ));
}

fn page_root(commands: &mut Commands, dialog: Entity, tab: Tab, name: &'static str) -> Entity {
    commands
        .spawn((
            tab,
            Name::new(name),
            Node {
                flex_grow: 1.,
                flex_basis: px(0.),
                min_height: px(0.),
                flex_direction: FlexDirection::Column,
                row_gap: px(5.),
                ..default()
            },
            ChildOf(dialog),
        ))
        .id()
}

/// The list takes the height that the other parts of its page leave.
fn result_list(
    commands: &mut Commands,
    skins: &Skins,
    page: Entity,
    name: &'static str,
) -> (Entity, Entity) {
    let list = commands
        .spawn((
            ScrollArea,
            Name::new(name),
            Node {
                flex_grow: 1.,
                flex_basis: px(0.),
                min_height: px(0.),
                border: px(1.).all(),
                overflow: Overflow::scroll_y(),
                flex_direction: FlexDirection::Column,
                ..default()
            },
            BackgroundColor(Color::srgb_u8(64, 64, 64)),
            BorderColor {
                top: Color::srgb_u8(20, 20, 20),
                left: Color::srgb_u8(20, 20, 20),
                bottom: Color::srgb_u8(117, 117, 117),
                right: Color::srgb_u8(117, 117, 117),
            },
            ChildOf(page),
        ))
        .id();
    (list, label(commands, skins, list, ""))
}

/// Shows a line of text; an empty line takes no space.
fn show_note(commands: &mut Commands, entity: Entity, value: &str) {
    commands.entity(entity).try_insert(Text::new(value));
    visibility(commands, entity, !value.is_empty());
}

fn visibility(commands: &mut Commands, entity: Entity, visible: bool) {
    commands
        .entity(entity)
        .queue(move |mut entity: EntityWorldMut| {
            if let Some(mut node) = entity.get_mut::<Node>() {
                node.display = if visible {
                    Display::Flex
                } else {
                    Display::None
                };
            }
            entity.insert(if visible {
                Visibility::Inherited
            } else {
                Visibility::Hidden
            });
        });
}

impl Page {
    fn project(
        &mut self,
        commands: &mut Commands,
        skins: &Skins,
        key: Key,
        panel: &Panel,
        tab: Tab,
    ) {
        let visible = Tab::for_panel(panel) == tab;
        visibility(commands, self.entity, visible);
        visibility(commands, self.footer, visible);
        if !visible {
            return;
        }

        // A pending refresh temporarily clears the result. Compare completed pages.
        if let Some(result) = &panel.result {
            let handles: Vec<_> = match result {
                TeamFinderResult::Browse { listings, .. } => {
                    listings.iter().map(|row| row.leader_handle).collect()
                }
                TeamFinderResult::Applicants { members, .. } => {
                    members.iter().map(|row| row.handle).collect()
                }
            };
            if self.listing_handles != handles {
                commands
                    .entity(self.list)
                    .try_insert(ScrollPosition::default());
                self.listing_handles = handles;
            }
        }

        let names = panel.visible_names();
        let status = if !panel.selected {
            tr!("Team discovery is unavailable in this session")
        } else if panel.result.is_none() && panel.pending.is_none() {
            match tab {
                Tab::Join => tr!("Refresh to search for teams."),
                Tab::Manage => tr!("Refresh to see your applicants."),
            }
        } else if panel.outdated() {
            oteryn_client_ui::team_finder::outdated_text()
        } else if panel.result.is_some() && names.is_empty() {
            match tab {
                Tab::Join => {
                    tr!("No teams match on this page. Adjust filters or browse the next page.")
                }
                Tab::Manage => tr!("No applicants on this page."),
            }
        } else {
            ""
        };
        show_note(commands, self.status, status);
        show_note(commands, self.feedback, &panel.feedback);

        // Grow with the page, then reuse the same row controls for later replies.
        while self.rows.len() < names.len() {
            self.rows.push(button(commands, skins, self.list, None));
        }
        for (index, row) in self.rows.iter().enumerate() {
            let name = names.get(index);
            visibility(commands, row.entity, name.is_some());
            let value = match name {
                Some(name) if index == panel.selected_row => format!("> {name}"),
                Some(name) => name.clone(),
                None => String::new(),
            };
            row.project(
                commands,
                key,
                Kind::Select(index),
                &value,
                name.is_some() && panel.selected && panel.pending.is_none(),
            );
        }
    }
}

pub(super) fn captions(mut captions: Query<(&Caption, &mut Text)>) {
    for (caption, mut text) in &mut captions {
        let value = (caption.0)();
        if text.0 != value {
            text.0 = value.into();
        }
    }
}

impl Widgets {
    pub(super) fn project(
        &mut self,
        commands: &mut Commands,
        skins: &Skins,
        key: Key,
        snapshot: &Snapshot,
    ) {
        let (_, panel, leader) = snapshot;
        let title = if panel.applicants {
            tr!("Social — Manage Team")
        } else {
            tr!("Social — Join Team")
        };
        commands
            .entity(self.header)
            .queue(move |header: EntityWorldMut| {
                if let Some(text) = header
                    .get::<Children>()
                    .and_then(|children| children.first())
                    .copied()
                {
                    header
                        .into_world_mut()
                        .entity_mut(text)
                        .insert(Text::new(title));
                }
            });
        self.join.project(commands, skins, key, panel, Tab::Join);
        self.manage
            .project(commands, skins, key, panel, Tab::Manage);

        let ready = panel.selected && panel.pending.is_none();
        if panel.applicants {
            let [
                join,
                refresh,
                next,
                invite,
                accept,
                decline,
                publish,
                withdraw,
            ] = &self.manage.buttons;
            let chosen = ready && panel.decision_handle().is_some();
            let editable = leader.selected && !leader.pending;
            for (button, kind, caption, enabled) in [
                (join, Kind::Browse(false), tr!("Join Team"), ready),
                (refresh, Kind::Applicants(false), tr!("Refresh"), ready),
                (
                    next,
                    Kind::Applicants(true),
                    tr!("Next page"),
                    ready && panel.next().is_some(),
                ),
                (invite, Kind::Decide(2), tr!("Invite"), chosen),
                (accept, Kind::Decide(3), tr!("Accept"), chosen),
                (decline, Kind::Decide(4), tr!("Decline"), chosen),
                (
                    publish,
                    Kind::Publish(Vec::new()),
                    tr!("Publish listing"),
                    editable,
                ),
                (
                    withdraw,
                    Kind::Withdraw,
                    tr!("Remove listing"),
                    editable && leader.confirmed.is_some(),
                ),
            ] {
                button.project(commands, key, kind, caption, enabled);
            }
        } else {
            let [
                manage,
                search,
                capacity,
                activity,
                refresh,
                next,
                apply,
                cancel,
            ] = &self.join.buttons;
            let mut open = panel.filter.clone();
            open.only_open = !open.only_open;
            let mut target = panel.filter.clone();
            target.target = (target.target.min(3) + 1) % 4;
            let selected = match &panel.result {
                Some(TeamFinderResult::Browse { listings, .. }) => panel
                    .visible_indices()
                    .get(panel.selected_row)
                    .and_then(|index| listings.get(*index)),
                _ => None,
            };
            let can_apply =
                crate::play::feature_0232_team_finder_members::input::team_application_allowed(
                    panel,
                );
            let can_cancel = selected.is_some_and(|row| {
                matches!(
                    row.status,
                    MemberStatus::Pending | MemberStatus::Invited | MemberStatus::Accepted
                )
            });
            for (button, kind, caption, enabled) in [
                (manage, Kind::Applicants(false), tr!("Manage Team"), ready),
                (
                    search,
                    Kind::Filter(panel.filter.clone()),
                    tr!("Search"),
                    ready,
                ),
                (
                    capacity,
                    Kind::Filter(open),
                    if panel.filter.only_open {
                        tr!("Open slots only")
                    } else {
                        tr!("All capacities")
                    },
                    ready,
                ),
                (
                    activity,
                    Kind::Filter(target),
                    [
                        tr!("All activities"),
                        tr!("Boss"),
                        tr!("Hunt"),
                        tr!("Quest"),
                    ][usize::from(panel.filter.target.min(3))],
                    ready,
                ),
                (refresh, Kind::Browse(false), tr!("Refresh"), ready),
                (
                    next,
                    Kind::Browse(true),
                    tr!("Next page"),
                    ready && panel.next().is_some(),
                ),
                (
                    apply,
                    Kind::Apply(false),
                    tr!("Apply to team"),
                    ready && can_apply,
                ),
                (
                    cancel,
                    Kind::Apply(true),
                    tr!("Cancel application"),
                    ready && can_cancel,
                ),
            ] {
                button.project(commands, key, kind, caption, enabled);
            }
        }
        show_note(commands, self.leader_feedback, &leader.feedback);

        self.close
            .project(commands, key, Kind::Close, tr!("Close"), true);
    }
}

/// The editor values for a listing, empty without one.
pub(super) fn listing_values(listing: Option<LeaderListing>) -> [String; LISTING_FIELDS] {
    let Some(listing) = listing else {
        return Default::default();
    };
    let (activity, id, area) = match listing.target {
        TeamTarget::Boss(id) => (1, id, String::new()),
        TeamTarget::Hunt { kind, area } => (2, kind, area.to_string()),
        TeamTarget::Quest(id) => (3, id, String::new()),
    };
    [
        listing.min_level.to_string(),
        listing.max_level.to_string(),
        listing.vocation_mask.to_string(),
        listing.slots.to_string(),
        listing.free_slots.to_string(),
        u8::from(listing.party_members_join).to_string(),
        activity.to_string(),
        id.to_string(),
        area,
    ]
}
