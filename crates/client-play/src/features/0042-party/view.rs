use crate::play::{PlayLink, mailbox::lock};
use oteryn_client_ui::party::PartyPanel;

impl PlayLink {
    #[must_use]
    pub fn party_panel(&self) -> PartyPanel {
        lock(&self.mailbox).party.clone()
    }

    /// The title of the client window while this character plays.
    #[cfg(bevy_shell)]
    pub fn window_title(&self) -> String {
        match lock(&self.mailbox).party.own_character_name.as_str() {
            "" => "Oteryn".into(),
            name => format!("Oteryn - {name}"),
        }
    }
}

#[cfg(bevy_shell)]
#[derive(Clone, Copy)]
pub enum PartyViewAction {
    Member(u64),
    Invitation(u64),
    Request(oteryn_client_ui::party::Intent),
}
#[cfg(bevy_shell)]
fn same_party_view(panel: &PartyPanel, expected: &PartyPanel) -> bool {
    panel.selected
        && expected.selected
        && !panel.busy()
        && panel.state == expected.state
        && panel.own_character_name == expected.own_character_name
        && panel.chat_selected == expected.chat_selected
}

/// Whether the party still admits a menu row offered on `expected`. Members move, get hurt and
/// spend mana all the time, so only what the row itself names has to be unchanged.
#[cfg(bevy_shell)]
fn menu_row_holds(
    panel: &PartyPanel,
    expected: &PartyPanel,
    intent: &oteryn_client_ui::party::Intent,
    handle: Option<u64>,
) -> bool {
    use oteryn_client_ui::party::Intent;
    if !panel.selected
        || panel.busy()
        || panel.own_character_name != expected.own_character_name
    {
        return false;
    }
    let (Some(state), Some(offered)) = (&panel.state, &expected.state) else {
        return false;
    };
    match intent {
        Intent::Join => offered
            .invitations
            .iter()
            .find(|entry| Some(entry.handle) == handle)
            .is_some_and(|offer| {
                state
                    .invitations
                    .iter()
                    .any(|entry| entry.handle == offer.handle && entry.name == offer.name)
            }),
        Intent::PassLeadership => {
            panel.is_leader()
                && offered
                    .members
                    .iter()
                    .find(|entry| Some(entry.handle) == handle)
                    .is_some_and(|offer| {
                        state.members.iter().any(|entry| {
                            entry.handle == offer.handle
                                && entry.name == offer.name
                                && !entry.leader
                        })
                    })
        }
        Intent::Revoke(entity) => panel.can_revoke(*entity),
        Intent::Leave => !state.members.is_empty(),
        Intent::ToggleSharedExperience => {
            panel.is_leader()
                && panel.chat_selected
                && state.shared_xp_enabled == offered.shared_xp_enabled
        }
        Intent::Kick => {
            panel.is_leader() && handle.is_some_and(|handle| same_member(panel, expected, handle))
        }
        Intent::Refresh => true,
        Intent::Invite(_) => same_party_view(panel, expected),
    }
}

/// The member the player saw under `handle` is still in the party under it.
#[cfg(bevy_shell)]
fn same_member(panel: &PartyPanel, expected: &PartyPanel, handle: u64) -> bool {
    let name = |panel: &PartyPanel| {
        let members = &panel.state.as_ref()?.members;
        let member = members.iter().find(|entry| entry.handle == handle)?;
        Some(member.name.clone())
    };
    name(expected).is_some_and(|shown| name(panel) == Some(shown))
}

