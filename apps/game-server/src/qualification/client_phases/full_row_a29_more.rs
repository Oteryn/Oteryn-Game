//! A29 part 1: what two players see of each other: status, shared hunt, guild texts and removals.
use super::*;
use full_e2ef4::keep_alive;
use full_row_g15::{party, see_each_other};
use oteryn_dev_client::client_runtime::party::party::{PartyDisposition, PartyIntent};
use oteryn_protocol_oteryn::{
    analyser_party::{HuntInterval, HuntRequest, Price, ValuationSource},
    guild::{self, GuildIntent, GuildQuery, GuildQueryResult, GuildTextEdit, GuildTextIntent},
    guild_bank as bank,
    refusal_detail::{RefusalDetail, split_refusal_detail},
    zones_nologout as zones,
};

const GUILD: &str = "Qualification Texts";

pub(super) async fn run(steps: &mut Steps, clients: &SeamClients<'_>) {
    let Some((accounts, characters)) = steps
        .check(
            "pair-characters",
            60,
            prep::dedicated_slots(
                clients,
                &[
                    (0, "NODE_BOOT_C19B_DRUID_ACCOUNT"),
                    (1, "NODE_BOOT_C19B_PALADIN_ACCOUNT"),
                ],
            ),
        )
        .await
    else {
        return;
    };
    let scope = &SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*clients
    };
    prep::declare_seeded(
        "A29.full",
        "level 100 druid leader with Premium and level 100 paladin member",
        "found a guild and share a hunt without levelling two characters",
    );
    for (name, index, profile) in [
        ("leader-build", 0, "sweep-druid"),
        ("member-build", 1, "sweep-paladin"),
    ] {
        steps
            .check(name, 90, prep::prepare_build(scope, index, 100, profile))
            .await;
    }
    let Some(mut a) = steps
        .check("leader", 60, connect_character(scope, 0x7a, 0))
        .await
    else {
        return;
    };
    let member = steps
        .check(
            "member",
            60,
            keep_alive(&mut a, connect_character(scope, 0x7b, 1)),
        )
        .await;
    if let Some(mut b) = member {
        steps
            .check("leader-premium", 10, prep::grant_premium(&a))
            .await;
        status(steps, &mut a, &mut b, scope).await;
        hunt(steps, &mut a, &mut b).await;
        texts(steps, &mut a, &mut b, scope).await;
        steps
            .check(
                "member-logout",
                40,
                keep_alive(&mut a, harness_support::seed_logout(&mut b)),
            )
            .await;
    }
    steps
        .check("leader-logout", 40, harness_support::seed_logout(&mut a))
        .await;
}

async fn status(steps: &mut Steps, a: &mut Client, b: &mut Client, clients: &SeamClients<'_>) {
    const CAP: u32 = zones::CAPABILITY_PLAYER_STATUS_V1;
    const KIND: u32 = zones::COMMAND_TYPE_PLAYER_STATUS_QUERY;
    steps
        .check("player-status", 60, async {
            let peer = see_each_other(a, b, clients).await?;
            let query = zones::encode_player_status_query(peer).ok_or("status query")?;
            let reply = accepted(a, CAP, KIND, &query).await?;
            let seen = zones::PlayerStatus::decode(&reply).ok_or("status undecodable")?;
            require(
                seen.presence == zones::PlayerPresence::Online,
                ("expected the other player online", seen),
            )
        })
        .await;
    steps
        .check("own-status-refused", 15, async {
            let own = full_row_g15::own(a)?;
            let query = zones::encode_player_status_query(own).ok_or("status query")?;
            let (status, reply) = ask(a, CAP, KIND, &query).await?;
            require(
                status == Rejected,
                ("expected own status refused", status, reply),
            )
        })
        .await;
}

async fn hunt_ask(c: &mut Client, request: &HuntRequest) -> TestResult<(CommandStatus, Vec<u8>)> {
    use oteryn_protocol_oteryn::analyser_party as wire;
    let (command, payload) = request.encode()?;
    let capability = if command == wire::COMMAND_TYPE_ANALYSER_PARTY_VALUATION {
        wire::CAPABILITY_ANALYSER_PARTY_VALUATION_V1
    } else {
        wire::CAPABILITY_ANALYSER_PARTY_INTERVAL_V1
    };
    ask(c, capability, command, &payload).await
}

