//! A29 solo part: every window that only asks the server and shows the answer.
use super::*;
use oteryn_protocol_oteryn::{
    account_achievements as account, analyser_catalogue as prices, animus_mastery as animus,
    channel_switch as channel, character_info::PageRequest, charm_progression::catalogue as charm,
    cyclopedia_character as cyclopedia, daily_reward as daily, death_protection as death,
    imbuement_details as imbue, loop_training as training, personal_map_marks as marks,
    player_report as report, quest_log as journal, sanction_record as sanctions,
    server_info as info, staff, staff_tools, store, wheel_presentation as wheel,
};

pub(super) async fn run(steps: &mut Steps, c: &mut Client, clients: &SeamClients<'_>) {
    channels(steps, c, clients).await;
    character(steps, c, clients).await;
    rewards(steps, c).await;
    shops(steps, c, clients).await;
    quests(steps, c).await;
    reports(steps, c).await;
}

async fn channels(steps: &mut Steps, c: &mut Client, clients: &SeamClients<'_>) {
    const CAP: u32 = channel::CAPABILITY_CHANNEL_SWITCH_V1;
    steps
        .check("channel-status", 10, async {
            let reply = accepted(c, CAP, channel::COMMAND_TYPE_CHANNEL_SWITCH_STATUS, &[]).await?;
            let status = channel::decode_status(&reply).ok_or("channel status undecodable")?;
            require(
                status == channel::SwitchStatus::READY,
                ("expected a free channel switch", status),
            )
        })
        .await;
    steps
        .check("channel-load", 10, async {
            let reply = accepted(c, CAP, channel::COMMAND_TYPE_CHANNEL_LOAD, &[]).await?;
            let load = channel::decode_load(&reply).ok_or("channel load undecodable")?;
            require(
                load.iter()
                    .any(|(id, players)| *id == clients.channel && *players >= 1),
                ("expected this channel with this player", load),
            )
        })
        .await;
    for (name, target, lock) in [
        (
            "channel-same",
            clients.channel,
            channel::SwitchLock::SameChannel,
        ),
        (
            "channel-unknown",
            [0xee; 16],
            channel::SwitchLock::Destination,
        ),
    ] {
        steps
            .check(name, 10, async {
                let (status, reply) = ask(
                    c,
                    CAP,
                    channel::COMMAND_TYPE_CHANNEL_SWITCH_REQUEST,
                    &channel::encode_request(target),
                )
                .await?;
                let seen = channel::decode_status(&reply);
                require(
                    status == Rejected && seen.is_some_and(|seen| seen.lock == lock),
                    ("expected a named switch refusal", lock, status, seen),
                )
            })
            .await;
    }
}

