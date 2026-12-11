use crate::node::config::{NodeConfig, tests::NODE};

#[test]
fn metrics_config_defaults_off_and_requires_loopback() -> Result<(), Box<dyn std::error::Error>> {
    assert!(NodeConfig::parse(NODE.as_bytes())?.metrics.is_none());
    for address in ["127.0.0.1:9400", "[::1]:9400"] {
        let document = format!("{NODE}\n[metrics]\naddress = \"{address}\"\n");
        let config = NodeConfig::parse(document.as_bytes())?;
        assert_eq!(
            config.metrics.ok_or("missing metrics config")?.address,
            address.parse()?
        );
    }
    let document = format!("{NODE}\n[metrics]\naddress = \"0.0.0.0:9400\"\n");
    assert_eq!(
        NodeConfig::parse(document.as_bytes())
            .err()
            .map(|error| error.key),
        Some("metrics.address")
    );
    Ok(())
}
