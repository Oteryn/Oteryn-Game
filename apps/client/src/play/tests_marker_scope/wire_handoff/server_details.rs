use super::{
    DuplexStream, Error, admit, id, join, play_channel, read_frame, run_session, scenario, wire,
    write_frame,
};
use crate::play::{FeatureForm, PlayLink};
use oteryn_protocol_oteryn::{depot_search as depot, guild_bank as bank, guild_war as war};

pub(super) fn form(link: &PlayLink, title: &str) -> Result<FeatureForm, Error> {
    FeatureForm::all()
        .iter()
        .copied()
        .find(|form| form.title(link) == title)
        .ok_or_else(|| format!("missing form {title}").into())
}

async fn connected(caps: &[u32]) -> Result<(PlayLink, DuplexStream), Error> {
    let (client, mut peer) = tokio::io::duplex(256 * 1024);
    let (session, joined) = tokio::join!(
        admit(client, oteryn_session::CLIENT_SUPPORTED_CAPABILITIES),
        join(&mut peer, caps)
    );
    joined?;
    let (link, commands, outbox) = play_channel();
    tokio::spawn(run_session(session?, commands, outbox));
    Ok((link, peer))
}

async fn reply(peer: &mut DuplexStream, kind: u32, payload: &[u8]) -> Result<Vec<u8>, Error> {
    exchange(peer, kind, wire::CommandStatus::Accepted, payload).await
}

async fn exchange(
    peer: &mut DuplexStream,
    kind: u32,
    status: wire::CommandStatus,
    payload: &[u8],
) -> Result<Vec<u8>, Error> {
    let frame = read_frame(peer).await?;
    let command = wire::decode_wire_envelope(&frame)?.client_command(1)?;
    assert_eq!(command.command_type, kind);
    write_frame(
        peer,
        &wire::encode_command_result(1, command.command_id, command.command_id, status, payload)?,
    )
    .await?;
    Ok(command.payload.to_vec())
}

#[test]
fn s6nsb_guild_bank_identifies_war_and_preserves_legacy_actor() -> Result<(), Error> {
    scenario(async {
        for detail in [true, false] {
            let mut caps = vec![bank::CAPABILITY_GUILD_BANK_V1];
            if detail {
                caps.push(bank::CAPABILITY_GUILD_BANK_ENTRY_SOURCE_V1);
            }
            let (link, mut peer) = connected(&caps).await?;
            while !link.guild_bank_panel().selected {
                tokio::task::yield_now().await;
            }
            link.guild_bank_open();
            let view = form(&link, "Guild bank")?;
            let button = link
                .feature_form_view(view)
                .buttons
                .iter()
                .position(|label| *label == "Refresh")
                .ok_or("Refresh")?;
            link.feature_form_submit(
                view,
                button,
                vec!["05050505-0505-7005-8005-050505050505".into()],
            );
            let payload = bank::encode_guild_bank_reply(&bank::GuildBankReply {
                code: 1,
                bank_balance: 0,
                guild_balance: 100,
                claim: 0,
                entries: vec![bank::GuildBankEntry {
                    ordinal: 1,
                    kind: 2,
                    amount: 20,
                    before: 120,
                    after: 100,
                    source: if detail {
                        bank::GuildBankEntrySource::War(id(6))
                    } else {
                        bank::GuildBankEntrySource::Actor(id(6))
                    },
                }],
                next: None,
                claims: vec![],
                next_claim: None,
            })
            .map_err(|e| format!("{e:?}"))?;
            let query = reply(&mut peer, bank::COMMAND_TYPE_GUILD_BANK_QUERY, &payload).await?;
            assert_eq!(
                bank::decode_guild_bank_query(&query)
                    .map_err(|e| format!("{e:?}"))?
                    .guild,
                Some(id(5))
            );
            while link.guild_bank_panel().pending {
                tokio::task::yield_now().await;
            }
            let text = link.feature_form_view(view).text;
            let expected = if detail {
                "War reserve 20 (120 → 100) — War: 06060606-0606-7006-8006-060606060606"
            } else {
                "Withdrawal 20 (120 → 100) — Actor: 06060606060670068006060606060606"
            };
            assert!(text.contains(expected), "{text}");
        }
        Ok(())
    })
}