async fn character(steps: &mut Steps, c: &mut Client, clients: &SeamClients<'_>) {
    use cyclopedia::{achievements as own, kill_credits};
    steps
        .check("account-achievements", 20, async {
            const CAP: u32 = account::CAPABILITY_ACHIEVEMENT_COMPLETION_FILTER_V1;
            const KIND: u32 = account::COMMAND_TYPE_ACCOUNT_ACHIEVEMENTS_FILTER;
            let mut rows = Vec::new();
            for filter in [
                account::AchievementCompletion::Completed,
                account::AchievementCompletion::Incomplete,
            ] {
                let query = account::encode_account_achievements_filter(0, filter);
                let reply = accepted(c, CAP, KIND, &query).await?;
                let page = account::decode_account_achievements_result(&reply)
                    .map_err(|e| format!("account achievements: {e:?}"))?;
                rows.push(page.rows);
            }
            require(
                !rows[1].is_empty()
                    && rows[1].iter().all(|row| row.earned_at.is_none())
                    && rows[0].iter().all(|row| row.earned_at.is_some()),
                ("expected earned and unearned pages apart", &rows),
            )?;
            refused(c, CAP, KIND, &[9], &[]).await
        })
        .await;
    steps
        .check("character-achievements", 20, async {
            let request = own::FilteredRequest {
                completion: own::Completion::All,
                page: 0,
                target: None,
            };
            let reply = accepted(
                c,
                own::CAPABILITY_CYCLOPEDIA_CHARACTER_ACHIEVEMENT_FILTER_V1,
                own::COMMAND_TYPE_CYCLOPEDIA_CHARACTER_ACHIEVEMENT_FILTER,
                &request.encode(),
            )
            .await?;
            let page = own::AchievementPage::decode(&reply)
                .map_err(|e| format!("character achievements: {e:?}"))?;
            require(
                page.character == clients.characters[1]
                    && page.name == own_name(c)?
                    && !page.page.rows.is_empty(),
                ("expected this character's achievements", page),
            )
        })
        .await;
    steps
        .check("death-and-kills", 15, async {
            const CAP: u32 = death::CAPABILITY_COMBAT_OCCURRENCES_V1;
            let reply = accepted(c, CAP, death::COMMAND_TYPE_DEATH_OCCURRENCE, &[]).await?;
            let last = death::DeathOccurrenceReply::decode(&reply).ok_or("death undecodable")?;
            let request = kill_credits::encode_request(PageRequest {
                offset: 0,
                limit: 50,
            });
            let reply = accepted(
                c,
                CAP,
                kill_credits::COMMAND_TYPE_PLAYER_KILL_CREDITS,
                &request,
            )
            .await?;
            let credits = kill_credits::decode_reply(&reply).ok_or("credits undecodable")?;
            require(
                credits.is_empty(),
                ("expected no player kills", &last, credits),
            )
        })
        .await;
    steps
        .check("training-skills", 15, async {
            const CAP: u32 = training::CAPABILITY_OFFLINE_TRAINING_CHOICE_V1;
            let reply =
                accepted(c, CAP, training::COMMAND_TYPE_OFFLINE_TRAINING_SKILLS, &[]).await?;
            let skills = training::OfflineTrainingSkills::decode(&reply)
                .map_err(|e| format!("training skills: {e:?}"))?;
            require(
                skills.pool_minutes <= 720 && skills.levels[1..].iter().all(|level| *level >= 10),
                ("expected real skill levels and pool", skills),
            )?;
            let (status, reply) = ask(
                c,
                CAP,
                training::COMMAND_TYPE_OFFLINE_TRAINING_CHOOSE,
                &[99],
            )
            .await?;
            require(
                status == Rejected,
                ("expected an unknown skill refused", status, reply),
            )
        })
        .await;
    steps
        .check("animus-mastery", 20, async {
            const CAP: u32 = animus::CAPABILITY_ANIMUS_MASTERY_XP_V1;
            let page = animus::AnimusPage {
                offset: 0,
                limit: 50,
            };
            let reply = accepted(
                c,
                CAP,
                animus::COMMAND_TYPE_ANIMUS_MASTERY_XP_QUERY,
                &page.encode(),
            )
            .await?;
            let (bonus, masteries) =
                animus::decode_xp_page(&reply).ok_or("animus page undecodable")?;
            require(
                bonus == 0 && masteries.total == 0 && masteries.keys.is_empty(),
                ("expected no mastery", bonus, masteries),
            )
        })
        .await;
    steps
        .check("bestiary-animus", 20, async {
            let request = charm::Request {
                after: None,
                race: None,
                category: None,
            };
            let reply = accepted(
                c,
                animus::CAPABILITY_ANIMUS_MASTERY_XP_V1,
                charm::COMMAND_TYPE_BESTIARY_ANIMUS_XP_QUERY,
                &charm::encode_request(&request).map_err(|e| format!("bestiary: {e:?}"))?,
            )
            .await?;
            require(!reply.is_empty(), "expected bestiary rows, seen none")
        })
        .await;
    steps
        .check("wheel-inspect", 15, async {
            const CAP: u32 = wheel::CAPABILITY_WHEEL_PRESENTATION_V1;
            const KIND: u32 = wheel::COMMAND_TYPE_WHEEL_INSPECT_CHARACTER;
            refused(c, CAP, KIND, &[0xee; 16], wheel::WHEEL_INSPECT_REFUSAL).await?;
            refused(c, CAP, KIND, &[1], &[]).await
        })
        .await;
}

