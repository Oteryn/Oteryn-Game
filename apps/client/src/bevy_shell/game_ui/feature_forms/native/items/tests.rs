
use super::*;

#[test]
fn the_facts_of_a_timed_item_leave_out_what_the_server_does_not_know() {
    let known = "Revision 6 | Charges Some(8) | Remaining ms Some(14400000)\r\n\
                     Retired: false | Repair fee: 10000 gold";
    assert_eq!(
        details(known),
        "Charges: 8\nTime left: 4h 0min\nRepair fee: 10000 gold"
    );
    let unknown = "Revision 6 | Charges None | Remaining ms None\r\n\
                       Retired: true | Repair fee: 0 gold";
    assert_eq!(details(unknown), "This item is used up.");
    assert_eq!(details(""), "");
}

#[test]
fn an_item_from_its_own_menu_stays_chosen() {
    let shown = with_chosen(Vec::new(), 1, "77");
    assert_eq!(shown.len(), 1);
    assert!(shown[0].chosen);
    assert_eq!(shown[0].values, [(1, "77".to_owned())]);
    assert!(with_chosen(Vec::new(), 1, " ").is_empty());
}
