use super::{VipCommand, VipPanel, VipResponse, vip};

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
    if response.result.code == 0 {
        panel.feedback = Some(tr!("VIP request rejected").into());
        return;
    }
    if let Some(wait) = response.rate_limit_wait() {
        let limited = tr!("VIP request rate limited");
        panel.feedback = Some(if wait == 0 {
            limited.to_owned()
        } else {
            let delay = lfmt!("Wait {time}", time = format!("{wait} s"));
            format!("{limited}. {delay}")
        });
        return;
    }
    if response.result.code == 9 {
        let detail = serde_json::from_str::<serde_json::Value>(&response.result.view).ok();
        let reason = detail
            .as_ref()
            .and_then(|value| value.get("reason"))
            .and_then(serde_json::Value::as_str);
        panel.feedback = Some(
            match reason {
                Some("holder_unavailable") => {
                    tr!("VIP data is temporarily unavailable. Try again in a moment.")
                }
                _ => tr!("VIP service unavailable"),
            }
            .into(),
        );
        return;
    }
    // Account results carry revision 0; the VIP list keeps its own.
    if response.result.revision != 0 {
        panel.revision = response.result.revision;
    }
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
            _ => tr!("VIP request rejected"),
        }
        .to_owned()
    });
}
