//! The settings of the Account Friends window: the group of a friend, who sees the main
//! character, and whose invitations are blocked. The window shows what the server says it kept.
use super::{fill, pick, press, reads, row, row_reads, window};
use crate::bevy_shell::{
    click_harness::{Client, SIZES, TestResult, scenario},
    game_ui::live_client_tests::{
        Live,
        batch17_script::{Answer, Played, fault},
    },
};
use bevy::prelude::{Entity, Name};
use oteryn_protocol_oteryn::vip::{
    CAPABILITY_VIP_V1, COMMAND_TYPE_VIP_QUERY, Operation, Request, decode_request, encode_request,
    encode_result,
};

/// What the server keeps for the account.
struct Settings {
    /// The group of the friend Carol, handle 5.
    group: u8,
    public: bool,
    shared: Vec<u8>,
    /// Bob's open invitation, handle 4.
    bob: bool,
    /// How many changes the rate limit still refuses.
    limited: u8,
}

impl Settings {
    /// The view `query` of `vip/account.rs` (`crates/gameplay/durability`) builds.
    fn view(&self) -> String {
        let mut rows = Vec::new();
        if self.bob {
            rows.push(
                r#"{"group":2,"handle":4,"main_character":null,"name":"Bob","state":"incoming"}"#
                    .to_owned(),
            );
        }
        rows.push(format!(
            r#"{{"group":{},"handle":5,"main_character":null,"name":"Carol","state":"friend"}}"#,
            self.group
        ));
        format!(
            r#"{{"account_friends":[{}],"main_character":"Knight","next_friend":0,"public_main":{},"share_groups":{:?}}}"#,
            rows.join(","),
            self.public,
            self.shared
        )
    }

    /// The code `execute` of the same file gives; a name it does not know is 2.
    fn change(&mut self, request: &Request) -> Result<u8, String> {
        if self.limited > 0 {
            self.limited -= 1;
            return Ok(8);
        }
        match (request.operation, request.number, request.text.as_str()) {
            (Operation::FriendGroup, 5, _) => {
                self.group = *request.groups.first().ok_or("no group")?;
            }
            (Operation::FriendGroup, ..) => return Ok(7),
            (Operation::FriendDisclosure, public, _) => {
                self.public = public == 1;
                self.shared.clone_from(&request.groups);
            }
            // A block also takes back the open invitation of that account.
            (Operation::FriendInvitationBlock, 1, "Bob") => self.bob = false,
            (Operation::FriendInvitationBlock, 0, "Bob") => {}
            (Operation::FriendInvitationBlock, ..) => return Ok(2),
            _ => return Err(format!("no answer to {request:?}")),
        }
        Ok(1)
    }

