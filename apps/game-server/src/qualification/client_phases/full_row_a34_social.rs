//! A34 part 2. What the other players get when one of them acts: trade, party,
//! private channel, guild and house, each with a third player who looks on.
use super::setup::{Trio, bank_do, guest_list, guild_do, guild_ok, own_guild, trio};
use super::*;
use full_row_a07::party_command;
use full_row_g01::HOUSE;
use oteryn_dev_client::{
    ChatDisposition, ChatIntent, ChatLine, ChatSpeechMode, SessionEvent,
    client_runtime::house::{self as client_house, Action},
};
use oteryn_protocol_oteryn::{
    character_info::CAPABILITY_CHARACTER_INFO_REFUSAL_V1,
    chat::{
        guild_guest::{CAPABILITY_CHAT_GUILD_GUEST_V1, GUILD_GUEST_RANK},
        line_extended::{CAPABILITY_CHAT_PRIVATE_ECHO_V1, ChannelNoticeKind},
        private_channel::PrivateChannelIntent as Room,
    },
    guild::{CAPABILITY_GUILD_BY_NAME_V1, GuildIntent},
    guild_bank::GuildBankAction,
    house::HouseDisposition,
    party::{CAPABILITY_PARTY_MEMBERSHIP_NOTICES_V1, PartyMembershipChange, PartyResult},
};

const CLOSED: &str = "Trade cancelled.";

pub(super) async fn run(steps: &mut Steps, clients: &SeamClients<'_>) {
    Box::pin(town(steps, clients)).await;
    Box::pin(house(steps, clients)).await;
}

/// A session that is told about party and channel changes of others.
async fn chatter(clients: &SeamClients<'_>, slot: usize, p: TilePos) -> TestResult<Client> {
    prep::place_released_character(clients, slot, ROW, p, "stand beside the other players").await?;
    let wanted = world_join_capabilities(
        &[
            CAPABILITY_CHAT_PRIVATE_ECHO_V1,
            CAPABILITY_CHARACTER_INFO_REFUSAL_V1,
            CAPABILITY_PARTY_MEMBERSHIP_NOTICES_V1,
            CAPABILITY_CHAT_GUILD_GUEST_V1,
            CAPABILITY_GUILD_BY_NAME_V1,
        ],
        &[],
    );
    connect_character_with_capabilities(clients, 0x40 + u8::try_from(slot)?, slot, &wanted).await
}

async fn town(steps: &mut Steps, clients: &SeamClients<'_>) {
    const ALL: [&str; 11] = [
        "trade-item-moved",
        "trade-two-partners",
        "trade-hidden",
        "party-notices",
        "party-refusals",
        "party-revoke",
        "channel-notices",
        "guild-guest-speaks",
        "guild-disband",
        "leader-logs-out",
        "trade-partner-lost",
    ];
    prep::declare_seeded(
        ROW,
        "three level 100 knights in the town, a shovel and 20 mushrooms",
        "two players who act and a third who looks on",
    );
    let ready = steps
        .check("social-players", 260, async {
            let world = full_e2ef7::qualification_world(clients)?;
            let (accounts, characters) = trio(
                clients,
                [
                    "NODE_BOOT_P01_ACCOUNT",
                    "NODE_BOOT_P02_ACCOUNT",
                    "NODE_BOOT_P07_ACCOUNT",
                ],
            )
            .await?;
            let scope = &SeamClients {
                accounts: &accounts,
                characters: &characters,
                ..*clients
            };
            for slot in 0..3 {
                prep::prepare_build(scope, slot, 100, "knight").await?;
            }
            kit(scope, 0, &[(SHOVEL, 1)]).await?;
            kit(scope, 1, &[(MUSHROOM, 20)]).await?;
            let centre = square(world, prep::home_temple(scope, 0, world).await?, true)?;
            let at = [beside(centre, -1)?, centre, beside(centre, 1)?];
            let mut a = chatter(scope, 0, at[0]).await?;
            let mut b = keep_alive(&mut a, chatter(scope, 1, at[1])).await?;
            let c = keep_alive(&mut a, keep_alive(&mut b, chatter(scope, 2, at[2]))).await?;
            Ok((Trio { a, b, c }, at, accounts, characters))
        })
        .await;
    let Some((mut all, at, accounts, characters)) = ready else {
        steps.blocked(&ALL, "social-players");
        return;
    };
    let scope = &SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    steps
        .check("trade-item-moved", 40, trade_moved(&mut all, at[0]))
        .await;
    steps
        .check("trade-two-partners", 30, trade_twice(&mut all))
        .await;
    // Both trades above ran beside the third player.
    steps
        .check("trade-hidden", 20, trade_hidden(&mut all))
        .await;
    steps
        .check("party-notices", 40, party_notices(&mut all))
        .await;
    steps
        .check("party-refusals", 30, party_refusals(&mut all))
        .await;
    steps
        .check("party-revoke", 30, party_revoke(&mut all))
        .await;
    let channel = steps
        .check("channel-notices", 50, channel_notices(&mut all))
        .await;
    let guild = steps
        .check("guild-guest-speaks", 50, guild_guest(&mut all))
        .await;
    match guild {
        Some(guild) => {
            steps
                .check("guild-disband", 30, guild_disband(&mut all, guild))
                .await;
        }
        None => steps.blocked(&["guild-disband"], "guild-guest-speaks"),
    }
    let channel = channel.unwrap_or(0);
    steps
        .check("leader-logs-out", 60, leader_out(&mut all, channel))
        .await;
    steps
        .check("trade-partner-lost", 180, partner_lost(all, scope, at))
        .await;
}

