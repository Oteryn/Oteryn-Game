use oteryn_client::character_selection::{SelectionAction, join};
use oteryn_client::device_login::{DeviceLogin, vault::Vault};
use oteryn_client::play::MiscellaneousPreferences;
use oteryn_foundation::CancellationToken;
use oteryn_platform_client::native_login::{
    CharacterAvailability, NativeLoginClient, OwnerCharacter,
};
use oteryn_platform_client::{PlatformClientConfig, parse_directory};
use std::sync::{Arc, Mutex};

type TestResult = Result<(), Box<dyn std::error::Error>>;

#[derive(Default)]
struct VaultMemory(Mutex<Option<Vec<u8>>>);

impl Vault for VaultMemory {
    fn available(&self) -> bool {
        true
    }

    fn read(&self) -> Result<Option<Vec<u8>>, String> {
        Ok(self.0.lock().map_err(|error| error.to_string())?.clone())
    }

    fn write(&self, bytes: &[u8]) -> Result<(), String> {
        *self.0.lock().map_err(|error| error.to_string())? = Some(bytes.to_vec());
        Ok(())
    }

    fn clear(&self) -> Result<(), String> {
        *self.0.lock().map_err(|error| error.to_string())? = None;
        Ok(())
    }
}

#[tokio::test]
async fn remembered_character_is_reused_only_while_available_in_the_current_picker() -> TestResult {
    const ORIGIN: &str = "https://platform.example";
    const CLIENT: &str = "019a5f4a-1000-7000-8000-000000000001";
    const WORLD: &str = "019a5f4a-3000-7000-8000-000000000004";
    const ARI: &str = "019a5f4a-3000-7000-8000-000000000008";
    const ZOE: &str = "019a5f4a-3000-7000-8000-000000000009";
    const OLD_CHANNEL: &str = "019a5f4a-3000-7000-8000-000000000006";
    let directory = parse_directory(include_bytes!(
        "../../../docs/contracts/fixtures/client-directory-v1/directory-three-channels.json"
    ))?;
    let character = |id: &str, name: &str, availability| OwnerCharacter {
        level: None,
        vocation: None,
        character_id: id.to_owned(),
        world_id: WORLD.to_owned(),
        name: name.to_owned(),
        availability,
    };
    // Crystal 201189f8 src/account/account_repository_db.cpp:263 supplies the roster order.
    let ari = character(ARI, "Ari", CharacterAvailability::Available);
    let zoe = character(ZOE, "Zoe", CharacterAvailability::Available);
    let rows = join(vec![ari.clone(), zoe], &directory);
    let profile = tempfile::tempdir()?;
    let owner = DeviceLogin::configured(ORIGIN, CLIENT, true).with_storage(
        profile.path().to_owned(),
        Arc::new(VaultMemory::default()),
        |_| Arc::new(VaultMemory::default()),
    );
    let platform = PlatformClientConfig::new(ORIGIN)?;
    let client = NativeLoginClient::new(&platform, &platform, CLIENT)?;
    let options = MiscellaneousPreferences {
        stay_logged_in: true,
        quick_login: true,
        ..Default::default()
    };
    let cancel = CancellationToken::new();
    let first = owner
        .begin(&client, options, cancel.clone())
        .await?
        .ok_or("first device attempt")?;
    assert_eq!(first.quick_selection(&rows), None);
    first.remember_selection(ZOE, Some(OLD_CHANNEL));
    drop(first);

    let next = owner
        .begin(&client, options, cancel)
        .await?
        .ok_or("next device attempt")?;
    assert_eq!(
        next.quick_selection(&rows),
        Some(SelectionAction::Play {
            character_id: ZOE.into(),
            channel_id: None,
        })
    );
    let unavailable = character(ZOE, "Zoe", CharacterAvailability::Unavailable);
    let rows = join(vec![ari, unavailable], &directory);
    assert_eq!(next.quick_selection(&rows), None);
    assert_eq!(next.quick_selection(&rows[..1]), None);
    Ok(())
}
