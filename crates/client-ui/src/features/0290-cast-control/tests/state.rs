use super::*;
#[test]
fn s17a_native_start_update_stop_use_confirmed_revision() -> Result<(), &'static str> {
    let mut panel = Panel {
        selected: true,
        ..Default::default()
    };
    assert_eq!(panel.delay, 0);
    assert!(!panel.active);
    assert!(matches!(
        panel.command(0)?,
        Message::Start {
            revision: 0,
            delay: 0,
            ..
        }
    ));
    panel.apply(Message::CasterState {
        cast_id: [7; 16],
        revision: 4,
        epoch: 2,
        delay: 30,
        count: 3,
    })?;
    assert!(panel.text().contains("3 viewers"));
    // The draft of the next settings is not what the cast runs with.
    panel.sent_cap = Some(10);
    panel.apply(Message::CasterState {
        cast_id: [7; 16],
        revision: 4,
        epoch: 2,
        delay: 30,
        count: 3,
    })?;
    panel.delay = 60;
    panel.cap = 20;
    assert!(panel.text().contains("delay 30 s · limit 10"));
    assert!(matches!(
        panel.command(0)?,
        Message::Update { revision: 4, .. }
    ));
    assert_eq!(panel.command(1)?, Message::Stop { revision: 4 });
    panel.delay = 301;
    assert!(panel.command(0).is_err());
    panel.feedback = "Cast unavailable".into();
    panel.apply(Message::End)?;
    assert!(!panel.active);
    assert_eq!(panel.revision, 0);
    assert!(panel.feedback.is_empty());
    assert!(
        panel
            .apply(Message::Chat("wrong direction".into()))
            .is_err()
    );
    Ok(())
}
