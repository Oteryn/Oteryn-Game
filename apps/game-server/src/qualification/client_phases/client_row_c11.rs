//! Client replay capture for SCENARIO_MATRIX C11.

use super::*;

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    if let Err(error) = verdict::observe(capture(clients)).await {
        evidence(&format!(
            "SEAM_EVIDENCE e2e_all scenario=C11.client status=FAIL evidence={error}"
        ));
    }
}

async fn capture(clients: &SeamClients<'_>) -> TestResult {
    use oteryn_protocol_oteryn::battle_instinct_status as wire;

    let mut client = connect_world(clients, 0xcd).await?;
    let reply = client
        .session_mut()
        .gated_command(
            wire::CAPABILITY_BATTLE_INSTINCT_STATUS_V1,
            wire::COMMAND_TYPE_BATTLE_INSTINCT_STATUS_QUERY,
            &[],
        )
        .await?;
    if reply.status != CommandStatus::Accepted {
        return Err(format!("Battle Instinct query returned {:?}", reply.status).into());
    }
    let status = wire::BattleInstinctStatus::decode(&reply.payload)
        .ok_or("Battle Instinct query returned a malformed payload")?;
    // Every character answers this query; only an active perk with its bonus is the mechanic.
    if !status.active || (status.melee == 0 && status.shielding == 0) {
        return Err(verdict::HarnessError::boxed(
            verdict::Cause::Precondition {
                name: "active-battle-instinct".into(),
            },
            format!(
                "Battle Instinct is not active: active={} melee={} shielding={}",
                status.active, status.melee, status.shielding
            ),
        ));
    }

    {
        let path =
            std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("E2E_ALL_CAPTURE_DIR is not set")?;
        let path = Path::new(&path);
        let expected = format!(
            "active={} melee={} shielding={}\n",
            u8::from(status.active),
            status.melee,
            status.shielding
        );
        for (name, result) in [
            (
                "c11-battle-instinct.bin",
                std::fs::write(path.join("c11-battle-instinct.bin"), &reply.payload),
            ),
            (
                "c11-expected.txt",
                std::fs::write(path.join("c11-expected.txt"), expected),
            ),
        ] {
            result.map_err(|error| format!("C11 capture write {name}: {error}"))?;
        }
    }
    super::full_row_p05::logout_after_combat(&mut client).await?;
    evidence(&format!(
        "SEAM_EVIDENCE e2e_all scenario=C11.client status=CAPTURED evidence=active-{}-melee-{}-shielding-{}",
        status.active, status.melee, status.shielding
    ));
    Ok(())
}
