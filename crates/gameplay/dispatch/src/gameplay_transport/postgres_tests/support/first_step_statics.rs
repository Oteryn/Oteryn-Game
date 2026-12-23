//! One-time content parsing that a process otherwise pays inside its first STEP.
use super::TestResult;

/// Loads the static catalogues the first STEP reads while it holds the durability
/// holder. A debug build takes about a second to parse them, which is the whole
/// command window of that STEP. This keeps the first parse out of the budget; the
/// STEP itself still runs through the real owner and its own deadline.
pub(super) fn load_first_step_statics(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
) -> TestResult {
    let _callbacks = owner.callback_content();
    // A bundle STEP looks up the outfit disguises, which parses every reward callback document.
    oteryn_gameplay_quests::quest::item_disguises::rules().ok_or("item disguise rules")?;
    crate::movement::speed::StepSpeedTable::embedded().ok_or("step speed table")?;
    Ok(())
}
