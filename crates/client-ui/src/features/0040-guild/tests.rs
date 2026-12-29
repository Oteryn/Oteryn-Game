use super::*;
use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent};

#[test]
fn guild_entry_requires_ctrl_g_pressed_without_repeat()
-> Result<(), oteryn_input_actions::InputError> {
    let key = KeyCode::new(10)?;
    let event = |state, modifiers, repeat| NormalizedInputEvent::Key {
        code: key,
        state,
        modifiers,
        repeat,
    };
    let ctrl = Modifiers::one(Modifier::Control);
    assert!(open_key(&[event(ButtonState::Pressed, ctrl, false)]));
    for input in [
        event(ButtonState::Released, ctrl, false),
        event(ButtonState::Pressed, ctrl, true),
        event(ButtonState::Pressed, Modifiers::NONE, false),
    ] {
        assert!(!open_key(&[input]));
    }
    Ok(())
}

#[test]
fn no_next_page_does_not_repeat_the_first_page() {
    let mut panel = GuildPanel {
        selected: true,
        own: Some(guild::GuildSummary {
            guild: [1; 16],
            name: "Knights".into(),
            state: 1,
            revision: 3,
            own_rank: 0,
            title: String::new(),
            message: String::new(),
            ranks: vec!["Leader".into()],
        }),
        ..Default::default()
    };
    assert_eq!(request(&mut panel, Intent::MoreRoster), None);
    panel.roster.push(guild::GuildMember {
        channel: None,
        character: [2; 16],
        name: "Alice".into(),
        level: 2,
        title: String::new(),
    });
    apply_result(
        &mut panel,
        &GuildReply::Query {
            status: oteryn_client_runtime::guild::CommandStatus::Accepted,
            result: Some(guild::GuildQueryResult::Own(None)),
        },
    );
    assert!(panel.roster.is_empty());
    assert!(!panel_text(&panel).contains("Alice"));
}

#[test]
fn own_guild_rank_name_resolves_by_one_based_level() -> Result<(), Box<dyn std::error::Error>> {
    let mut panel = GuildPanel {
        selected: true,
        ..Default::default()
    };
    let mut guild_id = [1; 16];
    guild_id[6] = 0x70;
    guild_id[8] = 0x80;
    let mut displayed = Vec::new();
    for own_rank in [1, 3] {
        assert_eq!(
            request(&mut panel, Intent::RefreshOwn),
            Some(GuildCommand::Query(guild::GuildQuery::Own))
        );
        let bytes = guild::encode_guild_query_result(&guild::GuildQueryResult::Own(Some(
            guild::GuildSummary {
                guild: guild_id,
                name: "Knights".into(),
                state: 1,
                revision: 3,
                own_rank,
                title: String::new(),
                message: String::new(),
                ranks: vec!["Leader".into(), "Vice Leader".into(), "Member".into()],
            },
        )))
        .map_err(|error| format!("{error:?}"))?;
        apply_result(
            &mut panel,
            &GuildReply::Query {
                status: oteryn_client_runtime::guild::CommandStatus::Accepted,
                result: Some(
                    guild::decode_guild_query_result(&bytes)
                        .map_err(|error| format!("{error:?}"))?,
                ),
            },
        );
        displayed.push(
            panel_text(&panel)
                .lines()
                .find_map(|line| line.strip_prefix("Rank: "))
                .ok_or("guild rank missing from panel")?
                .to_owned(),
        );
    }
    assert_eq!(displayed, ["Leader", "Member"]);
    Ok(())
}

#[test]
fn guild_semantic_refusals_show_the_server_reason() {
    use oteryn_client_runtime::guild::CommandStatus;

    for (code, reason) in [
        (2, "You cannot perform this guild action"),
        (3, "You are already in a guild"),
        (4, "The guild is full"),
        (5, "You have not been invited to this guild"),
        (6, "The guild has reached its invitation limit"),
        (7, "The guild is disbanding"),
        (8, "The guild deadline has passed"),
        (9, "That guild name is already taken"),
        (10, "This account already holds a guild position"),
        (11, "Premium Time is required for this guild action"),
        (
            12,
            "Characters on the starter island cannot hold this guild position",
        ),
        (13, "The guild has changed. Refresh and try again"),
        (14, "Enter a valid guild name"),
    ] {
        let mut panel = GuildPanel {
            selected: true,
            ..GuildPanel::default()
        };
        assert!(request(&mut panel, Intent::Found("Knights".into())).is_some());
        apply_result(
            &mut panel,
            &GuildReply::Intent {
                status: CommandStatus::Accepted,
                result: Some(guild::GuildIntentResult {
                    code,
                    guild: [1; 16],
                    revision: None,
                }),
            },
        );
        assert!(!panel.pending);
        assert!(
            panel_text(&panel).ends_with(reason),
            "code {code}: {:?}",
            panel.feedback
        );
    }
}

