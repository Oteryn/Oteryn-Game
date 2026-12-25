//! An empty Cyclopedia tracker owner for the Bestiary Track Kills checkbox tests.
use oteryn_client_runtime::cyclopedia_tracker as tracker;

pub(super) fn initialize_empty(
    outbox: &crate::play::Outbox,
) -> Result<(), Box<dyn std::error::Error>> {
    outbox.bevy_cyclopedia_tracker_initialize();
    outbox.bevy_cyclopedia_tracker_push(
        tracker::encode_domain_snapshot(
            &tracker::TrackerSnapshot {
                boss: false,
                entries: vec![],
            },
            &tracker::TrackerSnapshot {
                boss: true,
                entries: vec![],
            },
        )
        .ok_or("empty tracker snapshot")?,
    );
    Ok(())
}
