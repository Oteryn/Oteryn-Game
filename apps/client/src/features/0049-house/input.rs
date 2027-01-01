#[path = "input/exchange.rs"]
pub(in crate::play) mod exchange;
#[path = "input/ownership.rs"]
pub(in crate::play) mod ownership;
use crate::combat_input::PlayCommand;
use crate::play::{
    PlayLink,
    mailbox::{Mailbox, lock},
};
use oteryn_client_runtime::house::Action;
use tokio::sync::mpsc::UnboundedSender;
#[path = "controller.rs"]
pub(super) mod controller;
use super::state::Panel;
pub(in crate::play) const BUTTONS: &[&str] = &[
    controller::BUTTONS[0],
    controller::BUTTONS[1],
    controller::BUTTONS[2],
    controller::BUTTONS[3],
    controller::BUTTONS[4],
    controller::BUTTONS[5],
    controller::BUTTONS[6],
    controller::BUTTONS[7],
    controller::BUTTONS[8],
    controller::BUTTONS[9],
    "Show entrance map",
    "Load guests",
    "Load subowners",
    "Load door",
    "Ownership and move-out",
    "Sort by auction end",
    "Save guild guests",
    "Save guild subowners",
    "Catalogue order",
    "Save door guilds",
];

pub(in crate::play) fn prepare(
    panel: &mut Panel,
    selection: usize,
) -> Result<oteryn_client_runtime::raw_feature::FeatureCommand, String> {
    if selection >= BUTTONS.len() {
        return Err(tr!("Invalid action").into());
    }
    if !panel.model.selected {
        return Err(tr!("Unavailable in this session").into());
    }
    if panel.model.pending.is_some() {
        return Err(tr!("Waiting for the server").into());
    }
    let uuid = crate::play::feature_0115_mail::protocol::uuid;
    let world = uuid(panel.fields[0].trim())?;
    let town = panel.fields[1].trim();
    if panel.model.world != world || panel.model.town != town {
        panel.model.page_after = None;
        panel.model.collecting = false;
        panel.model.page = Default::default();
        panel.model.index = 0;
        panel.model.world = world;
        panel.model.town = town.into();
    }
    if matches!(selection, 15 | 18) {
        let command = oteryn_client_ui::house::query(&mut panel.model, selection == 15)
            .map_err(str::to_owned)?;
        panel.unselect();
        return Ok(command);
    }
    if selection >= 2 {
        panel.model.index = panel.fields[2]
            .trim()
            .parse::<usize>()
            .ok()
            .and_then(|n| n.checked_sub(1))
            .ok_or(tr!("Select a house row (starting at 1)"))?;
    }
    if matches!(selection, 3..=6 | 16 | 17 | 19) && panel.list_misplaced(&panel.fields[2]) {
        return Err(tr!("The loaded access list belongs to another house. Load it again.").into());
    }
    if matches!(selection, 16 | 17) {
        confirm(panel)?;
        let rules = guild_rules(&panel.fields[7])?;
        let command =
            oteryn_client_ui::house::replace_guild_acl(&mut panel.model, selection == 17, &rules)
                .map_err(str::to_owned)?;
        panel.fields[6].clear();
        return Ok(command);
    }
    if matches!(selection, 11..=14) {
        use oteryn_client_runtime::house::HouseAclSelector;
        let selector = match selection {
            11 => HouseAclSelector::Guest,
            12 => HouseAclSelector::Subowner,
            13 => {
                let fields = panel.fields[5].split_whitespace().collect::<Vec<_>>();
                let [x, y, floor] = fields.as_slice() else {
                    return Err(tr!("Enter door x y floor").into());
                };
                HouseAclSelector::Door {
                    x: x.parse().map_err(|_| tr!("Invalid door x"))?,
                    y: y.parse().map_err(|_| tr!("Invalid door y"))?,
                    floor: floor.parse().map_err(|_| tr!("Invalid door floor"))?,
                }
            }
            _ => return Err("Invalid access list".into()),
        };
        return oteryn_client_ui::house::read_acl(&mut panel.model, selector)
            .map_err(str::to_owned);
    }
    let mut members = Vec::new();
    let mut names = Vec::new();
    if matches!(selection, 3..=5 | 19) {
        for line in panel.fields[4]
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
        {
            // Keep a loaded member's stable identity, even after a later rename.
            let loaded = panel.model.acl_snapshot.as_ref().and_then(|snapshot| {
                let index = snapshot.member_names.iter().position(|name| name == line)?;
                snapshot.members.get(index).copied()
            });
            if let Some(id) = loaded {
                members.push(id);
            } else if let Ok(ids) = line
                .split_whitespace()
                .map(uuid)
                .collect::<Result<Vec<_>, _>>()
            {
                members.extend(ids);
            } else {
                names.push(line.to_owned());
            }
            if members.len() + names.len() > 200 {
                return Err("At most 200 members".into());
            }
        }
    }
    let amount = || {
        panel.fields[3]
            .trim()
            .parse::<u64>()
            .map_err(|_| tr!("Enter an amount or Unix time").to_owned())
    };
    let action = match selection {
        0 | 1 | 7 | 9 => None,
        2 => Some(Action::Bid(amount()?)),
        3 => Some(Action::Guests(members)),
        4 => Some(Action::Subowners(members)),
        5 | 19 => {
            let coordinates = panel.fields[5].split_whitespace().collect::<Vec<_>>();
            let [x, y, floor] = coordinates.as_slice() else {
                return Err(tr!("Enter door x y floor").into());
            };
            Some(Action::Door {
                x: x.parse().map_err(|_| tr!("Invalid door x"))?,
                y: y.parse().map_err(|_| tr!("Invalid door y"))?,
                floor: floor.parse().map_err(|_| tr!("Invalid door floor"))?,
                revision: panel
                    .model
                    .page
                    .rows
                    .get(panel.model.index)
                    .ok_or(tr!("Select a house"))?
                    .acl_revision,
                members,
            })
        }
        6 => Some(Action::Kick(uuid(panel.fields[4].trim())?)),
        8 => Some(Action::Notice(amount()?)),
        _ => return Err(tr!("Invalid action").into()),
    };
    if selection >= 2 {
        confirm(panel)?;
    }
    let result = if let (19, Some(action)) = (selection, action.as_ref()) {
        let rules = guild_rules(&panel.fields[7])?;
        oteryn_client_ui::house::replace_door_acl_with_guild(&mut panel.model, action, &rules)
    } else {
        controller::submit(&mut panel.model, selection, action)
    }
    .map_err(str::to_owned);
    let mut command = result?;
    if !names.is_empty() {
        command =
            oteryn_client_runtime::house::with_acl_names(command, &names).map_err(str::to_owned)?;
        panel.model.pending = Some(command.clone());
    }
    panel.fields[6].clear();
    Ok(command)
}
fn guild_rules(text: &str) -> Result<Vec<&str>, String> {
    let rules: Vec<_> = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    if rules.iter().any(|line| {
        !line
            .split_once('@')
            .is_some_and(|(_, guild)| !guild.trim().is_empty() && !guild.contains('@'))
    }) {
        return Err("Enter one @Guild or Rank@Guild selector per line".into());
    }
    Ok(rules)
}

