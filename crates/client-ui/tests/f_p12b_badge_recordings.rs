use oteryn_client_runtime::raw_feature::{CommandStatus, GatedCommandResult};
use oteryn_client_ui::cyclopedia_character::{
    BadgeFilter, CyclopediaCharacterPanel, Intent, PreparedRequest, badge_rows,
};

// Command 387 payloads from the dispatch PostgreSQL lost-reply case. The owner
// earned grades 1 and 2 and hid grade 1. The consenting viewer received grade 2.
const SELF_REPLY: &[u8] = &[0xf0, 2, 6, 7, 1, 6];
const VIEWER_REPLY: &[u8] = &[0xf0, 1, 7, 0];
const OWNER: [u8; 16] = [41, 2, 3, 4, 5, 6, 0x70, 8, 0x80, 10, 11, 12, 13, 14, 15, 41];

#[test]
fn recorded_badge_replies_restore_earned_and_hidden_views_after_reconnect()
-> Result<(), &'static str> {
    let new_panel = || CyclopediaCharacterPanel {
        selected: true,
        ..Default::default()
    };
    let mut own = new_panel();
    let mut viewer = new_panel();
    let own_query = [0xf0, 0];
    let mut viewer_query = vec![0xf0, 1];
    viewer_query.extend(OWNER);
    for generation in 1..=2 {
        if generation == 2 {
            own = new_panel();
            viewer = new_panel();
        }
        viewer.change_target(Some(OWNER));
        for (panel, query, payload, earned, hidden) in [
            (
                &mut own,
                own_query.as_slice(),
                SELF_REPLY,
                &[6, 7][..],
                &[6][..],
            ),
            (
                &mut viewer,
                viewer_query.as_slice(),
                VIEWER_REPLY,
                &[7][..],
                &[][..],
            ),
        ] {
            assert!(panel.badges.is_none());
            assert!(!panel.badge_visibility_known);
            let request = PreparedRequest::character(panel, Intent::Badges).ok_or("badge query")?;
            assert_eq!(request.command().kind, 387);
            assert_eq!(request.command().payload, query);
            request.mark_pending(panel);
            request.apply_reply(
                panel,
                None,
                &GatedCommandResult {
                    command_id: 1,
                    server_sequence: generation,
                    status: CommandStatus::Accepted,
                    payload: payload.to_vec(),
                },
                false,
            );
            assert!(!panel.pending);
            assert_eq!(panel.badges.as_deref(), Some(earned));
            assert!(panel.badge_visibility_known);
            for (filter, expected) in [
                (BadgeFilter::Earned, earned),
                (BadgeFilter::HiddenPublic, hidden),
                (BadgeFilter::Public, &[7][..]),
            ] {
                panel.badge_filter = filter;
                let ids: Vec<_> = badge_rows(panel).into_iter().map(|row| row.id).collect();
                assert_eq!(ids, expected, "{filter:?} in connection {generation}");
            }
        }
        assert!(
            PreparedRequest::character(
                &viewer,
                Intent::SetBadgeVisibility {
                    badge: 7,
                    public: false,
                }
            )
            .is_none()
        );
    }
    Ok(())
}
