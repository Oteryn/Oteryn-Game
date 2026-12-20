use crate::play::play_channel;
use oteryn_client_ui::depot::{DepotPanel, Intent, request};
#[test]
fn depot_commands_require_authoritative_town_and_one_pending_request() {
    let mut p = DepotPanel {
        selected: true,
        ..Default::default()
    };
    assert!(request(&mut p, Intent::Withdraw(0)).is_none());
    assert!(
        request(
            &mut p,
            Intent::Browse {
                box_number: 1,
                page: 0
            }
        )
        .is_some()
    );
    assert!(
        request(
            &mut p,
            Intent::Browse {
                box_number: 2,
                page: 0
            }
        )
        .is_none()
    );
}
#[test]
fn depot_visible_panel_receives_authoritative_refusal() {
    let (link, _commands, outbox) = play_channel();
    outbox.depot_initialize(true);
    link.open_depot();
    assert!(link.depot_panel().pending);
    outbox.depot_result(None);
    assert!(!link.depot_panel().pending);
    assert!(link.depot_panel().feedback.contains("refused"));
}

#[test]
fn depot_town_selector_sends_field_7_when_627_selected() -> Result<(), Box<dyn std::error::Error>> {
    use crate::combat_input::PlayCommand;
    use oteryn_session::{CAPABILITY_DEPOT_V1, COMMAND_TYPE_DEPOT_INTENT};

    let (link, mut commands, outbox) = play_channel();
    outbox.depot_initialize(true);
    link.depot_request(Intent::BrowseTown(Some(6)));
    assert!(commands.try_recv().is_err());

    crate::play::mailbox::lock(&outbox.0)
        .depot
        .cross_town_selected = true;
    link.depot_request(Intent::BrowseTown(Some(6)));
    let PlayCommand::Feature(command) = commands.try_recv()? else {
        return Err("cross-town browse did not enqueue a feature command".into());
    };
    assert_eq!(command.capability, CAPABILITY_DEPOT_V1);
    assert_eq!(command.kind, COMMAND_TYPE_DEPOT_INTENT);
    assert_eq!(command.payload, [8, 1, 16, 1, 24, 0, 40, 0, 32, 6, 56, 1]);
    Ok(())
}