async fn offer(from: &mut Client, to: &Client, id: u32) -> TestResult<ResultCode> {
    let partner = own_actor(to)?;
    let item = handle(from, id)?.get();
    trade_command(from, trade::Intent::Offer { partner, item }).await
}

/// game.cpp:5594-5632 internalCloseTrade: both windows close with one text.
async fn both_closed(a: &mut Client, b: &mut Client, what: &str) -> TestResult {
    let seen = (trade_phase(a, 4).await?, trade_phase(b, 4).await?);
    require(
        seen.0.message == CLOSED && seen.1.message == CLOSED,
        (
            what,
            "expected \"Trade cancelled.\" at both",
            seen.0.message,
            seen.1.message,
        ),
    )
}

/// player.cpp:2997 checkTradeState: the offered item leaves its place.
async fn trade_moved(all: &mut Trio, at: TilePos) -> TestResult {
    let before = (carried(&all.a)?, carried(&all.b)?);
    let sent = offer(&mut all.a, &all.b, SHOVEL).await?;
    require(
        sent == ResultCode::Offered,
        ("offer expected Offered", sent),
    )?;
    trade_phase(&mut all.b, 1).await?;
    let thing = handle(&all.a, SHOVEL)?;
    let moved = full_row_e09::post(&mut all.a, thing, at).await?;
    require(
        moved == ItemMoveOutcome::Moved,
        ("drop of an offered shovel expected Moved", moved),
    )?;
    both_closed(&mut all.a, &mut all.b, "moved item").await?;
    await_carried(
        &mut all.a,
        "trade-moved-owner",
        &changed(&before.0, &[(SHOVEL, -1)])?,
    )
    .await?;
    await_carried(&mut all.b, "trade-moved-partner", &before.1).await?;
    see_floor(&mut all.c, at, SHOVEL, 1).await?;
    let source = see_floor(&mut all.a, at, SHOVEL, 1).await?;
    let back = take(&mut all.a, source, None).await?;
    require(
        back.outcome == ItemMoveOutcome::Moved,
        ("shovel pick up expected Moved", back),
    )?;
    await_carried(&mut all.a, "trade-moved-back", &before.0).await
}

/// game.cpp:5313-5325: one item, two partners.
async fn trade_twice(all: &mut Trio) -> TestResult {
    let sent = offer(&mut all.a, &all.b, SHOVEL).await?;
    require(
        sent == ResultCode::Offered,
        ("offer expected Offered", sent),
    )?;
    trade_phase(&mut all.b, 1).await?;
    let second = offer(&mut all.a, &all.c, SHOVEL).await?;
    let open = all
        .b
        .session_mut()
        .player_trade_state()
        .map(|state| state.phase);
    let cancelled = trade_command(&mut all.a, trade::Intent::Cancel).await?;
    both_closed(&mut all.a, &mut all.b, "cancel").await?;
    require(
        second != ResultCode::Offered
            && second.message() == "This item is already being traded."
            && open == Some(1)
            && cancelled == ResultCode::Cancelled,
        (
            "second offer expected \"This item is already being traded.\" and the first open",
            second,
            second.message(),
            open,
            cancelled,
        ),
    )
}

