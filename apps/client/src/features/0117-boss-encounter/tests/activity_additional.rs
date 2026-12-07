use super::*;

#[test]
fn pc05_boss_activity_refusal_and_reconnect_scenario() -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> Result<(), Error> {
            let runtime = oteryn_client_runtime::ClientRuntime::new().checked()?;
            runtime
                .block_on(async {
                    let exchanges = Arc::new(Script {
                        entries: Mutex::new(VecDeque::new()),
                        release: tokio::sync::Semaphore::new(0),
                    });
                    let (link, mut incoming, outbox) = play_channel();
                    link.boss_encounter_request(Intent::Enter);
                    assert!(!link.boss_encounter_panel().pending);
                    assert!(incoming.try_recv().is_err());
                    let task = tokio::spawn(run_session(
                        Peer {
                            exchanges: Arc::clone(&exchanges),
                        },
                        incoming,
                        outbox.clone(),
                    ));
                    ready(&link).await.checked()?;
                    link.boss_encounter_edit(0, "boss:test".into());
                    let key = wire::encode_boss_key("boss:test").checked()?;
                    let mut handoff = [1; 16];
                    handoff[6] = 0x70;
                    handoff[8] = 0x80;
                    let accepted =
                        wire::encode_boss_activity_reply(&wire::BossActivityReply::Accepted {
                            handoff,
                            deadline_unix_ms: Some(123),
                        })
                        .checked()?;
                    for (intent, kind) in [
                        (Intent::Enter, 178),
                        (Intent::Defeated, 179),
                        (Intent::Timeout, 180),
                    ] {
                        send(
                            &link,
                            &exchanges,
                            intent,
                            kind,
                            key.clone(),
                            CommandStatus::Accepted,
                            accepted.clone(),
                        )
                        .await
                        .checked()?;
                        assert!(link.boss_encounter_panel().summary.contains("accepted"));
                        let summary = link.boss_encounter_panel().summary;
                        send(
                            &link,
                            &exchanges,
                            intent,
                            kind,
                            key.clone(),
                            CommandStatus::Rejected,
                            vec![],
                        )
                        .await
                        .checked()?;
                        assert!(link.boss_encounter_panel().feedback.is_some());
                        assert_eq!(link.boss_encounter_panel().summary, summary);
                        let refused = wire::encode_boss_activity_reply(
                            &wire::BossActivityReply::Refused(wire::BossActivityRefusal::Cooldown),
                        )
                        .checked()?;
                        send(
                            &link,
                            &exchanges,
                            intent,
                            kind,
                            key.clone(),
                            CommandStatus::Rejected,
                            refused,
                        )
                        .await
                        .checked()?;
                        assert_eq!(link.boss_encounter_panel().summary, "A party member is still on cooldown for this boss.");
                        send(
                            &link,
                            &exchanges,
                            intent,
                            kind,
                            key.clone(),
                            CommandStatus::DuplicateReplay,
                            accepted.clone(),
                        )
                        .await
                        .checked()?;
                        assert_eq!(link.boss_encounter_panel().summary, summary);
                        send(
                            &link,
                            &exchanges,
                            intent,
                            kind,
                            key.clone(),
                            CommandStatus::Accepted,
                            vec![255],
                        )
                        .await
                        .checked()?;
                        assert_eq!(link.boss_encounter_panel().summary, summary);
                    }
                    link.boss_encounter_edit(0, "oteryn:creature.test".into());
                    link.boss_encounter_edit(1, "2".into());
                    link.boss_encounter_edit(2, "3".into());
                    let chest = wire::encode_reward_chest(
                        100,
                        &[wire::BossRewardChestEntry {
                            death: [7; 16],
                            boss_key: "boss:test".into(),
                            minted_at_unix_ms: 1,
                            expires_at_unix_ms: 1 + wire::BOSS_REWARD_EXPIRY_MS,
                            item_count: 2,
                        }],
                    )
                    .checked()?;
                    for (intent, kind, payload, reply, text) in [
                        (Intent::HazardQuery, 169, vec![], vec![5, 2], "Hazard: 2"),
                        (Intent::HazardSelect, 169, vec![3], vec![5, 3], "Hazard: 3"),
                        (
                            Intent::SlotsQuery,
                            491,
                            vec![0],
                            vec![0; 26],
                            "Boss slots: Updated",
                        ),
                        (
                            Intent::SlotEquip,
                            491,
                            [vec![1, 2], b"oteryn:creature.test".to_vec()].concat(),
                            vec![0; 26],
                            "Boss slots: Updated",
                        ),
                        (
                            Intent::SlotRemove,
                            491,
                            vec![2, 2],
                            vec![0; 26],
                            "Boss slots: Updated",
                        ),
                        (Intent::Rewards, 340, vec![], chest, "Test | Death:"),
                    ] {
                        send(
                            &link,
                            &exchanges,
                            intent,
                            kind,
                            payload.clone(),
                            CommandStatus::Accepted,
                            reply,
                        )
                        .await
                        .checked()?;
                        assert!(link.boss_encounter_panel().summary.contains(text));
                        let summary = link.boss_encounter_panel().summary;
                        send(
                            &link,
                            &exchanges,
                            intent,
                            kind,
                            payload.clone(),
                            CommandStatus::Rejected,
                            vec![],
                        )
                        .await
                        .checked()?;
                        assert_eq!(link.boss_encounter_panel().summary, summary);
                        send(
                            &link,
                            &exchanges,
                            intent,
                            kind,
                            payload,
                            CommandStatus::Accepted,
                            vec![255],
                        )
                        .await
                        .checked()?;
                        assert_eq!(link.boss_encounter_panel().summary, summary);
                    }
                    // Hold the transport failure until the pending state has been observed.
                    exchanges
                        .entries
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .push_back((
                            178,
                            wire::encode_boss_key("oteryn:creature.test").checked()?,
                            None,
                            vec![],
                        ));
                    link.boss_encounter_request(Intent::Enter);
                    assert!(link.boss_encounter_panel().pending);
                    exchanges.release.add_permits(1);
                    task.await.checked()?;
                    let ended = link.boss_encounter_panel();
                    assert!(!ended.pending && !ended.open && !ended.selected);
                    assert!(ended.fields.iter().all(String::is_empty));
                    assert!(
                        ended.summary.is_empty()
                            && ended.snapshot.is_none()
                            && ended.rewards.is_none()
                    );
                    assert!(ended.feedback.is_some_and(|v| v.contains("ended")));
                    let (commands, receiver) = tokio::sync::mpsc::unbounded_channel();
                    let reconnected = PlayLink {
                        owns_session: true,
                        commands,
                        mailbox: Arc::clone(&link.mailbox),
                    };
                    let reconnect = tokio::spawn(run_session(
                        Peer {
                            exchanges: Arc::clone(&exchanges),
                        },
                        receiver,
                        outbox,
                    ));
                    ready(&reconnected).await.checked()?;
                    assert!(reconnected.boss_encounter_panel().summary.is_empty());
                    reconnected.boss_encounter_edit(0, "boss:test".into());
                    send(
                        &reconnected,
                        &exchanges,
                        Intent::Enter,
                        178,
                        key,
                        CommandStatus::Accepted,
                        accepted,
                    )
                    .await
                    .checked()?;
                    assert!(
                        reconnected
                            .boss_encounter_panel()
                            .summary
                            .contains("accepted")
                    );
                    drop(reconnected);
                    reconnect.await.checked()?;
                    Ok::<(), Error>(())
                })
                .checked()?
                .checked()?;
            Ok(())
        })
        .checked()?
        .join()
        .map_err(|_| "boss activity test thread failed")
        .checked()?
}

