//! A23 part 1. Crystal 201189f8, actions/items and actions/other.
use super::*;

const DUMMIES: &[u32] = &[28558, 28559, 28560, 28561, 28562, 28563, 28564, 28565];
const START: &str = "You have started training on an exercise dummy.";
pub(super) fn missile(id: u32) -> Option<u32> {
    match id {
        28544 | 28556 | 35283 | 35289 => Some(37),
        28543 | 28555 | 35282 | 35288 => Some(54),
        28545 | 28557 | 35284 | 35290 => Some(4),
        50292..=50295 => Some(26),
        _ => None,
    }
}

pub(super) async fn journey(steps: &mut Steps, clients: &SeamClients<'_>) {
    character_prep::declare_seeded(
        "A23.full",
        "builds,items,premium,house,source-and-dummy-positions",
        "test USE independently of acquisition",
    );
    let n = batch() % 4;
    let sources = [
        Station(
            "blood",
            2875,
            &[2525, 18615, 18616, 18617, 18618, 18619],
            5,
            "Gulp.",
        ),
        Station("mud", 2874, &[391], 4, "Gulp."),
        Station(
            "tub-empty",
            2876,
            &[1922, 1923, 1924, 1925],
            1,
            "It is empty.",
        ),
        Station("tub-wrong", 2874, &[2520], 3, "You need water."),
        Station(
            "tub-water",
            2876,
            &[1922, 1923, 1924, 1925],
            1,
            "water splash 54",
        ),
        Station(
            "prepare-blood",
            2875,
            &[2525, 18615, 18616, 18617, 18618, 18619],
            5,
            "blood subtype 5",
        ),
        Station("tombstone", 2875, &[1982], 5, "Muahahahaha.."),
        Station(
            "exercise-ice",
            [28544, 28556, 35283, 35289][n],
            DUMMIES,
            0,
            START,
        ),
        Station(
            "exercise-arrow",
            [28543, 28555, 35282, 35288][n],
            DUMMIES,
            0,
            START,
        ),
        Station(
            "exercise-fire",
            [28545, 28557, 35284, 35290][n],
            DUMMIES,
            0,
            START,
        ),
        Station(
            "exercise-fist",
            [50292, 50293, 50294, 50295][n],
            DUMMIES,
            0,
            START,
        ),
        Station(
            "outside-protection",
            [28543, 28555, 35282, 35288][n],
            DUMMIES,
            0,
            "You need to be in a protection zone.",
        ),
        Station("exercise-stop", 28540, DUMMIES, 0, START),
        Station("exercise-interrupt", 28540, DUMMIES, 0, START),
    ];
    stations(steps, clients, &sources).await;
    cosmetics(steps, clients).await;
    group(
        steps,
        clients,
        "NODE_BOOT_P01_ACCOUNT",
        1000,
        "sweep-knight",
        &[
            Case("empty-tile", 2874, "It is empty.", &[]),
            Case("primal-bag", 39546, "", &[]),
            Case("coveted-bag", 43895, "", &[]),
            Case("costume-bag", [653, 654, 655, 24949][n], "", &[14]),
            Case(
                "surprise-bag",
                [6570, 6571, 8853, 14751, 14759][batch() % 5],
                "",
                &[28],
            ),
        ],
    )
    .await;
    // Only this step depends on the quest track and the lake tile.
    group(
        steps,
        clients,
        "NODE_BOOT_C08_ACCOUNT",
        1000,
        "sweep-knight",
        &[
            Case(
                "lake-panpipes",
                2953,
                "Mysteriously some colourful music notes fall of the panpipes. - Hurry, they will fade away quickly.",
                &[24],
            ),
        ],
    )
    .await;
    group(
        steps,
        clients,
        "NODE_BOOT_M06_ACCOUNT",
        1000,
        "sweep-knight",
        &[
            Case("music-bongo", 2951, "", &[24]),
            Case("music-didgeridoo", 2965, "", &[19]),
            Case("music-war-drum", 2966, "", &[20]),
            Case("music-wooden-whistle", 5786, "", &[19]),
            Case("music-small-whistle", 12602, "", &[24]),
            Case("music-cornucopia", 3103, "", &[22]),
            Case("music-bell", 23725, "", &[25]),
            Case("music-panpipes", 2952, "", &[19]),
        ],
    )
    .await;
    const ROCKETS: &[(u32, &[u32])] = &[
        (37448, &[5]),
        (37453, &[54]),
        (37450, &[214]),
        (37459, &[233]),
        (37456, &[73]),
        (37452, &[181]),
        (37454, &[36]),
        (37458, &[234]),
        (37455, &[206]),
        (37460, &[37]),
        (37451, &[184]),
    ];
    let (rocket, effect) = ROCKETS[batch() % ROCKETS.len()];
    group(
        steps,
        clients,
        "NODE_BOOT_W16_ACCOUNT",
        1000,
        "sweep-knight",
        &[
            Case(
                "container-firework",
                rocket,
                "You can't use this item in a container.",
                &[],
            ),
            Case("ground-special", rocket, "", effect),
            Case("ground-rocket", 6576, "", &[29, 30, 31]),
            Case(
                "ground-piano",
                [2959, 2960, 2961, 2962, 6123, 8142, 8645, 21372][batch() % 8],
                "",
                &[24],
            ),
            Case("ground-harp", [2963, 2964][batch() % 2], "", &[24]),
        ],
    )
    .await;
    group(
        steps,
        clients,
        "NODE_BOOT_SOULPIT_ACCOUNT",
        1000,
        "sweep-knight",
        &[
            Case("ground-drum", 3255, "", &[19]),
            Case("ground-fanfare", 3256, "", &[19]),
            Case("ground-cornucopia", 3257, "", &[22]),
            Case("ground-lute", 3258, "", &[19]),
            Case("ground-horn", 3259, "", &[24]),
            Case("ground-lyre", 3260, "", &[19]),
            Case("ground-pipes", 3261, "", &[24]),
        ],
    )
    .await;
    house(steps, clients).await;
}