async fn rewards(steps: &mut Steps, c: &mut Client) {
    const CAP: u32 = daily::CAPABILITY_DAILY_REWARD_ACCESS_V1;
    steps
        .check("daily-remote", 20, async {
            let reply =
                accepted(c, CAP, daily::COMMAND_TYPE_DAILY_REWARD_REMOTE_QUERY, &[]).await?;
            let (wall, access) = daily::DailyRewardWall::decode_remote(&reply)
                .map_err(|e| format!("remote wall: {e:?}"))?;
            require(
                access.instant_access_tokens == 0,
                ("expected no instant reward access", wall, access),
            )?;
            let (status, reply) =
                ask(c, CAP, daily::COMMAND_TYPE_DAILY_REWARD_REMOTE_CLAIM, &[]).await?;
            require(
                status == Rejected,
                ("expected a claim without token refused", status, reply),
            )
        })
        .await;
    steps
        .check("daily-reset-time", 15, async {
            let reply = accepted(c, CAP, daily::details::COMMAND_TYPE_WITH_RESET, &[]).await?;
            let details = daily::details::Details::decode(&reply)
                .map_err(|e| format!("daily details: {e:?}"))?;
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_secs();
            let reset = details.next_reset_at.ok_or("expected a next reset time")?;
            // The server save is at most a day ahead. Accept seconds or milliseconds.
            let seconds = if reset > 100_000_000_000 {
                reset / 1000
            } else {
                reset
            };
            let ahead = seconds - i64::try_from(now)?;
            require(
                (0..=86_700).contains(&ahead),
                ("expected the reset within a day", reset, ahead),
            )
        })
        .await;
}

async fn shops(steps: &mut Steps, c: &mut Client, clients: &SeamClients<'_>) {
    use oteryn_dev_client::client_runtime::house;
    steps
        .check("store-recent", 20, async {
            let query = |category: &str| {
                store::browse::Query {
                    category: category.into(),
                    search: String::new(),
                    sort: 0,
                    cursor: String::new(),
                }
                .encode()
                .map_err(|e| format!("recent query: {e:?}"))
            };
            let reply = accepted(
                c,
                store::browse::CAPABILITY_HOME_V1,
                store::browse::COMMAND_TYPE_RECENT,
                &query("featured")?,
            )
            .await?;
            let page =
                store::browse::Page::decode(&reply).map_err(|e| format!("recent page: {e:?}"))?;
            require(
                !page.categories.is_empty(),
                ("expected the Store categories", page),
            )?;
            let (status, reply) = ask(
                c,
                store::browse::CAPABILITY_HOME_V1,
                store::browse::COMMAND_TYPE_RECENT,
                &query("boosts")?,
            )
            .await?;
            require(
                status == Rejected,
                ("expected another category refused", status, reply),
            )
        })
        .await;
    steps
        .check("store-banners", 15, async {
            let reply = accepted(
                c,
                store::browse::CAPABILITY_HOME_V1,
                store::browse::COMMAND_TYPE_BANNERS,
                &[],
            )
            .await?;
            let banners =
                store::browse::Banners::decode(&reply).map_err(|e| format!("banners: {e:?}"))?;
            require(
                banners.delay_seconds > 0 && !banners.images.is_empty(),
                ("expected Store banners", banners),
            )
        })
        .await;
    steps
        .check("store-name-input", 15, async {
            for (name, valid) in [("Qualified Druid", true), ("x1!", false)] {
                let reply = accepted(
                    c,
                    store::CAPABILITY_NAME_INPUT_V1,
                    store::COMMAND_TYPE_NAME_INPUT,
                    name.as_bytes(),
                )
                .await?;
                let seen = store::decode_name_input_result(&reply)
                    .map_err(|e| format!("name input: {e:?}"))?;
                require(seen == valid, ("expected name validity", name, valid, seen))?;
            }
            Ok(())
        })
        .await;
    steps
        .check("auction-list", 30, async {
            let authored = full_row_g01::authored_house()?;
            let town = authored["town"]["key"].as_str().ok_or("house town key")?;
            let plain = house::query(clients.world, town, None)?;
            let ordered = house::auction_query(clients.world, town, None)?;
            let reply = accepted(c, plain.capability, plain.kind, &plain.payload).await?;
            let mut expected: Vec<_> = house::page(&reply)?
                .rows
                .into_iter()
                .map(|r| r.house)
                .collect();
            let reply = accepted(c, ordered.capability, ordered.kind, &ordered.payload).await?;
            let page = house::auction_page(&reply)?;
            let mut seen: Vec<_> = page.rows.into_iter().map(|row| row.house).collect();
            require(
                !seen.is_empty() && seen.len() == expected.len(),
                ("expected a full auction page", &seen, &expected),
            )?;
            // A single page lists the same houses; only the order may differ.
            if page.cursor.is_none() {
                seen.sort();
                expected.sort();
                require(
                    seen == expected,
                    ("expected the same houses", seen, expected),
                )?;
            }
            Ok(())
        })
        .await;
    steps
        .check("imbue-affordable", 20, async {
            const CAP: u32 = imbue::CAPABILITY_IMBUEMENT_AFFORDABILITY_V1;
            let query = imbue::encode_query(held(c, SWORD)?);
            let reply =
                accepted(c, CAP, imbue::COMMAND_TYPE_IMBUEMENT_AFFORDABILITY, &query).await?;
            let view = imbue::AffordabilityReply::decode(&reply)
                .map_err(|e| format!("affordability: {e:?}"))?;
            let gold = full_e2ef7::player_gold(c).await?;
            require(
                !view.details.quotes.is_empty()
                    && view
                        .details
                        .quotes
                        .iter()
                        .zip(&view.affordable)
                        .all(|(quote, can)| *can == (u64::from(quote.gold) <= gold)),
                ("expected affordability by gold", gold, view),
            )?;
            refused(
                c,
                CAP,
                imbue::COMMAND_TYPE_IMBUEMENT_PROTECTION,
                &query,
                imbue::IMBUEMENT_PROTECTION_REFUSAL.as_bytes(),
            )
            .await
        })
        .await;
    steps
        .check("npc-prices", 20, async {
            let sword = key(SWORD)?.get();
            let mut values = Vec::new();
            for request in [
                prices::encode_request(&[sword])?,
                prices::encode_npc_sell_price_request(&[sword])?,
            ] {
                let reply = accepted(
                    c,
                    prices::CAPABILITY_ANALYSER_NPC_PRICES_V1,
                    prices::COMMAND_TYPE_ANALYSER_NPC_PRICES,
                    &request,
                )
                .await?;
                values.push(prices::decode_npc_prices(&reply)?);
            }
            require(
                values
                    .iter()
                    .all(|rows| rows.len() == 1 && rows[0].0 == sword)
                    && values.iter().any(|rows| rows[0].1.is_some_and(|p| p > 0)),
                ("expected an NPC price for the sword", values),
            )
        })
        .await;
}

