//! Core part of `gameplay_transport::attack::equipped_offence`, moved unchanged from `oteryn-gameplay-dispatch`.

#[derive(Debug, Clone, Copy, Default)]
pub struct HitModifiers {
    pub critical: bool,
    pub fatal: bool,
    pub perfect_shot: bool,
}
