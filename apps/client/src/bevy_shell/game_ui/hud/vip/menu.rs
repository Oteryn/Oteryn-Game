//! The list's right-click menus, as `game_viplist` builds them: on a contact, on a group and on
//! the free part of the list.
use super::*;
use crate::bevy_shell::{
    game_ui::hud_panes::context_menu,
    gameplay_dialogs::popup::{Item, context_caption},
};
use crate::play::{VipListPreferences, VipSort};
use bevy::picking::{
    events::{PointerClick, PointerPress},
    pointer::PointerButton,
};
use oteryn_session::VipPresenceStatus;

#[derive(Clone, Copy)]
enum Target {
    List,
    Contact(u64),
    Group(u8),
}

/// Resolve the physical button using the same preferences for contact and list clicks.
pub(in crate::bevy_shell::game_ui) fn button_role(
    owner: &HostOwner,
    button: PointerButton,
) -> PointerButton {
    let preferences = &owner.settings.preferences;
    let swapped = (preferences.controls.mouse == crate::play::MousePreset::LeftHanded)
        ^ preferences.swap_mouse_buttons;
    match (swapped, button) {
        (true, PointerButton::Primary) => PointerButton::Secondary,
        (true, PointerButton::Secondary) => PointerButton::Primary,
        _ => button,
    }
}

/// Bevy's button activates for every mouse button; the one that opens a menu does no more.
pub(super) fn select_only(
    event: On<PointerPress>,
    owner: NonSend<HostOwner>,
    mut commands: Commands,
) {
    if button_role(&owner, event.button) == PointerButton::Secondary {
        commands.entity(event.entity).remove::<bevy::ui::Pressed>();
    }
}

/// A right click anywhere in the list, or on a group's button, opens the menu of what is under the pointer.
pub(super) fn click(
    event: On<PointerClick>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    (parents, controls): (Query<&ChildOf>, Query<&Control>),
    (skins, scale): (Res<Skins>, Option<Res<UiScale>>),
    mut commands: Commands,
) {
    if button_role(&owner, event.button) != PointerButton::Secondary
        || !guard.allows(event.entity)
        || !available(&owner)
    {
        return;
    }
    let clicked = event.original_event_target();
    let control = std::iter::once(clicked)
        .chain(parents.iter_ancestors(clicked))
        .take_while(|id| *id != event.entity)
        .chain(std::iter::once(event.entity))
        .find_map(|id| controls.get(id).ok());
    let target = match control.map(|control| control.command) {
        None => Target::List,
        Some(Action::Edit(entry) | Action::Context(entry)) => Target::Contact(entry),
        Some(Action::GroupRename(group)) => Target::Group(group),
        Some(_) => return,
    };
    open(
        &mut commands,
        &skins,
        (event.pointer.location().position, scale.as_deref()),
        &owner,
        target,
    );
}

/// The row's button opens the contact's menu below itself, also from the keyboard.
pub(super) fn below_button(
    event: On<Activate>,
    guard: ModalGuard,
    owner: NonSend<HostOwner>,
    buttons: Query<(&Control, &ComputedNode, &UiGlobalTransform)>,
    (skins, scale): (Res<Skins>, Option<Res<UiScale>>),
    mut commands: Commands,
) {
    if !guard.allows(event.entity) || !available(&owner) {
        return;
    }
    let Ok((control, node, place)) = buttons.get(event.entity) else {
        return;
    };
    let Action::Context(entry) = control.command else {
        return;
    };
    if control.generation != owner.generation() {
        return;
    }
    let scale = scale.as_deref();
    // The menu takes logical window coordinates.
    let at = (place.translation + node.size() * Vec2::new(-0.5, 0.5))
        * node.inverse_scale_factor
        * scale.map_or(1., |scale| scale.0);
    open(
        &mut commands,
        &skins,
        (at, scale),
        &owner,
        Target::Contact(entry),
    );
}

type Rows = Vec<(Item, Option<(Control, Name)>)>;

struct Builder {
    generation: u64,
    revision: u64,
    rows: Rows,
}

impl Builder {
    fn entry(&mut self, caption: impl Into<String>, command: Action, id: &'static str) {
        let control = Control {
            generation: self.generation,
            revision: self.revision,
            command,
        };
        self.rows
            .push((Item::entry(caption), Some((control, Name::new(id)))));
    }

    fn separator(&mut self) {
        self.rows.push((Item::Separator, None));
    }

    fn named(&mut self, (en, pl): (&'static str, &'static str), name: &str, command: Action) {
        let id = match command {
            Action::Message(_) => "vip.message",
            _ => "vip.menu.action",
        };
        self.entry(format!("{} {name}", context_caption(en, pl)), command, id);
    }

    fn add_vip(&mut self) {
        self.entry(
            context_caption("Add new VIP", "Dodaj do listy VIP"),
            Action::Add,
            "vip.add",
        );
    }

    fn add_group(&mut self) {
        self.entry(
            context_caption("Add new group", "Dodaj grupę VIP"),
            Action::GroupAdd,
            "vip.groups.add",
        );
    }

