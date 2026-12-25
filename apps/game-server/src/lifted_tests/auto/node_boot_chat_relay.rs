use crate::node::config::{NodeConfig, tests::NODE};
use std::path::Path;

#[test]
fn production_node_config_accepts_a_world_chat_relay_key_file()
-> Result<(), Box<dyn std::error::Error>> {
    let document =
        format!("{NODE}\n[chat_relay]\nkeys_file = \"/srv/game/secrets/chat-relay.keys\"\n");
    let config = NodeConfig::parse(document.as_bytes())?;
    assert!(!config.qualification_fixture);
    assert_eq!(
        config
            .chat_relay
            .ok_or("World chat relay configuration")?
            .keys_file,
        Path::new("/srv/game/secrets/chat-relay.keys"),
    );
    Ok(())
}

#[test]
fn production_node_config_rejects_a_relative_world_chat_relay_key_file() {
    let document = format!("{NODE}\n[chat_relay]\nkeys_file = \"chat-relay.keys\"\n");
    assert!(NodeConfig::parse(document.as_bytes()).is_err());
}
