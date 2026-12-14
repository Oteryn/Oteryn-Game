use super::TestResult;
use super::fixture::{Harness, debug, id, run};
use crate::chat::relay::{RelayKey, RelayKeyRing};
use crate::gameplay_transport::chat_relay::{ChatRelay, holder_test};

#[test]
fn chat_relay_runtime_wait_releases_a_stalled_listener_slot() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::item_look_fixtures::large_stack(|| {
        run(async |admin| {
            let h = Harness::create(admin, "chat_relay_holder", false).await?;
            let result = async {
                let keys = RelayKeyRing::new(vec![RelayKey::new(1, 0, [19; 32])]).map_err(debug)?;
                let options = h
                    .root
                    .chat_relay_connect_options()
                    .ok_or("relay endpoint")?;
                let relay = ChatRelay::new(keys, id(42), options).map_err(debug)?;
                holder_test::stalled_listener_releases_its_pool_slot(&relay, &h.pool).await
            }
            .await;
            h.cleanup().await?;
            result
        })
    })
}