#[test]
fn endgame_native_selection_submits_each_source_boss_and_browses_rewards() -> Result<(), Error> {
    use oteryn_client_ui::boss_encounter::EndgameChain;
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> Result<(), Error> {
            let runtime = oteryn_client_runtime::ClientRuntime::new().checked()?;
            runtime
                .block_on(async {
                    let exchanges = Arc::new(Script {
                        entries: Mutex::new(VecDeque::new()),
                        release: tokio::sync::Semaphore::new(0),
                    });
                    let (link, incoming, outbox) = play_channel();
                    assert!(!select_chain(&link, EndgameChain::SoulWar));
                    let task = tokio::spawn(run_session(
                        Peer {
                            exchanges: Arc::clone(&exchanges),
                        },
                        incoming,
                        outbox,
                    ));
                    ready(&link).await.checked()?;
                    for (chain, bosses) in [
                        (
                            EndgameChain::SoulWar,
                            vec![
                                "goshnar_s_cruelty",
                                "goshnar_s_greed",
                                "goshnar_s_hatred",
                                "goshnar_s_malice",
                                "goshnar_s_spite",
                                "goshnar_s_megalomania_purple",
                            ],
                        ),
                        (
                            EndgameChain::RottenBlood,
                            vec!["ichgahal", "murcion", "vemiath", "chagorz", "bakragore"],
                        ),
                    ] {
                        for boss in bosses {
                            assert!(select_chain(&link, chain));
                            let key = format!("oteryn:creature.{boss}");
                            assert_eq!(link.boss_encounter_panel().fields[0], key);
                            let lever_key = match (chain, boss) {
                                (EndgameChain::SoulWar, "goshnar_s_megalomania_purple") => {
                                    "oteryn:boss.goshnar_s_megalomania".into()
                                }
                                (EndgameChain::SoulWar, boss) => format!("oteryn:boss.{boss}"),
                                (EndgameChain::RottenBlood, _) => key.clone(),
                            };
                            let reply = wire::encode_boss_activity_reply(
                                &wire::BossActivityReply::Refused(
                                    wire::BossActivityRefusal::ContentUnavailable,
                                ),
                            )
                            .checked()?;
                            send(
                                &link,
                                &exchanges,
                                Intent::Enter,
                                178,
                                wire::encode_boss_key(&lever_key).checked()?,
                                CommandStatus::Rejected,
                                reply,
                            )
                            .await
                            .checked()?;
                            assert_eq!(
                                link.boss_encounter_panel().summary,
                                "This boss room is currently unavailable."
                            );
                            // An unavailable source room must remain a visible refusal, never
                            // advance local quest state or silently choose another boss.
                            assert_eq!(link.boss_encounter_panel().fields[0], key);
                        }
                        let chest = wire::encode_reward_chest(100, &[]).checked()?;
                        send(
                            &link,
                            &exchanges,
                            Intent::Rewards,
                            340,
                            vec![],
                            CommandStatus::Accepted,
                            chest,
                        )
                        .await
                        .checked()?;
                        assert!(link.boss_encounter_panel().rewards.is_some());
                    }
                    drop(link);
                    task.await.checked()?;
                    Ok::<(), Error>(())
                })
                .checked()?
                .checked()?;
            Ok(())
        })?
        .join()
        .map_err(|_| "endgame client selection thread panicked")?
}