async fn cosmetics(steps: &mut Steps, clients: &SeamClients<'_>) {
    const FREE: &str = "You need a premium account.";
    group(
        steps,
        clients,
        "NODE_BOOT_S16A_ACCOUNT",
        1000,
        "sweep-knight",
        &[
            Case("free-outfit", 16252, FREE, &[]),
            Case("free-mount", 23538, FREE, &[]),
            Case("free-afflicted", 12551, FREE, &[]),
            Case(
                "activate-premium",
                14758,
                "You have activated your 30 day premium time, relog to make it effective.",
                &[11],
            ),
        ],
    )
    .await;
    // premium_scroll.lua tests the existing days before adding thirty. The first
    // scroll above and twelve more cross 365. Use separate grants for backpack space.
    const MONTHS: [&str; 12] = [
        "day-60", "day-90", "day-120", "day-150", "day-180", "day-210", "day-240", "day-270",
        "day-300", "day-330", "day-360", "day-390",
    ];
    for names in MONTHS.chunks(6) {
        let mut scrolls: Vec<_> = names
            .iter()
            .map(|&name| {
                Case(
                    name,
                    14758,
                    "You have activated your 30 day premium time, relog to make it effective.",
                    &[11],
                )
            })
            .collect();
        if names.last() == Some(&"day-390") {
            scrolls.push(Case(
                "scroll-cap",
                14758,
                "You can not buy more than 365 days of premium account.",
                &[],
            ));
        }
        group(
            steps,
            clients,
            "NODE_BOOT_S16A_ACCOUNT",
            1000,
            "sweep-knight",
            &scrolls,
        )
        .await;
    }
    group(
        steps,
        clients,
        "NODE_BOOT_P06_ACCOUNT",
        1000,
        "sweep-knight",
        &[
            Case(
                "premium-say-restore",
                12551,
                "You have restored an outfit.",
                &[3],
            ),
            Case(
                "premium-say-mask",
                12786,
                "You gained a plague mask for your outfit.",
                &[3],
            ),
            Case(
                "premium-say-bell",
                12787,
                "You gained a plague bell for your outfit.",
                &[3],
            ),
        ],
    )
    .await;
    group(
        steps,
        clients,
        "NODE_BOOT_C03_KNIGHT_ACCOUNT",
        1000,
        "sweep-knight",
        &[
            Case("premium-soil", 16252, "", &[9]),
            Case("soil-first", 16253, "", &[9]),
            Case("crystal-base", 16255, "", &[53]),
            Case("crystal-first", 16256, "", &[53]),
            Case("crystal-second", 16257, "", &[53]),
            Case("fiend-base", 50067, "", &[217]),
            Case("fiend-first", 50060, "", &[217]),
            Case("fiend-second", 50061, "", &[217]),
        ],
    )
    .await;
    group(
        steps,
        clients,
        "NODE_BOOT_P10_ACCOUNT",
        1000,
        "sweep-knight",
        &[
            Case(
                "premium-plan",
                27655,
                "By using the plan you knock together a makeshift armour out of wooden planks, rusty nails and leather rags.",
                &[28],
            ),
            Case(
                "planks",
                27657,
                "You use the wooden planks to knock up a makeshift shield and weapon.",
                &[28],
            ),
            Case(
                "pot",
                27656,
                "You use the tinged pot as a makeshift helmet.",
                &[28],
            ),
            Case(
                "premium-say-sparkion",
                23538,
                "You receive the permission to ride a sparkion.",
                &[],
            ),
            Case(
                "premium-say-neon",
                23684,
                "You receive the permission to ride a neon sparkid.",
                &[],
            ),
            Case(
                "premium-say-vortexion",
                23685,
                "You receive the permission to ride a vortexion.",
                &[],
            ),
            Case(
                "premium-say-haze",
                32629,
                "You are now versed to ride the haze!",
                &[],
            ),
            Case(
                "premium-say-demonosaur",
                50064,
                "Bound by ancient magic, the primal demonic beast bows to the will of the boxes owner ... for now.",
                &[],
            ),
        ],
    )
    .await;
    group(
        steps,
        clients,
        "NODE_BOOT_P18_ACCOUNT",
        1000,
        "sweep-knight",
        &[
            Case("purity-one", 44048, "", &[40]),
            Case("purity-two", 44048, "", &[40]),
            Case("purity-three", 44048, "", &[40]),
            Case(
                "purity-four",
                44048,
                "Spirit of Purity is now yours!",
                &[40],
            ),
            Case("singe-one", 36938, "", &[37]),
            Case("singe-two", 36938, "", &[37]),
            Case("singe-three", 36938, "", &[37]),
            Case("singe-four", 36938, "Singeing Steed is now yours!", &[37]),
            Case("jade-one", 34072, "", &[40]),
            Case("jade-two", 34072, "", &[40]),
            Case("jade-three", 34072, "", &[40]),
            Case("jade-four", 34072, "", &[40]),
            Case("jade-saddle", 34073, "", &[40]),
            Case("jade-tack", 34074, "Phantasmal jade is now yours!", &[40]),
        ],
    )
    .await;
}
pub(super) const PRIMAL: &[(u32, &str)] = &[
    (39147, "spiritthorn armor"),
    (39148, "spiritthorn helmet"),
    (39177, "charged spiritthorn ring"),
    (39149, "alicorn headguard"),
    (39150, "alicorn quiver"),
    (39180, "charged alicorn ring"),
    (39151, "arcanomancer regalia"),
    (39152, "arcanomancer folio"),
    (39183, "charged arcanomancer sigil"),
    (39153, "arboreal crown"),
    (39154, "arboreal tome"),
    (39186, "charged arboreal ring"),
    (50149, "charged ethereal ring"),
    (50188, "ethereal coned hat"),
];
pub(super) const COVET: &[(u32, &str)] = &[
    (43864, "sanguine blade"),
    (43866, "sanguine cudgel"),
    (43868, "sanguine hatchet"),
    (43870, "sanguine razor"),
    (43872, "sanguine bludgeon"),
    (43874, "sanguine battleaxe"),
    (43876, "sanguine legs"),
    (43877, "sanguine bow"),
    (43879, "sanguine crossbow"),
    (43881, "sanguine greaves"),
    (43882, "sanguine coil"),
    (43884, "sanguine boots"),
    (43885, "sanguine rod"),
    (43887, "sanguine galoshes"),
    (43865, "grand sanguine blade"),
    (43867, "grand sanguine cudgel"),
    (43869, "grand sanguine hatchet"),
    (43871, "grand sanguine razor"),
    (43873, "grand sanguine bludgeon"),
    (43875, "grand sanguine battleaxe"),
    (43878, "grand sanguine bow"),
    (43880, "grand sanguine crossbow"),
    (43883, "grand sanguine coil"),
    (43886, "grand sanguine rod"),
    (50146, "sanguine trousers"),
    (50157, "sanguine claws"),
];

