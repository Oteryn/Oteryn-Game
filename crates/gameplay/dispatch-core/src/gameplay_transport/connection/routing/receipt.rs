//! The original wire of a command whose receipt read missed, for the turn that runs it.

use crate::foundation::CommandRef;

pub struct ProbedCommand {
    pub reference: CommandRef,
    pub command_type: u32,
    pub payload: Vec<u8>,
}

tokio::task_local! {
    // The miss carried into the live route. The original wire is evidence for the
    // writer's receipt only. All authority still comes from the writer fence.
    pub static PROBED_COMMAND: ProbedCommand;
}

pub fn probed(reference: CommandRef) -> bool {
    PROBED_COMMAND
        .try_with(|command| command.reference == reference)
        .unwrap_or(false)
}

pub fn original_wire(reference: CommandRef, command_type: u32) -> Option<Vec<u8>> {
    PROBED_COMMAND
        .try_with(|command| {
            (command.reference == reference && command.command_type == command_type)
                .then(|| command.payload.clone())
        })
        .ok()
        .flatten()
}

pub fn probed_wire(reference: CommandRef) -> Option<Vec<u8>> {
    PROBED_COMMAND
        .try_with(|command| (command.reference == reference).then(|| command.payload.clone()))
        .ok()
        .flatten()
}
