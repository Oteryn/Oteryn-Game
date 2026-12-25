use super::*;

#[test]
fn an_aim_button_during_a_draft_aims_the_drafted_spell() -> TestResult {
    use crate::play::{BarAction, SpellAim};
    let (mut app, _) = super::super::super::tests::fixture()?;
    let mut draft = Some(vec![BarAction::Spell {
        name: "Mending".into(),
        words: "exura".into(),
        aim: SpellAim::Target,
    }]);
    let mut owner = app.world_mut().non_send_mut::<HostOwner>();
    super::super::assign::apply(&mut owner, 0, Edit::AimSelfOrigin, &[], &mut draft);
    assert!(matches!(
        draft.as_deref(),
        Some([BarAction::Spell {
            aim: SpellAim::SelfOrigin,
            ..
        }])
    ));
    Ok(())
}