async fn quests(steps: &mut Steps, c: &mut Client) {
    let quests = steps
        .check("server-info", 20, async {
            const CAP: u32 = info::CAPABILITY_SERVER_INFO_V1;
            const KIND: u32 = info::COMMAND_TYPE_SERVER_INFO_QUERY;
            let index = client_spell_journey::spell_index(native_spell_book()?, "utamo vita")?;
            let spells = info::Query::Spells(vec![index.get()]);
            let bytes = spells.encode().ok_or("spell info query")?;
            let reply = accepted(c, CAP, KIND, &bytes).await?;
            let seen = info::Reply::decode(&reply).ok_or("spell info undecodable")?;
            let described = matches!(&seen, info::Reply::Spells(rows)
                if rows.iter().all(|row| row.description.is_some() && row.cooldown_ms > 0));
            require(
                seen.matches(&spells) && described,
                ("expected the spell's text and cooldown", &seen),
            )?;
            let bytes = info::Query::Quests.encode().ok_or("quest info query")?;
            let reply = accepted(c, CAP, KIND, &bytes).await?;
            match info::Reply::decode(&reply) {
                Some(info::Reply::Quests(rows)) if !rows.is_empty() => Ok(rows),
                other => Err(format!("expected quest names, seen {other:?}").into()),
            }
        })
        .await;
    steps
        .check("mission-tracking", 20, async {
            const CAP: u32 = journal::CAPABILITY_QUEST_MISSION_TRACKING_V1;
            const KIND: u32 = journal::COMMAND_TYPE_QUEST_MISSION_TRACK;
            let encode = |pairs: &[journal::TrackedMission]| {
                journal::encode_quest_mission_track(pairs).map_err(|e| format!("track: {e:?}"))
            };
            accepted(c, CAP, KIND, &encode(&[])?).await?;
            // A quest that was never started cannot be tracked.
            let quest_index = quests
                .as_ref()
                .and_then(|rows| rows.last())
                .map(|row| row.0)
                .ok_or("no quest names")?;
            let unknown = journal::TrackedMission {
                quest_index,
                mission_index: 999,
            };
            refused(c, CAP, KIND, &encode(&[unknown])?, &[]).await
        })
        .await;
    steps
        .check("map-marks", 15, async {
            let reply = accepted(
                c,
                marks::CAPABILITY_PERSONAL_MAP_MARKS_V1,
                marks::COMMAND_TYPE_PERSONAL_MAP_MARKS_QUERY,
                &[],
            )
            .await?;
            let marks = marks::PersonalMapMarks::decode(&reply).ok_or("map marks undecodable")?;
            require(
                marks.0.iter().all(|mark| !mark.key.is_empty()),
                ("expected named map marks", marks),
            )
        })
        .await;
}