async fn trade_hidden(all: &mut Trio) -> TestResult {
    let (sent, name) = (offer(&mut all.a, &all.b, SHOVEL).await?, own_name(&all.a)?);
    require(
        sent == ResultCode::Offered,
        ("offer expected Offered", sent),
    )?;
    trade_phase(&mut all.b, 1).await?;
    let mut seen = Seen::start(&mut all.c);
    seen.watch(&mut all.c, Duration::from_secs(1)).await?;
    let window = all.c.session_mut().player_trade_state();
    trade_command(&mut all.a, trade::Intent::Cancel).await?;
    both_closed(&mut all.a, &mut all.b, "cancel").await?;
    require(
        window
            .as_ref()
            .is_none_or(|s| s.phase == 4 && s.partner.is_none())
            && seen.texts.iter().all(|(_, text)| !text.contains(&name)),
        ("third player expected no trade", window, seen),
    )
}

async fn roster(c: &mut Client) -> TestResult<PartyResult> {
    party_command(c, None, PartyDisposition::Ok).await
}

async fn invite(from: &mut Client, to: &Client) -> TestResult {
    let who = own_actor(to)?;
    party_command(from, Some(PartyIntent::Invite(who)), PartyDisposition::Ok).await?;
    Ok(())
}

async fn join(c: &mut Client, leader: &str) -> TestResult {
    let handle = roster(c)
        .await?
        .invitations
        .into_iter()
        .find(|entry| entry.name == leader)
        .ok_or_else(|| format!("expected an invitation of {leader}, none shown"))?
        .handle;
    party_command(c, Some(PartyIntent::Accept(handle)), PartyDisposition::Ok).await?;
    Ok(())
}

/// The handle under which this player's own roster lists `name`.
async fn member(c: &mut Client, name: &str) -> TestResult<u64> {
    let view = roster(c).await?;
    view.members
        .iter()
        .find(|m| m.name == name)
        .map(|m| m.handle)
        .ok_or_else(|| format!("expected {name} in the roster, saw {:?}", view.members).into())
}

/// The notice behind "X has joined the party." and its siblings (party.cpp:75-420).
async fn told(c: &mut Client, who: Option<u64>, change: PartyMembershipChange) -> TestResult {
    let mut other = Vec::new();
    prep::await_state(c, "the party notice", |_, events| {
        for event in events {
            if let SessionEvent::PartyMembershipNotice(delta) = event {
                if delta.value.change == change
                    && who.is_none_or(|handle| handle == delta.value.member_handle)
                {
                    return Some(());
                }
                other.push(delta.value);
            }
        }
        None
    })
    .await
    .map_err(|e| format!("expected {change:?} of {who:?}, saw {other:?}: {e}").into())
}

fn listed(view: &PartyResult, names: &[&str], leader: &str) -> bool {
    view.members.len() == names.len()
        && view
            .members
            .iter()
            .all(|m| names.contains(&m.name.as_str()) && m.leader == (m.name == leader))
}

async fn full_party(all: &mut Trio) -> TestResult<[String; 3]> {
    let names = [own_name(&all.a)?, own_name(&all.b)?, own_name(&all.c)?];
    invite(&mut all.a, &all.b).await?;
    join(&mut all.b, &names[0]).await?;
    invite(&mut all.a, &all.c).await?;
    Ok(names)
}

/// The third player joins and leaves; the leader and the other member are told.
async fn party_notices(all: &mut Trio) -> TestResult {
    drop(all.c.take_events());
    let names = full_party(all).await?;
    let invited = told(&mut all.c, None, PartyMembershipChange::Invited).await;
    drop((all.a.take_events(), all.b.take_events()));
    join(&mut all.c, &names[0]).await?;
    for c in [&mut all.a, &mut all.b] {
        let who = member(c, &names[2]).await?;
        told(c, Some(who), PartyMembershipChange::Joined).await?;
    }
    let expected = [names[0].as_str(), names[1].as_str(), names[2].as_str()];
    for c in [&mut all.a, &mut all.b, &mut all.c] {
        let view = roster(c).await?;
        require(
            listed(&view, &expected, &names[0]),
            ("roster expected", expected, view.members),
        )?;
    }
    let who = (
        member(&mut all.a, &names[2]).await?,
        member(&mut all.b, &names[2]).await?,
    );
    drop((all.a.take_events(), all.b.take_events()));
    party_command(&mut all.c, Some(PartyIntent::Leave), PartyDisposition::Ok).await?;
    told(&mut all.a, Some(who.0), PartyMembershipChange::Left).await?;
    told(&mut all.b, Some(who.1), PartyMembershipChange::Left).await?;
    for c in [&mut all.a, &mut all.b] {
        let view = roster(c).await?;
        require(
            listed(&view, &expected[..2], &names[0]),
            (
                "roster expected after leaving",
                &expected[..2],
                view.members,
            ),
        )?;
    }
    let view = roster(&mut all.c).await?;
    require(
        view.members.is_empty(),
        ("left player expected no party", view.members),
    )?;
    invited
}

