
use super::*;
type TestResult = Result<(), Box<dyn std::error::Error>>;

#[test]
fn help_topics_navigate_and_show_the_local_guide_text() -> TestResult {
    let mut app = super::super::tests::app(Page::Help, None)?;
    for topic in Topic::ALL {
        let button = app.world_mut().spawn(Pick(topic)).observe(pick).id();
        app.world_mut().trigger(Activate { entity: button });
        assert_eq!(
            app.world().resource::<OptionsState>().help_topic,
            Some(topic)
        );
        let owner = app.world().non_send::<HostOwner>();
        assert!(!owner.settings.help_text(topic).is_empty());
    }
    Ok(())
}