async fn reports(steps: &mut Steps, c: &mut Client) {
    const CAP: u32 = report::CAPABILITY_RULE_VIOLATION_V1;
    steps
        .check("sanctions", 15, async {
            let reply = accepted(
                c,
                sanctions::CAPABILITY_SANCTION_RECORD_V1,
                sanctions::COMMAND_TYPE_SANCTION_RECORD_QUERY,
                &sanctions::encode_query(),
            )
            .await?;
            let record = sanctions::decode_reply(&reply).ok_or("sanctions undecodable")?;
            require(
                record.entries.is_empty() && !record.more,
                ("expected a clean record", record),
            )
        })
        .await;
    steps
        .check("named-report", 20, async {
            let request = report::PlayerReportRequest {
                kind: report::KIND_RULE_VIOLATION,
                category: 0,
                reason: 1,
                action: 0,
                target: own_name(c)?,
                comment: "A29 qualification self report".into(),
                map_x: 0,
                map_y: 0,
                map_floor: 0,
            };
            for suggestion in [
                report::SanctionSuggestion::None,
                report::SanctionSuggestion::AccountBan,
                report::SanctionSuggestion::Namelock,
            ] {
                let bytes = report::encode_named_rule_violation(&request, suggestion)
                    .map_err(|e| format!("named report: {e:?}"))?;
                let (status, reply) =
                    ask(c, CAP, report::COMMAND_TYPE_NAMED_RULE_VIOLATION, &bytes).await?;
                let seen = report::decode_player_report_reply(&reply)
                    .map_err(|e| format!("named report reply: {e:?}"))?;
                require(
                    seen.code == report::PlayerReportCode::SelfReport && seen.report == 0,
                    ("expected SelfReport", suggestion, status, seen),
                )?;
            }
            Ok(())
        })
        .await;
    steps
        .check("conversation-report", 15, async {
            refused(
                c,
                CAP,
                report::COMMAND_TYPE_RULE_VIOLATION_CONVERSATION,
                b"\x01please help",
                report::CONVERSATION_UNAVAILABLE.as_bytes(),
            )
            .await
        })
        .await;
    steps
        .check("staff-refused", 20, async {
            let envelope = staff::encode_envelope(&staff::SignedEnvelope {
                principal: "qualification-player".into(),
                canonical: b"{}".to_vec(),
                signature: vec![1; 64],
            })
            .map_err(|e| format!("staff envelope: {e:?}"))?;
            for (capability, command) in [
                (
                    staff::CAPABILITY_STAFF_V1,
                    staff::COMMAND_TYPE_STAFF_REQUEST,
                ),
                (
                    staff_tools::CAPABILITY_STAFF_TOOLS_V1,
                    staff_tools::COMMAND_TYPE_STAFF_TOOLS_REQUEST,
                ),
            ] {
                let (status, reply) = ask(c, capability, command, &envelope).await?;
                require(
                    status != Accepted,
                    ("expected staff command refused", command, status, reply),
                )?;
            }
            Ok(())
        })
        .await;
}