async fn hire(client: &mut DevClientSession) -> TestResult {
    use oteryn_protocol_oteryn::store;
    let page = full_row_a12::quotes(client, "houses.hirelings").await?;
    let key = "store:hireling:25440";
    let offer = page
        .offers
        .iter()
        .find(|o| o.offer_key == key)
        .ok_or("expected hireling in store, saw no offer")?;
    let payload = store::encode_hireling_purchase_request(
        &store::StorePurchaseRequest {
            purchase_request_id: crate::node::operator_files::uuid_v7()?,
            offer_key: key.into(),
            catalog_revision: page.catalog_revision,
            price: offer.price,
            currency: "TIBIA_COIN".into(),
            requested_name: None,
        },
        &store::StoreHirelingCustomization {
            hireling_id: None,
            name: Some("Althea".into()),
            sex: Some(1),
        },
    )
    .map_err(|e| format!("hire request {e:?}"))?;
    let bytes = full_row_a10::accepted(
        client,
        store::CAPABILITY_STORE_V1,
        store::COMMAND_TYPE_STORE_PURCHASE,
        &payload,
    )
    .await?;
    let bought = store::decode_purchase_result(&bytes).map_err(|e| format!("hire reply {e:?}"))?;
    full_row_a17::require(
        bought.code == store::StorePurchaseCode::Accepted,
        ("expected hireling purchase accepted", bought),
    )
}

