//! A23 item USE, rows=329:1. Run OTERYN_E2E_ROW_PART=0 and 1 on fresh fixtures.
//! A23_BATCH rotates the table entries. The default is zero.
use super::*;
use full_row_a17::Steps;
#[path = "full_row_a23_more.rs"]
mod more;

pub(super) async fn run_packet(clients: &SeamClients<'_>) {
    let mut steps = Steps::new("A23");
    match std::env::var("OTERYN_E2E_ROW_PART") {
        Err(std::env::VarError::NotPresent) => Box::pin(journey(&mut steps, clients)).await,
        Ok(part) if part == "0" => Box::pin(journey(&mut steps, clients)).await,
        Ok(part) if part == "1" => Box::pin(more::journey(&mut steps, clients)).await,
        other => {
            steps
                .check("row-part", 1, async {
                    Err::<(), _>(
                        format!("OTERYN_E2E_ROW_PART expected 0 or 1, saw {other:?}").into(),
                    )
                })
                .await;
        }
    }
    steps.finish("a23");
}

use oteryn_dev_client::DevClientSession;
use oteryn_dev_client::client_runtime::{item_use, world_interaction::Target};
use oteryn_protocol_oteryn::item_view::ItemHandle;
use seen::{Cue, Seen};

struct Case(&'static str, u32, &'static str, &'static [u32]);

// Zero-based rotation of instruments and rust targets. All three note colours run every time.
fn batch() -> usize {
    std::env::var("A23_BATCH")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or_default()
}

struct Rust(u32, &'static [u32], &'static str);
fn rust() -> &'static Rust {
    const TARGETS: &[Rust] = &[
        Rust(
            8894,
            &[3358, 3377, 3359, 3357],
            "The armor was already damaged so badly that it broke when you tried to clean it.",
        ),
        Rust(
            8895,
            &[3358, 3359, 3357, 3370, 8063, 3381],
            "The armor was already damaged so badly that it broke when you tried to clean it.",
        ),
        Rust(
            8896,
            &[3359, 3357, 3370, 3381, 8063, 3360],
            "The armor was already damaged so badly that it broke when you tried to clean it.",
        ),
        Rust(
            8897,
            &[3558, 3362, 3372, 3557],
            "The legs were already damaged so badly that they broke when you tried to clean them.",
        ),
        Rust(
            8898,
            &[3362, 3558, 3372, 3557, 3371],
            "The legs were already damaged so badly that they broke when you tried to clean them.",
        ),
        Rust(
            8899,
            &[3372, 3557, 3371, 3382, 3364],
            "The legs were already damaged so badly that they broke when you tried to clean them.",
        ),
        Rust(
            8902,
            &[3410, 3432, 7460, 3419, 3434],
            "The shield was already damaged so badly that it broke when you tried to clean it.",
        ),
        Rust(
            8907,
            &[3354, 3376, 3353, 3351, 3385, 3391],
            "The helmet was already damaged so badly that it broke when you tried to clean it.",
        ),
        Rust(
            8908,
            &[3353, 3351, 3385, 3391, 3392],
            "The helmet was already damaged so badly that it broke when you tried to clean it.",
        ),
    ];
    &TARGETS[batch() % TARGETS.len()]
}

