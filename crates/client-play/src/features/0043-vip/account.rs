use crate::{
    combat_input::PlayCommand,
    play::{
        PlayLink,
        mailbox::{Mailbox, lock},
    },
};
use oteryn_client_ui::vip::{Intent, request};
use tokio::sync::mpsc::UnboundedSender;
impl PlayLink {
    pub fn account_friends_open(&self) {
        let mut mailbox = lock(&self.mailbox);
        mailbox.open_panel_read(crate::play::activity_scope::PanelRead::AccountFriends, &self.commands, |mailbox, commands| {
            submit(mailbox, commands, 0);
        });
    }
    pub fn account_friends_control(&self, action: usize, fields: [String; 2]) {
        let mut mailbox = lock(&self.mailbox);
        if mailbox.vip.pending {
            return;
        }
        let [name, handle] = fields;
        mailbox.vip.account_fields[0] = name;
        mailbox.vip.account_fields[1] = handle;
        submit(&mut mailbox, &self.commands, action);
    }
}
fn submit(mailbox: &mut Mailbox, commands: &UnboundedSender<PlayCommand>, action: usize) {
    let fields = &mailbox.vip.account_fields;
    let handle = fields[1].trim().parse::<u64>().ok().filter(|n| *n > 0);
    let account_view = mailbox
        .vip
        .account_view
        .as_deref()
        .and_then(|raw| serde_json::from_str::<serde_json::Value>(raw).ok());
    if action >= 7
        && !account_view
            .as_ref()
            .is_some_and(|view| view["public_main"].is_boolean())
    {
        mailbox.vip.feedback =
            Some("Refresh to check whether this server supports account friend settings".into());
        return;
    }
    let intent = match action {
        0 => Some(Intent::FriendsQuery(0)),
        1 => Some(Intent::MainCharacter),
        2 => Some(Intent::FriendInvite(fields[0].clone())),
        3 => handle.map(Intent::FriendAccept),
        4 => handle.map(Intent::FriendRevoke),
        5 => handle.map(Intent::FriendReject),
        6 => account_view
            .as_ref()
            .and_then(|view| view["next_friend"].as_u64())
            .filter(|n| *n > 0)
            .map(Intent::FriendsQuery),
        7 => handle
            .zip(fields[2].trim().parse::<u8>().ok())
            .map(|(handle, group)| Intent::FriendGroup { handle, group }),
        8 => {
            let groups = fields[2].trim();
            let groups = if groups.is_empty() {
                Some(vec![])
            } else {
                groups
                    .split(',')
                    .map(|group| group.trim().parse::<u8>().ok())
                    .collect::<Option<Vec<_>>>()
            };
            groups.map(|groups| Intent::FriendDisclosure {
                public: false,
                groups,
            })
        }
        9 => {
            let groups = account_view
                .as_ref()
                .and_then(|view| view["share_groups"].as_array())
                .into_iter()
                .flatten()
                .filter_map(|group| group.as_u64().and_then(|n| u8::try_from(n).ok()))
                .collect();
            Some(Intent::FriendDisclosure {
                public: true,
                groups,
            })
        }
        10 | 11 => Some(Intent::FriendInvitationBlock {
            name: fields[0].clone(),
            blocked: action == 10,
        }),
        12 => Some(Intent::FriendPublicMain(fields[0].clone())),
        _ => None,
    };
    if let Some(intent) = intent {
        if let Some(command) = request(&mut mailbox.vip, intent)
            && commands.send(PlayCommand::Vip(command)).is_err()
        {
            mailbox.vip.pending = false;
            mailbox.vip.feedback = Some("Session ended".into());
        }
    } else if handle.is_none() && matches!(action, 3 | 4 | 5 | 7) {
        mailbox.vip.feedback = Some("Choose a friend in the list first".into());
    } else {
        mailbox.vip.feedback = Some("Check the friend handle, group numbers, or page".into());
    }
}
fn text(mailbox: &Mailbox) -> String {
    let mut text = String::from(
        "Accepting can share your main character according to your disclosure settings.\r\n",
    );
    if let Some(value) = mailbox
        .vip
        .account_view
        .as_deref()
        .and_then(|raw| serde_json::from_str::<serde_json::Value>(raw).ok())
    {
        text.push_str(&format!(
            "My main character: {}\r\n",
            value["main_character"].as_str().unwrap_or("not selected")
        ));
        if let Some(public) = value["public_main"].as_bool() {
            text.push_str(&format!(
                "Groups: 1 Close Friends, 2 Friends, 3 Contacts\r\nDisclosure: {}\r\n",
                if public {
                    "Public".into()
                } else {
                    format!("Groups {}", value["share_groups"])
                },
            ));
        }
        for row in value["account_friends"].as_array().into_iter().flatten() {
            text.push_str(&format!(
                "#{} {} — {}{} — main: {}\r\n",
                row["handle"],
                row["name"].as_str().unwrap_or(""),
                row["state"].as_str().unwrap_or(""),
                row["group"]
                    .as_u64()
                    .filter(|_| row["state"] == "friend")
                    .map_or_else(String::new, |group| format!(" (group {group})")),
                row["main_character"].as_str().unwrap_or("not shared")
            ));
        }
    }
    if let Some(feedback) = &mailbox.vip.feedback {
        text.push_str(feedback);
    }
    text
}