async fn summon(client: &mut DevClientSession) -> TestResult {
    use oteryn_protocol_oteryn::hireling;
    let at = client.world_spatial().actor_position;
    let p = tile(at)?;
    let request = hireling::Request::Summon {
        x: p.x,
        y: p.y,
        floor: -p.floor,
    }
    .encode();
    let mut seen = Seen::start(client);
    let reply = character_prep::command_unless_busy(
        client,
        hireling::CAPABILITY_HIRELING_V1,
        hireling::COMMAND_TYPE_HIRELING,
        &request,
    )
    .await?;
    seen.watch(client, Duration::from_secs(2)).await?;
    full_row_a17::require(
        hireling::decode_reply(&reply.payload) == Some(true) && seen.effects.contains(&(at, 11)),
        (
            "expected hireling summoned with teleport effect 11",
            at,
            reply,
            seen,
        ),
    )
}

async fn house(steps: &mut Steps, scope: &SeamClients<'_>) {
    // The second player has Store funds, as in A14. G01 takes its owner from slot zero.
    let Some((account, character)) = steps
        .check("house-partner", 1, async {
            let account = scope
                .accounts
                .get(1)
                .ok_or("expected funded second account, none")?;
            let character = scope
                .characters
                .get(1)
                .ok_or("expected second character, none")?;
            Ok((account.clone(), *character))
        })
        .await
    else {
        return;
    };
    let accounts = [account];
    let characters = [character];
    let clients = &SeamClients {
        accounts: &accounts,
        characters: &characters,
        ..*scope
    };
    let Some((mut client, world)) = steps
        .check("lamp-house", 100, async {
            full_row_g01::prepare_owned_house(clients).await?;
            full_row_g07::assign_fixture_scope(clients).await?;
            let world = full_e2ef7::qualification_world(clients)?;
            let entrance = full_row_a14::entrance()?;
            let start = character_prep::placement_start(world, entrance, |at| at == entrance)
                .ok_or("expected walk to house, no route")?;
            character_prep::place_released_character(
                clients,
                0,
                "A23.full",
                start,
                "house entrance",
            )
            .await?;
            let mut seed = connect_character(clients, 0xa3, 0).await?;
            let grant = character_prep::grant_item(&seed, 29432, 2).await;
            harness_support::seed_logout(&mut seed).await?;
            drop(seed);
            grant?;
            Ok((connect_character(clients, 0xa3, 0).await?, world))
        })
        .await
    else {
        return;
    };
    steps
        .check("lamp-guest", 85, guest(&mut client, scope, world))
        .await;
    let hired = steps.check("hire", 30, hire(&mut client)).await;
    if steps
        .check(
            "lamp-doorway",
            45,
            full_row_g07::enter_house(&mut client, clients),
        )
        .await
        .is_some()
    {
        steps
            .check(
                "lamp-door",
                12,
                check_use(
                    &mut client,
                    &Case(
                        "door",
                        29432,
                        "You cannot spawn a hireling on the door",
                        &[3],
                    ),
                ),
            )
            .await;
        let inside = steps
            .check("walk-inside", 20, walk_inside(&mut client, world))
            .await;
        if inside.is_some() {
            steps.check("orphan-lamp",12,check_use(&mut client,&Case("orphan",29432,"There was an error creating the hireling and it has been deleted, please, contact server admin.",&[]))).await;
        }
        if inside.is_some() && hired.is_some() {
            steps
                .check("summon-teleport", 20, summon(&mut client))
                .await;
            steps
                .check(
                    "lamp-occupied",
                    12,
                    check_use(
                        &mut client,
                        &Case(
                            "occupied",
                            29432,
                            "You cannot spawn another hireling here.",
                            &[3],
                        ),
                    ),
                )
                .await;
        }
    }
    steps
        .check(
            "house-logout",
            15,
            harness_support::seed_logout(&mut client),
        )
        .await;
}