    fn sorts(&mut self, current: Option<VipSort>) {
        for (sort, en, pl, id) in [
            (
                VipSort::Name,
                "Sort by name",
                "Sortuj wg nazwy",
                "vip.sort.name",
            ),
            (
                VipSort::Icon,
                "Sort by type",
                "Sortuj wg typu",
                "vip.sort.type",
            ),
            (
                VipSort::Status,
                "Sort by status",
                "Sortuj wg statusu",
                "vip.sort.status",
            ),
        ] {
            if current != Some(sort) {
                self.entry(context_caption(en, pl), Action::Sort(sort), id);
            }
        }
    }

    fn hide(&mut self, preferences: &VipListPreferences) {
        let caption = if preferences.hide_offline {
            context_caption("Show offline VIPs", "Pokaż niedostępnych")
        } else {
            context_caption("Hide offline VIPs", "Ukryj niedostępnych")
        };
        self.entry(caption, Action::HideOffline, "vip.hide_offline");
    }

    fn groups(&mut self, preferences: &VipListPreferences) {
        let caption = if preferences.grouped {
            context_caption("Hide groups", "Ukryj grupy")
        } else {
            context_caption("Show groups", "Pokaż grupy")
        };
        self.entry(caption, Action::Grouped, "vip.grouped");
    }
}

fn open(
    commands: &mut Commands,
    skins: &Skins,
    place: (Vec2, Option<&UiScale>),
    owner: &HostOwner,
    target: Target,
) {
    let Some(play) = &owner.play else { return };
    let preferences = &owner.settings.preferences.vip_list;
    let panel = play.link.vip_panel();
    let snapshot = Snapshot::read(&panel).ok();
    let mut menu = Builder {
        generation: owner.generation(),
        revision: panel.revision,
        rows: Vec::new(),
    };
    match target {
        Target::List => {
            menu.add_vip();
            menu.separator();
            menu.add_group();
            menu.separator();
            menu.sorts(Some(preferences.sort));
            menu.hide(preferences);
            menu.groups(preferences);
            // The server sends a long list in pages, and only this menu asks for the next one.
            menu.separator();
            if let Some(cursor) = snapshot
                .as_ref()
                .and_then(|snapshot| snapshot.next_entry)
                .filter(|cursor| *cursor != 0)
            {
                menu.entry(
                    context_caption("Next page", "Następna strona"),
                    Action::Next(cursor),
                    "vip.next",
                );
            }
            menu.entry(
                context_caption("Refresh", "Odśwież"),
                Action::Refresh,
                "vip.refresh",
            );
        }
        Target::Contact(entry) => {
            let Some(contact) = snapshot
                .as_ref()
                .and_then(|snapshot| snapshot.entries.iter().find(|row| row.entry == entry))
            else {
                return;
            };
            let name = contact.name.as_str();
            menu.named(("Edit", "Edytuj"), name, Action::Edit(entry));
            menu.named(("Remove", "Usuń"), name, Action::Remove(entry));
            let online = play
                .link
                .vip_presence_panel()
                .presence
                .entries
                .iter()
                .any(|row| row.entry == entry && row.status == VipPresenceStatus::Online);
            if online {
                menu.named(("Message to", "Wiadomość do"), name, Action::Message(entry));
            }
            menu.add_vip();
            if play.link.vip_private_channel_available() {
                menu.separator();
                menu.entry(
                    context_caption("Invite to private chat", "Zaproś na prywatny czat"),
                    Action::Invite(entry),
                    "vip.channel.invite",
                );
                menu.entry(
                    context_caption("Exclude from private chat", "Wyklucz z prywatnego czatu"),
                    Action::Exclude(entry),
                    "vip.channel.exclude",
                );
            }
            menu.separator();
            menu.add_group();
            menu.separator();
            menu.hide(preferences);
            menu.sorts(None);
            menu.groups(preferences);
            menu.separator();
            menu.entry(
                context_caption("Copy Name", "Kopiuj nazwę"),
                Action::CopyName(entry),
                "vip.copy",
            );
            menu.entry(
                context_caption("Withdraw consent", "Wycofaj zgodę"),
                Action::Withdraw(entry),
                "vip.menu.withdraw",
            );
        }
        Target::Group(group) => {
            let Some(row) = snapshot
                .as_ref()
                .and_then(|snapshot| snapshot.groups.iter().find(|row| row.group == group))
            else {
                return;
            };
            menu.add_vip();
            menu.separator();
            menu.named(
                ("Edit group", "Edytuj grupę"),
                &row.name,
                Action::GroupRename(group),
            );
            menu.named(
                ("Remove group", "Usuń grupę"),
                &row.name,
                Action::GroupRemove(group),
            );
            menu.add_group();
            menu.separator();
            menu.hide(preferences);
            menu.sorts(None);
            menu.groups(preferences);
        }
    }
    let opened = context_menu::open(commands, skins, place, menu.rows);
    commands
        .entity(opened.layer)
        .try_insert(Name::new(match target {
            Target::List => "vip.list_menu",
            _ => "vip.menu",
        }));
    for entry in opened.entries {
        commands.entity(entry).observe(input::activate);
    }
}