#[test]
fn s6nsb_guild_war_confirms_explicit_stakes_and_keeps_symmetric_default() -> Result<(), Error> {
    scenario(async {
        for detail in [true, false] {
            let mut caps = vec![
                war::CAPABILITY_GUILD_WAR_V1,
                war::CAPABILITY_GUILD_WAR_ESCROW_V1,
            ];
            if detail {
                caps.push(war::CAPABILITY_GUILD_WAR_STAKES_V1);
            }
            let (link, mut peer) = connected(&caps).await?;
            while !link.guild_war_panel().selected {
                tokio::task::yield_now().await;
            }
            link.guild_war_open();
            let form = form(&link, "Guild wars")?;
            let declaring = 50;
            for opposing in [None, Some(0), Some(70)] {
                if opposing.is_some() && !detail {
                    continue;
                }
                let mut draft = vec![
                    "05050505-0505-7005-8005-050505050505".into(),
                    "10".into(),
                    "7".into(),
                    declaring.to_string(),
                ];
                if detail {
                    draft.push(
                        opposing
                            .map(|gold: u32| gold.to_string())
                            .unwrap_or_default(),
                    );
                }
                assert_eq!(link.feature_form_view(form).labels.len(), draft.len());
                link.feature_form_submit(form, 0, draft);
                let stakes = opposing.map(|opposing| war::GuildWarStakes {
                    declaring,
                    opposing,
                });
                let payload = war::encode_guild_war_result(&war::GuildWarResult {
                    code: 1,
                    war: id(6),
                    stakes,
                })
                .map_err(|e| format!("{e:?}"))?;
                let request =
                    reply(&mut peer, war::COMMAND_TYPE_GUILD_WAR_INTENT, &payload).await?;
                let expected = match stakes {
                    Some(stakes) => war::GuildWarIntent::DeclareWithStakes {
                        opponent: id(5),
                        frag_limit: 10,
                        duration_days: 7,
                        stakes,
                    },
                    None => war::GuildWarIntent::DeclareStaked {
                        opponent: id(5),
                        frag_limit: 10,
                        duration_days: 7,
                        stake_gold: declaring,
                    },
                };
                assert_eq!(
                    war::decode_guild_war_intent(&request).map_err(|e| format!("{e:?}"))?,
                    expected
                );
                while link.guild_war_panel().pending {
                    tokio::task::yield_now().await;
                }
                let text = link.feature_form_view(form).text;
                assert!(text.contains("War UUID:"), "{text}");
                if let Some(stakes) = stakes {
                    assert!(text.contains("Declaring guild stake: 50 gold"), "{text}");
                    assert!(
                        text.contains(&format!("Opposing guild stake: {} gold", stakes.opposing)),
                        "{text}"
                    );
                } else {
                    assert!(!text.contains("Opposing guild stake"), "{text}");
                }
            }
        }
        Ok(())
    })
}