async fn hunt_ok(c: &mut Client, request: &HuntRequest) -> TestResult<HuntInterval> {
    let (status, reply) = hunt_ask(c, request).await?;
    require(
        status == Accepted,
        ("expected a hunt reply", request, status, &reply),
    )?;
    Ok(HuntInterval::decode(&reply)?)
}

async fn hunt_refused(c: &mut Client, request: &HuntRequest, detail: RefusalDetail) -> TestResult {
    let (status, reply) = hunt_ask(c, request).await?;
    let (_, seen) = split_refusal_detail(&reply).map_err(|e| format!("refusal detail: {e:?}"))?;
    require(
        status == Rejected && seen == Some(detail),
        ("expected a named refusal", request, detail, status, seen),
    )
}

async fn hunt(steps: &mut Steps, a: &mut Client, b: &mut Client) {
    steps
        .check(
            "hunt-without-party",
            10,
            hunt_refused(a, &HuntRequest::Interval, RefusalDetail::NotInParty),
        )
        .await;
    let formed = steps
        .check("form-party", 30, async {
            let identity = full_row_g15::own(b)?.identity;
            let peer = full_row_g15::seen(a, identity).ok_or("member left the leader's view")?;
            let (reply, _) = party(a, Some(PartyIntent::Invite(peer))).await?;
            require(reply == PartyDisposition::Ok, ("invite", reply))?;
            let (_, view) = party(b, None).await?;
            let handle = view.invitations.first().ok_or("no invitation")?.handle;
            let (reply, _) = party(b, Some(PartyIntent::Accept(handle))).await?;
            require(reply == PartyDisposition::Ok, ("accept", reply))
        })
        .await;
    if formed.is_none() {
        return;
    }
    steps
        .check("hunt-both-listed", 20, async {
            let (leader, member) = (own_name(a)?, own_name(b)?);
            for client in [&mut *a, &mut *b] {
                let view = hunt_ok(client, &HuntRequest::Interval).await?;
                require(
                    view.source == ValuationSource::Market
                        && [&leader, &member]
                            .iter()
                            .all(|name| view.members.iter().any(|row| row.name == **name)),
                    ("expected both hunters at market prices", view),
                )?;
            }
            Ok(())
        })
        .await;
    steps
        .check("hunt-reset", 20, async {
            let before = hunt_ok(a, &HuntRequest::Interval).await?;
            hunt_refused(b, &HuntRequest::Reset, RefusalDetail::NotPartyLeader).await?;
            hunt_ok(a, &HuntRequest::Reset).await?;
            let after = hunt_ok(b, &HuntRequest::Interval).await?;
            require(
                after.number == before.number + 1,
                ("expected a new hunt for the member", before.number, after),
            )
        })
        .await;
    steps
        .check("hunt-leader-prices", 30, async {
            let price = |item| {
                let prices = vec![Price {
                    item,
                    loot: Some(5),
                    supply: Some(7),
                }];
                HuntRequest::Valuation(ValuationSource::Leader, prices)
            };
            let sword = key(SWORD)?.get();
            hunt_refused(b, &price(sword), RefusalDetail::NotPartyLeader).await?;
            hunt_refused(a, &price(60_000), RefusalDetail::InvalidValuationItem).await?;
            hunt_ok(a, &price(sword)).await?;
            let seen = hunt_ok(b, &HuntRequest::Interval).await?;
            require(
                seen.source == ValuationSource::Leader,
                ("expected the leader's prices at the member", seen),
            )?;
            let market = HuntRequest::Valuation(ValuationSource::Market, Vec::new());
            hunt_ok(a, &market).await?;
            let seen = hunt_ok(b, &HuntRequest::Interval).await?;
            require(
                seen.source == ValuationSource::Market,
                ("expected market prices again", seen),
            )
        })
        .await;
    steps
        .check("party-kick", 25, async {
            let name = own_name(b)?;
            let (_, view) = party(a, None).await?;
            let handle = view
                .members
                .iter()
                .find(|entry| entry.name == name)
                .ok_or_else(|| format!("expected {name} in the party, seen {:?}", view.members))?
                .handle;
            let (reply, _) = party(b, Some(PartyIntent::Kick(handle))).await?;
            require(
                reply != PartyDisposition::Ok,
                ("expected a member's kick refused", reply),
            )?;
            let (reply, _) = party(a, Some(PartyIntent::Kick(handle))).await?;
            let (_, left) = party(b, None).await?;
            require(
                reply == PartyDisposition::Ok && left.members.is_empty(),
                ("expected the member out of the party", reply, left),
            )
        })
        .await;
    // Harmless when the kick already ended the party.
    for client in [b, a] {
        party(client, Some(PartyIntent::Leave)).await.ok();
    }
}