/// game.cpp:9326-9391. The party of the first two players stands.
async fn party_refusals(all: &mut Trio) -> TestResult {
    let (b, c) = (own_actor(&all.b)?, own_actor(&all.c)?);
    let names = (own_name(&all.a)?, own_name(&all.b)?);
    // "X is already in a party."
    party_command(
        &mut all.a,
        Some(PartyIntent::Invite(b)),
        PartyDisposition::AlreadyInParty,
    )
    .await?;
    // Only the leader may invite (game.cpp:9339).
    party_command(
        &mut all.b,
        Some(PartyIntent::Invite(c)),
        PartyDisposition::NotLeader,
    )
    .await?;
    let leader = member(&mut all.b, &names.0).await?;
    party_command(
        &mut all.b,
        Some(PartyIntent::Kick(leader)),
        PartyDisposition::NotLeader,
    )
    .await?;
    party_command(
        &mut all.c,
        Some(PartyIntent::Leave),
        PartyDisposition::NotMember,
    )
    .await?;
    let view = roster(&mut all.a).await?;
    let third = roster(&mut all.c).await?;
    require(
        listed(&view, &[&names.0, &names.1], &names.0)
            && third.members.is_empty()
            && third.invitations.is_empty(),
        ("refusals expected no change", view, third),
    )
}

/// party.cpp:330-352: a revoked invitation is gone at the invited player.
async fn party_revoke(all: &mut Trio) -> TestResult {
    let (leader, who) = (own_name(&all.a)?, own_actor(&all.c)?);
    invite(&mut all.a, &all.c).await?;
    let handle = roster(&mut all.c)
        .await?
        .invitations
        .iter()
        .find(|entry| entry.name == leader)
        .map(|entry| entry.handle)
        .ok_or("expected the invitation before the revoke, none")?;
    party_command(
        &mut all.a,
        Some(PartyIntent::Revoke(who)),
        PartyDisposition::Ok,
    )
    .await?;
    let view = roster(&mut all.c).await?;
    require(
        view.invitations.is_empty(),
        ("revoked invitation expected gone", view.invitations),
    )?;
    party_command(
        &mut all.c,
        Some(PartyIntent::Accept(handle)),
        PartyDisposition::NotInvited,
    )
    .await?;
    Ok(())
}

async fn room(c: &mut Client, intent: Room, expected: ChatDisposition) -> TestResult {
    let shown = format!("{intent:?}");
    let reply = c.chat(&ChatIntent::PrivateChannel(intent)).await?;
    require(
        reply.disposition == expected,
        (shown, "expected", expected, reply),
    )
}

async fn channel_told(
    c: &mut Client,
    channel: u16,
    kind: ChannelNoticeKind,
    name: &str,
) -> TestResult {
    let mut other = Vec::new();
    prep::await_state(c, "the channel notice", |_, events| {
        for event in events {
            if let SessionEvent::ChatNotice(delta) = event {
                let n = delta.value;
                if n.channel_id == channel && n.kind == kind && n.name == name {
                    return Some(());
                }
                other.push(n);
            }
        }
        None
    })
    .await
    .map_err(|e| format!("expected {kind:?} of {name} in {channel}, saw {other:?}: {e}").into())
}