pub(in crate::play) fn form(_link: &PlayLink) -> crate::play::feature_0115_mail::view::form::Form {
    use crate::play::feature_0115_mail::view::form::Form;
    Form {
        title: "Account Friends",
        labels: &[
            "Character name",
            "Session friend handle",
            "Group numbers (comma-separated)",
        ],
        buttons: &[
            "Refresh",
            "Use this character as main",
            "Invite account",
            "Accept account friendship",
            "Withdraw / revoke",
            "Reject account invitation",
            "Next page",
            "Set friend group",
            "Share with groups",
            "Share publicly",
            "Block invitations",
            "Unblock invitations",
            "Find public main",
        ],
        snapshot: |mailbox| {
            (
                mailbox.vip.account_open,
                mailbox.vip.pending,
                mailbox.vip.account_fields.to_vec(),
                text(mailbox),
            )
        },
        set_open: |mailbox, value| mailbox.vip.account_open = value,
        submit: |mailbox, commands, action, values| {
            if mailbox.vip.pending {
                return;
            }
            for (slot, value) in mailbox.vip.account_fields.iter_mut().zip(values) {
                *slot = value;
            }
            submit(mailbox, commands, action);
        },
    }
}
#[cfg(any(test, feature = "test-support"))]
mod tests {
    use super::*;
    #[test]
    fn account_friends_caller_sends_explicit_consent_and_main_selection_without_optimistic_state()
    -> Result<(), Box<dyn std::error::Error>> {
        let (link, mut commands, outbox) = crate::play::play_channel();
        outbox.vip_initialize(true);
        link.account_friends_open();
        let PlayCommand::Vip(query) = commands.try_recv()? else {
            return Err("query".into());
        };
        assert_eq!(
            oteryn_client_ui::vip::vip::decode_request(query.kind, &query.payload)
                .map_err(|_| "query wire")?
                .operation,
            oteryn_client_ui::vip::vip::Operation::FriendsQuery
        );
        lock(&outbox.0).vip.pending = false;
        link.account_friends_control(1, [String::new(), String::new()]);
        let PlayCommand::Vip(main) = commands.try_recv()? else {
            return Err("main".into());
        };
        assert_eq!(main.payload, [8, 13]);
        assert!(lock(&outbox.0).vip.account_view.is_none());
        lock(&outbox.0).vip.pending = false;
        link.account_friends_control(3, [String::new(), "7".into()]);
        let PlayCommand::Vip(accept) = commands.try_recv()? else {
            return Err("accept".into());
        };
        let request = oteryn_client_ui::vip::vip::decode_request(accept.kind, &accept.payload)
            .map_err(|_| "accept wire")?;
        assert_eq!(
            request.operation,
            oteryn_client_ui::vip::vip::Operation::FriendAccept
        );
        assert_eq!(request.number, 7);
        assert!(text(&lock(&outbox.0)).contains("according to your disclosure settings"));
        let response = oteryn_client_runtime::vip::VipResponse {
            status: oteryn_session::CommandStatus::Accepted,
            result: oteryn_client_ui::vip::vip::ResultView {
                code: 1,
                revision: 0,
                number: 0,
                wait: 0,
                view: r#"{"account_friends":[],"main_character":"Alice","next_friend":0}"#.into(),
            },
        };
        let refresh = crate::play::feature_0043_vip::protocol::refresh_after(&accept, &response)
            .ok_or("account refresh")?;
        assert_eq!(
            oteryn_client_ui::vip::vip::decode_request(refresh.kind, &refresh.payload)
                .map_err(|_| "refresh wire")?
                .operation,
            oteryn_client_ui::vip::vip::Operation::FriendsQuery
        );
        outbox.vip_result(&response);
        assert!(lock(&outbox.0).vip.view.is_none());
        assert!(text(&lock(&outbox.0)).contains("My main character: Alice"));

        Ok(())
    }

