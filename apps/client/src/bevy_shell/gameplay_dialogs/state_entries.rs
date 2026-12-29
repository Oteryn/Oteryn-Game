//! Menu rows that reach functions of other windows. Each is offered only in the state where
//! its owner admits it, and the owner re-proves that state when the row is chosen.
use super::{Choice, HostOwner, popup::Item};
use oteryn_client_ui::party::{Intent, PartyPanel};
use oteryn_session::EntityRef;

/// The party row of another player, chosen by the state of both, as by the reference's shields.
enum PartyRow {
    Join(u64),
    Revoke(EntityRef),
    Pass(u64),
    Invite,
}

#[derive(Default)]
pub(super) struct StateEntries {
    /// The shown name of the creature, for Copy Name.
    pub(super) name: Option<String>,
    /// The menu of an NPC's list row.
    pub(super) npc_row: bool,
    /// The clicked player is already on the VIP list, or there is none.
    no_vip: bool,
    /// The clicked player, when the client ignores them.
    ignored: Option<String>,
    /// The followed creature the menu was opened on.
    stop_follow: Option<EntityRef>,
    /// The clicked player's party row; the outer `None` while the party is not known.
    party_row: Option<Option<(String, PartyRow)>>,
    /// The clicked player, when the own private chat channel can take them.
    chat: Option<String>,
    customise: bool,
    prey: bool,
    mounted: Option<bool>,
    leave: bool,
    /// Whether shared experience is enabled, when the own character may change it.
    shared: Option<bool>,
    /// The party view the party rows were offered on.
    party: Option<Box<PartyPanel>>,
}

/// `None` while the party is not known; `Some(None)` when the reference offers nothing.
fn party_row(panel: &PartyPanel, entity: EntityRef, name: &str) -> Option<Option<PartyRow>> {
    let state = panel.state.as_ref().filter(|_| panel.selected)?;
    if state.members.is_empty() {
        let invitation = state
            .invitations
            .iter()
            .find(|invitation| invitation.name.eq_ignore_ascii_case(name));
        return Some(Some(invitation.map_or(PartyRow::Invite, |invitation| {
            PartyRow::Join(invitation.handle)
        })));
    }
    if !panel.is_leader() {
        return Some(None);
    }
    let member = state
        .members
        .iter()
        .find(|member| member.name.eq_ignore_ascii_case(name));
    Some(Some(if let Some(member) = member {
        PartyRow::Pass(member.handle)
    } else if panel.outgoing_invitations.contains(&entity) {
        PartyRow::Revoke(entity)
    } else {
        PartyRow::Invite
    }))
}

impl StateEntries {
    pub(super) fn capture(
        owner: &HostOwner,
        player: Option<&(EntityRef, Option<String>)>,
        creature: Option<EntityRef>,
        follow: Option<EntityRef>,
    ) -> Self {
        let Some(play) = &owner.play else {
            return Self::default();
        };
        let followed = play.link.actor_live_state().follow_target();
        let mut entries = Self {
            stop_follow: follow.filter(|target| followed == Some(*target)),
            name: creature.and_then(|target| play.view.context_creature(target)?.1),
            ..Self::default()
        };
        let panel = play.link.party_panel();
        if let Some((entity, Some(name))) = player {
            entries.party_row =
                party_row(&panel, *entity, name).map(|row| row.map(|row| (name.clone(), row)));
            entries.chat = play
                .link
                .vip_private_channel_available()
                .then(|| name.clone());
            let lists = play.link.chat_panel().console.communication;
            let vip = play.link.vip_panel();
            entries.no_vip = !vip.selected || lists.vip_names.contains(&name.trim().to_lowercase());
            entries.ignored = lists
                .ignored
                .iter()
                .any(|ignored| ignored.eq_ignore_ascii_case(name))
                .then(|| name.clone());
        }
        if creature.is_some_and(|target| Some(target.identity) == play.view.scene().own_identity())
        {
            let joined = panel.selected
                && !panel.busy()
                && panel
                    .state
                    .as_ref()
                    .is_some_and(|state| !state.members.is_empty());
            entries.customise = play.link.appearance_panel().selected;
            entries.prey = play.link.prey_panel().selected;
            entries.mounted = play.link.riding();
            entries.leave = joined;
            entries.shared = panel
                .state
                .as_ref()
                .filter(|_| joined && panel.chat_selected && panel.is_leader())
                .map(|state| state.shared_xp_enabled);
        }
        entries.party = Some(Box::new(panel));
        entries
    }

    pub(super) fn is_empty(&self) -> bool {
        self.name.is_none()
            && self.stop_follow.is_none()
            && self.chat.is_none()
            && !matches!(self.party_row, Some(Some(_)))
            && self.rows().is_empty()
    }

    /// The rows of the own character.
    fn rows(&self) -> Vec<(Item, Choice)> {
        let mut rows = Vec::new();
        if self.customise {
            rows.push((Item::entry("Customise Character"), Choice::Customise));
        }
        if self.prey {
            rows.push((Item::entry("Prey Dialog"), Choice::Prey));
        }
        if let Some(riding) = self.mounted {
            let caption = if riding { "Dismount" } else { "Mount" };
            rows.push((Item::entry(caption), Choice::Mount));
        }
        if let Some(enabled) = self.shared {
            let caption = if enabled {
                "Disable Shared Experience"
            } else {
                "Enable Shared Experience"
            };
            rows.push((Item::entry(caption), Choice::SharedExperience));
        }
        if self.leave {
            rows.push((Item::entry("Leave Party"), Choice::LeaveParty));
        }
        rows
    }

