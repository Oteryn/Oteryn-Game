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

#[path = "wire.rs"]
mod wire;

#[test]
fn cross_town_depot_round_trip_through_session() -> Result<(), wire::Error> {
    depot_session(true)
}

#[test]
fn depot_without_town_keeps_legacy_bytes() -> Result<(), wire::Error> {
    depot_session(false)
}

fn depot_session(cross_town: bool) -> Result<(), wire::Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?;
            runtime.block_on(async {
                tokio::time::timeout(
                    std::time::Duration::from_secs(5),
                    depot_exchanges(cross_town),
                )
                .await?
            })
        })?
        .join()
        .map_err(|_| "depot session thread panicked")?
}

async fn depot_exchanges(cross_town: bool) -> Result<(), wire::Error> {
    const THAIS: u16 = 8;
    const CARLIN: u16 = 6;
    const LOCAL_OPEN: &[u8] = &[8, 1, 16, 1, 24, 0, 40, 0];
    const CARLIN_OPEN: &[u8] = &[8, 1, 16, 1, 24, 0, 40, 0, 32, 6, 56, 1];
    const CARLIN_PAGE: &[u8] = &[8, 1, 16, 2, 24, 1, 40, 0, 32, 6, 56, 1];

    let (session, mut peer) = wire::admit(cross_town).await?;
    let selected = session.selected_capabilities().to_vec();
    let (link, commands, outbox) = play_channel();
    let task = tokio::spawn(crate::play::run_session(session, commands, outbox));
    loop {
        let panel = link.depot_panel();
        if panel.selected && panel.cross_town_selected == cross_town {
            break;
        }
        tokio::task::yield_now().await;
    }

    let mut exchanges = vec![(Intent::BrowseLocal, LOCAL_OPEN, THAIS)];
    if cross_town {
        exchanges.extend([
            (Intent::BrowseTown(Some(CARLIN)), CARLIN_OPEN, CARLIN),
            (
                Intent::Browse {
                    box_number: 2,
                    page: 1,
                },
                CARLIN_PAGE,
                CARLIN,
            ),
            (Intent::BrowseLocal, LOCAL_OPEN, THAIS),
        ]);
    } else {
        link.depot_request(Intent::BrowseTown(Some(CARLIN)));
        assert!(!link.depot_panel().pending);
    }
    for (index, (intent, expected, town)) in exchanges.into_iter().enumerate() {
        link.depot_request(intent);
        assert!(link.depot_panel().pending);
        let sequence = u64::try_from(index)? + 1;
        let reply = wire::reply(&mut peer, &selected, sequence, expected, town).await?;
        while link.depot_panel().pending {
            tokio::task::yield_now().await;
        }
        assert_eq!(link.depot_panel().reply, Some(reply));
    }
    drop(link);
    task.await?;
    Ok(())
}