async fn group(
    steps: &mut Steps,
    scope: &SeamClients<'_>,
    account: &'static str,
    level: u32,
    profile: &'static str,
    cases: &[Case],
) {
    let Some(own) = steps
        .check(
            account,
            20,
            character_prep::dedicated_character(scope, account),
        )
        .await
    else {
        return;
    };
    let clients = &own.clients(scope);
    let ready = steps
        .check(account, 110, async {
            // Monthly scroll batches continue on the already prepared account.
            if !cases.first().is_some_and(|case| case.0.starts_with("day-")) {
                character_prep::prepare_build(clients, 0, level, profile).await?;
            }
            let mut grants = std::collections::BTreeMap::new();
            for case in cases {
                *grants.entry(case.1).or_insert(0u32) += 1;
            }
            if grants.contains_key(&9016) {
                grants.insert(rust().0, 1);
            }
            if grants.contains_key(&3577) {
                grants.insert(3577, 7);
            }
            if grants.contains_key(&12551) && !cases.iter().any(|c| c.0 == "free-afflicted") {
                for id in 12552..=12556 {
                    grants.insert(id, 1);
                }
            }
            if grants.len() > 8 || grants.values().sum::<u32>() > 100 {
                return Err(format!("expected one legal grant, saw {grants:?}").into());
            }
            if grants.contains_key(&2953) && cases.iter().any(|c| c.0 == "lake-panpipes") {
                more::lake(clients).await?;
            }
            let mut seed = connect_character(clients, 0xa3, 0).await?;
            let grants = grants.into_iter().collect::<Vec<_>>();
            let result = character_prep::grant_items(&seed, &grants).await;
            harness_support::seed_logout(&mut seed).await?;
            drop(seed);
            let Err(refusal) = result else {
                return Ok(Ok(()));
            };
            // One Item the node cannot mint must not hide the others: each comes alone then.
            let mut refused = vec![refusal.to_string()];
            for grant in grants {
                let mut seed = connect_character(clients, 0xa3, 0).await?;
                // The refused list may have placed the Items before the one it stopped at.
                let carried = provisioning::item_reference(&provisioning::item_index()?, grant.0)
                    .is_ok_and(|item| {
                        seed.inventory().is_some_and(|view| {
                            view.entries.iter().any(|e| e.item_definition_ref == item)
                        })
                    });
                if !carried && let Err(error) = character_prep::grant_items(&seed, &[grant]).await {
                    refused.push(format!("{grant:?}: {error}"));
                }
                harness_support::seed_logout(&mut seed).await?;
            }
            Ok(Err(refused))
        })
        .await;
    let Some(grant) = ready else { return };
    steps
        .check(account, 10, async {
            full_row_a17::require(grant.is_ok(), ("expected every Item granted", &grant))
        })
        .await;
    let mut session = None;
    for case in cases {
        let Some(mut client) = (match session.take() {
            Some(client) => Some(client),
            None => {
                steps
                    .check(account, 20, connect_character(clients, 0xa3, 0))
                    .await
            }
        }) else {
            steps.blocked(&[case.0], "character connection");
            continue;
        };
        let passed = steps
            .check(
                case.0,
                if case.0.starts_with("ground-") || matches!(case.1, 3577 | 9016 | 6578) {
                    35
                } else {
                    10
                },
                async {
                    check_use(&mut client, case).await.map_err(|error| {
                        format!(
                            "{} id={} expected {:?} effects {:?}, saw {error}",
                            case.0, case.1, case.2, case.3
                        )
                        .into()
                    })
                },
            )
            .await;
        if passed.is_some() {
            session = Some(client);
        } else {
            steps
                .check("logout", 15, harness_support::seed_logout(&mut client))
                .await;
        }
    }
    if let Some(mut client) = session {
        steps
            .check("logout", 15, harness_support::seed_logout(&mut client))
            .await;
    }
}

