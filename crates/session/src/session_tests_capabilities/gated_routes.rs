use super::*;

#[test]
fn derived_gated_routes_match_previous_table() -> Result<(), &'static str> {
    // Former routes plus PKG5 hotkeys and CP01 property/service commands.
    // Compare sets because
    // the protocol registry generates its entries in capability order.
    let expected: &[(u32, &[u32], &[u32])] = &[
        (3, &[7, 8], &[7, 8]),
        (7, &[13, 6117], &[12]),
        (17, &[11, 12, 740], &[10]),
        // WU26 retires picker commands 6122/6123; their numbers remain reserved.
        (182, &[354, 355, 738, 6124, 6125], &[]),
        // B09 Daily Reward access adds remote claim, remote query, and reset details.
        (580, &[6321, 6322, 6323], &[]),
        (49, &[56, 57, 6129], &[]),
        (51, &[60, 61], &[]),
        // P-C06 routes existing timed-item, cyclopedia-map and party-skull queries/intents.
        (39, &[38], &[]),
        (57, &[72, 73, 6178], &[]),
        (134, &[155], &[]),
        (40, &[40, 41], &[]),
        (42, &[45, 46], &[]),
        (43, &[48, 49, 50], &[]),
        (53, &[64], &[]),
        (54, &[66, 67], &[]),
        (55, &[68, 69], &[]),
        // P-C04: existing move-out, scope-transfer and guildhall leadership routes.
        (59, &[76, 77], &[]),
        (86, &[102], &[51]),
        (99, &[115], &[]),
        // P-C01 already routes charm progression and expert fight modes on this base.
        (67, &[84], &[]),
        (87, &[103], &[52]),
        (60, &[78], &[26]),
        (62, &[79], &[27]),
        (63, &[80, 6126, 6128], &[28]),
        (64, &[81], &[]),
        // P-C01 already enables charm progression and PvP expert; preserve that exact table.
        (67, &[84], &[]),
        (87, &[103], &[52]),
        (68, &[85], &[]),
        (72, &[89, 6120], &[]),
        (75, &[], &[40]),
        // B13: Player Report retains its legacy submission command.
        (76, &[93], &[]),
        (81, &[97], &[]),
        (82, &[98], &[]),
        // P-C03 routes the existing character-info and raid-schedule commands.
        (97, &[113], &[]),
        (149, &[171, 172, 173], &[]),
        (98, &[114], &[63]),
        (132, &[153], &[97]),
        (200, &[390, 391], &[]),
        (232, &[444, 445, 446], &[]),
        (285, &[501], &[]),
        (287, &[], &[100]),
        (115, &[124], &[]),
        // P-C05 exposes the existing 117 routes (133, 169, 178-180, 340, 491); no table change.
        // C49: the boss status panel uses the registry-owned capability 117 route.
        (117, &[133, 169, 178, 179, 180, 340, 491, 710], &[99]),
        (140, &[160], &[]),
        (165, &[220], &[]),
        (16, &[22], &[16]),
        // B06: native quest mission tracking uses command 6318.
        (577, &[6318], &[]),
        (18, &[], &[17]),
        (19, &[], &[18]),
        (23, &[], &[19, 20]),
        (288, &[], &[101]),
        // CLCAST: native caster controls and room; Watch 289 stays account-only.
        (290, &[502, 505], &[]),
        (291, &[504], &[103]),
        (292, &[503], &[]),
        (330, &[560, 561], &[]),
        (37, &[36], &[]),
        (31, &[], &[23]),
        (25, &[25], &[21]),
        (26, &[], &[22]),
        (1, &[4, 5], &[4, 5]),
        (8, &[], &[13]),
        (9, &[14], &[]),
        (10, &[734, 735], &[15]),
        // B21 Analyser: shared party intervals, party valuation and NPC mean buy prices.
        (597, &[6357, 6358], &[]),
        (598, &[6359], &[]),
        (599, &[6360], &[]),
        // C12 enables the existing world-interaction and item-look command routes.
        (11, &[15, 31], &[]),
        (28, &[30], &[]),
        (14, &[21], &[14]),
        (179, &[348], &[]),
        (180, &[], &[]),
        // PREY-DIFF: native Prey controls use the existing command160.
        (140, &[160], &[]),
        (146, &[168], &[]),
        (147, &[170], &[]),
        // Wheel and Atelier are playable through the selected capability 148.
        (148, &[161, 308, 309, 424, 6119, 6121, 6378, 6379], &[]),
        (483, &[6210, 6211, 6212, 6213, 6214], &[]),
        (497, &[6240], &[]),
        (512, &[6247, 6248, 6251], &[]),
        (513, &[], &[]),
        // B22: player status and actor live-state queries use their gated routes.
        (600, &[6363], &[]),
        (604, &[6369, 6370], &[]),
        (605, &[6371, 6372], &[]),
        (500, &[6241], &[]),
        (502, &[6242], &[]),
        (150, &[174, 175, 176, 739], &[]),
        // Live balances use their own selected capability without changing Atelier V1.
        (272, &[484], &[]),
        // pkg4 additions: raid server messages arrive on domain 57 under 92 zones_nologout;
        // animus mastery (168) and loyalty skills (274) query through their gated commands.
        (92, &[], &[57]),
        (168, &[232], &[]),
        (274, &[488], &[]),
        (276, &[492], &[]),
        (277, &[493], &[]),
        (278, &[494], &[]),
        (279, &[495], &[]),
        (280, &[496], &[]),
        // NX-5: item-only visuals use a separate transient stream.
        (
            350,
            &[],
            &[oteryn_protocol_oteryn::presentation::STATE_DOMAIN_ITEM_EFFECTS],
        ),
        (370, &[640], &[]),
        (381, &[662], &[]),
        (382, &[664], &[]),
        (383, &[], &[]),
        (384, &[669], &[]),
        (448, &[732], &[]),
        (450, &[736, 737, 6196], &[]),
        (479, &[6187, 6188], &[]),
        (461, &[], &[]),
        (462, &[6144, 6145], &[]),
        (463, &[6147], &[]),
        (470, &[], &[]),
        (474, &[6172, 6174], &[]),
        // B07: Task Board daily bounty token claim.
        (578, &[6319], &[]),
        (449, &[733], &[]),
        (207, &[402], &[]),
        (445, &[730], &[]),
        (446, &[], &[]),
        (447, &[731], &[]),
        // B10: imbuement shrine protection and affordability.
        (582, &[6327, 6328], &[]),
        // CL25J: native feature adapters now use these existing gated wire routes.
        (151, &[177], &[]),
        (152, &[181, 668, 6116], &[]),
        (153, &[182], &[]),
        (154, &[183, 184, 185, 186, 6118, 6127], &[]),
        (195, &[378, 379, 380, 392, 393, 394, 395, 641, 660], &[]),
        (197, &[383, 384], &[98]),
        (199, &[387, 388], &[]),
        (504, &[6243], &[]),
        (224, &[428, 429, 430], &[]),
        (225, &[431], &[]),
        (230, &[440], &[]),
        (233, &[447], &[]),
        // Hireling management (command 470), next to its prerequisite banker hireling 165.
        (250, &[470], &[]),
        // P-C01: native Bestiary/Charms (command 84) and PvP expert (command 103,
        // confirmed-mode domain 52) panels use their existing gated routes.
        (67, &[84], &[]),
        (83, &[], &[48]),
        (87, &[103], &[52]),
        (507, &[6244, 6245], &[]),
        (511, &[6246], &[]),
        // B27: native Animus Mastery and Bestiary XP queries.
        (613, &[6388, 6389], &[]),
        // B20: Item inscription attribution.
        (596, &[6356], &[]),
        // B14: Store Home and Character Name Change syntax validation.
        (586, &[6335, 6336], &[]),
        (587, &[6337], &[]),
        // B13: named rule violations and report conversation requests.
        (585, &[6333, 6334], &[]),
        // Character Reports: blessing holdings, death reports, and combat occurrences.
        (584, &[6330, 6331], &[]),
        (595, &[6352, 6354], &[]),
        // B11: Highscores BattlEye catalogue (command 6329).
        (583, &[6329], &[]),
        // B04: house guild ACL and auction ordering use their gated command routes.
        (515, &[6252], &[]),
        (614, &[6390], &[]),
        // B03: Container Pages uses the gated seek command.
        (606, &[6375], &[]),
        (
            forge_world_open::CAPABILITY_FORGE_WORLD_OPEN_V1,
            &[forge_world_open::COMMAND_TYPE_FORGE_WORLD_OPEN],
            &[],
        ),
    ];
    let expected: std::collections::BTreeSet<_> = expected.iter().copied().collect();
    let derived: std::collections::BTreeSet<_> = gated_routes().collect();
    assert_eq!(derived, expected);
    Ok(())
}

