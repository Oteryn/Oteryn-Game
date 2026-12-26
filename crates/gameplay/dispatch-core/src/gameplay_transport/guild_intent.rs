//! Core part of `gameplay_transport::guild_intent`, moved unchanged from `oteryn-gameplay-dispatch`.

#[derive(Debug)]
pub enum GuildReply {
    Rejected,
    Payload(Vec<u8>),
    Unavailable,
}
