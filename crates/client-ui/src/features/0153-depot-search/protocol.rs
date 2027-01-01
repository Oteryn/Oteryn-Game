use super::DepotSearchPanel;
use oteryn_client_runtime::cui3::depot_search::{self, Reply, Request};
use oteryn_client_runtime::server_mechanic::{
    CommandStatus, ServerMechanicCommand, ServerMechanicResponse,
};
pub fn command(payload: Vec<u8>) -> ServerMechanicCommand {
    ServerMechanicCommand {
        capability: 153,
        command_type: 182,
        payload,
    }
}
pub fn search(p: &mut DepotSearchPanel) -> Option<ServerMechanicCommand> {
    let payload = depot_search::encode_request(Request::Search {
        client_id: p.item_id,
    })
    .ok()
    .or_else(|| {
        p.feedback = Some(tr!("Enter a valid item id").into());
        None
    })?;
    request(p, command(payload))
}
pub fn detail(p: &mut DepotSearchPanel) -> Option<ServerMechanicCommand> {
    let payload = depot_search::encode_request(Request::Detail {
        client_id: p.item_id,
        tier: p.tier,
    })
    .ok()?;
    request(p, command(payload))
}
pub fn request(
    p: &mut DepotSearchPanel,
    c: ServerMechanicCommand,
) -> Option<ServerMechanicCommand> {
    if !p.selected || p.pending {
        return None;
    }
    let asked = depot_search::decode_request(&c.payload);
    p.asked = asked.as_ref().ok().copied();
    match asked {
        Ok(Request::Search { client_id }) => p.item_id = client_id,
        Ok(Request::Detail { client_id, tier }) => {
            p.item_id = client_id;
            p.tier = tier;
        }
        _ => {}
    }
    p.pending = true;
    p.feedback = None;
    Some(c)
}
pub fn apply_result(p: &mut DepotSearchPanel, r: &ServerMechanicResponse) {
    p.pending = false;
    if !matches!(
        r.status,
        CommandStatus::Accepted | CommandStatus::DuplicateReplay
    ) || (r.status == CommandStatus::DuplicateReplay && r.payload.is_empty())
    {
        p.feedback = Some(
            if r.status == CommandStatus::DuplicateOutcomeExpired {
                tr!("The depot search result expired. Try the search again.")
            } else {
                tr!("The server refused the depot search.")
            }
            .into(),
        );
        return;
    }
    match depot_search::decode_reply(&r.payload) {
        Ok(v) => {
            keep(p, &v);
            show(p, v);
        }
        Err(_) => p.feedback = Some(tr!("The server returned invalid depot results").into()),
    }
}
/// What the window keeps of an answer: the whole list and the item looked up last.
fn keep(p: &mut DepotSearchPanel, v: &Reply) {
    use depot_search::Outcome;
    let asked = p.asked.take();
    match (v.outcome, asked) {
        (Outcome::Listed | Outcome::More, _) => {
            let after = match asked {
                Some(Request::Open { after }) => after,
                _ => 0,
            };
            if after == 0 {
                p.listed.clear();
            }
            p.listed.extend(v.results.iter().cloned());
            // A page that does not lead on ends the list.
            p.next_page = (v.results.last().map(|last| last.client_id))
                .filter(|last| v.outcome == Outcome::More && *last > after);
        }
        (Outcome::Found, _) => {
            p.located = v.results.first().cloned();
            // The server tells the places tier by tier.
            p.details = (p.located.iter())
                .flat_map(|item| {
                    item.tiers
                        .iter()
                        .rev()
                        .map(|tier| (item.client_id, tier.tier))
                })
                .collect();
        }
        (Outcome::Detailed, _) => {
            let Some(part) = v.results.first() else {
                return;
            };
            match &mut p.located {
                Some(item) if item.client_id == part.client_id => {
                    item.locations.extend(part.locations.iter().cloned());
                    item.locations_truncated |= part.locations_truncated;
                }
                other => *other = Some(part.clone()),
            }
        }
        // The list no longer tells what is there.
        (Outcome::Retrieved | Outcome::NotFound, Some(Request::Retrieve { client_id, .. })) => {
            p.next_page = Some(0);
            p.located = None;
            p.details.clear();
            p.look = Some(client_id);
        }
        (Outcome::NotFound, Some(Request::Search { .. } | Request::Detail { .. })) => {
            p.located = None;
            p.details.clear();
        }
        _ => {}
    }
}
fn show(p: &mut DepotSearchPanel, v: Reply) {
    match v {
        v if v.outcome == depot_search::Outcome::NoRoom
            && p.reply
                .as_ref()
                .is_some_and(|reply| !reply.results.is_empty()) =>
        {
            p.feedback = Some(tr!("Not enough inventory room to retrieve the items").into());
        }
        v => {
            p.reply = Some(v);
            p.feedback = None
        }
    }
}
#[cfg(test)]
// Direct fixture construction keeps the wire assertions readable.
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use oteryn_client_runtime::cui3::depot_search::{
        DepotBox, ItemLocation, MAX_RESULTS, Outcome, SearchResult, TierCount,
    };
    #[test]
    fn controls_encode_reply_and_refusal() {
        let mut p = DepotSearchPanel {
            selected: true,
            item_id: 100,
            ..Default::default()
        };
        let c = search(&mut p).unwrap();
        assert_eq!(
            depot_search::decode_request(&c.payload).unwrap(),
            Request::Search { client_id: 100 }
        );
        let wire = depot_search::encode_reply(&Reply {
            outcome: Outcome::Found,
            retrieved: 0,
            results: vec![SearchResult {
                client_id: 100,
                depot: 2,
                stash: 0,
                inbox: 0,
                locations: Vec::new(),
                locations_truncated: false,
                tiers: vec![TierCount { tier: 0, count: 2 }],
            }],
        })
        .unwrap();
        apply_result(
            &mut p,
            &ServerMechanicResponse {
                command_id: 1,
                status: CommandStatus::Accepted,
                server_sequence: 1,
                payload: wire,
            },
        );
        assert_eq!(p.reply.as_ref().unwrap().results[0].depot, 2);
        apply_result(
            &mut p,
            &ServerMechanicResponse {
                command_id: 2,
                status: CommandStatus::Rejected,
                server_sequence: 2,
                payload: vec![],
            },
        );
        assert!(p.feedback.unwrap().contains("refused"));
    }

    fn item(client_id: u32, depot: u32) -> SearchResult {
        SearchResult {
            client_id,
            depot,
            stash: 0,
            inbox: 0,
            locations: Vec::new(),
            locations_truncated: false,
            tiers: vec![TierCount {
                tier: 0,
                count: depot,
            }],
        }
    }
    fn answer(p: &mut DepotSearchPanel, outcome: Outcome, results: Vec<SearchResult>) {
        let payload = depot_search::encode_reply(&Reply {
            outcome,
            retrieved: u32::from(outcome == Outcome::Retrieved),
            results,
        })
        .unwrap();
        apply_result(
            p,
            &ServerMechanicResponse {
                command_id: 1,
                status: CommandStatus::Accepted,
                server_sequence: 1,
                payload,
            },
        );
    }
    /// Sends what the window asks by itself, and says what it was.
    fn ask(p: &mut DepotSearchPanel) -> Option<Request> {
        let next = p.next_request()?;
        let payload = depot_search::encode_request(next).unwrap();
        request(p, command(payload)).unwrap();
        Some(next)
    }
    #[test]
    fn the_list_reads_on_and_again_after_a_retrieval() {
        let mut p = DepotSearchPanel {
            selected: true,
            ..Default::default()
        };
        assert_eq!(ask(&mut p), None);
        p.read_again();
        assert_eq!(ask(&mut p), Some(Request::Open { after: 0 }));
        assert_eq!(ask(&mut p), None, "one request at a time");
        let page = (200..).take(MAX_RESULTS).map(|id| item(id, 1)).collect();
        answer(&mut p, Outcome::More, page);
        // A picked item goes before the next page.
        p.look = Some(200);
        assert_eq!(ask(&mut p), Some(Request::Search { client_id: 200 }));
        answer(&mut p, Outcome::Found, vec![item(200, 1)]);
        assert_eq!(p.located, Some(item(200, 1)));
        let places = Request::Detail {
            client_id: 200,
            tier: 0,
        };
        assert_eq!(ask(&mut p), Some(places));
        let mut detailed = item(200, 1);
        detailed.locations = vec![ItemLocation {
            depot_box: Some(DepotBox {
                town_id: 8,
                box_number: 3,
            }),
            path: vec![1],
            quantity: 1,
        }];
        answer(&mut p, Outcome::Detailed, vec![detailed.clone()]);
        assert_eq!(p.located, Some(detailed));
        assert_eq!(ask(&mut p), Some(Request::Open { after: 263 }));
        answer(&mut p, Outcome::Listed, vec![item(300, 1)]);
        assert_eq!(p.listed.len(), MAX_RESULTS + 1);
        assert_eq!(ask(&mut p), None);

        let all = Request::Retrieve {
            client_id: 200,
            all: true,
        };
        request(&mut p, command(depot_search::encode_request(all).unwrap())).unwrap();
        answer(&mut p, Outcome::Retrieved, Vec::new());
        assert_eq!(p.located, None);
        assert_eq!(ask(&mut p), Some(Request::Search { client_id: 200 }));
        answer(&mut p, Outcome::NotFound, Vec::new());
        assert_eq!(ask(&mut p), Some(Request::Open { after: 0 }));
        answer(&mut p, Outcome::Listed, vec![item(100, 2)]);
        assert_eq!(p.listed, [item(100, 2)]);
        assert_eq!(ask(&mut p), None);
    }
}