    /// Exactly one of Join, Revoke, Pass and Invite once the party is known.
    fn apply_party(&self, entries: &mut Vec<(Item, Choice)>) {
        let Some(row) = &self.party_row else {
            return;
        };
        let at = entries
            .iter()
            .position(|(_, choice)| matches!(choice, Choice::Invite));
        entries.retain(|(_, choice)| !matches!(choice, Choice::Invite | Choice::Party));
        let (Some(at), Some((name, row))) = (at, row) else {
            return;
        };
        use oteryn_client_ui::localization::{Language, current};
        let pl = current() == Language::Pl;
        let (caption, choice) = match row {
            PartyRow::Join(_) if pl => (
                format!("Dołącz do drużyny gracza {name}"),
                Choice::JoinParty,
            ),
            PartyRow::Join(_) => (format!("Join {name}'s party"), Choice::JoinParty),
            PartyRow::Revoke(_) if pl => (
                format!("Wycofaj zaproszenie dla gracza {name}"),
                Choice::RevokeInvitation,
            ),
            PartyRow::Revoke(_) => (
                format!("Revoke {name}'s party invitation"),
                Choice::RevokeInvitation,
            ),
            PartyRow::Pass(_) if pl => (
                format!("Przekaż dowodzenie graczowi {name}"),
                Choice::PassLeadership,
            ),
            PartyRow::Pass(_) => (format!("Pass leadership to {name}"), Choice::PassLeadership),
            PartyRow::Invite => ("Invite to Party".to_owned(), Choice::Invite),
        };
        entries.insert(at, (Item::entry(caption), choice));
    }

    /// Puts each row in the place that `createThingMenu` gives it.
    pub(super) fn apply(&self, entries: &mut Vec<(Item, Choice)>) {
        if self.no_vip {
            entries.retain(|(_, choice)| !matches!(choice, Choice::Vip));
        }
        for (item, choice) in entries.iter_mut() {
            if self.stop_follow.is_some() && matches!(choice, Choice::Follow) {
                *item = Item::entry("Stop Follow");
                *choice = Choice::StopFollow;
            } else if matches!(choice, Choice::Ignore)
                && let Some(name) = &self.ignored
            {
                *item = Item::entry(format!(
                    "{} {name}",
                    super::popup::context_caption("Unignore", "Przestań ignorować")
                ));
                *choice = Choice::Unignore;
            }
        }
        self.apply_party(entries);
        if self.chat.is_some()
            && let Some(at) = entries
                .iter()
                .position(|(_, choice)| matches!(choice, Choice::Message))
        {
            entries.splice(
                at + 1..at + 1,
                [
                    (Item::entry("Invite to private chat"), Choice::InviteChat),
                    (
                        Item::entry("Exclude from private chat"),
                        Choice::ExcludeChat,
                    ),
                ],
            );
        }
        let rows = self.rows();
        if !rows.is_empty() {
            if !entries.is_empty() {
                entries.push((Item::Separator, Choice::Cancel));
            }
            entries.extend(rows);
        }
        if self.name.is_some()
            && !entries
                .iter()
                .any(|(_, choice)| matches!(choice, Choice::CopyName))
        {
            if !entries.is_empty() {
                entries.push((Item::Separator, Choice::Cancel));
            }
            entries.push((Item::entry("Copy Name"), Choice::CopyName));
        }
    }

    pub(super) fn choose(&self, owner: &mut HostOwner, choice: Choice) -> bool {
        if owner.modal_active() {
            return false;
        }
        let Some(play) = owner.play.as_mut() else {
            return false;
        };
        if play.view.gameplay_input_blocked(&play.link) {
            return false;
        }
        let party = |intent, handle| {
            self.party
                .as_deref()
                .is_some_and(|panel| play.link.party_menu_request(panel, intent, handle))
        };
        match choice {
            Choice::StopFollow => self
                .stop_follow
                .is_some_and(|target| play.view.stop_follow_context(&play.link, target)),
            Choice::JoinParty | Choice::RevokeInvitation | Choice::PassLeadership => {
                match &self.party_row {
                    Some(Some((_, PartyRow::Join(handle)))) => party(Intent::Join, Some(*handle)),
                    Some(Some((_, PartyRow::Revoke(entity)))) => {
                        party(Intent::Revoke(*entity), None)
                    }
                    Some(Some((_, PartyRow::Pass(handle)))) => {
                        party(Intent::PassLeadership, Some(*handle))
                    }
                    _ => false,
                }
            }
            Choice::LeaveParty if self.leave => party(Intent::Leave, None),
            Choice::SharedExperience if self.shared.is_some() => {
                party(Intent::ToggleSharedExperience, None)
            }
            Choice::InviteChat | Choice::ExcludeChat => self.chat.as_ref().is_some_and(|name| {
                play.link
                    .vip_private_recipient(name, matches!(choice, Choice::InviteChat));
                true
            }),
            Choice::Customise if self.customise => {
                play.link.appearance_open();
                true
            }
            Choice::Prey if self.prey => {
                play.link.prey_set_open(true);
                true
            }
            // The toggle must still mean what the row said.
            Choice::Mount if self.mounted.is_some() && play.link.riding() == self.mounted => {
                play.link.mount_request();
                true
            }
            _ => false,
        }
    }
}