#[test]
fn forge_world_open_gated_command_requires_both_capabilities() -> Result<(), BoxError> {
    use forge_world_open::{
        CAPABILITY_FORGE_WORLD_OPEN_V1 as WORLD_OPEN, COMMAND_TYPE_FORGE_WORLD_OPEN, Request,
        Status,
    };
    use item_forge::CAPABILITY_ITEM_FORGE_V1 as ITEM_FORGE;
    const CAPABILITIES: &[u32] = &[ITEM_FORGE, WORLD_OPEN];
    assert!(
        CAPABILITIES
            .iter()
            .all(|id| CLIENT_SUPPORTED_CAPABILITIES.contains(id))
    );

    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            block_on(async {
                let request = Request {
                    x: 0x8123,
                    y: 0x8245,
                    z: 7,
                    stack_index: 3,
                    item_type_id: 37122,
                };
                let (client, mut server) = tokio::io::duplex(64 * 1024);
                let peer = tokio::spawn(async move {
                    join_peer(&mut server, CAPABILITIES, CAPABILITIES, &[]).await?;
                    for (id, sequence, status) in [(7, 41, Status::Busy), (8, 42, Status::Opened)] {
                        let frame = read_frame(&mut server).await?;
                        let command = decode_wire_envelope(&frame)?.client_command(1)?;
                        assert_eq!(command.command_id, id);
                        assert_eq!(command.command_type, COMMAND_TYPE_FORGE_WORLD_OPEN);
                        assert_eq!(Request::decode(command.payload), Some(request));
                        write_frame(
                            &mut server,
                            &encode_command_result(
                                1,
                                sequence,
                                id,
                                CommandStatus::Accepted,
                                &status.encode(),
                            )?,
                        )
                        .await?;
                    }
                    Ok::<(), BoxError>(())
                });
                let mut session = Session::admit(client, admission_with(CAPABILITIES)?).await?;
                for status in [Status::Busy, Status::Opened] {
                    let reply = session
                        .gated_command(WORLD_OPEN, COMMAND_TYPE_FORGE_WORLD_OPEN, &request.encode())
                        .await?;
                    assert_eq!(reply.status, CommandStatus::Accepted);
                    assert_eq!(reply.payload, status.encode());
                }
                peer.await??;

                // Admission forbids selecting world-open alone. Exercise the command's own
                // prerequisite check independently of that admission check.
                for (selected, missing) in [(WORLD_OPEN, ITEM_FORGE), (ITEM_FORGE, WORLD_OPEN)] {
                    session.selected_capabilities = vec![selected];
                    assert!(matches!(
                        session
                            .gated_command(WORLD_OPEN, COMMAND_TYPE_FORGE_WORLD_OPEN, &request.encode())
                            .await,
                        Err(SessionError::CapabilityNotSelected { capability }) if capability == missing
                    ));
                    assert_eq!(session.next_command_id(), 9);
                }
                Ok(())
            })?
        })?
        .join()
        .map_err(|_| "Forge world-open session test panicked")?
}