/// Whether the party still admits a click on a row or button drawn from `expected`.
#[cfg(bevy_shell)]
fn action_holds(panel: &PartyPanel, expected: &PartyPanel, action: PartyViewAction) -> bool {
    use oteryn_client_ui::party::Intent;
    let known = panel.selected
        && expected.selected
        && !panel.busy()
        && panel.own_character_name == expected.own_character_name
        && panel.chat_selected == expected.chat_selected;
    known
        && match action {
            PartyViewAction::Member(handle) => same_member(panel, expected, handle),
            PartyViewAction::Invitation(handle) => {
                menu_row_holds(panel, expected, &Intent::Join, Some(handle))
            }
            // The first roster can still be on its way when the player asks for it.
            PartyViewAction::Request(Intent::Refresh) => true,
            PartyViewAction::Request(intent) => {
                let handle = if intent == Intent::Join {
                    expected.selected_invitation
                } else {
                    expected.selected_member
                };
                menu_row_holds(panel, expected, &intent, handle)
            }
        }
}

impl PlayLink {
    #[must_use]
    pub fn party_is_open(&self) -> bool {
        lock(&self.mailbox).party.open
    }
    pub fn party_close(&self) {
        lock(&self.mailbox).party.open = false;
    }
    /// Re-proves the displayed typed view before selecting a handle or preparing a request.
    #[cfg(bevy_shell)]
    pub fn party_action_bound(
        &self,
        expected: &PartyPanel,
        action: PartyViewAction,
    ) -> bool {
        use oteryn_client_runtime::party::party::COMMAND_TYPE_PARTY_QUERY;
        use oteryn_client_ui::party::Intent;
        let mut mailbox = lock(&self.mailbox);
        let panel = &mut mailbox.party;
        if !action_holds(panel, expected, action) {
            return false;
        }
        if !panel.open && !matches!(action, PartyViewAction::Request(Intent::Invite(_))) {
            return false;
        }
        match action {
            PartyViewAction::Member(handle) => {
                panel.selected_member = Some(handle);
                return true;
            }
            PartyViewAction::Invitation(handle) => {
                panel.selected_invitation = Some(handle);
                return true;
            }
            PartyViewAction::Request(intent) => {
                // A roster query already in flight is the refresh that was asked for.
                if intent == Intent::Refresh && panel.pending.is_some() {
                    panel.refresh_asked = true;
                    // Clear the last action's line as a sent refresh would.
                    if panel
                        .pending
                        .as_ref()
                        .is_some_and(|pending| pending.kind == COMMAND_TYPE_PARTY_QUERY)
                    {
                        panel.feedback = None;
                        panel.server_feedback = None;
                    }
                    return true;
                }
                if matches!(intent, Intent::Kick | Intent::PassLeadership)
                    && panel.selected_member != expected.selected_member
                    || matches!(intent, Intent::Join)
                        && panel.selected_invitation != expected.selected_invitation
                {
                    return false;
                }
                if !super::protocol::submit(&mut mailbox, &self.commands, intent) {
                    return false;
                }
                if matches!(intent, Intent::Invite(_)) && !mailbox.party.open {
                    mailbox.party.open = true;
                    drop(mailbox);
                    self.start_party_refresh();
                }
            }
        }
        true
    }