async fn guild_do(c: &mut Client, intent: &GuildIntent) -> TestResult<guild::GuildIntentResult> {
    let payload = guild::encode_guild_intent(intent).map_err(|e| format!("intent: {e:?}"))?;
    let (status, reply) = ask(
        c,
        intent.required_capability(),
        guild::COMMAND_TYPE_GUILD_INTENT,
        &payload,
    )
    .await?;
    guild::decode_guild_intent_result(&reply)
        .map_err(|e| format!("{intent:?} gave {status:?} {e:?}").into())
}

async fn guild_ok(c: &mut Client, intent: &GuildIntent) -> TestResult {
    let result = guild_do(c, intent).await?;
    require(
        result.code == 1,
        ("expected the guild change", intent, result),
    )
}

async fn guild_ask(c: &mut Client, query: &GuildQuery) -> TestResult<GuildQueryResult> {
    let payload = guild::encode_guild_query(query).map_err(|e| format!("query: {e:?}"))?;
    let reply = accepted(
        c,
        guild::CAPABILITY_GUILD_V1,
        guild::COMMAND_TYPE_GUILD_QUERY,
        &payload,
    )
    .await?;
    guild::decode_guild_query_result(&reply).map_err(|e| format!("query reply: {e:?}").into())
}

async fn own_guild(c: &mut Client) -> TestResult<Option<guild::GuildSummary>> {
    match guild_ask(c, &GuildQuery::Own).await? {
        GuildQueryResult::Own(summary) => Ok(summary),
        other => Err(format!("expected the own guild, seen {other:?}").into()),
    }
}

/// Edits one text and returns the result code; 1 is success.
async fn edit(c: &mut Client, edit: GuildTextEdit) -> TestResult<u8> {
    let own = own_guild(c).await?.ok_or("no guild to edit")?;
    let intent = GuildTextIntent {
        guild: own.guild,
        expected_revision: own.revision,
        edit,
    };
    let payload = guild::encode_guild_text_intent(&intent).map_err(|e| format!("text: {e:?}"))?;
    let (status, reply) = ask(
        c,
        guild::CAPABILITY_GUILD_TEXT_V1,
        guild::COMMAND_TYPE_GUILD_TEXT_INTENT,
        &payload,
    )
    .await?;
    let result = guild::decode_guild_intent_result(&reply)
        .map_err(|e| format!("{intent:?} gave {status:?} {e:?}"))?;
    Ok(result.code)
}

async fn texts(steps: &mut Steps, a: &mut Client, b: &mut Client, clients: &SeamClients<'_>) {
    let found = steps
        .check("guild-found", 20, async {
            let intent = GuildIntent::Found { name: GUILD.into() };
            let result = guild_do(a, &intent).await?;
            require(result.code == 1, ("expected a new guild", &result))?;
            Ok(result.guild)
        })
        .await;
    let Some(guild_id) = found else { return };
    guild_journey(steps, a, b, guild_id, clients.characters[1]).await;
    steps
        .check("guild-disband", 20, async {
            let intent = bank::GuildBankIntent {
                guild: guild_id,
                action: bank::GuildBankAction::Disband(GUILD.into()),
            };
            let payload =
                bank::encode_guild_bank_intent(&intent).map_err(|e| format!("disband: {e:?}"))?;
            let reply = accepted(
                a,
                bank::CAPABILITY_GUILD_BANK_V1,
                bank::COMMAND_TYPE_GUILD_BANK_INTENT,
                &payload,
            )
            .await?;
            let result = bank::decode_guild_bank_reply(&reply)
                .map_err(|e| format!("disband reply: {e:?}"))?;
            require(result.code == 1, ("expected the guild gone", result))
        })
        .await;
}

