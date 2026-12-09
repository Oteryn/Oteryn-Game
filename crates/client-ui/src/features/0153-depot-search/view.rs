use oteryn_client_runtime::cui3::depot_search::Outcome;
use std::fmt::Write;
pub fn panel_text(p: &super::DepotSearchPanel) -> String {
    let mut s = lfmt!(
        "Depot Search\nItem id: {}\nSelected tier: {}\nRetrieve one retrieves one unit. Retrieve all includes every tier of the selected item.",
        p.item_id,
        p.tier
    );
    if let Some(r) = &p.reply {
        let outcome = match r.outcome {
            Outcome::Found => tr!("Item found"),
            Outcome::Retrieved => tr!("Items retrieved"),
            Outcome::NotFound => tr!("No matching items in depot, stash or inbox"),
            Outcome::NoRoom => tr!("Not enough inventory room to retrieve the items"),
            Outcome::Rejected => tr!("The server refused the depot action"),
            Outcome::Listed => tr!("Depot holdings listed"),
            Outcome::More => tr!("Depot holdings listed, with more results available"),
            Outcome::Detailed => tr!("Selected item tier details"),
        };
        let _ = lwriteln!(s, "\nResult: {}\nRetrieved: {}", outcome, r.retrieved);
        if r.outcome == Outcome::More {
            s.push_str(tr!("\nMore results: Next page"));
        }
        if r.outcome == Outcome::Listed && r.results.is_empty() {
            s.push_str(tr!("\nNo matching holdings on this page"));
        }
        for (index, x) in r.results.iter().enumerate() {
            let _ = lwrite!(
                s,
                "\nRow {index} | Item {}: depot {}, stash {}, inbox {}; total {}",
                x.client_id,
                x.depot,
                x.stash,
                x.inbox,
                u64::from(x.depot) + u64::from(x.stash) + u64::from(x.inbox),
                index = index
            );
            for t in &x.tiers {
                let _ = lwrite!(s, "; tier {} x{}", t.tier, t.count);
            }
            for location in &x.locations {
                let root = match location.depot_box {
                    Some(depot) => lfmt!("Depot town {}, box {}", depot.town_id, depot.box_number),
                    None => tr!("Inbox").into(),
                };
                let path = location
                    .path
                    .iter()
                    .map(u64::to_string)
                    .collect::<Vec<_>>()
                    .join(" / ");
                let _ = lwrite!(
                    s,
                    "\n{} · placement {} · quantity {}",
                    root,
                    path,
                    location.quantity
                );
            }
            if x.locations_truncated {
                s.push_str(tr!("\nMore matching locations"));
            }
        }
    }
    if let Some(f) = &p.feedback {
        let _ = write!(s, "\n{f}");
    }
    s
}
