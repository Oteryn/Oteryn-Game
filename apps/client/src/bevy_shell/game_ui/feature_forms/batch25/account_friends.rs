//! The Account Friends window: whose friendship is answered, and that closing it answers nothing.
use super::{button, fits, pick, press, reads, row_reads, window};
use crate::bevy_shell::{
    click_harness::{Client, SIZES, TestResult, scenario},
    game_ui::live_client_tests::{
        Live,
        batch17_script::{Answer, Played, fault},
        texts,
    },
};
use oteryn_protocol_oteryn::vip::{
    CAPABILITY_VIP_V1, COMMAND_TYPE_VIP_CONSENT, COMMAND_TYPE_VIP_LIST, Operation, Request,
    decode_request, encode_request, encode_result,
};

/// The friends of the account by handle: name and whether both sides agreed.
struct Friends {
    rows: Vec<(u64, &'static str, bool)>,
    main: Option<&'static str>,
}

impl Friends {
    /// The view `vip/account.rs` (`crates/gameplay/durability`) builds for a friends query.
    fn view(&self) -> String {
        let rows: Vec<String> = self
            .rows
            .iter()
            .map(|(handle, name, friend)| {
                let (state, main) = if *friend {
                    ("friend", format!(r#""{name} the Main""#))
                } else {
                    ("incoming", "null".to_owned())
                };
                format!(
                    r#"{{"group":2,"handle":{handle},"main_character":{main},"name":"{name}","state":"{state}"}}"#
                )
            })
            .collect();
        let main = self
            .main
            .map_or_else(|| "null".to_owned(), |name| format!(r#""{name}""#));
        format!(
            r#"{{"account_friends":[{}],"main_character":{main},"next_friend":0,"public_main":false,"share_groups":[1,2,3]}}"#,
            rows.join(",")
        )
    }

    /// The result `execute` of the same file gives, with the view a query adds.
    fn answer(&mut self, request: &Request) -> Result<Answer, String> {
        let row = self
            .rows
            .iter()
            .position(|(handle, ..)| *handle == request.number);
        let code = match (request.operation, row) {
            (Operation::Query | Operation::FriendsQuery, _) => 1,
            (Operation::MainCharacter, _) => {
                self.main = Some("Tomas Reed");
                1
            }
            (Operation::FriendAccept, Some(row)) if !self.rows[row].2 => {
                self.rows[row].2 = true;
                1
            }
            (Operation::FriendAccept, Some(_)) => 10,
            (Operation::FriendReject | Operation::FriendRevoke, Some(row)) => {
                self.rows.remove(row);
                1
            }
            (_, None) => 7,
            _ => return Err(format!("no answer to {request:?}")),
        };
        let view = match request.operation {
            Operation::FriendsQuery => self.view(),
            // The VIP list of the side bar, which reads itself once.
            Operation::Query => {
                r#"{"consents":[],"entries":[],"groups":[],"next_entry":0,"shown":true}"#.into()
            }
            _ => String::new(),
        };
        encode_result(code, 0, 0, 0, &view)
            .map(Answer::accept)
            .map_err(fault)
    }
}

/// The Account Friends window with the requests of two accounts.
fn opened(size: [u32; 2]) -> TestResult<Played> {
    let mut friends = Friends {
        rows: vec![(4, "Bob", false), (5, "Carol", false)],
        main: None,
    };
    let mut played = Played::new(size, &[CAPABILITY_VIP_V1], &[], move |kind, payload| {
        friends.answer(&decode_request(kind, payload).map_err(fault)?)
    })?;
    let client = &mut played.client;
    client.wait("the VIP list of the session", |app| {
        Live::play(app).is_some_and(|play| {
            let panel = play.link.vip_panel();
            panel.view.is_some() && !panel.pending
        })
    })?;
    client.link()?.account_friends_open();
    row_reads(client, "Carol", &["Invites you", "not shared"])?;
    fits(client, 650.)?;
    Ok(played)
}

/// The next command of this type is exactly this request.
fn sent(played: &mut Played, operation: Operation, number: u64) -> TestResult {
    let (kind, wanted) = encode_request(&Request {
        operation,
        number,
        text: String::new(),
        icon: 0,
        notify: false,
        groups: Vec::new(),
    })
    .map_err(fault)?;
    assert_eq!(played.sent(kind)?, wanted, "wanted {operation:?} {number}");
    Ok(())
}

fn gone(client: &mut Client, name: &str) -> TestResult {
    client.wait(&format!("{name} gone from the window"), |app| {
        window(app).is_some_and(|root| !texts(app.world(), root).contains(name))
    })
}

#[test]
fn the_picked_account_is_accepted_and_later_revoked() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut played = opened(size)?;
            pick(&mut played.client, "Carol")?;
            press(&mut played.client, "Accept account friendship")?;
            sent(&mut played, Operation::FriendAccept, 5)?;
            let client = &mut played.client;
            row_reads(client, "Carol", &["Friend\nFriends\nCarol the Main"])?;
            row_reads(client, "Bob", &["Invites you", "not shared"])?;

            press(client, "Withdraw / revoke")?;
            sent(&mut played, Operation::FriendRevoke, 5)?;
            let client = &mut played.client;
            gone(client, "Carol")?;
            row_reads(client, "Bob", &["Invites you"])?;
            // The friendship is gone, so the last choice names nobody and nothing goes out.
            press(client, "Accept account friendship")?;
            reads(client, "Choose a friend in the list first")?;
            assert!(played.unread(COMMAND_TYPE_VIP_CONSENT).is_empty());

            pick(&mut played.client, "Bob")?;
            press(&mut played.client, "Reject account invitation")?;
            sent(&mut played, Operation::FriendReject, 4)?;
            gone(&mut played.client, "Bob")?;
        }
        Ok(())
    })
}

#[test]
fn a_closed_window_answers_nothing_and_the_main_character_is_chosen_by_its_button() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut played = opened(size)?;
            pick(&mut played.client, "Carol")?;
            let client = &mut played.client;
            client.option_press("Close", |app| button(app, None))?;
            client.wait("the window closed", |app| window(app).is_none())?;
            client.link()?.account_friends_open();
            client.wait("the friends read again", |app| {
                Live::play(app).is_some_and(|play| !play.link.vip_panel().pending)
            })?;
            reads(client, "My main character: not selected")?;
            row_reads(client, "Carol", &["Invites you", "not shared"])?;

            press(client, "Use this character as main")?;
            sent(&mut played, Operation::MainCharacter, 0)?;
            reads(&mut played.client, "My main character: Tomas Reed")?;
            for kind in [COMMAND_TYPE_VIP_CONSENT, COMMAND_TYPE_VIP_LIST] {
                assert!(played.unread(kind).is_empty(), "nothing else was answered");
            }
        }
        Ok(())
    })
}