fn confirm(panel: &Panel) -> Result<(), String> {
    if panel.fields[6].trim() != "CONFIRM" {
        return Err(tr!("Review the selected house and enter CONFIRM to apply").into());
    }
    Ok(())
}

pub(in crate::play) fn submit(
    mailbox: &mut Mailbox,
    commands: &UnboundedSender<PlayCommand>,
    selection: usize,
) {
    let mut panel = mailbox.properties.house.clone();
    match prepare(&mut panel, selection) {
        Ok(command) => {
            let mutation = matches!(selection, 2..=6 | 8 | 16 | 17 | 19);
            exchange::enqueue(
                mailbox,
                commands,
                command,
                exchange::Reservation::Catalogue(Box::new(panel)),
                mutation,
            );
        }
        Err(message) => mailbox.properties.house.model.feedback = message,
    }
}
#[cfg(all(test, bevy_shell))]
std::thread_local! {
    static SUBMIT_HANDOFF: std::cell::Cell<Option<fn(&PlayLink)>> = const { std::cell::Cell::new(None) };
}

impl PlayLink {
    #[cfg(bevy_shell)]
    pub(crate) fn house_submit(
        &self,
        revision: u64,
        expected: &oteryn_client_ui::house::Panel,
        expected_fields: &[String; 8],
        fields: [String; 8],
        selection: usize,
    ) -> bool {
        let mut mailbox = lock(&self.mailbox);
        let current = &mut mailbox.properties.house;
        if current.activity_revision != revision
            || current.model != *expected
            || current.fields != *expected_fields
            || fields
                .iter()
                .any(|value| !oteryn_client_ui::modal_dialogs::TextEditor::accepts(value, 8192))
            || current.model.pending.is_some()
        {
            return false;
        }
        #[cfg(test)]
        self.probe_house_handoff();
        current.fields = fields;
        #[cfg(test)]
        self.probe_house_handoff();
        submit(&mut mailbox, &self.commands, selection);
        true
    }
    #[cfg(bevy_shell)]
    pub(crate) fn house_catalogue_next(
        &self,
        revision: u64,
        displayed: &oteryn_client_ui::house::Panel,
        world: &str,
        town: &str,
    ) {
        let mut mailbox = lock(&self.mailbox);
        let current = &mailbox.properties.house;
        let live = &current.model;
        if mailbox.world_input_blocked()
            || mailbox.scope_initialize
            || mailbox.activity_reset_commands
            || current.activity_revision != revision
            || live.pending.is_some()
            || live.world != displayed.world
            || live.town != displayed.town
            || live.auction_order != displayed.auction_order
            || live.page_after != displayed.page_after
            || live.page.cursor != displayed.page.cursor
            || crate::play::feature_0115_mail::protocol::uuid(world.trim()).ok()
                != Some(displayed.world)
            || town.trim() != displayed.town
        {
            return;
        }
        let mut prepared = mailbox.properties.house.clone();
        match oteryn_client_ui::house::request(&mut prepared.model, None, true) {
            Ok(command) => {
                exchange::enqueue(
                    &mut mailbox,
                    &self.commands,
                    command,
                    exchange::Reservation::Catalogue(Box::new(prepared)),
                    false,
                );
            }
            Err(message) => mailbox.properties.house.model.feedback = message.into(),
        }
    }