/// chat.cpp:60-92,140-172: every other user of the channel reads the change.
async fn channel_notices(all: &mut Trio) -> TestResult<u16> {
    use ChatDisposition::{Ok as Done, RoomNotOpen};
    let names = (own_name(&all.b)?, own_name(&all.c)?);
    drop(all.a.take_events());
    room(&mut all.a, Room::Create, Done).await?;
    let channel_id = prep::await_state(&mut all.a, "the own channel", |_, events| {
        events.into_iter().find_map(|event| match event {
            SessionEvent::ChatChannelList(delta) => delta.value.own_channel,
            _ => None,
        })
    })
    .await?;
    for name in [names.0.clone(), names.1.clone()] {
        room(&mut all.a, Room::Invite { name }, Done).await?;
    }
    drop(all.a.take_events());
    room(&mut all.b, Room::Join { channel_id }, Done).await?;
    channel_told(&mut all.a, channel_id, ChannelNoticeKind::Joined, &names.0).await?;
    drop(all.b.take_events());
    room(&mut all.c, Room::Join { channel_id }, Done).await?;
    channel_told(&mut all.a, channel_id, ChannelNoticeKind::Joined, &names.1).await?;
    channel_told(&mut all.b, channel_id, ChannelNoticeKind::Joined, &names.1).await?;
    let text = "A34 three in a channel";
    room(
        &mut all.c,
        Room::Say {
            channel_id,
            text: text.to_owned(),
        },
        Done,
    )
    .await?;
    for c in [&mut all.a, &mut all.b] {
        prep::await_state(c, "the channel line", |c, _| {
            c.chat_log()?
                .lines()
                .any(|line| {
                    matches!(line, ChatLine::PrivateChannel(line)
                        if line.channel_id == channel_id
                            && line.speaker_name == names.1
                            && line.text == text)
                })
                .then_some(())
        })
        .await?;
    }
    room(&mut all.c, Room::Leave { channel_id }, Done).await?;
    channel_told(&mut all.a, channel_id, ChannelNoticeKind::Left, &names.1).await?;
    channel_told(&mut all.b, channel_id, ChannelNoticeKind::Left, &names.1).await?;
    room(&mut all.c, Room::Join { channel_id }, Done).await?;
    drop((all.a.take_events(), all.b.take_events()));
    room(
        &mut all.a,
        Room::Exclude {
            name: names.1.clone(),
        },
        Done,
    )
    .await?;
    channel_told(
        &mut all.b,
        channel_id,
        ChannelNoticeKind::Excluded,
        &names.1,
    )
    .await?;
    room(
        &mut all.c,
        Room::Say {
            channel_id,
            text: "A34 after the exclusion".to_owned(),
        },
        RoomNotOpen,
    )
    .await?;
    Ok(channel_id)
}

/// A guest has no rank in the guild (chat/guild_guest.rs GUILD_GUEST_RANK).
async fn guild_guest(all: &mut Trio) -> TestResult<[u8; 16]> {
    const TEXT: &str = "A34 a guest greets the guild";
    let names = (own_name(&all.b)?, own_name(&all.c)?);
    let made = guild_do(
        &mut all.a,
        &GuildIntent::Found {
            name: "Guest Hearers".to_owned(),
        },
    )
    .await?;
    require(made.code == 1, ("guild founding expected code 1", &made))?;
    let guild = made.guild;
    guild_ok(
        &mut all.a,
        &GuildIntent::Invite {
            guild,
            name: names.0,
        },
    )
    .await?;
    guild_ok(&mut all.b, &GuildIntent::Join { guild }).await?;
    let asked = all.a.session_mut().guild_guest_edit(&names.1, true).await?;
    require(
        asked.disposition == ChatDisposition::Ok,
        ("guest invitation expected Ok", asked),
    )?;
    let said = all.c.session_mut().guild_guest_say(guild, TEXT).await?;
    require(
        said.disposition == ChatDisposition::Ok,
        ("guest line expected Ok", said),
    )?;
    for c in [&mut all.a, &mut all.b] {
        prep::await_state(c, "the guest's line at a member", |c, _| {
            c.chat_log()?
                .lines()
                .any(|line| {
                    matches!(line, ChatLine::Guild(line)
                        if line.guild_id == guild
                            && line.rank == GUILD_GUEST_RANK
                            && line.speaker_name == names.1
                            && line.text == TEXT)
                })
                .then_some(())
        })
        .await?;
    }
    let gone = all
        .a
        .session_mut()
        .guild_guest_edit(&names.1, false)
        .await?;
    let after = all
        .c
        .session_mut()
        .guild_guest_say(guild, "A34 after the exclusion")
        .await?;
    require(
        gone.disposition == ChatDisposition::Ok && after.disposition != ChatDisposition::Ok,
        ("excluded guest expected a refusal", gone, after),
    )?;
    Ok(guild)
}

/// The leader disbands; the member online has no guild and no channel left.
async fn guild_disband(all: &mut Trio, guild: [u8; 16]) -> TestResult {
    let gone = bank_do(
        &mut all.a,
        guild,
        GuildBankAction::Disband("Guest Hearers".to_owned()),
    )
    .await?;
    require(gone.code == 1, ("disband expected code 1", gone))?;
    all.rest(SETTLE).await?;
    let left = own_guild(&mut all.b).await?;
    let said = all
        .b
        .chat(&ChatIntent::Guild {
            text: "A34 no guild left".to_owned(),
        })
        .await?;
    require(
        left.is_none() && said.disposition != ChatDisposition::Ok,
        ("member expected no guild and no channel", left, said),
    )
}