#[test]
fn w11_client_soul_war_successful_chain() -> Result<(), Error> {
    use oteryn_client_ui::boss_encounter::EndgameChain;
    run_endgame_chain(
        EndgameChain::SoulWar,
        &[
            ("goshnar_s_cruelty", "oteryn:boss.goshnar_s_cruelty"),
            ("goshnar_s_greed", "oteryn:boss.goshnar_s_greed"),
            ("goshnar_s_hatred", "oteryn:boss.goshnar_s_hatred"),
            ("goshnar_s_malice", "oteryn:boss.goshnar_s_malice"),
            ("goshnar_s_spite", "oteryn:boss.goshnar_s_spite"),
            ("goshnar_s_megalomania_purple", "oteryn:boss.goshnar_s_megalomania"),
        ],
    )
}

#[test]
fn w11_client_rotten_blood_successful_chain() -> Result<(), Error> {
    use oteryn_client_ui::boss_encounter::EndgameChain;
    run_endgame_chain(
        EndgameChain::RottenBlood,
        &[
            ("ichgahal", "oteryn:creature.ichgahal"),
            ("murcion", "oteryn:creature.murcion"),
            ("vemiath", "oteryn:creature.vemiath"),
            ("chagorz", "oteryn:creature.chagorz"),
            ("bakragore", "oteryn:creature.bakragore"),
        ],
    )
}