    fn answer(&mut self, request: &Request) -> Result<Answer, String> {
        let (code, view) = match request.operation {
            Operation::Query => (
                1,
                r#"{"consents":[],"entries":[],"groups":[],"next_entry":0,"shown":true}"#.into(),
            ),
            Operation::FriendsQuery => (1, self.view()),
            // `public_main` of the same file: null unless that account shares it with everybody.
            Operation::FriendPublicMain if request.text == "Carol" => {
                (1, r#"{"public_main_character":"Carol the Main"}"#.into())
            }
            Operation::FriendPublicMain => (1, r#"{"public_main_character":null}"#.into()),
            _ => (self.change(request)?, String::new()),
        };
        encode_result(code, 0, 0, if code == 8 { 3 } else { 0 }, &view)
            .map(Answer::accept)
            .map_err(fault)
    }
}

const EVERY_GROUP: &str = "Main character shown to: Close Friends, Friends, Contacts";

/// Clicks the choice of this name.
fn choose(client: &mut Client, name: &str) -> TestResult {
    client.option_press(name, |app| {
        let world = app.world_mut();
        world
            .query::<(Entity, &Name)>()
            .iter(world)
            .find_map(|(entity, found)| (found.as_str() == name).then_some(entity))
    })
}

fn opened(size: [u32; 2], limited: u8) -> TestResult<Played> {
    let mut settings = Settings {
        group: 2,
        public: false,
        shared: vec![1, 2, 3],
        bob: true,
        limited,
    };
    let mut played = Played::new(size, &[CAPABILITY_VIP_V1], &[], move |kind, payload| {
        settings.answer(&decode_request(kind, payload).map_err(fault)?)
    })?;
    let client = &mut played.client;
    client.wait("the VIP list of the session", |app| {
        Live::play(app).is_some_and(|play| {
            let panel = play.link.vip_panel();
            panel.view.is_some() && !panel.pending
        })
    })?;
    client.link()?.account_friends_open();
    reads(client, EVERY_GROUP)?;
    row_reads(client, "Carol", &["Friend\nFriends"])?;
    Ok(played)
}

/// The next change, or the next search, is exactly this request.
fn sent(
    played: &mut Played,
    operation: Operation,
    number: u64,
    text: &str,
    groups: &[u8],
) -> TestResult {
    let (kind, wanted) = encode_request(&Request {
        operation,
        number,
        text: text.into(),
        icon: 0,
        notify: false,
        groups: groups.to_vec(),
    })
    .map_err(fault)?;
    loop {
        let payload = played.sent(kind)?;
        // The window reads itself with the command type the search uses too.
        let read = kind == COMMAND_TYPE_VIP_QUERY
            && matches!(
                decode_request(kind, &payload).map_err(fault)?.operation,
                Operation::Query | Operation::FriendsQuery
            );
        if !read {
            assert_eq!(payload, wanted, "wanted {operation:?} {number} {text}");
            return Ok(());
        }
    }
}

#[test]
fn groups_and_the_public_main_character_change_when_the_server_agrees() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut played = opened(size, 1)?;
            // The first change meets the rate limit and changes nothing on the window.
            press(&mut played.client, "Share publicly")?;
            sent(&mut played, Operation::FriendDisclosure, 1, "", &[1, 2, 3])?;
            reads(&mut played.client, "You are exhausted. Wait 3 s")?;
            reads(&mut played.client, EVERY_GROUP)?;
            press(&mut played.client, "Share publicly")?;
            sent(&mut played, Operation::FriendDisclosure, 1, "", &[1, 2, 3])?;
            reads(&mut played.client, "Main character shown to: everyone")?;

            // The check of the second group goes out.
            choose(&mut played.client, "friends.share.2")?;
            press(&mut played.client, "Share with groups")?;
            sent(&mut played, Operation::FriendDisclosure, 0, "", &[1, 3])?;
            reads(
                &mut played.client,
                "Main character shown to: Close Friends, Contacts",
            )?;

            // An invitation is no friendship yet, so it has no group to change.
            pick(&mut played.client, "Bob")?;
            choose(&mut played.client, "friends.group.3")?;
            press(&mut played.client, "Set friend group")?;
            sent(&mut played, Operation::FriendGroup, 4, "", &[3])?;
            reads(&mut played.client, "This player is not in your list.")?;
            row_reads(&mut played.client, "Carol", &["Friend\nFriends"])?;
            pick(&mut played.client, "Carol")?;
            choose(&mut played.client, "friends.group.1")?;
            press(&mut played.client, "Set friend group")?;
            sent(&mut played, Operation::FriendGroup, 5, "", &[1])?;
            row_reads(&mut played.client, "Carol", &["Friend\nClose Friends"])?;
        }
        Ok(())
    })
}

#[test]
fn a_block_names_the_typed_character_and_takes_its_invitation_away() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut played = opened(size, 0)?;
            fill(&mut played.client, 0, "Bbo")?;
            press(&mut played.client, "Block invitations")?;
            sent(&mut played, Operation::FriendInvitationBlock, 1, "Bbo", &[])?;
            reads(
                &mut played.client,
                "A player with this name does not exist.",
            )?;
            row_reads(&mut played.client, "Bob", &["Invites you"])?;

            fill(&mut played.client, 0, "Bob")?;
            press(&mut played.client, "Block invitations")?;
            sent(&mut played, Operation::FriendInvitationBlock, 1, "Bob", &[])?;
            played.client.wait("Bob gone from the window", |app| {
                window(app).is_some() && row(app, "Bob").is_none()
            })?;
            press(&mut played.client, "Unblock invitations")?;
            sent(&mut played, Operation::FriendInvitationBlock, 0, "Bob", &[])?;

            press(&mut played.client, "Find public main")?;
            sent(&mut played, Operation::FriendPublicMain, 0, "Bob", &[])?;
            reads(&mut played.client, "No public main character")?;
            fill(&mut played.client, 0, "Carol")?;
            press(&mut played.client, "Find public main")?;
            sent(&mut played, Operation::FriendPublicMain, 0, "Carol", &[])?;
            reads(&mut played.client, "Public main character: Carol the Main")?;
        }
        Ok(())
    })
}