/// player.cpp:11619-11640: the leader's logout passes the party on and closes
/// his own channel. Leaving a party of two disbands it (party.cpp:160).
async fn leader_out(all: &mut Trio, channel_id: u16) -> TestResult {
    let names = [own_name(&all.a)?, own_name(&all.b)?, own_name(&all.c)?];
    invite(&mut all.a, &all.c).await?;
    join(&mut all.c, &names[0]).await?;
    let who = (
        member(&mut all.b, &names[0]).await?,
        member(&mut all.c, &names[0]).await?,
    );
    drop((all.b.take_events(), all.c.take_events()));
    harness_support::seed_logout(&mut all.a).await?;
    told(&mut all.b, Some(who.0), PartyMembershipChange::Left).await?;
    told(&mut all.c, Some(who.1), PartyMembershipChange::Left).await?;
    for c in [&mut all.b, &mut all.c] {
        let view = roster(c).await?;
        require(
            listed(&view, &[&names[1], &names[2]], &names[1]),
            ("the first member expected to lead", view.members),
        )?;
    }
    let closed = room(
        &mut all.b,
        Room::Say {
            channel_id,
            text: "A34 without the owner".to_owned(),
        },
        ChatDisposition::RoomNotOpen,
    )
    .await;
    party_command(&mut all.c, Some(PartyIntent::Leave), PartyDisposition::Ok).await?;
    told(&mut all.b, None, PartyMembershipChange::Disbanded).await?;
    let view = roster(&mut all.b).await?;
    require(
        view.members.is_empty(),
        ("last member expected no party", view.members),
    )?;
    closed
}

/// player.cpp:11637 closes the trade when the partner leaves the game, by a
/// logout or a lost connection. Both keep their goods.
async fn partner_lost(all: Trio, scope: &SeamClients<'_>, at: [TilePos; 3]) -> TestResult {
    let Trio { a, mut b, mut c } = all;
    drop(a);
    let mut a = keep_alive(&mut b, keep_alive(&mut c, chatter(scope, 0, at[0]))).await?;
    let before = (carried(&a)?, carried(&b)?);
    let sent = offer(&mut a, &b, SHOVEL).await?;
    require(
        sent == ResultCode::Offered,
        ("offer expected Offered", sent),
    )?;
    trade_phase(&mut b, 1).await?;
    harness_support::seed_logout(&mut b).await?;
    drop(b);
    let after_logout = trade_phase(&mut a, 4).await?;
    let mut b = keep_alive(&mut a, keep_alive(&mut c, chatter(scope, 1, at[1]))).await?;
    let sent = offer(&mut a, &b, SHOVEL).await?;
    require(
        sent == ResultCode::Offered,
        ("second offer expected Offered", sent),
    )?;
    trade_phase(&mut b, 1).await?;
    drop(b);
    let after_loss = trade_phase(&mut a, 4).await;
    let mut b = keep_alive(&mut a, keep_alive(&mut c, chatter(scope, 1, at[1]))).await?;
    let now = (carried(&a)?, carried(&b)?);
    let window = b.session_mut().player_trade_state();
    let out = Trio { a, b, c }.leave().await;
    require(
        after_logout.message == CLOSED && now == before,
        (
            "partner logout expected \"Trade cancelled.\" and equal bags",
            after_logout.message,
            before,
            now,
        ),
    )?;
    let after_loss = after_loss?;
    require(
        after_loss.message == CLOSED && window.as_ref().is_none_or(|s| s.phase == 4),
        (
            "lost partner expected \"Trade cancelled.\" and no trade on return",
            after_loss.message,
            window,
        ),
    )?;
    out
}

struct Home {
    owner: Client,
    guest: Client,
    owner_at: TilePos,
}

/// The tile outside the door of Upper Swamp Lane 4.
const ENTRY: TilePos = TilePos {
    x: 32360,
    y: 32252,
    floor: -7,
};