pub(super) async fn interrupt(
    steps: &mut Steps,
    client: &mut DevClientSession,
    site: &Site,
    stop: bool,
) {
    use oteryn_protocol_oteryn::{
        item_view::{ItemMoveDestination, ItemMoveIntent, ItemMoveOutcome, WorldTilePosition},
        loop_training as wire,
    };
    let Some((payload, weapon)) = steps
        .check("exercise-sword", 12, async {
            let weapon = full_row_w19b::handle(client, 28540)?;
            let (dummy, _) = visible_dummy(client, |at| at == site.at)?;
            let mut payload = vec![8, 1, 16];
            push_varint(&mut payload, weapon.get());
            payload.push(24);
            push_varint(&mut payload, dummy.get());
            Ok((payload, weapon))
        })
        .await
    else {
        return;
    };
    if stop {
        steps
            .check("start-before-stop", 20, async {
                let mut seen = Seen::start(client);
                character_prep::command_unless_busy(
                    client,
                    wire::CAPABILITY_TRAINING_V1,
                    wire::COMMAND_TYPE_EXERCISE_TRAINING,
                    &payload,
                )
                .await?;
                seen.require(
                    client,
                    Duration::from_secs(2),
                    &[Cue::Text(START.into()), Cue::EffectAt(site.position(), 10)],
                )
                .await
            })
            .await;
        for (name, request, words) in [
            ("stop-training", &[8u8, 3][..], "You have stopped training."),
            (
                "exercise-cooldown",
                payload.as_slice(),
                "This exercise dummy can only be used after a 10 seconds cooldown.",
            ),
        ] {
            steps
                .check(name, 20, async {
                    client.service_liveness(Duration::from_millis(250)).await?;
                    let mut seen = Seen::start(client);
                    character_prep::command_unless_busy(
                        client,
                        wire::CAPABILITY_TRAINING_V1,
                        wire::COMMAND_TYPE_EXERCISE_TRAINING,
                        request,
                    )
                    .await?;
                    seen.require(client, Duration::from_secs(3), &[Cue::Text(words.into())])
                        .await
                })
                .await;
        }
        return;
    }
    for (name, words) in [
        ("start-sword", START),
        ("already-training", "You are already training!"),
    ] {
        steps
            .check(name, 20, async {
                client.service_liveness(Duration::from_millis(250)).await?;
                let mut seen = Seen::start(client);
                character_prep::command_unless_busy(
                    client,
                    wire::CAPABILITY_TRAINING_V1,
                    wire::COMMAND_TYPE_EXERCISE_TRAINING,
                    &payload,
                )
                .await?;
                seen.require(client, Duration::from_secs(2), &[Cue::Text(words.into())])
                    .await
            })
            .await;
    }
    steps
        .check("drop-training-weapon", 25, async {
            let here = client.world_spatial().actor_position;
            let destination = ItemMoveDestination::Ground(WorldTilePosition {
                x: here.x,
                y: here.y,
                floor: here.floor,
            });
            let mut seen = Seen::start(client);
            let (moved, _, _) = character_prep::move_item_unless_busy(
                client,
                &ItemMoveIntent {
                    source: weapon,
                    destination,
                },
            )
            .await?;
            full_row_a17::require(
                moved.outcome == ItemMoveOutcome::Moved,
                ("expected sword dropped", moved.outcome),
            )?;
            seen.require(
                client,
                Duration::from_secs(6),
                &[Cue::Text(
                    "You need the training weapon in the backpack, the training has stopped."
                        .into(),
                )],
            )
            .await
        })
        .await;
}