    #[cfg(all(test, bevy_shell))]
    fn probe_house_handoff(&self) {
        SUBMIT_HANDOFF.with(|hook| {
            if let Some(handoff) = hook.get() {
                handoff(self);
            }
        });
    }
    /// Drops the chosen row after the window reordered or replaced the listed houses.
    #[cfg(bevy_shell)]
    pub(crate) fn house_unselect(&self) {
        lock(&self.mailbox).properties.house.unselect();
    }
    /// Drops the loaded access list after the player chose another house.
    #[cfg(bevy_shell)]
    pub(crate) fn house_drop_list(&self) {
        lock(&self.mailbox).properties.house.drop_list();
    }
    pub(crate) fn house_world(&self, world: &str) {
        lock(&self.mailbox).properties.house.fields[0] = world.into();
    }
    #[cfg(bevy_shell)]
    pub(crate) fn house_browse_all(&self, start: bool) {
        let mut mailbox = lock(&self.mailbox);
        if start && mailbox.collect_owned_house_pages() {
            return;
        }
        let mut prepared = mailbox.properties.house.clone();
        let panel = &mut prepared.model;
        if !panel.selected {
            return;
        }
        if start {
            panel.collecting = true;
        }
        if !panel.collecting || panel.pending.is_some() {
            return;
        }
        let first = panel.page_after.is_some();
        if !first && panel.page.cursor.is_none() {
            mailbox.properties.house.model.collecting = false;
            return;
        }
        match oteryn_client_ui::house::request(panel, None, !first) {
            Ok(command) => {
                exchange::enqueue(
                    &mut mailbox,
                    &self.commands,
                    command,
                    exchange::Reservation::Catalogue(Box::new(prepared)),
                    false,
                );
            }
            Err(error) => {
                mailbox.properties.house.model.collecting = false;
                mailbox.properties.house.model.feedback = error.into();
            }
        }
    }
    pub fn house_request(&self, selection: usize) {
        if matches!(selection, 8 | 9 | 14) {
            self.house_ownership_open();
            return;
        }
        submit(&mut lock(&self.mailbox), &self.commands, selection);
    }
    pub fn house_edit(&self, field: usize, value: String) {
        let mut mailbox = lock(&self.mailbox);
        let panel = &mut mailbox.properties.house;
        if panel.model.pending.is_none()
            && value.len() <= 8192
            && !value.contains('\0')
            && let Some(slot) = panel.fields.get_mut(field)
        {
            *slot = value;
        }
    }
    pub fn house_input(&self, events: &[oteryn_input_actions::NormalizedInputEvent]) -> bool {
        use oteryn_input_actions::{ButtonState, Modifier, Modifiers, NormalizedInputEvent};
        if !events.iter().any(|event| matches!(event, NormalizedInputEvent::Key {
            code, state: ButtonState::Pressed, modifiers, repeat: false
        } if code.get() == 11 && *modifiers == Modifiers::one(Modifier::Control).with(Modifier::Alt).with(Modifier::Shift))) { return false; }
        self.house_open();
        true
    }
    pub fn house_open(&self) {
        lock(&self.mailbox).properties.house.model.open = true;
    }
}

#[cfg(all(test, bevy_shell))]
#[test]
fn house_query_serializes_handoff_with_draft_and_dispatch() -> Result<(), Box<dyn std::error::Error>>
{
    let (link, mut receiver, outbox) = crate::play::play_channel();
    link.bevy_house_list_fixture();
    let expected = link.house_panel();
    let mut fields = expected.fields.clone();
    fields[4] = "source activity draft".into();

    // Exercise the handoff's real invalidation at each boundary if the mailbox can be acquired.
    SUBMIT_HANDOFF.set(Some(|link| {
        std::thread::scope(|scope| {
            let mailbox = &link.mailbox;
            scope.spawn(move || match mailbox.try_lock() {
                Ok(mut mailbox) => mailbox.cancel_activity_requests(),
                Err(std::sync::TryLockError::WouldBlock) => {}
                Err(std::sync::TryLockError::Poisoned(error)) => {
                    error.into_inner().cancel_activity_requests();
                }
            });
        });
    }));
    let submitted = link.house_submit(
        expected.activity_revision,
        &expected.model,
        &expected.fields,
        fields.clone(),
        0,
    );
    SUBMIT_HANDOFF.set(None);

    assert!(submitted);
    let current = link.house_panel();
    assert_eq!(current.activity_revision, expected.activity_revision);
    assert_eq!(current.fields, fields);
    let Some(command) = outbox.fixture_feature_command(receiver.try_recv()?) else {
        return Err("house query".into());
    };
    assert_eq!(command.kind, 57);
    assert_eq!(current.model.pending, Some(command));
    Ok(())
}