async fn house(steps: &mut Steps, clients: &SeamClients<'_>) {
    const ALL: [&str; 5] = [
        "guest-takes-item",
        "kick-by-spell",
        "kick-by-command",
        "leave-by-spell",
        "owner-logs-out",
    ];
    prep::declare_seeded(
        ROW,
        "Upper Swamp Lane 4 ownership and a shovel",
        "an invited guest and the owner inside one house",
    );
    let ready = steps
        .check("house-players", 260, async {
            let (accounts, characters) = prep::dedicated_slots(
                clients,
                &[
                    (0, "NODE_BOOT_C19B_PALADIN_ACCOUNT"),
                    (1, "NODE_BOOT_G23_ACCOUNT"),
                ],
            )
            .await?;
            let scope = &SeamClients {
                accounts: &accounts,
                characters: &characters,
                ..*clients
            };
            for (slot, profile) in [(0, "paladin"), (1, "g23")] {
                prep::prepare_build(scope, slot, 100, profile).await?;
            }
            kit(scope, 0, &[(SHOVEL, 1)]).await?;
            full_row_g01::prepare_owned_house(scope).await?;
            full_row_g07::assign_fixture_scope(scope).await?;
            let mut owner = login(scope, 0, ENTRY).await?;
            guest_list(&mut owner, scope.world, vec![characters[1]]).await?;
            full_row_g07::enter_house(&mut owner, scope).await?;
            let world = full_e2ef7::qualification_world(clients)?;
            let inner = inside_tile(&owner, world)?;
            let from = here(&owner)?;
            let path = route(world, from, |p| p == inner)
                .ok_or_else(|| format!("no way from {from:?} to {inner:?} in the house"))?;
            walk(&mut owner, world, &path).await?;
            let guest = keep_alive(&mut owner, async {
                let mut guest = login(scope, 1, ENTRY).await?;
                full_row_g07::enter_house(&mut guest, scope).await?;
                Ok(guest)
            })
            .await?;
            let home = Home {
                owner,
                guest,
                owner_at: inner,
            };
            Ok((home, accounts, characters))
        })
        .await;
    let Some((mut home, accounts, characters)) = ready else {
        steps.blocked(&ALL, "house-players");
        return;
    };
    let scope = &SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    steps
        .check("guest-takes-item", 30, guest_takes(&mut home))
        .await;
    steps
        .check("kick-by-spell", 40, kick_spell(&mut home, scope))
        .await;
    steps
        .check("kick-by-command", 40, kick_command(&mut home, scope))
        .await;
    steps
        .check("leave-by-spell", 40, leave_spell(&mut home, scope))
        .await;
    steps.check("owner-logs-out", 90, owner_out(home)).await;
}

/// A free tile of this house two or three steps from the door.
fn inside_tile(c: &Client, w: &BundleWorld) -> TestResult<TilePos> {
    let from = here(c)?;
    let house = w.facts().house_id(from);
    let blocked = visible_blocking_tiles(c);
    let good = |p: TilePos| {
        house.is_some()
            && w.facts().house_id(p) == house
            && full_row_a19::plain(w, p)
            && !blocked.contains(&p)
    };
    full_row_a19::around(from)
        .flat_map(full_row_a19::around)
        .find(|&p| !within(from, p, 1) && good(p) && route(w, from, |q| q == p).is_some())
        .ok_or_else(|| format!("expected a free house tile near {from:?}, none").into())
}

/// The owner's thing on the floor: a guest may not move it (game.cpp:5260).
async fn guest_takes(home: &mut Home) -> TestResult {
    let at = home.owner_at;
    let before = (carried(&home.owner)?, carried(&home.guest)?);
    let thing = handle(&home.owner, SHOVEL)?;
    let moved = full_row_e09::post(&mut home.owner, thing, at).await?;
    require(
        moved == ItemMoveOutcome::Moved,
        ("owner's drop expected Moved", moved),
    )?;
    let source = see_floor(&mut home.guest, at, SHOVEL, 1).await?;
    let answer = take(&mut home.guest, source, None).await?;
    home.guest.service_liveness(SETTLE).await?;
    let held = carried(&home.guest)?;
    let back = see_floor(&mut home.owner, at, SHOVEL, 1).await?;
    let taken = take(&mut home.owner, back, None).await?;
    require(
        answer.outcome != ItemMoveOutcome::Moved && held == before.1,
        (
            "guest expected a refusal and no shovel",
            answer,
            before.1,
            held,
        ),
    )?;
    require(
        taken.outcome == ItemMoveOutcome::Moved,
        ("owner's pick up expected Moved", taken),
    )?;
    await_carried(&mut home.owner, "house-owner-item", &before.0).await
}