pub(super) async fn ground(client: &mut DevClientSession, case: &Case) -> TestResult {
    use oteryn_protocol_oteryn::{
        item_view::{ItemMoveDestination, ItemMoveIntent, ItemMoveOutcome, WorldTilePosition},
        world_map::{MapDefinition, MapOrigin},
    };
    let source = full_row_w19b::handle(client, case.1)?;
    let key = provisioning::item_reference(&provisioning::item_index()?, case.1)?;
    let here = client.world_spatial().actor_position;
    let at = WorldTilePosition {
        x: here.x,
        y: here.y,
        floor: here.floor,
    };
    let destination = ItemMoveDestination::Ground(at);
    let (moved, _, _) = character_prep::move_item_unless_busy(
        client,
        &ItemMoveIntent {
            source,
            destination,
        },
    )
    .await?;
    full_row_a17::require(
        moved.outcome == ItemMoveOutcome::Moved,
        ("expected dropped item", case.1, moved.outcome),
    )?;
    let handle = character_prep::await_state(client, "ground item handle", |c, _| {
        c.session_mut()
            .world_map_snapshot()?
            .tiles
            .into_iter()
            .filter(|t| {
                (t.position.x, t.position.y, t.position.floor) == (here.x, here.y, here.floor)
            })
            .flat_map(|t| t.items)
            .find_map(|i| match i.origin {
                MapOrigin::Handle(h) if i.definition == MapDefinition::Item(key) => Some(h),
                _ => None,
            })
    })
    .await?;
    client.service_liveness(Duration::from_millis(250)).await?;
    let mut seen = Seen::start(client);
    character_prep::use_item_unless_busy(client, handle, Duration::from_secs(4)).await?;
    if case.1 == 6576 {
        seen.watch(client, Duration::from_secs(2)).await?;
        let colors = seen
            .effects
            .iter()
            .filter(|(at, id)| *at == here && (29..=31).contains(id))
            .count();
        return full_row_a17::require(
            colors == 1,
            ("expected one firework effect 29,30 or 31", here, seen),
        );
    }
    if (37448..=37460).contains(&case.1) {
        seen.watch(client, Duration::from_secs(9)).await?;
        full_row_a17::require(
            !seen.effects.iter().any(|(_, id)| case.3.contains(id)),
            ("expected no early burst before ten second fuse", &seen),
        )?;
        return seen
            .require(client, Duration::from_secs(6), &[Cue::Effect(case.3[0])])
            .await;
    }
    seen.require(
        client,
        Duration::from_secs(2),
        &[Cue::EffectAt(here, case.3[0])],
    )
    .await
}