async fn check_use(client: &mut DevClientSession, case: &Case) -> TestResult {
    if case.0 == "empty-tile" {
        return more::empty_tile(client).await;
    }
    if case.0.starts_with("ground-") {
        return more::ground(client, case).await;
    }
    if case.1 == 3577 {
        // Six portions of meat at 180 seconds each leave less than one portion free.
        for portion in 1..=6 {
            let source = full_row_w19b::handle(client, 3577)?;
            client.service_liveness(Duration::from_millis(1100)).await?;
            let mut meal = Seen::start(client);
            let (_, outcome, _) =
                character_prep::use_item_unless_busy(client, source, Duration::from_secs(2))
                    .await?;
            meal.watch(client, Duration::from_millis(200)).await?;
            full_row_a17::require(
                outcome == oteryn_protocol_oteryn::world_object::UseDisposition::Committed,
                ("expected meat consumed", portion, outcome, meal),
            )?;
        }
    }
    let handle = if case.1 == 6578 {
        let key = provisioning::item_reference(&provisioning::item_index()?, case.1)?;
        character_prep::equip_unless_busy(client, key).await?;
        character_prep::await_state(client, "party hat on head", |c, _| {
            c.inventory()?
                .equipment
                .iter()
                .find(|e| {
                    e.slot == oteryn_protocol_oteryn::item_view::EquipmentSlot::Head
                        && e.item.item_definition_ref == key
                })
                .map(|e| e.item.handle)
        })
        .await?
    } else {
        full_row_w19b::handle(client, case.1)?
    };
    client.service_liveness(Duration::from_millis(1100)).await?;
    let before = if matches!(case.1, 9016 | 34109 | 39546 | 43895 | 39704 | 2953) {
        full_row_w19b::carried(client)?
    } else {
        std::collections::BTreeMap::new()
    };
    let mut seen = Seen::start(client);
    if case.0.starts_with("free-") {
        // PremiumRequired is rendered by the client, not delivered in a chat event.
        use oteryn_dev_client::client_runtime::world_interaction as ui;
        let command = ui::Command {
            target: Target::Item(handle),
            action: ui::Action::Use,
            selection: None,
        };
        seen.answered(ui::send(client.session_mut(), &command).await?);
        return seen
            .require(client, Duration::from_secs(2), &[Cue::Text(case.2.into())])
            .await;
    }
    if case.1 == 9016 {
        let target = full_row_w19b::handle(client, rust().0)?;
        let payload = item_use::use_with_payload(handle, &Target::Item(target))?;
        let reply = character_prep::use_payload_unless_busy(client, &payload).await?;
        seen.watch(client, Duration::from_secs(2)).await?;
        let after = full_row_w19b::carried(client)?;
        let mut results = Vec::new();
        for &id in rust().1 {
            if after.get(&id).copied().unwrap_or_default()
                == before.get(&id).copied().unwrap_or_default() + 1
            {
                results.push(id);
            }
        }
        let expected = if results.is_empty() {
            vec![
                Cue::TextAs("local:MonsterSay".into(), case.2.into()),
                Cue::Effect(4),
            ]
        } else {
            vec![Cue::Effect(15)]
        };
        return full_row_a17::require(
            full_row_w19b::handle(client, rust().0).is_err()
                && full_row_w19b::handle(client, 9016).is_err()
                && results.len() <= 1
                && seen.missing(&expected).is_empty(),
            (
                "expected rust target and remover consumed",
                rust().0,
                expected,
                results,
                reply.status,
                seen,
            ),
        );
    }
    let (reply, outcome, _) =
        character_prep::use_item_unless_busy(client, handle, Duration::from_secs(4)).await?;
    if let Some(words) = client
        .session_mut()
        .decode_use_receipt(&reply.payload)
        .ok()
        .and_then(|receipt| receipt.utterance)
    {
        seen.answered(words.text());
    }
    if let Ok((_, Some(detail))) =
        oteryn_protocol_oteryn::refusal_detail::split_command_refusal_detail(&reply.payload)
    {
        seen.answered(detail.reference_message());
    }
    if matches!(case.1, 34109 | 39546 | 43895) {
        seen.watch(client, Duration::from_secs(2)).await?;
        let after = full_row_w19b::carried(client)?;
        let pool = match case.1 {
            39546 => more::PRIMAL,
            43895 => more::COVET,
            _ => SOUL,
        };
        let drawn: Vec<_> = pool
            .iter()
            .filter(|(id, _)| {
                after.get(id).copied().unwrap_or_default()
                    == before.get(id).copied().unwrap_or_default() + 1
            })
            .collect();
        let [(_, name)] = drawn.as_slice() else {
            return Err(
                format!("expected one reward from {pool:?}, saw {drawn:?} {seen:?}").into(),
            );
        };
        return seen
            .require(
                client,
                Duration::from_millis(250),
                &[Cue::Text(format!("You received a {name}."))],
            )
            .await;
    }
    if case.1 == 39704 {
        seen.watch(client, Duration::from_secs(2)).await?;
        let expected = full_row_w19b::changed(
            &before,
            &[
                (39704, -1),
                (37533, 1),
                (37530, 1),
                (37531, 1),
                (37532, 1),
                (37461, 1),
                (37463, 1),
                (37467, 1),
                (37468, 1),
            ],
        )?;
        let after = full_row_w19b::carried(client)?;
        let sparks = seen
            .effects
            .iter()
            .filter(|&&(at, id)| at == client.world_spatial().actor_position && id == 203)
            .count();
        return full_row_a17::require(
            after == expected && sparks == 8,
            ("expected eight sparks and contents", expected, after, seen),
        );
    }
    if case.0 == "lake-panpipes" {
        seen.watch(client, Duration::from_secs(1)).await?;
        let after = full_row_w19b::carried(client)?;
        let expected = full_row_w19b::changed(&before, &[(25782, 1)])?;
        full_row_a17::require(
            after == expected,
            ("expected colourful notes", expected, after, &seen),
        )?;
    }
    let mut cues: Vec<_> = case
        .3
        .iter()
        .map(|&id| {
            if case.0 == "lake-panpipes"
                || case.0.starts_with("music-")
                || matches!(
                    case.1,
                    6570 | 6571 | 8853 | 14751 | 14759 | 6558 | 6572 | 21203 | 2948
                        ..=2958 | 14253 | 3219
                )
            {
                Cue::Effect(id)
            } else {
                Cue::EffectAt(client.world_spatial().actor_position, id)
            }
        })
        .collect();
    if case.0.starts_with("drink-") {
        cues.push(Cue::Sound(2787));
    }
    if case.0.starts_with("premium-say-")
        || case.0.starts_with("dish-") && case.0 != "dish-cooldown"
        || matches!(case.1, 6572 | 6576)
    {
        cues.push(Cue::TextAs("local:MonsterSay".into(), case.2.into()));
    } else if !case.2.is_empty() {
        cues.push(Cue::Text(case.2.to_owned()));
    }
    seen.require(client, Duration::from_secs(2), &cues)
        .await
        .map_err(|error| format!("{outcome:?} {error} {seen:?}").into())
}

