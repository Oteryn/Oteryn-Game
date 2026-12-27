use super::hash;
use crate::quest::{loader, npc_rules};

/// Every definition that differs from the staging release 802a2dc914.
#[test]
fn content_train_accepts_every_changed_staging_save() -> Result<(), String> {
    let state =
        loader::load_embedded_quest_state("content-1").map_err(|error| format!("{error:?}"))?;
    let catalogue = state.catalogue();
    for (quest, staging) in [
        (
            "oteryn:quest.a_pirates_tail",
            hash(b"91f101f8fde3b40d48238b22be7692e1cdca8b48e1b984a6721a32cd3962c10d"),
        ),
        (
            "oteryn:quest.bigfoot_s_burden_quest",
            hash(b"843046f2213171891a909857b018c211063547dbf871b25852838260e13ca934"),
        ),
        (
            "oteryn:quest.blood_brothers_quest",
            hash(b"f1d82455975c430dd9ca2c04fd7af44f46663fbc743d1579c643d3eaf8b24680"),
        ),
        (
            "oteryn:quest.cults_of_tibia_quest",
            hash(b"21c0a577a9ad4e906dab2f1a81ca60127c3c37cb8c031df4fafeeaa9a72cd184"),
        ),
        (
            "oteryn:quest.ferumbras_ascension_quest",
            hash(b"f8af03dc54dafba9eabf82270507f9950e1d228aa7f4a3d8a030493f8f8419d6"),
        ),
        (
            "oteryn:quest.forgotten_knowledge_quest",
            hash(b"39800538b3c20a790038acdaa408a97c5a082006d8a7aad33e5dff54720024bb"),
        ),
        (
            "oteryn:quest.the_dream_courts_quest",
            hash(b"9b3ceab7affc7d990a0cee19c8b7d32af276d397b377e03eabdbb87d58ec67c6"),
        ),
        (
            "oteryn:quest.the_secret_library_quest",
            hash(b"066113b1d9de04a9356f96e1b3bd107c39ec8dfece29fd1721cc1ec38f21bf59"),
        ),
        (
            "oteryn:quest.authored.the_repenters_quest",
            hash(b"e2fcde1e503a32a8076775946d039b823a09f618a62b2a541f779b535240a737"),
        ),
        (
            "oteryn:quest.wrath_of_the_emperor_quest",
            hash(b"bdf1bc374f63e51c8a7f32e462a09405b45d425755e3d119da5e4df5977ad58c"),
        ),
    ] {
        assert_ne!(catalogue.definition_hash(quest), Some(staging), "{quest}");
        assert!(
            npc_rules::legacy_defaults(catalogue, quest, &staging).is_some(),
            "{quest}"
        );
    }
    Ok(())
}
