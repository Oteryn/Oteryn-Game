//! The content heights the reference client gives its fixed sidebar windows.
use super::*;

/// The least window height for the taller bundled widgets: in a lower one they would push the
/// containers and the trackers out of view.
pub(super) const TALL_WINDOW: f32 = 1200.;

// OTUI gives the outer size. Older profiles store a 75px body for the
// default collapsed list. Keep custom sizes and independent floating layouts.
pub(super) fn body_height(widget: Widget, saved: f32, floating: bool, available: f32) -> f32 {
    if Some(saved) != widget.content_height() {
        return saved;
    }
    let outer = match widget {
        Widget::BattleList | Widget::BattleExtra(_) if !floating && available >= 720. => {
            super::super::otui::BATTLE_H
        }
        Widget::Skills => super::super::otui::SKILLS_H,
        Widget::Vip => super::super::otui::VIP_H,
        Widget::AnalyticsSelector => super::super::otui::SELECTOR_H,
        _ => return saved,
    };
    (outer - HEADER - BORDER).max(MIN_CONTENT)
}

#[cfg(test)]
#[test]
fn selector_scroll_viewport_keeps_the_nine_standard_tools_visible() {
    let widget = Widget::AnalyticsSelector;
    let saved = widget.content_height().unwrap_or_default();
    for floating in [false, true] {
        let body = body_height(widget, saved, floating, 900.);
        let frame = HEADER + BORDER;
        assert_eq!(body + frame, 237.);
        let last_bottom = super::super::otui::SELECTOR_Y - HEADER + 9. * 20. + 8. * 2.;
        assert!(body >= last_bottom && body <= last_bottom + 2. + 22.);
        assert_eq!(body_height(widget, 180., floating, 900.), 180.);
    }
}

#[cfg(test)]
#[test]
fn native_height_respects_manual_heights_and_floating_battle_lists() {
    for id in [Widget::Skills, Widget::Vip] {
        assert_eq!(body_height(id, 200., false, 900.) + HEADER + BORDER, 150.);
        assert_eq!(body_height(id, 200., true, 900.) + HEADER + BORDER, 150.);
        assert_eq!(body_height(id, 189., false, 900.), 189.);
    }
    for list in [Widget::BattleList, Widget::BattleExtra(1)] {
        for viewport in [900., 1152., 1440.] {
            assert_eq!(
                body_height(list, 75., false, viewport) + HEADER + BORDER,
                166.
            );
        }
        assert_eq!(body_height(list, 75., false, 540.), 75.);
        assert_eq!(body_height(list, 99., false, 1152.), 99.);
        assert_eq!(body_height(list, 75., true, 1152.), 75.);
    }
}
