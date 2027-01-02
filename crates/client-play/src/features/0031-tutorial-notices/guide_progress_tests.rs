use super::*;
#[test]
fn guide_waits_for_server_and_deduplicates_visible_reads() -> Result<(), Box<dyn std::error::Error>>
{
    let (link, mut commands, outbox) = crate::play::play_channel();
    outbox.guide_initialize(true);
    link.notices_set_open(true);
    let PlayCommand::Feature(query) = commands.try_recv()? else {
        return Err("guide request".into());
    };
    assert_eq!(query.payload, [guide::SELECTOR, 0, 0]);
    let result = |read| GatedCommandResult {
        command_id: 1,
        server_sequence: 2,
        status: CommandStatus::Accepted,
        payload: guide::Progress { unlocked: 15, read }
            .encode()
            .unwrap_or_default(),
    };
    outbox.guide_reply(&query, &result(0));
    link.guide_request(16);
    assert!(commands.try_recv().is_err());
    link.guide_request(1);
    link.guide_request(1);
    let PlayCommand::Feature(mark) = commands.try_recv()? else {
        return Err("article acknowledgement".into());
    };
    assert!(commands.try_recv().is_err());
    assert_eq!(link.notices_panel().guide.read, 0);
    outbox.guide_reply(&mark, &result(1));
    assert_eq!(link.notices_panel().guide.read, 1);
    outbox.guide_initialize(false);
    assert_eq!(link.notices_panel().guide, GuideProgress::default());
    Ok(())
}