#[test]
fn s6nsb_depot_detail_shows_depot_and_inbox_locations_with_legacy_totals() -> Result<(), Error> {
    use crate::play::feature_0153_depot_search::view::native;
    scenario(async {
        for detail in [true, false] {
            let mut caps = vec![depot::CAPABILITY_DEPOT_SEARCH_V1];
            if detail {
                caps.push(depot::CAPABILITY_DEPOT_SEARCH_LOCATIONS_V1);
            }
            let (link, mut peer) = connected(&caps).await?;
            while !link.depot_search_panel().selected {
                tokio::task::yield_now().await;
            }
            let inputs = native::Inputs::default();
            let mut row = depot::SearchResult {
                client_id: 100,
                depot: 1,
                stash: 2,
                inbox: 3,
                tiers: vec![depot::TierCount { tier: 2, count: 6 }],
                locations: vec![],
                locations_truncated: false,
            };
            native::submit(&link, &inputs);
            let found = depot::encode_reply(&depot::Reply {
                outcome: depot::Outcome::Found,
                retrieved: 0,
                results: vec![row.clone()],
            })
            .map_err(|e| format!("{e:?}"))?;
            let request = reply(&mut peer, depot::COMMAND_TYPE_DEPOT_SEARCH, &found).await?;
            assert_eq!(
                depot::decode_request(&request).map_err(|e| format!("{e:?}"))?,
                depot::Request::Search { client_id: 100 }
            );
            while link.depot_search_panel().pending {
                tokio::task::yield_now().await;
            }
            link.depot_search_request(
                depot::encode_request(depot::Request::Detail {
                    client_id: 100,
                    tier: 2,
                })
                .map_err(|e| format!("{e:?}"))?,
            );
            if detail {
                row.locations = vec![
                    depot::ItemLocation {
                        depot_box: Some(depot::DepotBox {
                            town_id: 2,
                            box_number: 4,
                        }),
                        path: vec![8, 11],
                        quantity: 1,
                    },
                    depot::ItemLocation {
                        depot_box: None,
                        path: vec![9],
                        quantity: 2,
                    },
                ];
                row.locations_truncated = true;
            }
            let details = depot::encode_reply(&depot::Reply {
                outcome: depot::Outcome::Detailed,
                retrieved: 0,
                results: vec![row],
            })
            .map_err(|e| format!("{e:?}"))?;
            let request = reply(&mut peer, depot::COMMAND_TYPE_DEPOT_SEARCH, &details).await?;
            assert_eq!(
                depot::decode_request(&request).map_err(|e| format!("{e:?}"))?,
                depot::Request::Detail {
                    client_id: 100,
                    tier: 2
                }
            );
            while link.depot_search_panel().pending {
                tokio::task::yield_now().await;
            }
            let text = native::presentation(&link.depot_search_panel());
            assert!(text.contains("Selected tier: 2"), "{text}");
            assert!(
                text.contains("depot 1, stash 2, inbox 3; total 6"),
                "{text}"
            );
            if detail {
                assert!(
                    text.contains("Depot town 2, box 4 · placement 8 / 11 · quantity 1"),
                    "{text}"
                );
                assert!(text.contains("Inbox · placement 9 · quantity 2"), "{text}");
                assert!(text.contains("More matching locations"), "{text}");
            } else {
                assert!(
                    !text.contains("placement") && !text.contains("More matching locations"),
                    "{text}"
                );
            }
        }
        Ok(())
    })
}

#[test]
fn s6nsb_move_out_refusal_replaces_stale_status_when_negotiated() -> Result<(), Error> {
    use oteryn_protocol_oteryn::{
        house_move_out as move_out,
        refusal_detail::{RefusalDetail, append_command_refusal_detail},
    };
    scenario(async {
        const HOUSE: &str = "oteryn:content.house.audit";
        for detail in [true, false] {
            let mut caps = vec![move_out::CAPABILITY_HOUSE_MOVE_OUT_V1];
            if detail {
                caps.extend([66, 744]);
            }
            let (link, mut peer) = connected(&caps).await?;
            while !link.house_move_out_panel().selected {
                tokio::task::yield_now().await;
            }
            link.house_move_out_open();
            let form = form(&link, "House move-out")?;
            link.feature_form_submit(form, 0, vec![HOUSE.into()]);
            let snapshot = move_out::encode_house_move_out_reply(&move_out::HouseMoveOutReply {
                operation: None,
                state: 0,
                due_at_unix_ms: 0,
                census_count: 0,
                delivered: 0,
            })
            .map_err(|e| format!("{e:?}"))?;
            reply(
                &mut peer,
                move_out::COMMAND_TYPE_HOUSE_MOVE_OUT_QUERY,
                &snapshot,
            )
            .await?;
            while link.house_move_out_panel().pending {
                tokio::task::yield_now().await;
            }
            assert!(link.feature_form_view(form).text.contains("No notice"));
            link.feature_form_submit(form, 1, vec![HOUSE.into(), "1800000000000".into()]);
            let reason = RefusalDetail::NotHouseOwner;
            let mut refusal = Vec::new();
            append_command_refusal_detail(&mut refusal, &caps, reason);
            let request = exchange(
                &mut peer,
                move_out::COMMAND_TYPE_HOUSE_MOVE_OUT,
                wire::CommandStatus::Rejected,
                &refusal,
            )
            .await?;
            assert_eq!(
                move_out::decode_house_move_out_request(&request).map_err(|e| format!("{e:?}"))?,
                move_out::HouseMoveOutRequest {
                    house: HOUSE.into(),
                    action: 1,
                    due_at_unix_ms: 1_800_000_000_000
                }
            );
            while link.house_move_out_panel().pending {
                tokio::task::yield_now().await;
            }
            let text = link.feature_form_view(form).text;
            assert!(
                text.contains(if detail {
                    reason.reference_message()
                } else {
                    "The server refused the request"
                }),
                "{text}"
            );
            assert_eq!(text.contains("No notice"), !detail, "{text}");
        }
        Ok(())
    })
}
