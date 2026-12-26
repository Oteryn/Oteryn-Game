//! Core part of `gameplay_transport::actor_spell::training_save`, moved unchanged from `oteryn-gameplay-dispatch`.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrainingSave {
    NotApplicable,
    Saved,
    FencedOut,
    Unknown,
}