fn own_guild(by_name: bool) -> GuildPanel {
    GuildPanel {
        selected: true,
        by_name,
        own: Some(guild::GuildSummary {
            guild: [1; 16],
            name: "Knights".into(),
            state: 1,
            revision: 3,
            own_rank: 1,
            title: String::new(),
            message: String::new(),
            ranks: vec!["Leader".into()],
        }),
        ..GuildPanel::default()
    }
}

#[test]
fn an_action_by_name_that_cannot_be_sent_says_why() {
    let long = "a".repeat(30);
    let mut outsider = own_guild(true);
    outsider.own = None;
    for (panel, name, reason) in [
        (
            own_guild(false),
            "Bryn",
            "This guild action is unavailable in this session",
        ),
        (outsider, "Bryn", "You are not in a guild"),
        (own_guild(true), "  ", "Enter a valid character name"),
        (own_guild(true), "Br\nyn", "Enter a valid character name"),
        (
            own_guild(true),
            long.as_str(),
            "Enter a valid character name",
        ),
    ] {
        for intent in [
            Intent::RevokeInvite(name.into()),
            Intent::InviteGuest(name.into()),
            Intent::ExcludeGuest(name.into()),
        ] {
            let mut panel = panel.clone();
            assert_eq!(request(&mut panel, intent), None);
            assert!(!panel.pending);
            assert_eq!(panel.feedback.as_deref(), Some(reason));
        }
    }
    let longest = "a".repeat(29);
    assert_eq!(
        request(&mut own_guild(true), Intent::InviteGuest(longest.clone())),
        Some(GuildCommand::GuestEdit {
            name: longest,
            invite: true,
        })
    );
}

#[test]
fn a_missing_invitation_is_explained_for_the_named_character_only() {
    let refused = GuildReply::Intent {
        status: oteryn_client_runtime::guild::CommandStatus::Accepted,
        result: Some(guild::GuildIntentResult {
            code: 5,
            guild: [1; 16],
            revision: None,
        }),
    };
    let mut panel = own_guild(true);
    for (intent, reason) in [
        (
            Intent::RevokeInvite("Bryn".into()),
            "That character has no open invitation to your guild",
        ),
        (
            Intent::Join([2; 16]),
            "You have not been invited to this guild",
        ),
    ] {
        assert!(request(&mut panel, intent).is_some());
        apply_result(&mut panel, &refused);
        assert!(!panel.pending);
        assert_eq!(panel.feedback.as_deref(), Some(reason));
    }
}

#[test]
fn a_guest_change_shows_the_server_answer() {
    use oteryn_client_runtime::guild::ChatDisposition;
    let mut panel = own_guild(true);
    for (disposition, shown) in [
        (ChatDisposition::Ok, "Guild action accepted"),
        (
            ChatDisposition::NotAllowed,
            "The guild chat guests did not change. Check your guild rank, the name and whether that player is online.",
        ),
        (ChatDisposition::ChatUnavailable, "Chat is unavailable"),
        (
            ChatDisposition::Muted,
            "Guild request refused by the server",
        ),
    ] {
        assert!(request(&mut panel, Intent::InviteGuest("Bryn".into())).is_some());
        apply_result(&mut panel, &GuildReply::GuestEdit(disposition));
        assert!(!panel.pending);
        assert_eq!(panel.feedback.as_deref(), Some(shown));
    }
}

/// The codec refuses these values, and its error ends the player's session.
#[test]
fn a_value_no_guild_request_can_carry_is_refused_with_a_reason() {
    let mut panel = own_guild(true);
    let rank = |level| Intent::SetRank {
        character: [2; 16],
        level,
    };
    for (intent, reason) in [
        (Intent::Found("a".repeat(30)), "Enter a valid guild name"),
        (Intent::Found("a\0b".into()), "Enter a valid guild name"),
        (
            Intent::Invite("a".repeat(30)),
            "Enter a valid character name",
        ),
        (rank(0), "Enter a member row and a rank level"),
        (rank(21), "Enter a member row and a rank level"),
    ] {
        assert!(request(&mut panel, intent.clone()).is_none(), "{intent:?}");
        assert!(!panel.pending, "{intent:?}");
        assert!(panel_text(&panel).ends_with(reason), "{intent:?}");
    }
    for intent in [Intent::Found("a".repeat(29)), rank(1), rank(20)] {
        assert!(request(&mut panel, intent.clone()).is_some(), "{intent:?}");
        panel.pending = false;
    }
}