async fn journey(steps: &mut Steps, clients: &SeamClients<'_>) {
    character_prep::declare_seeded(
        "A23.full",
        "vocations,levels,premium,carried-items,source-and-dummy-positions",
        "isolate item use from acquisition and levelling",
    );
    stations(steps, clients, STATIONS).await;
    group(
        steps,
        clients,
        "NODE_BOOT_P02_ACCOUNT",
        8,
        "knight-level8",
        &[
            Case(
                "refuse-236",
                236,
                "Only knights, monks and paladins of level 50 or above may drink this fluid.",
                &[],
            ),
            Case(
                "refuse-237",
                237,
                "Only players of level 50 or above may drink this fluid.",
                &[],
            ),
            Case(
                "refuse-238",
                238,
                "Only players of level 80 or above may drink this fluid.",
                &[],
            ),
            Case(
                "refuse-239",
                239,
                "Only knights of level 80 or above may drink this fluid.",
                &[],
            ),
            Case(
                "refuse-7643",
                7643,
                "Only knights of level 130 or above may drink this fluid.",
                &[],
            ),
            Case(
                "refuse-23375",
                23375,
                "Only knights of level 200 or above may drink this fluid.",
                &[],
            ),
            Case(
                "refuse-53163",
                53163,
                "Only players of level 130 or above may drink this fluid.",
                &[],
            ),
            Case("dish-29416", 29416, "Blurg.", &[]),
        ],
    )
    .await;
    group(
        steps,
        clients,
        "NODE_BOOT_P07_ACCOUNT",
        8,
        "knight-level8",
        &[
            Case(
                "scroll-level",
                43946,
                "Only a hero of level 51 or above can decipher this scroll.",
                &[],
            ),
            Case("dish-29408", 29408, "Chomp.", &[]),
            Case(
                "dish-cooldown",
                29409,
                "You're still too full to eat any gourmet dishes for a while.",
                &[],
            ),
            Case(
                "lamp-outside",
                29432,
                "You may use this only inside a house.",
                &[3],
            ),
            Case("full", 3577, "You are full.", &[]),
            Case("soul-bag", 34109, "", &[]),
            Case(
                "refuse-53164",
                53164,
                "Only players of level 200 or above may drink this fluid.",
                &[],
            ),
            Case("empty-vial", 2874, "It is empty.", &[]),
        ],
    )
    .await;
    group(
        steps,
        clients,
        "NODE_BOOT_P06_ACCOUNT",
        1000,
        "sweep-knight",
        &[
            Case(
                "refuse-7440",
                7440,
                "Only sorcerers and druids may drink this potion.",
                &[],
            ),
            Case(
                "refuse-7443",
                7443,
                "Only paladins may drink this potion.",
                &[],
            ),
            Case(
                "refuse-7642",
                7642,
                "Only monks and paladins of level 80 or above may drink this fluid.",
                &[],
            ),
            Case(
                "refuse-23373",
                23373,
                "Only druids and sorcerers of level 130 or above may drink this fluid.",
                &[],
            ),
            Case(
                "refuse-23374",
                23374,
                "Only monks and paladins of level 130 or above may drink this fluid.",
                &[],
            ),
            Case(
                "refuse-35563",
                35563,
                "Only sorcerers and druids of level 14 or above may drink this potion.",
                &[],
            ),
            Case(
                "refuse-53162",
                53162,
                "Only paladins, monks, sorcerers and druids of level 100 or above may drink this fluid.",
                &[],
            ),
            Case(
                "dish-29409",
                29409,
                "Yummm.",
                &[],
            ),
        ],
    )
    .await;
    group(
        steps,
        clients,
        "NODE_BOOT_P10_ACCOUNT",
        1000,
        "sweep-sorcerer",
        &[
            Case(
                "refuse-7439",
                7439,
                "Only knights may drink this potion.",
                &[],
            ),
            Case("drink-mastermind", 7440, "You feel smarter.", &[13]),
            Case("drink-shield", 35563, "Aaaah...", &[38]),
            Case("dish-29410", 29410, "Munch.", &[]),
            Case(
                "green-notes",
                [2948, 2949, 2950, 14253, 2954, 2955, 2956, 3219, 2957][batch() % 9],
                "",
                &[19],
            ),
            Case("panpipes", 2953, "", &[24]),
            Case("war-horn", 2958, "", &[20]),
            Case("trumpet", 6572, "TOOOOOOT!", &[24]),
        ],
    )
    .await;
    group(
        steps,
        clients,
        "NODE_BOOT_P18_ACCOUNT",
        1000,
        "sweep-paladin",
        &[
            Case("drink-bullseye", 7443, "You feel more accurate.", &[15]),
            Case("drink-antidote", 7644, "Aaaah...", &[13]),
            Case("drink-blood", 6558, "", &[1]),
            Case("dish-29411", 29411, "Munch.", &[]),
            Case(
                "rocket",
                6576,
                "Ouch! Rather place it on the ground next time.",
                &[7, 16],
            ),
            Case("hat", 6578, "", &[28]),
            Case("rust-remover", 9016, rust().2, &[4]),
        ],
    )
    .await;
    group(
        steps,
        clients,
        "NODE_BOOT_P01_ACCOUNT",
        1000,
        "sweep-knight",
        &[
            Case(
                "scroll-abridged",
                43946,
                "You have gained 3 promotion points for the Wheel of Destiny by deciphering the abridged promotion scroll.",
                &[],
            ),
            Case(
                "scroll-basic",
                43947,
                "You have gained 5 promotion points for the Wheel of Destiny by deciphering the basic promotion scroll.",
                &[],
            ),
            Case(
                "scroll-revised",
                43948,
                "You have gained 9 promotion points for the Wheel of Destiny by deciphering the revised promotion scroll.",
                &[],
            ),
            Case(
                "scroll-extended",
                43949,
                "You have gained 13 promotion points for the Wheel of Destiny by deciphering the extended promotion scroll.",
                &[],
            ),
            Case(
                "scroll-advanced",
                43950,
                "You have gained 20 promotion points for the Wheel of Destiny by deciphering the advanced promotion scroll.",
                &[],
            ),
            Case(
                "scroll-duplicate",
                43946,
                "You have already deciphered this scroll.",
                &[],
            ),
            Case(
                "dish-29412",
                29412,
                "Yummm.",
                &[],
            ),
            Case(
                "drink-berserk",
                7439,
                "You feel stronger.",
                &[14],
            ),
            Case(
                "drink-transcendence",
                49271,
                "You feel more balanced.",
                &[14],
            ),
        ],
    )
    .await;
    group(
        steps,
        clients,
        "NODE_BOOT_W16_ACCOUNT",
        1000,
        "sweep-knight",
        &[
            Case(
                "dish-29413",
                29413,
                "Mmmmm.",
                &[],
            ),
            Case(
                "addon-before-base",
                16253,
                "You need the outfit for this part.",
                &[],
            ),
            Case(
                "soil-guardian",
                16252,
                "",
                &[9],
            ),
            Case(
                "soil-addon",
                16254,
                "",
                &[9],
            ),
            Case(
                "duplicate-outfit",
                16252,
                "You already own this outfit part.",
                &[],
            ),
            Case(
                "warlord",
                16255,
                "",
                &[53],
            ),
            Case(
                "makeshift",
                27655,
                "By using the plan you knock together a makeshift armour out of wooden planks, rusty nails and leather rags.",
                &[28],
            ),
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
            Case("dish-29414", 29414, "Munch.", &[]),
            Case("anniversary", 39704, "", &[203]),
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
            Case("dish-29415", 29415, "Chomp.", &[]),
            Case("surprise", 12045, "", &[3]),
            Case("glooth", 21203, "", &[17]),
            Case("christmas", 6506, "", &[28]),
        ],
    )
    .await;
}