pub(super) async fn lake(clients: &SeamClients<'_>) -> TestResult {
    const TRACK: &str = "oteryn:quest-progress/crystalserver/quest/u11_40/threatened_dreams/mission03/unlikely_couple";
    character_prep::seed_quest_track(clients, 0, "oteryn:quest.threatened_dreams_quest", TRACK, 2)
        .await?;
    let world = full_e2ef7::qualification_world(clients)?;
    let at = (33540..=33542)
        .flat_map(|x| (32245..=32247).map(move |y| TilePos { x, y, floor: -7 }))
        .find(|&at| world.enterable(at))
        .ok_or("expected accessible lake panpipe tile, none")?;
    character_prep::place_released_character(clients, 0, "A23.full", at, "Threatened Dreams lake")
        .await
}

pub(super) async fn tub(
    client: &mut DevClientSession,
    source: ItemHandle,
    s: &Station,
) -> TestResult {
    let target = full_row_w19b::handle(client, 26076)?;
    let payload = item_use::use_with_payload(source, &Target::Item(target))?;
    let mut seen = Seen::start(client);
    character_prep::use_payload_unless_busy(client, &payload).await?;
    let expected = if s.0 == "tub-water" {
        Cue::Effect(54)
    } else {
        Cue::Text(s.4.into())
    };
    seen.require(client, Duration::from_secs(2), &[expected])
        .await
}

pub(super) async fn tombstone(client: &mut DevClientSession, payload: &[u8]) -> TestResult {
    use oteryn_protocol_oteryn::world_spatial::ActorPosition;
    let vessel = full_row_w19b::handle(client, 2875)?;
    let subtype = client
        .inventory()
        .and_then(|bag| bag.entries.iter().find(|e| e.handle == vessel))
        .map(|e| e.sub_type);
    full_row_a17::require(subtype == Some(5), ("expected blood subtype 5", subtype))?;
    let from = ActorPosition {
        x: 32791,
        y: 32334,
        floor: 9,
    };
    let to = ActorPosition {
        x: 32791,
        y: 32332,
        floor: 10,
    };
    let mut seen = Seen::start(client);
    character_prep::use_payload_unless_busy(client, payload).await?;
    seen.watch(client, Duration::from_secs(2)).await?;
    let cues = [
        Cue::TextAs("local:MonsterSay".into(), "Muahahahaha..".into()),
        Cue::EffectAt(from, 1),
        Cue::EffectAt(to, 18),
    ];
    let at = client.world_spatial().actor_position;
    full_row_a17::require(
        at == to && seen.missing(&cues).is_empty(),
        (
            "expected tombstone destination and cues",
            to,
            cues,
            at,
            seen,
        ),
    )
}

pub(super) async fn empty_tile(client: &mut DevClientSession) -> TestResult {
    use oteryn_protocol_oteryn::{
        actor_spell::SpellTargetPosition,
        world_object::{UseIntent, UseTarget, encode_item_use_intent},
    };
    let at = client.world_spatial().actor_position;
    let source = full_row_w19b::handle(client, 2874)?;
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::Item(source),
        use_with: None,
        use_with_map_item: None,
        use_with_position: Some(SpellTargetPosition {
            x: at.x + 1,
            y: at.y,
            floor: at.floor,
        }),
    })
    .map_err(|e| format!("empty vial encoding {e:?}"))?;
    client.service_liveness(Duration::from_millis(250)).await?;
    let mut seen = Seen::start(client);
    character_prep::use_payload_unless_busy(client, &payload).await?;
    seen.require(
        client,
        Duration::from_secs(2),
        &[Cue::Text("It is empty.".into())],
    )
    .await
}

