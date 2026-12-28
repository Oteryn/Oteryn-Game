//! Menu rows that reach functions of other windows. Each is offered only in the state where
//! its owner admits it, and the owner re-proves that state when the row is chosen.
use super::{Choice, HostOwner, popup::Item};
use oteryn_client_ui::party::{Intent, PartyPanel};
use oteryn_renderer::TileCoord;
use oteryn_session::EntityRef;

#[derive(Default)]
pub(super) struct StateEntries {
    pub(super) npc_name: Option<String>,
    /// The followed creature the menu was opened on.
    stop_follow: Option<EntityRef>,
    /// The clicked player's invitation to their party.
    join: Option<(String, u64)>,
    revoke: Option<(String, EntityRef)>,
    pass: Option<(String, u64)>,
    /// The clicked player, when the own private chat channel can take them.
    chat: Option<String>,
    customise: bool,
    mounted: Option<bool>,
    leave: bool,
    /// Whether shared experience is enabled, when the own character may change it.
    shared: Option<bool>,
    /// The party view the party rows were offered on.
    party: Option<Box<PartyPanel>>,
}

impl StateEntries {
    pub(super) fn capture(owner: &HostOwner, tile: TileCoord, follow: Option<EntityRef>) -> Self {
        let mut entries = Self::following(owner, follow);
        let Some(play) = &owner.play else {
            return entries;
        };
        let panel = play.link.party_panel();
        let ready = panel.selected && !panel.busy();
        let members = panel.state.as_ref().map(|state| &state.members);
        if let Some((entity, Some(name))) = play.view.party_context_target(tile) {
            if ready {
                entries.join = panel.state.as_ref().and_then(|state| {
                    state
                        .invitations
                        .iter()
                        .find(|invitation| invitation.name.eq_ignore_ascii_case(&name))
                        .map(|invitation| (name.clone(), invitation.handle))
                });
                entries.revoke = panel.can_revoke(entity).then(|| (name.clone(), entity));
                entries.pass = members.filter(|_| panel.is_leader()).and_then(|members| {
                    members
                        .iter()
                        .find(|member| !member.leader && member.name.eq_ignore_ascii_case(&name))
                        .map(|member| (name.clone(), member.handle))
                });
            }
            entries.chat = play.link.vip_private_channel_available().then_some(name);
        }
        let own = matches!(
            play.view.world_context_target(tile),
            Some(oteryn_client_ui::world_interaction::menu::Target::Creature(target))
                if Some(target.identity) == play.view.scene().own_identity()
        );
        if own {
            let joined = ready && members.is_some_and(|members| !members.is_empty());
            entries.customise = play.link.appearance_panel().selected;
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

    /// A battle row away from its tile offers only the follow state.
    pub(super) fn following(owner: &HostOwner, follow: Option<EntityRef>) -> Self {
        let followed = owner
            .play
            .as_ref()
            .and_then(|play| play.link.actor_live_state().follow_target());
        Self {
            stop_follow: follow.filter(|target| followed == Some(*target)),
            ..Self::default()
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.stop_follow.is_none() && self.rows().is_empty()
    }

    fn rows(&self) -> Vec<(Item, Choice)> {
        let mut rows = Vec::new();
        use oteryn_client_ui::localization::{Language, current};
        let pl = current() == Language::Pl;
        if let Some((name, _)) = &self.join {
            rows.push((
                Item::entry(if pl {
                    format!("Dołącz do drużyny gracza {name}")
                } else {
                    format!("Join {name}'s party")
                }),
                Choice::JoinParty,
            ));
        }
        if let Some((name, _)) = &self.revoke {
            let caption = if pl {
                format!("Wycofaj zaproszenie dla gracza {name}")
            } else {
                format!("Revoke {name}'s party invitation")
            };
            rows.push((Item::entry(caption), Choice::RevokeInvitation));
        }
        if let Some((name, _)) = &self.pass {
            let caption = if pl {
                format!("Przekaż dowodzenie graczowi {name}")
            } else {
                format!("Pass leadership to {name}")
            };
            rows.push((Item::entry(caption), Choice::PassLeadership));
        }
        if self.chat.is_some() {
            rows.push((Item::entry("Invite to private chat"), Choice::InviteChat));
            rows.push((
                Item::entry("Exclude from private chat"),
                Choice::ExcludeChat,
            ));
        }
        if self.customise {
            rows.push((Item::entry("Customise Character"), Choice::Customise));
        }
        if let Some(riding) = self.mounted {
            let caption = if riding { "Dismount" } else { "Mount" };
            rows.push((Item::entry(caption), Choice::Mount));
        }
        if self.leave {
            rows.push((Item::entry("Leave Party"), Choice::LeaveParty));
        }
        if let Some(enabled) = self.shared {
            let caption = if enabled {
                "Disable Shared Experience"
            } else {
                "Enable Shared Experience"
            };
            rows.push((Item::entry(caption), Choice::SharedExperience));
        }
        rows
    }

    /// "Stop Follow" takes the place of "Follow"; the other rows follow as their own group.
    pub(super) fn apply(&self, entries: &mut Vec<(Item, Choice)>) {
        if self.stop_follow.is_some() {
            for (item, choice) in entries.iter_mut() {
                if matches!(choice, Choice::Follow) {
                    *item = Item::entry("Stop Follow");
                    *choice = Choice::StopFollow;
                }
            }
        }
        let rows = self.rows();
        if !rows.is_empty() {
            if !entries.is_empty() {
                entries.push((Item::Separator, Choice::Cancel));
            }
            entries.extend(rows);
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
            Choice::JoinParty => self
                .join
                .as_ref()
                .is_some_and(|(_, handle)| party(Intent::Join, Some(*handle))),
            Choice::RevokeInvitation => self
                .revoke
                .as_ref()
                .is_some_and(|(_, entity)| party(Intent::Revoke(*entity), None)),
            Choice::PassLeadership => self
                .pass
                .as_ref()
                .is_some_and(|(_, handle)| party(Intent::PassLeadership, Some(*handle))),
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
            // The toggle must still mean what the row said.
            Choice::Mount if self.mounted.is_some() && play.link.riding() == self.mounted => {
                play.link.mount_request();
                true
            }
            _ => false,
        }
    }
}
