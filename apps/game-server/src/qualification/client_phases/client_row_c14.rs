//! Capture the real C14 skill-display reply and spell-catalog snapshot after `full_e2ef18` has
//! driven combat experience, skill progression, a level-up, and automatic spell learning.

use super::*;
use oteryn_protocol_oteryn::{actor_spell_catalog, skill_display};

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let Some(path) = std::env::var_os("E2E_ALL_CAPTURE_DIR") else {
        return;
    };
    match verdict::observe(capture(clients, Path::new(&path))).await {
        Ok(()) => evidence(
            "e2e_all scenario=C14.client status=CAPTURED evidence=skill-display-and-spell-catalog",
        ),
        Err(error) => evidence(&format!(
            "e2e_all scenario=C14.client status=FAIL evidence={error}"
        )),
    }
}

async fn query_display(
    client: &mut oteryn_dev_client::DevClientSession,
) -> TestResult<(Vec<u8>, skill_display::SkillDisplay)> {
    let reply = client
        .session_mut()
        .gated_command(
            skill_display::CAPABILITY_SKILL_DISPLAY_V1,
            skill_display::COMMAND_TYPE_SKILL_DISPLAY_QUERY,
            &[],
        )
        .await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!("C14 skill-display reply was {reply:?}").into());
    }
    let display = skill_display::SkillDisplay::decode(&reply.payload)
        .ok_or("C14 skill-display payload was malformed")?;
    Ok((reply.payload, display))
}

async fn capture(clients: &SeamClients<'_>, path: &Path) -> TestResult {
    let path = path.canonicalize()?;

    let mut client = connect_character(clients, 0xc1, 0).await?;
    let (mut payload, mut display) = query_display(&mut client).await?;
    // The full row that trains this character can run in another shard.
    if display.experience == 0 {
        super::character_prep::declare_seeded(
            "C14.client",
            "level-100-build",
            "capture non-empty skill progression",
        );
        client = provisioning::provision_fixture(client, clients, 0, 100).await?;
        (payload, display) = query_display(&mut client).await?;
    }
    let catalog = client
        .session_mut()
        .spell_catalog()?
        .ok_or("C14 spell catalog was absent")?;
    let catalog_payload = client
        .session_mut()
        .gated_snapshot(actor_spell_catalog::STATE_DOMAIN_ACTOR_SPELL_CATALOG)
        .ok_or("C14 raw spell-catalog snapshot was absent")?
        .payload
        .clone();
    // A fresh character has neither: without the progression this capture proves nothing.
    if display.experience == 0 || !catalog.entries.iter().any(|entry| entry.learned) {
        return Err(verdict::HarnessError::boxed(
            verdict::Cause::Precondition {
                name: "earned-progression".into(),
            },
            format!(
                "C14 character shows no earned progression: {}",
                expected(&display, &catalog.entries).trim_end()
            ),
        ));
    }

    std::fs::write(path.join("c14-skill-display.bin"), &payload)?;
    std::fs::write(path.join("c14-spell-catalog.bin"), catalog_payload)?;
    std::fs::write(
        path.join("c14-expected.txt"),
        expected(&display, &catalog.entries),
    )?;
    super::full_row_p05::logout_after_combat(&mut client).await?;
    Ok(())
}

fn expected(
    display: &skill_display::SkillDisplay,
    entries: &[actor_spell_catalog::SpellCatalogEntry],
) -> String {
    let skills = display
        .trained
        .skills
        .iter()
        .map(|skill| {
            format!(
                "{}:{}/{}:{}",
                skill.level, skill.progress, skill.required, skill.percent
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    let learned = entries
        .iter()
        .filter(|entry| entry.learned)
        .map(|entry| entry.cast_index.to_string())
        .collect::<Vec<_>>()
        .join(",");
    format!(
        "level={} experience={} level_percent={} skills={} learned={}\n",
        display.level, display.experience, display.level_percent, skills, learned
    )
}