// Source ids from Crystal data/items/items.xml, words and subtypes from fluids.lua.
// Use separate vessels so a failed drink cannot supply the next case.
struct Station(&'static str, u32, &'static [u32], u8, &'static str);
const STATIONS: &[Station] = &[
    Station(
        "water",
        2874,
        &[1922, 1923, 1924, 1925, 1926, 1927],
        1,
        "Gulp.",
    ),
    Station(
        "wine",
        2875,
        &[2521, 2527, 2528, 2529, 2530, 2531, 2532, 2533, 2534],
        2,
        "Aah...",
    ),
    Station("beer", 2876, &[2520], 3, "Aah..."),
    Station("lemonade", 2877, &[2522], 12, "Mmmh."),
    Station("rum", 2879, &[4848, 5512, 5513], 13, "Aah..."),
    Station("slime", 2880, &[2098, 2099, 2100, 2101], 6, "Urgh!"),
    Station(
        "exercise-distance",
        28552,
        &[28558, 28559, 28560, 28561, 28562, 28563, 28564, 28565],
        0,
        "Get closer to the dummy.",
    ),
    Station(
        "exercise-bow",
        28555,
        &[28558, 28559, 28560, 28561, 28562, 28563, 28564, 28565],
        0,
        "You have started training on an exercise dummy.",
    ),
];

struct Site {
    at: TilePos,
    ordinal: u8,
    start: TilePos,
}

impl Site {
    fn position(&self) -> oteryn_protocol_oteryn::world_spatial::ActorPosition {
        oteryn_protocol_oteryn::world_spatial::ActorPosition {
            x: i32::from(self.at.x),
            y: i32::from(self.at.y),
            floor: -i16::from(self.at.floor),
        }
    }
}

fn sites(
    clients: &SeamClients<'_>,
    stations: &[Station],
) -> TestResult<(&'static BundleWorld, Vec<Option<Site>>)> {
    let bytes = std::fs::read(required("NODE_BOOT_WORLD_BUNDLE")?)?;
    let pin = serde_json::from_slice(&std::fs::read(required("NODE_BOOT_WORLD_PIN")?)?)?;
    let world = load_world(
        bytes.clone(),
        &pin,
        WorldId::decode(&clients.world)?,
        ChannelId::decode(&clients.channel)?,
    )?;
    let mut found: Vec<Option<Site>> = stations.iter().map(|_| None).collect();
    let mut keys = std::collections::BTreeMap::new();
    for (i, s) in stations.iter().enumerate() {
        for id in s.2 {
            keys.entry(format!("oteryn:item.tibia.i{id}"))
                .or_insert_with(Vec::new)
                .push(i);
        }
    }
    oteryn_world_bundle::bundle::visit(&bytes, |manifest, sector| {
        for t in sector.tiles {
            for (ordinal, item) in t.items.iter().filter(|item| item.depth == 0).enumerate() {
                let Some(indices) = keys.get(&manifest.palette[item.palette as usize].key) else {
                    continue;
                };
                let Ok(ordinal) = u8::try_from(ordinal) else {
                    continue;
                };
                let at = TilePos {
                    x: t.x,
                    y: t.y,
                    floor: sector.floor,
                };
                for &i in indices {
                    if found[i].is_some() {
                        continue;
                    }
                    let s = &stations[i];
                    if s.0 == "tombstone" && (at.x, at.y, at.floor) != (32791, 32333, -9) {
                        continue;
                    }
                    if let Some(start) = character_prep::nearby_start(world, at, |p| {
                        let distance = p.x.abs_diff(at.x).max(p.y.abs_diff(at.y));
                        if s.0 == "tombstone" {
                            return (p.x, p.y) == (32791, 32334);
                        }
                        if s.0 == "outside-protection" {
                            return world
                                .base()
                                .tile(p.x, p.y, p.floor)
                                .is_some_and(|t| !t.protection_zone())
                                && world.facts().house_id(p).is_none();
                        }

                        distance == if s.1 == 28552 { 2 } else { 1 }
                            && (s.3 != 0
                                || world
                                    .base()
                                    .tile(p.x, p.y, p.floor)
                                    .is_some_and(|t| t.protection_zone()))
                    }) {
                        found[i] = Some(Site { at, ordinal, start });
                    }
                }
            }
        }
        Ok(())
    })?;
    Ok((world, found))
}

async fn stations(steps: &mut Steps, scope: &SeamClients<'_>, stations: &[Station]) {
    let Some(own) = steps
        .check(
            "source-player",
            20,
            character_prep::dedicated_character(scope, "NODE_BOOT_P17_CASTER_ACCOUNT"),
        )
        .await
    else {
        return;
    };
    let clients = &own.clients(scope);
    let Some((world, found)) = steps
        .check("find-sources", 90, async { sites(clients, stations) })
        .await
    else {
        return;
    };
    if steps
        .check("vessels-and-weapons", 60, async {
            character_prep::prepare_build(clients, 0, 1000, "sweep-paladin").await?;
            let mut seed = connect_character(clients, 0xa3, 0).await?;
            let mut items = stations.iter().map(|s| (s.1, 1)).collect::<Vec<_>>();
            items.sort_unstable();
            items.dedup();
            let result = character_prep::grant_items(&seed, &items).await;
            harness_support::seed_logout(&mut seed).await?;
            result
        })
        .await
        .is_none()
    {
        return;
    }
    if stations.iter().any(|s| s.0 == "tub-empty") {
        steps
            .check("tub-vessel", 20, async {
                let mut seed = connect_character(clients, 0xa3, 0).await?;
                let grant = character_prep::grant_item(&seed, 26076, 1).await;
                harness_support::seed_logout(&mut seed).await?;
                grant
            })
            .await;
    }
    for (s, site) in stations.iter().zip(found) {
        if matches!(s.0, "exercise-interrupt" | "exercise-stop") {
            if let Some((mut client, site)) = steps
                .check(s.0, 40, async {
                    let site = site.ok_or("expected accessible dummy, none found")?;
                    character_prep::place_released_character(
                        clients, 0, "A23.full", site.start, s.0,
                    )
                    .await?;
                    let mut client = connect_character(clients, 0xa3, 0).await?;
                    client.service_liveness(Duration::from_secs(10)).await?;
                    Ok((client, site))
                })
                .await
            {
                more::interrupt(steps, &mut client, &site, s.0 == "exercise-stop").await;
                steps
                    .check(
                        "exercise-logout",
                        15,
                        harness_support::seed_logout(&mut client),
                    )
                    .await;
            }
            continue;
        }
        steps
            .check(s.0, 40, async {
                let site = site.ok_or_else(|| {
                    format!("{} expected accessible source {:?}, found none", s.0, s.2)
                })?;
                character_prep::place_released_character(clients, 0, "A23.full", site.start, s.0)
                    .await?;
                let mut client = connect_character(clients, 0xa3, 0).await?;
                if s.3 == 0 {
                    client.service_liveness(Duration::from_secs(10)).await?;
                }
                let result = at_station(&mut client, world, s, &site).await;
                let logout = harness_support::seed_logout(&mut client).await;
                result.map_err(|error| format!("{} expected {:?}, saw {error}", s.0, s.4))?;
                logout
            })
            .await;
    }
}

async fn at_station(
    client: &mut DevClientSession,
    world: &BundleWorld,
    s: &Station,
    site: &Site,
) -> TestResult {
    use oteryn_protocol_oteryn::world_object::{
        MapUseTarget, UseIntent, UseTarget, WorldObjectTarget, encode_item_use_intent,
    };
    let source = full_row_w19b::handle(client, s.1)?;
    if s.0 == "tub-empty" {
        return more::tub(client, source, s).await;
    }
    if s.3 == 0 {
        use oteryn_protocol_oteryn::loop_training as wire;
        let (dummy, _) = visible_dummy(client, |at| at == site.at)?;
        let mut payload = vec![8, 1, 16];
        push_varint(&mut payload, source.get());
        payload.push(24);
        push_varint(&mut payload, dummy.get());
        let mut seen = Seen::start(client);
        let reply = character_prep::command_unless_busy(
            client,
            wire::CAPABILITY_TRAINING_V1,
            wire::COMMAND_TYPE_EXERCISE_TRAINING,
            &payload,
        )
        .await?;
        let origin = client.world_spatial().actor_position;
        let mut cues = vec![Cue::Text(s.4.into())];
        if s.0 != "outside-protection"
            && let Some(missile) = more::missile(s.1)
        {
            cues.extend([Cue::EffectAt(site.position(), 10), Cue::Missile(missile)]);
        }
        let result = seen.require(client, Duration::from_secs(5), &cues).await;
        if s.0 != "outside-protection"
            && let Some(missile) = more::missile(s.1)
        {
            client.service_liveness(Duration::from_millis(200)).await?;
            character_prep::command_unless_busy(
                client,
                wire::CAPABILITY_TRAINING_V1,
                wire::COMMAND_TYPE_EXERCISE_TRAINING,
                &[8, 3],
            )
            .await?;
            let flight = (origin, site.position(), missile);
            if !seen.missiles.contains(&flight) {
                return Err(format!(
                    "{} expected {cues:?} and flight {flight:?}, saw {seen:?}",
                    s.0
                )
                .into());
            }
        }
        return result.map_err(|error| format!("{:?} {seen:?} {error}", reply.status).into());
    }
    let key = crate::map::view::placement_key(site.at, site.ordinal)
        .ok_or("missing fluid source placement")?;
    let mut placement = world.base().digest().to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::Item(source),
        use_with: None,
        use_with_map_item: Some(MapUseTarget::Object(WorldObjectTarget {
            placement,
            expected_revision: 0,
        })),
        use_with_position: None,
    })
    .map_err(|e| format!("fill encoding {e:?}"))?;
    if s.0 == "tombstone" {
        return more::tombstone(client, &payload).await;
    }
    let mut fill = Seen::start(client);
    let reply = character_prep::use_payload_unless_busy(client, &payload).await?;
    let key = provisioning::item_reference(&provisioning::item_index()?, s.1)?;
    let handle = character_prep::await_state(client, "filled vessel", |c, events| {
        fill.note(&events);
        c.inventory()?
            .entries
            .iter()
            .find(|e| e.item_definition_ref == key && e.sub_type == u32::from(s.3))
            .map(|e| e.handle)
    })
    .await
    .map_err(|e| {
        format!(
            "expected subtype {} saw {:?} {fill:?} {e}",
            s.3, reply.status
        )
    })?;
    if s.0 == "prepare-blood" {
        return Ok(());
    }
    client.service_liveness(Duration::from_millis(250)).await?;
    if s.0.starts_with("tub-") {
        return more::tub(client, handle, s).await;
    }
    let mut seen = Seen::start(client);
    let (reply, _, _) =
        character_prep::use_item_unless_busy(client, handle, Duration::from_secs(4)).await?;
    if let Some(words) = client
        .session_mut()
        .decode_use_receipt(&reply.payload)
        .ok()
        .and_then(|r| r.utterance)
    {
        seen.answered(words.text());
    }
    seen.require(
        client,
        Duration::from_secs(2),
        &[Cue::TextAs("local:MonsterSay".into(), s.4.into())],
    )
    .await
}
fn push_varint(out: &mut Vec<u8>, mut value: u64) {
    while value >= 128 {
        out.push((value as u8 & 127) | 128);
        value >>= 7;
    }
    out.push(value as u8);
}
fn visible_dummy(
    client: &mut DevClientSession,
    select: impl Fn(TilePos) -> bool,
) -> TestResult<(ItemHandle, TilePos)> {
    use oteryn_protocol_oteryn::world_map::{MapDefinition, MapOrigin};

    let index = provisioning::item_index()?;
    let refs: std::collections::BTreeSet<_> = (28558..=28565)
        .map(|id| provisioning::item_reference(&index, id))
        .collect::<TestResult<_>>()?;
    let map = client
        .session_mut()
        .world_map_snapshot()
        .ok_or("world-map snapshot missing")?;
    for map_tile in &map.tiles {
        let at = tile(map_tile.position)?;
        if !select(at) {
            continue;
        }
        for item in &map_tile.items {
            if let (MapDefinition::Item(reference), MapOrigin::Handle(handle)) =
                (item.definition, item.origin)
                && refs.contains(&reference)
            {
                return Ok((handle, at));
            }
        }
    }
    Err("step=exercise-dummy need=visible-authored-dummy-handle-at-planned-position".into())
}

// reward_bags.lua, BAG_YOU_DESIRE. Match the actual inventory delta.
const SOUL: &[(u32, &str)] = &[
    (34082, "soulcutter"),
    (34083, "soulshredder"),
    (34084, "soulbiter"),
    (34085, "souleater"),
    (34086, "soulcrusher"),
    (34087, "soulmaimer"),
    (34097, "pair of soulwalkers"),
    (34099, "soulbastion"),
    (34088, "soulbleeder"),
    (34089, "soulpiercer"),
    (34094, "soulshell"),
    (34098, "pair of soulstalkers"),
    (34090, "soultainter"),
    (34092, "soulshanks"),
    (34095, "soulmantle"),
    (34091, "soulhexer"),
    (34093, "soulstrider"),
    (34096, "soulshroud"),
    (50254, "soulgarb"),
    (50240, "soulsoles"),
    (50159, "soulkamas"),
];
