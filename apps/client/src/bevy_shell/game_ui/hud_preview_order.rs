use super::Widget;

pub(super) fn rank(widget: Option<Widget>, name: Option<&str>) -> u8 {
    match (widget, name) {
        (Some(Widget::Skills), _) => 0,
        (None, Some(id)) if id.starts_with("quest.tracker.") => 1,
        (None, Some("prey.tracker")) => 2,
        (None, Some("imbuement_tracker.window")) => 3,
        (Some(Widget::Vip), _) => 4,
        _ => 5,
    }
}

#[test]
fn preview_dock_preserves_order_for_multiple_quest_trackers() {
    let mut ids = [
        (Some(Widget::Vip), None),
        (None, Some("imbuement_tracker.window")),
        (None, Some("quest.tracker.2")),
        (None, Some("prey.tracker")),
        (Some(Widget::Skills), None),
        (None, Some("quest.tracker.1")),
    ];
    ids.sort_by_key(|(widget, name)| rank(*widget, *name));
    assert_eq!(ids.map(|(w, n)| rank(w, n)), [0, 1, 1, 2, 3, 4]);
    assert_eq!(ids[1].1, Some("quest.tracker.2"));
}