    /// The window opened while the friend list of the character was still on its way.
    #[test]
    fn account_friends_opened_during_another_answer_are_read_after_it() {
        let (link, mut commands, outbox) = crate::play::play_channel();
        outbox.vip_initialize(true);
        lock(&outbox.0).vip.pending = true;
        link.account_friends_open();
        assert!(commands.try_recv().is_err());
        lock(&outbox.0).drain_panel_reads();
        assert!(commands.try_recv().is_err(), "the answer is still awaited");
        lock(&outbox.0).vip.pending = false;
        lock(&outbox.0).drain_panel_reads();
        assert!(matches!(commands.try_recv(), Ok(PlayCommand::Vip(_))));
        assert!(commands.try_recv().is_err());
    }

    #[test]
    fn account_friends_form_sends_group_public_and_block_commands()
    -> Result<(), Box<dyn std::error::Error>> {
        use crate::play::FeatureForm;
        use oteryn_client_ui::vip::vip::{Operation, ResultView, decode_request};

        let (link, mut commands, outbox) = crate::play::play_channel();
        outbox.vip_initialize(true);
        link.account_friends_open();
        commands.try_recv()?;
        let form = FeatureForm::all()
            .iter()
            .copied()
            .find(|form| form.title(&link) == "Account Friends")
            .ok_or("Account Friends form")?;
        let reply = |view: &str| oteryn_client_runtime::vip::VipResponse {
            status: oteryn_session::CommandStatus::Accepted,
            result: ResultView {
                code: 1,
                revision: 0,
                number: 0,
                wait: 0,
                view: view.into(),
            },
        };
        outbox.vip_result(&reply(r#"{"account_friends":[],"main_character":"Claire","next_friend":0,"public_main":false,"share_groups":[2]}"#));
        for (label, group_input, operation, number, groups, name) in [
            (
                "Set friend group",
                "1",
                Operation::FriendGroup,
                7,
                vec![1],
                "",
            ),
            (
                "Share with groups",
                "1, 3",
                Operation::FriendDisclosure,
                0,
                vec![1, 3],
                "",
            ),
            (
                "Share publicly",
                "",
                Operation::FriendDisclosure,
                1,
                vec![2],
                "",
            ),
            (
                "Block invitations",
                "",
                Operation::FriendInvitationBlock,
                1,
                vec![],
                "Alice",
            ),
            (
                "Unblock invitations",
                "",
                Operation::FriendInvitationBlock,
                0,
                vec![],
                "Alice",
            ),
            (
                "Find public main",
                "",
                Operation::FriendPublicMain,
                0,
                vec![],
                "Alice",
            ),
        ] {
            let action = link
                .feature_form_view(form)
                .buttons
                .iter()
                .position(|button| *button == label)
                .ok_or("Account Friends button")?;
            link.feature_form_submit(
                form,
                action,
                vec!["Alice".into(), "7".into(), group_input.into()],
            );
            let PlayCommand::Vip(command) = commands.try_recv()? else {
                return Err("expected VIP command".into());
            };
            let request = decode_request(command.kind, &command.payload).map_err(|_| "VIP wire")?;
            assert_eq!(
                (
                    request.operation,
                    request.number,
                    request.groups,
                    request.text.as_str()
                ),
                (operation, number, groups, name)
            );
            lock(&outbox.0).vip.pending = false;
        }
        outbox.vip_result(&reply(r#"{"public_main_character":"Alice"}"#));
        let displayed = link.feature_form_view(form).text;
        assert!(displayed.contains("My main character: Claire"));
        assert!(displayed.contains("Public main character: Alice"));
        assert!(lock(&outbox.0).vip.view.is_none());
        Ok(())
    }
}