fn run_endgame_chain(
    chain: oteryn_client_ui::boss_encounter::EndgameChain,
    bosses: &'static [(&str, &str)],
) -> Result<(), Error> {
    use oteryn_client_ui::boss_encounter::EndgameChain;
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            let runtime = oteryn_client_runtime::ClientRuntime::new().checked()?;
            runtime
                .block_on(async move {
                    let exchanges = Arc::new(Script {
                        entries: Mutex::new(VecDeque::new()),
                        release: tokio::sync::Semaphore::new(0),
                    });
                    let (link, incoming, outbox) = play_channel();
                    let task = tokio::spawn(run_session(
                        Peer {
                            exchanges: Arc::clone(&exchanges),
                        },
                        incoming,
                        outbox,
                    ));
                    ready(&link).await?;
                    for (index, &(boss, room_key)) in bosses.iter().enumerate() {
                        assert!(select_chain(&link, chain));
                        let selected = format!("oteryn:creature.{boss}");
                        assert_eq!(link.boss_encounter_panel().fields[0], selected);
                        let wins = u8::try_from(index + 1)?;
                        let mut handoff = [1; 16];
                        handoff[6] = 0x70;
                        handoff[8] = 0x80;
                        for (intent, command, deadline, summary) in [
                            (
                                Intent::Enter,
                                wire::COMMAND_TYPE_BOSS_LEVER,
                                Some(123),
                                "Boss entry accepted. Deadline: 123",
                            ),
                            (
                                Intent::Defeated,
                                wire::COMMAND_TYPE_BOSS_DEFEATED,
                                None,
                                "Boss return accepted",
                            ),
                        ] {
                            handoff[15] += 1;
                            handoff[14] = wins;
                            send(
                                &link,
                                &exchanges,
                                intent,
                                command,
                                wire::encode_boss_key(room_key).checked()?,
                                CommandStatus::Accepted,
                                wire::encode_boss_activity_reply(&wire::BossActivityReply::Accepted {
                                    handoff,
                                    deadline_unix_ms: deadline,
                                })
                                .checked()?,
                            )
                            .await?;
                            let panel = link.boss_encounter_panel();
                            assert_eq!(panel.summary, summary, "{boss}");
                            assert!(panel.feedback.is_none(), "{boss}");
                            assert_eq!(panel.fields[0], selected);
                        }

                        let final_boss = index + 1 == bosses.len();
                        let regular = if final_boss { 0 } else { wins };
                        let taints = match chain {
                            EndgameChain::SoulWar => wire::BossTaints {
                                soul_war: regular,
                                rotten_blood: 0,
                                rotten_blood_flags: 0,
                                rotten_blood_final: false,
                            },
                            EndgameChain::RottenBlood => wire::BossTaints {
                                soul_war: 0,
                                rotten_blood: regular,
                                rotten_blood_flags: (1 << regular) - 1,
                                rotten_blood_final: final_boss,
                            },
                        };
                        let mut status = wire::encode_cooldown_list(100, &[], false).checked()?;
                        wire::append_boss_taints(&mut status, taints).checked()?;
                        send(
                            &link,
                            &exchanges,
                            Intent::Refresh,
                            wire::COMMAND_TYPE_BOSS_COOLDOWNS,
                            vec![16, 1],
                            CommandStatus::Accepted,
                            status,
                        )
                        .await?;
                        assert_eq!(
                            link.boss_encounter_panel().snapshot.and_then(|s| s.taints),
                            Some(wire::Taints {
                                soul_war: taints.soul_war,
                                rotten_blood: taints.rotten_blood,
                                rotten_blood_flags: taints.rotten_blood_flags,
                                rotten_blood_final: taints.rotten_blood_final,
                            }),
                            "{boss}",
                        );
                    }
                    let defeated_key = match chain {
                        EndgameChain::SoulWar => "oteryn:creature.goshnar_s_megalomania_green",
                        EndgameChain::RottenBlood => "oteryn:creature.bakragore",
                    };
                    let reward = wire::BossRewardChestEntry {
                        death: [7; 16],
                        boss_key: defeated_key.into(),
                        minted_at_unix_ms: 99,
                        expires_at_unix_ms: 99 + wire::BOSS_REWARD_EXPIRY_MS,
                        item_count: 1,
                    };
                    send(
                        &link,
                        &exchanges,
                        Intent::Rewards,
                        wire::COMMAND_TYPE_BOSS_REWARD_OPEN,
                        vec![],
                        CommandStatus::Accepted,
                        wire::encode_reward_chest(100, std::slice::from_ref(&reward)).checked()?,
                    )
                    .await?;
                    let panel = link.boss_encounter_panel();
                    let expected = match chain {
                        EndgameChain::SoulWar => "Goshnar S Megalomania Green",
                        EndgameChain::RottenBlood => "Bakragore",
                    };
                    assert!(panel.summary.contains(expected));
                    assert_eq!(panel.rewards.ok_or("final boss reward view")?.entries, [reward]);
                    drop(link);
                    task.await.checked()?;
                    Ok::<(), Error>(())
                })
                .checked()?
        })?
        .join()
        .map_err(|_| "endgame success scenario thread panicked")?
}