async fn guild_journey(
    steps: &mut Steps,
    a: &mut Client,
    b: &mut Client,
    guild: [u8; 16],
    member: [u8; 16],
) {
    steps
        .check("guild-invite-withdrawn", 25, async {
            let name = own_name(b)?;
            let invite = GuildIntent::Invite {
                guild,
                name: name.clone(),
            };
            guild_ok(a, &invite).await?;
            guild_ok(a, &GuildIntent::RevokeInviteByName { guild, name }).await?;
            let result = guild_do(b, &GuildIntent::Join { guild }).await?;
            require(
                result.code != 1 && own_guild(b).await?.is_none(),
                ("expected a withdrawn invitation refused", result),
            )
        })
        .await;
    let joined = steps
        .check("guild-join", 25, async {
            let name = own_name(b)?;
            guild_ok(a, &GuildIntent::Invite { guild, name }).await?;
            guild_ok(b, &GuildIntent::Join { guild }).await
        })
        .await;
    if joined.is_none() {
        return;
    }
    steps
        .check("guild-message", 25, async {
            let text = "A29 welcome, hunters";
            let code = edit(b, GuildTextEdit::Message("not allowed".into())).await?;
            require(code != 1, "a plain member changed the guild message")?;
            let code = edit(a, GuildTextEdit::Message(text.into())).await?;
            let seen = own_guild(b).await?.map(|own| own.message);
            require(
                code == 1 && seen.as_deref() == Some(text),
                ("expected the message at the member", code, seen),
            )
        })
        .await;
    steps
        .check("guild-member-title", 25, async {
            let title = |text: &str| GuildTextEdit::Title {
                character: member,
                title: text.into(),
            };
            let code = edit(b, title("Self made")).await?;
            require(code != 1, "a plain member changed a title")?;
            let code = edit(a, title("Scout")).await?;
            let own = own_guild(b).await?.map(|own| own.title);
            let roster = guild_ask(a, &GuildQuery::Roster { guild, after: None }).await?;
            let listed = matches!(&roster, GuildQueryResult::Roster { members, .. }
                if members.iter().any(|row| row.character == member && row.title == "Scout"));
            require(
                code == 1 && own.as_deref() == Some("Scout") && listed,
                ("expected the title for both", code, own, roster),
            )
        })
        .await;
    steps
        .check("guild-rank-name", 25, async {
            let mut names = own_guild(a).await?.ok_or("leader without guild")?.ranks;
            let last = names.last_mut().ok_or("guild without ranks")?;
            *last = "Recruit".into();
            let level = own_guild(b).await?.ok_or("member without guild")?.own_rank;
            let rename = GuildTextEdit::RankName {
                level,
                names: names.clone(),
            };
            let code = edit(b, rename.clone()).await?;
            require(code != 1, "a plain member renamed a rank")?;
            let code = edit(a, rename).await?;
            let seen = own_guild(b).await?.map(|own| own.ranks);
            require(
                code == 1 && seen.as_ref() == Some(&names),
                ("expected the new rank names", code, names, seen),
            )
        })
        .await;
    steps
        .check("guild-kick", 25, async {
            let kick = GuildIntent::Kick {
                guild,
                character: member,
            };
            guild_ok(a, &kick).await?;
            let own = own_guild(b).await?;
            let roster = guild_ask(a, &GuildQuery::Roster { guild, after: None }).await?;
            let gone = matches!(&roster, GuildQueryResult::Roster { members, .. }
                if members.iter().all(|row| row.character != member));
            require(
                own.is_none() && gone,
                ("expected the member out of the guild", own, roster),
            )
        })
        .await;
}