    /// A context menu choice on the party view it was offered on. `handle` is the invitation
    /// to join or the member to lead. The Party List opens to show the answer, as for Invite,
    /// or the current party when the row no longer holds.
    #[cfg(bevy_shell)]
    pub fn party_menu_request(
        &self,
        expected: &PartyPanel,
        intent: oteryn_client_ui::party::Intent,
        handle: Option<u64>,
    ) -> bool {
        use oteryn_client_ui::party::Intent;
        let mut mailbox = lock(&self.mailbox);
        let holds = menu_row_holds(&mailbox.party, expected, &intent, handle);
        if holds {
            match intent {
                Intent::Join => mailbox.party.selected_invitation = handle,
                Intent::PassLeadership => mailbox.party.selected_member = handle,
                _ => {}
            }
        }
        let sent = holds && super::protocol::submit(&mut mailbox, &self.commands, intent);
        if mailbox.party.selected && !mailbox.party.open {
            mailbox.party.open = true;
            drop(mailbox);
            self.start_party_refresh();
        }
        sent
    }
}
#[cfg(bevy_shell)]
impl crate::play::PlayView {
    /// A Party List member row can resolve an armed item crosshair.
    pub fn party_member_use_with(
        &self,
        link: &PlayLink,
        expected: &PartyPanel,
        handle: u64,
    ) -> bool {
        use oteryn_client_runtime::world_interaction::Target;

        let mut mailbox = lock(&link.mailbox);
        let Some(action) = mailbox.world_context.targeting_action() else {
            return false;
        };
        // The clicked member by identity, at its current entity: a refresh never swallows
        // the use or moves it to another member.
        let clicked = expected
            .state
            .as_ref()
            .and_then(|state| state.members.iter().find(|member| member.handle == handle));
        let target = mailbox
            .party
            .state
            .as_ref()
            .filter(|_| mailbox.party.selected && mailbox.party.open)
            .zip(clicked)
            .and_then(|(state, clicked)| {
                state
                    .members
                    .iter()
                    .find(|member| member.handle == handle && member.name == clicked.name)
            })
            .and_then(|member| member.list.iter().find(|row| !row.summon))
            .map(|row| row.entity);
        if let Some(entity) = target
            && self.context_creature_position(entity).is_some()
        {
            PlayLink::submit_use_with(
                &mut mailbox,
                &link.commands,
                action,
                Target::Creature(entity),
                None,
            );
        } else {
            mailbox
                .world_context
                .set_feedback(tr!("Target changed").into(), std::time::Instant::now());
        }
        true
    }

    /// Invite the exact player chosen from the context menu, wherever it now stands. A refused
    /// choice is said on screen.
    pub fn party_invite(&self, link: &PlayLink, entity: oteryn_session::EntityRef) -> bool {
        use oteryn_client_ui::party::Intent;

        let visible = self.entities.iter().any(|entry| {
            entry.entity == entity
                && entry.kind == oteryn_session::EntityKind::Player
                && entry.position.floor == self.floor
        });
        let panel = link.party_panel();
        let refusal = if !visible {
            tr!("Target changed")
        } else if !panel.selected {
            tr!("Parties are unavailable in this session")
        } else if panel.busy() {
            tr!("Waiting for the server")
        } else if panel
            .state
            .as_ref()
            .is_none_or(|state| !state.members.is_empty() && !panel.is_leader())
        {
            tr!("Only the party leader can manage another member")
        } else if link.party_action_bound(&panel, PartyViewAction::Request(Intent::Invite(entity)))
        {
            return true;
        } else {
            tr!("Target changed")
        };
        lock(&link.mailbox)
            .world_context
            .set_feedback(refusal.into(), std::time::Instant::now());
        false
    }

    /// Resolve the party icon's generation against the currently drawn player.
    pub fn party_outgoing_name(&self, target: oteryn_session::EntityRef) -> Option<&str> {
        self.entities
            .iter()
            .find(|entry| {
                entry.entity == target
                    && entry.kind == oteryn_session::EntityKind::Player
                    && entry.position.floor == self.floor
                    && Some(entry.entity.identity) != self.scene.own_identity()
            })?
            .display_name
            .as_ref()?
            .as_str()
            .ok()
    }

    /// A context label is only the exact visible player's server-supplied display name.
    pub fn party_context_target(
        &self,
        tile: oteryn_renderer::TileCoord,
    ) -> Option<(oteryn_session::EntityRef, Option<String>)> {
        self.party_context_entity(self.party_target(tile)?)
    }

    /// The same for a player named by a list row: another player on the own floor.
    pub fn party_context_entity(
        &self,
        entity: oteryn_session::EntityRef,
    ) -> Option<(oteryn_session::EntityRef, Option<String>)> {
        let entry = self.entities.iter().find(|entry| {
            entry.entity == entity
                && entry.kind == oteryn_session::EntityKind::Player
                && entry.position.floor == self.floor
                && Some(entity.identity) != self.scene.own_identity()
        })?;
        let name = entry
            .display_name
            .as_ref()
            .and_then(|name| name.as_str().ok())
            .map(str::to_owned);
        Some((entity, name))
    }
}