async fn walk_inside(client: &mut DevClientSession, world: &BundleWorld) -> TestResult {
    let from = tile(client.world_spatial().actor_position)?;
    let id = world
        .facts()
        .house_id(from)
        .ok_or("expected house doorway, no house")?;
    let inside = |p| world.facts().house_id(p) == Some(id);
    let path = route_avoiding(
        world,
        from,
        |p| inside(p) && world.facts().house_door(p, id).is_none(),
        inside,
    )
    .ok_or("expected non-door house tile, no route")?;
    walk(client, world, &path).await?;
    Ok(())
}

async fn guests(
    owner: &mut DevClientSession,
    world: [u8; 16],
    members: Vec<[u8; 16]>,
) -> TestResult<Vec<[u8; 16]>> {
    use full_row_g01::HOUSE;
    use oteryn_dev_client::client_runtime::house::{self as ui, Action};
    use oteryn_protocol_oteryn::house;
    let house = full_row_g01::authored_house()?;
    let town = house["town"]["key"].as_str().ok_or("missing house town")?;
    let query = house::encode_house_acl_read_query(
        world,
        town,
        &house::HouseAclRead {
            house: HOUSE.to_owned(),
            selector: house::HouseAclSelector::Guest,
        },
    )
    .map_err(|e| format!("guest query {e:?}"))?;
    let raw = full_row_a10::accepted(
        owner,
        house::CAPABILITY_HOUSE_V1,
        house::COMMAND_TYPE_HOUSE_QUERY,
        &query,
    )
    .await?;
    let list = house::decode_house_acl_snapshot(&raw).map_err(|e| format!("guest list {e:?}"))?;
    if list.members == members {
        return Ok(list.members);
    }
    let cmd = ui::mutation(world, HOUSE, list.revision, &Action::Guests(members))?;
    let reply = full_row_a10::accepted(owner, cmd.capability, cmd.kind, &cmd.payload).await?;
    let (status, revision) = ui::result(&reply)?;
    full_row_a17::require(
        status == house::HouseDisposition::Ok as u64 && revision > list.revision,
        ("expected updated guest list", status, revision),
    )?;
    Ok(list.members)
}

async fn guest(
    owner: &mut DevClientSession,
    clients: &SeamClients<'_>,
    world: &BundleWorld,
) -> TestResult {
    let original = guests(owner, clients.world, vec![clients.characters[0]]).await?;
    let result = full_e2ef4::keep_alive(owner, async {
        let entrance = full_row_a14::entrance()?;
        let start = character_prep::placement_start(world, entrance, |at| at == entrance)
            .ok_or("guest expected route to house, none")?;
        character_prep::place_released_character(clients, 0, "A23.full", start, "guest entrance")
            .await?;
        let mut seed = connect_character(clients, 0xa4, 0).await?;
        let grant = character_prep::grant_item(&seed, 29432, 1).await;
        harness_support::seed_logout(&mut seed).await?;
        drop(seed);
        grant?;
        let mut visitor = connect_character(clients, 0xa4, 0).await?;
        let checked = async {
            full_row_g07::enter_house(&mut visitor, clients).await?;
            walk_inside(&mut visitor, world).await?;
            check_use(
                &mut visitor,
                &Case(
                    "guest",
                    29432,
                    "You cannot spawn a hireling on another's person house.",
                    &[3],
                ),
            )
            .await
        }
        .await;
        harness_support::seed_logout(&mut visitor).await?;
        checked
    })
    .await;
    guests(owner, clients.world, original).await?;
    result
}
