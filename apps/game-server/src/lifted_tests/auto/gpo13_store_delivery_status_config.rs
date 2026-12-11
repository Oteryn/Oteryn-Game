use crate::node::config::{NodeConfig, tests::NODE};

#[test]
fn gpo13_delivery_status_scan_defaults_off_and_requires_explicit_node_opt_in()
-> Result<(), Box<dyn std::error::Error>> {
    assert!(!NodeConfig::parse(NODE.as_bytes())?.store_delivery_status_reconciliation);
    let enabled = format!("store_delivery_status_reconciliation = true\n{NODE}");
    assert!(NodeConfig::parse(enabled.as_bytes())?.store_delivery_status_reconciliation);
    let invalid = format!("store_delivery_status_reconciliation = \"yes\"\n{NODE}");
    assert!(NodeConfig::parse(invalid.as_bytes()).is_err());
    Ok(())
}
