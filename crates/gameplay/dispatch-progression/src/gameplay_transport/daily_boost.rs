//! BOOSTED-1: the committed World/server-save choice shared by queries, kills and home spawns.

use oteryn_protocol_oteryn::daily_boost as wire;

#[derive(Debug)]
pub enum DailyBoostReply {
    Rejected,
    Busy,
    Payload(Vec<u8>),
    Unavailable,
}

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static PRE_DAILY_BOOST_REPLY: oteryn_gameplay_dispatch_core::gameplay_transport::logout::RetryBarrier;
}

pub fn offered(
    base: &[oteryn_gameplay_dispatch_core::gameplay_transport::capabilities::OfferedCapability],
    available: bool,
) -> Vec<oteryn_gameplay_dispatch_core::gameplay_transport::capabilities::OfferedCapability> {
    let mut offers: Vec<_> = base
        .iter()
        .copied()
        .filter(|c| c.id != wire::CAPABILITY_DAILY_BOOST_V1)
        .collect();
    if available {
        let at = offers.partition_point(|c| c.id < wire::CAPABILITY_DAILY_BOOST_V1);
        offers.insert(
            at,
            oteryn_gameplay_dispatch_core::gameplay_transport::capabilities::OfferedCapability {
                id: wire::CAPABILITY_DAILY_BOOST_V1,
                requires: &[],
            },
        );
    }
    offers
}
