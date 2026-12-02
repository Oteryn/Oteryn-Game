pub use oteryn_client_runtime::vip::{VipCommand, VipResponse, vip};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Intent {
    Add(String),
    Remove(u64),
    Edit {
        number: u64,
        text: String,
        icon: u8,
        notify: bool,
        groups: Vec<u8>,
    },
    GroupAdd(String),
    GroupRename(u64, String),
    GroupRemove(u64),
    Accept(u64),
    Reject(u64),
    Revoke(u64),
    Withdraw(u64),
    Status(u64),
    Query(u64),
    MainCharacter,
    FriendInvite(String),
    FriendAccept(u64),
    FriendRevoke(u64),
    FriendsQuery(u64),
    FriendReject(u64),
    FriendDisclosure {
        public: bool,
        groups: Vec<u8>,
    },
    FriendGroup {
        handle: u64,
        group: u8,
    },
    FriendInvitationBlock {
        name: String,
        blocked: bool,
    },
    FriendPublicMain(String),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct VipPanel {
    pub account_view: Option<String>,
    pub account_open: bool,
    pub account_fields: [String; 3],
    pub friends_filter: FriendsFilter,
    pub selected: bool,
    pub open: bool,
    pub pending: bool,
    pub revision: u64,
    pub view: Option<String>,
    pub feedback: Option<String>,
}

pub fn request(panel: &mut VipPanel, intent: Intent) -> Option<VipCommand> {
    if !panel.selected || panel.pending {
        return None;
    }
    let (operation, number, text, icon, notify, groups) = match intent {
        Intent::Add(text) => (vip::Operation::Add, 0, text, 0, false, vec![]),
        Intent::Remove(n) => (vip::Operation::Remove, n, String::new(), 0, false, vec![]),
        Intent::Edit {
            number,
            text,
            icon,
            notify,
            groups,
        } => (vip::Operation::Edit, number, text, icon, notify, groups),
        Intent::GroupAdd(text) => (vip::Operation::GroupAdd, 0, text, 0, false, vec![]),
        Intent::GroupRename(n, text) => (vip::Operation::GroupRename, n, text, 0, false, vec![]),
        Intent::GroupRemove(n) => (
            vip::Operation::GroupRemove,
            n,
            String::new(),
            0,
            false,
            vec![],
        ),
        Intent::Accept(n) => (vip::Operation::Accept, n, String::new(), 0, false, vec![]),
        Intent::Reject(n) => (vip::Operation::Reject, n, String::new(), 0, false, vec![]),
        Intent::Revoke(n) => (vip::Operation::Revoke, n, String::new(), 0, false, vec![]),
        Intent::Withdraw(n) => (vip::Operation::Withdraw, n, String::new(), 0, false, vec![]),
        Intent::Status(n) => (vip::Operation::Status, n, String::new(), 0, false, vec![]),
        Intent::Query(n) => (vip::Operation::Query, n, String::new(), 0, false, vec![]),
        Intent::MainCharacter => (
            vip::Operation::MainCharacter,
            0,
            String::new(),
            0,
            false,
            vec![],
        ),
        Intent::FriendInvite(text) => (vip::Operation::FriendInvite, 0, text, 0, false, vec![]),
        Intent::FriendAccept(n) => (
            vip::Operation::FriendAccept,
            n,
            String::new(),
            0,
            false,
            vec![],
        ),
        Intent::FriendRevoke(n) => (
            vip::Operation::FriendRevoke,
            n,
            String::new(),
            0,
            false,
            vec![],
        ),
        Intent::FriendsQuery(n) => (
            vip::Operation::FriendsQuery,
            n,
            String::new(),
            0,
            false,
            vec![],
        ),
        Intent::FriendReject(n) => (
            vip::Operation::FriendReject,
            n,
            String::new(),
            0,
            false,
            vec![],
        ),
        Intent::FriendDisclosure { public, groups } => (
            vip::Operation::FriendDisclosure,
            u64::from(public),
            String::new(),
            0,
            false,
            groups,
        ),
        Intent::FriendGroup { handle, group } => (
            vip::Operation::FriendGroup,
            handle,
            String::new(),
            0,
            false,
            vec![group],
        ),
        Intent::FriendInvitationBlock { name, blocked } => (
            vip::Operation::FriendInvitationBlock,
            u64::from(blocked),
            name,
            0,
            false,
            vec![],
        ),
        Intent::FriendPublicMain(name) => {
            (vip::Operation::FriendPublicMain, 0, name, 0, false, vec![])
        }
    };
    let command = VipCommand::new(&vip::Request {
        operation,
        number,
        text,
        icon,
        notify,
        groups,
    });
    if command.is_some() {
        panel.pending = true;
        panel.feedback = None;
    } else {
        panel.feedback = Some(tr!("Invalid VIP request").into());
    }
    command
}

pub fn apply_result(panel: &mut VipPanel, response: &VipResponse) {
    panel.pending = false;
    panel.revision = response.result.revision;
    if !response.result.view.is_empty() {
        let view = serde_json::from_str::<serde_json::Value>(&response.result.view).ok();
        if let Some(main) = view
            .as_ref()
            .and_then(|value| value.get("public_main_character"))
        {
            panel.feedback = Some(match main.as_str() {
                Some(name) => lfmt!("Public main character: {name}", name = name),
                None => tr!("No public main character").into(),
            });
            return;
        }
        if view.is_some_and(|value| value.get("account_friends").is_some()) {
            panel.account_view = Some(response.result.view.clone());
        } else {
            panel.view = Some(response.result.view.clone());
        }
    }
    panel.feedback = (response.result.code != 1).then(|| {
        match response.result.code {
            2 => tr!("Unknown character name"),
            3 => tr!("Character is already listed"),
            4 => tr!("VIP list is full"),
            5 => tr!("VIP group limit reached"),
            6 => tr!("That group name is taken"),
            7 => tr!("VIP entry was not found"),
            8 => tr!("VIP request rate limited"),
            9 => tr!("VIP service unavailable"),
            _ => tr!("VIP request rejected"),
        }
        .to_owned()
    });
}

#[must_use]
pub fn panel_text(panel: &VipPanel) -> String {
    if !panel.selected {
        return tr!("VIP unavailable in this session").into();
    }
    let mut text = panel
        .view
        .clone()
        .unwrap_or_else(|| tr!("Loading VIP list…").into());
    if let Some(feedback) = &panel.feedback {
        text.push_str("\r\n");
        text.push_str(feedback);
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use oteryn_client_runtime::vip::CommandStatus;
    #[test]
    fn requests_every_operation_and_displays_refusals() {
        let mut panel = VipPanel {
            selected: true,
            ..VipPanel::default()
        };
        let intents = [
            Intent::Add("A".into()),
            Intent::Remove(1),
            Intent::GroupAdd("G".into()),
            Intent::GroupRename(1, "H".into()),
            Intent::GroupRemove(1),
            Intent::Accept(1),
            Intent::Reject(1),
            Intent::Revoke(1),
            Intent::Withdraw(1),
            Intent::Status(1),
            Intent::Query(0),
        ];
        for intent in intents {
            assert!(request(&mut panel, intent).is_some());
            panel.pending = false;
        }
        assert!(
            request(
                &mut panel,
                Intent::Edit {
                    number: 1,
                    text: "friend".into(),
                    icon: 2,
                    notify: true,
                    groups: vec![1]
                }
            )
            .is_some()
        );
        apply_result(
            &mut panel,
            &VipResponse {
                status: CommandStatus::Accepted,
                result: vip::ResultView {
                    code: 4,
                    revision: 3,
                    number: 0,
                    wait: 0,
                    view: "{\"entries\":[]}".into(),
                },
            },
        );
        assert!(panel_text(&panel).contains("VIP list is full"));
        assert_eq!(panel.revision, 3);
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum FriendsFilter {
    #[default]
    All,
    Confirmed,
    Invitations,
}
/// Account/world consent view from the existing VIP owner, without inferring main characters.
pub fn friends_text(panel: &VipPanel) -> String {
    if !panel.selected {
        return tr!("Friends unavailable in this session").into();
    }
    let Some(raw) = panel.view.as_deref() else {
        return tr!("Loading Friends…").into();
    };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(raw) else {
        return tr!("Friends reply is invalid; refresh").into();
    };
    let mut text = String::from(tr!("Friends and invitations (current page)\r\n"));
    if panel.friends_filter != FriendsFilter::Invitations {
        for row in value["entries"].as_array().into_iter().flatten() {
            let confirmed = row["confirmed"] == true;
            if panel.friends_filter == FriendsFilter::Confirmed && !confirmed {
                continue;
            }
            if let Some(name) = row["name"].as_str() {
                text.push_str(&format!(
                    "{name} — {}\r\n",
                    if confirmed {
                        "friend"
                    } else {
                        tr!("invitation sent")
                    }
                ));
            }
        }
    }
    if panel.friends_filter != FriendsFilter::Confirmed {
        for row in value["consents"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|row| row["accepted"] != true)
        {
            if let Some(name) = row["name"].as_str() {
                text.push_str(&lfmt!("{name} — invitation received\r\n", name = name));
            }
        }
    }
    text
}

#[cfg(test)]
#[path = "tests/e2e_s04a.rs"]
mod e2e_s04a;