async fn outside(c: &mut Client, seen: &mut Seen, old: TilePos) -> TestResult {
    let basis = spatial_basis::current(c)?;
    seen.watch(c, Duration::from_millis(1500)).await?;
    // house_kick.lua:22-24 and House::kickPlayer: puff behind, teleport before.
    let cues = [
        Cue::EffectAt(basis.position(old), 3),
        Cue::EffectAt(basis.position(ENTRY), 11),
    ];
    let now = here(c)?;
    require(
        now == ENTRY && seen.missing(&cues).is_empty(),
        ("expected outside with", cues, "from", old, now, &*seen),
    )
}

async fn cast(c: &mut Client, words: String) -> TestResult<ChatDisposition> {
    c.service_liveness(Duration::from_millis(2100)).await?;
    Ok(c.chat(&ChatIntent::Say {
        mode: ChatSpeechMode::Say,
        text: words,
    })
    .await?
    .disposition)
}

/// house_kick.lua: a guest may not kick the owner, the owner kicks the guest.
async fn kick_spell(home: &mut Home, scope: &SeamClients<'_>) -> TestResult {
    let names = (own_name(&home.owner)?, own_name(&home.guest)?);
    let old = here(&home.guest)?;
    let mut seen = Seen::start(&mut home.guest);
    cast(&mut home.guest, format!("alana sio \"{}\"", names.0)).await?;
    let refused = seen
        .require(
            &mut home.guest,
            Duration::from_secs(1),
            &[Cue::Text("Sorry, not possible.".to_owned()), Cue::Effect(3)],
        )
        .await;
    require(
        here(&home.owner)? == home.owner_at,
        ("owner expected to stay at", home.owner_at),
    )?;
    let mut seen = Seen::start(&mut home.guest);
    let answer = cast(&mut home.owner, format!("alana sio \"{}\"", names.1)).await?;
    let gone = outside(&mut home.guest, &mut seen, old).await;
    keep_alive(
        &mut home.owner,
        full_row_g07::enter_house(&mut home.guest, scope),
    )
    .await?;
    require(
        answer == ChatDisposition::Ok,
        ("kick spell expected Ok", answer),
    )?;
    gone?;
    refused
}

async fn kick_command(home: &mut Home, scope: &SeamClients<'_>) -> TestResult {
    let old = here(&home.guest)?;
    let change = client_house::mutation(scope.world, HOUSE, 0, &Action::Kick(scope.characters[1]))?;
    let mut seen = Seen::start(&mut home.guest);
    let bytes = full_row_a10::accepted(
        &mut home.owner,
        change.capability,
        change.kind,
        &change.payload,
    )
    .await?;
    let (answer, _) = client_house::result(&bytes)?;
    require(
        answer == HouseDisposition::Ok as u64,
        ("kick command expected Ok (1)", answer),
    )?;
    outside(&mut home.guest, &mut seen, old).await?;
    keep_alive(
        &mut home.owner,
        full_row_g07::enter_house(&mut home.guest, scope),
    )
    .await
}

/// house_kick.lua:16-26: without a name the caster leaves himself.
async fn leave_spell(home: &mut Home, scope: &SeamClients<'_>) -> TestResult {
    let old = here(&home.guest)?;
    let who = own_actor(&home.guest)?.identity;
    let mut seen = Seen::start(&mut home.guest);
    let answer = cast(&mut home.guest, "alana sio".to_owned()).await?;
    let gone = outside(&mut home.guest, &mut seen, old).await;
    home.owner.service_liveness(SETTLE).await?;
    let view = home
        .owner
        .world_entities()
        .ok_or("expected the owner's view, none")?
        .iter()
        .find(|e| e.entity.identity == who)
        .map(|e| tile(e.position))
        .transpose()?;
    keep_alive(
        &mut home.owner,
        full_row_g07::enter_house(&mut home.guest, scope),
    )
    .await?;
    require(
        answer == ChatDisposition::Ok && view.is_none_or(|p| p == ENTRY),
        (
            "leave spell expected Ok and the guest outside",
            answer,
            view,
        ),
    )?;
    gone
}

/// Nothing in House or Player::onRemoveCreature moves the guests out.
async fn owner_out(home: Home) -> TestResult {
    let Home {
        mut owner,
        mut guest,
        ..
    } = home;
    let at = here(&guest)?;
    let owner_id = own_actor(&owner)?.identity;
    keep_alive(&mut guest, harness_support::seed_logout(&mut owner)).await?;
    drop(owner);
    guest.service_liveness(Duration::from_secs(2)).await?;
    let now = here(&guest)?;
    let shown = full_row_g15::seen(&guest, owner_id);
    harness_support::seed_logout(&mut guest).await?;
    require(
        now == at && shown.is_none(),
        ("guest expected to stay", at, now, shown),
    )
}
