use std::error::Error;
use std::future::Future;
use std::str::FromStr as _;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering as SeqOrdering};

use oteryn_gameplay_dispatch_core::logging_pinned_off;
use oteryn_protocol_oteryn::chat::{ChatIntent, ChatLine, ChatRoom};
use oteryn_simulation_determinism::SemanticTimeMicros;
use sqlx::{Connection as _, PgConnection};

use super::*;
use crate::durability::MigrationExecutor;
use crate::foundation::GameSessionId;

type TestResult = Result<(), Box<dyn Error>>;

const WORLD: [u8; 16] = [
    0x01, 0x90, 0x0a, 0x5d, 0xac, 0x96, 0x7a, 0xb2, 0x80, 0xe7, 0x01, 0x23, 0x45, 0x67, 0x89, 0xab,
];
const BASE: SemanticTimeMicros = SemanticTimeMicros::from_micros(1_000_000);
static DB_SEQUENCE: AtomicU64 = AtomicU64::new(0);

fn key_line(id: u8, activate: u64) -> String {
    format!("{id} {activate} {}\n", STANDARD.encode([id; 32]))
}

fn ring() -> RelayKeyRing {
    parse_keys(key_line(1, 0).as_bytes()).expect("ring")
}

fn session_of(tag: u8) -> GameSessionId {
    GameSessionId::decode(&[
        0x01, 0x90, 0x00, 0x00, 0x00, tag, 0x70, 0x00, 0x80, 0x00, 0, 0, 0, 0, 0, tag,
    ])
    .expect("session")
}

#[test]
fn the_key_file_is_parsed_and_malformed_files_are_refused() {
    let two = format!("{}\n  {}", key_line(1, 0), key_line(2, 5_000));
    assert!(parse_keys(two.as_bytes()).is_ok());
    for bad in [
        String::new(),
        "1 0\n".to_owned(),
        format!("{} extra", key_line(1, 0).trim_end()),
        format!("256 0 {}", STANDARD.encode([1_u8; 32])),
        format!("1 -1 {}", STANDARD.encode([1_u8; 32])),
        format!("1 0 {}", STANDARD.encode([1_u8; 31])),
        "1 0 not-base64!\n".to_owned(),
    ] {
        assert!(parse_keys(bad.as_bytes()).is_err(), "{bad:?}");
    }
    assert_eq!(
        parse_keys(&[0xff, 0xfe]).err(),
        Some(RelayConfigError::Format)
    );
    let duplicate = format!("{}{}", key_line(1, 0), key_line(1, 9));
    assert_eq!(
        parse_keys(duplicate.as_bytes()).err(),
        Some(RelayConfigError::Ring)
    );
}

#[test]
fn the_world_channel_follows_the_uuid_text() {
    assert_eq!(
        uuid_text(&WORLD),
        "01900a5d-ac96-7ab2-80e7-0123456789ab".to_owned()
    );
    assert_eq!(
        channel_name(&uuid_text(&WORLD)).expect("channel"),
        "oteryn_chat_01900a5dac967ab280e70123456789ab"
    );
}

#[test]
fn configuration_errors_name_a_reason_only() {
    for (error, reason) in [
        (RelayConfigError::File, "key_file_unreadable"),
        (RelayConfigError::Format, "key_file_malformed"),
        (RelayConfigError::Ring, "key_ring_invalid"),
        (RelayConfigError::World, "world_id_invalid"),
        (RelayConfigError::Endpoint, "database_endpoint_unavailable"),
    ] {
        assert_eq!(error.to_string(), reason);
    }
}

/// The four logging settings the relay pins (CP decision D1400) and the values it pins.
const PINNED: [(&str, &str); 4] = [
    ("log_parameter_max_length", "0"),
    ("log_parameter_max_length_on_error", "0"),
    ("log_statement", "'none'"),
    ("log_min_duration_statement", "-1"),
];

#[test]
fn the_pin_sets_every_logging_setting_in_session_scope_and_the_backstop_reads_each_back() {
    let statements: Vec<&str> = PIN_LOGGING_OFF.split(';').map(str::trim).collect();
    assert_eq!(statements.len(), PINNED.len());
    for ((setting, value), statement) in PINNED.iter().zip(&statements) {
        assert_eq!(*statement, format!("SET SESSION {setting} = {value}"));
        let read_back = format!(
            "current_setting('{setting}') = '{}'",
            value.trim_matches('\'')
        );
        assert!(logging_pinned_off!().contains(&read_back), "{read_back}");
    }
    assert!(!PIN_LOGGING_OFF.contains('$'), "the pin binds no parameter");
}

#[test]
fn a_relay_that_never_listened_refuses_to_send() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime");
    runtime.block_on(async {
        let options =
            PgConnectOptions::from_str("postgresql://nobody@127.0.0.1:1/none").expect("options");
        let relay = ChatRelay::new(ring(), WORLD, options).expect("relay");
        assert!(!relay.is_ready());
        let sent = relay
            .send(
                RelayDestination::Room {
                    room: ChatRoom::Help,
                },
                CharacterName::parse("Aela").expect("name"),
                ChatText::parse("hello").expect("text"),
            )
            .await;
        assert_eq!(sent, Err(ChatDisposition::ChatUnavailable));
    });
}

// ---- PostgreSQL: the relay against a real LISTEN/NOTIFY server --------------------------------

struct IsolatedDatabase {
    admin_url: String,
    database_name: String,
}

impl IsolatedDatabase {
    async fn create(test_name: &str) -> Result<Self, Box<dyn Error>> {
        let admin_url = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL")?;
        if !(admin_url.starts_with("postgresql://oteryn_test_admin:")
            && admin_url.rsplit_once('@').is_some_and(|(_, host)| {
                host.strip_prefix("127.0.0.1:")
                    .or_else(|| host.strip_prefix("localhost:"))
                    .and_then(|rest| rest.strip_suffix("/postgres"))
                    .is_some_and(|port| {
                        port.bytes().all(|b| b.is_ascii_digit()) && port.parse::<u16>().is_ok()
                    })
            })
            && admin_url.ends_with("/postgres")
            && !admin_url.contains(['?', '#', '\n', '\r']))
        {
            return Err("unsafe PostgreSQL test-admin URL".into());
        }
        let ordinal = DB_SEQUENCE.fetch_add(1, SeqOrdering::Relaxed);
        let database_name = format!(
            "oteryn_game_review_{}_{}_{test_name}",
            std::process::id(),
            ordinal
        );
        let mut admin = PgConnection::connect(&admin_url).await?;
        admin
            .execute(sqlx::query(sqlx::AssertSqlSafe(format!(
                "CREATE DATABASE {database_name}"
            ))))
            .await?;
        Ok(Self {
            admin_url,
            database_name,
        })
    }

    fn database_url(&self) -> Result<String, Box<dyn Error>> {
        let prefix = self
            .admin_url
            .strip_suffix("/postgres")
            .ok_or("invalid PostgreSQL test-admin URL")?;
        Ok(format!("{prefix}/{}", self.database_name))
    }

    async fn cleanup(self) -> TestResult {
        let mut admin = PgConnection::connect(&self.admin_url).await?;
        sqlx::query(
            "SELECT pg_terminate_backend(pid) FROM pg_stat_activity \
             WHERE datname = $1 AND pid <> pg_backend_pid()",
        )
        .bind(&self.database_name)
        .execute(&mut admin)
        .await?;
        admin
            .execute(sqlx::query(sqlx::AssertSqlSafe(format!(
                "DROP DATABASE IF EXISTS {}",
                self.database_name
            ))))
            .await?;
        // The relay role's parameter grants are cluster-wide: revoke them before dropping it.
        let role = format!("{}_relay", self.database_name);
        admin
            .execute(sqlx::query(sqlx::AssertSqlSafe(parameter_acl_change(
                &format!(
                    "IF EXISTS (SELECT 1 FROM pg_roles WHERE rolname = '{role}') THEN \
                     EXECUTE 'DROP OWNED BY {role}'; END IF;"
                ),
            ))))
            .await?;
        admin
            .execute(sqlx::query(sqlx::AssertSqlSafe(format!(
                "DROP ROLE IF EXISTS {role}"
            ))))
            .await?;
        Ok(())
    }
}

/// One block that changes parameter privileges. Every test's relay role is granted the same
/// parameters, and PostgreSQL updates one cluster-wide catalog row per parameter, so concurrent
/// tests take one advisory lock for the change instead of failing with "tuple concurrently
/// updated".
fn parameter_acl_change(body: &str) -> String {
    format!("DO $$ BEGIN PERFORM pg_advisory_xact_lock(7312200122); {body} END $$")
}

fn run_postgres_test<F>(future: F) -> TestResult
where
    F: Future<Output = TestResult>,
{
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(Box::pin(future))
}

/// A migrated database and the URL the relay connects with, as a least-privilege member of
/// `oteryn_game_runtime`. The role is granted `SET` on each parameter in `grants` only, as the
/// provisioning note of migration 0122 has a superuser do.
async fn relay_database(
    test_name: &str,
    grants: &[&str],
) -> Result<(IsolatedDatabase, String), Box<dyn Error>> {
    let database = IsolatedDatabase::create(test_name).await?;
    let url = database.database_url()?;
    MigrationExecutor::connect_migration(&url)
        .await?
        .apply_embedded_ledger()
        .await?;
    let role = format!("{}_relay", database.database_name);
    let mut admin = PgConnection::connect(&database.admin_url).await?;
    for statement in [
        format!(
            "CREATE ROLE {role} LOGIN PASSWORD 'relay' NOSUPERUSER IN ROLE oteryn_game_runtime"
        ),
        format!(
            "GRANT CONNECT ON DATABASE {} TO {role}",
            database.database_name
        ),
    ] {
        admin
            .execute(sqlx::query(sqlx::AssertSqlSafe(statement)))
            .await?;
    }
    let granted: String = grants
        .iter()
        .map(|parameter| format!("EXECUTE 'GRANT SET ON PARAMETER {parameter} TO {role}'; "))
        .collect();
    admin
        .execute(sqlx::query(sqlx::AssertSqlSafe(parameter_acl_change(
            &granted,
        ))))
        .await?;
    let host = url.split_once('@').ok_or("invalid database URL")?.1;
    let url = format!("postgresql://{role}:relay@{host}");
    Ok((database, url))
}

/// Every parameter the relay pins: the grant of a correctly provisioned relay role.
fn all_pinned() -> Vec<&'static str> {
    PINNED.iter().map(|(setting, _)| *setting).collect()
}

/// Logging defaults for the relay role in `database` that would log everything, bind parameters
/// included, unless the session pins them off.
const LOG_EVERYTHING: [(&str, &str); 4] = [
    ("log_parameter_max_length", "-1"),
    ("log_parameter_max_length_on_error", "-1"),
    ("log_statement", "'all'"),
    ("log_min_duration_statement", "0"),
];

/// Sets logging settings for the relay role in `database`, as the test admin. They apply to
/// sessions that start afterwards.
async fn provision_logging(database: &IsolatedDatabase, settings: &[(&str, &str)]) -> TestResult {
    let mut admin = PgConnection::connect(&database.admin_url).await?;
    let name = &database.database_name;
    for (setting, value) in settings {
        admin
            .execute(sqlx::query(sqlx::AssertSqlSafe(format!(
                "ALTER ROLE {name}_relay IN DATABASE {name} SET {setting} = {value}"
            ))))
            .await?;
    }
    Ok(())
}

/// A node: its relay installed in its chat runtime, with one admitted session.
fn node(url: &str, session: GameSessionId, name: &str, character: [u8; 16]) -> ChatRuntime {
    let chat = ChatRuntime::default();
    let options = PgConnectOptions::from_str(url).expect("options");
    chat.install_relay(Arc::new(
        ChatRelay::new(ring(), WORLD, options).expect("relay"),
    ));
    chat.admit_as(session, name, Some(character), BASE);
    chat
}

/// A Channel node of `world`: one Channel runtime of that World, or of another World.
fn node_in(
    world: [u8; 16],
    url: &str,
    session: GameSessionId,
    name: &str,
    character: [u8; 16],
) -> ChatRuntime {
    let chat = ChatRuntime::default();
    let options = PgConnectOptions::from_str(url).expect("options");
    chat.install_relay(Arc::new(
        ChatRelay::new(ring(), world, options).expect("relay"),
    ));
    chat.admit_as(session, name, Some(character), BASE);
    chat
}

fn relay_of(chat: &ChatRuntime) -> &ChatRelay {
    chat.relay().expect("installed relay")
}

/// Waits up to `seconds` for `done`.
async fn wait_for(seconds: u64, mut done: impl FnMut() -> bool) -> bool {
    for _ in 0..seconds * 20 {
        if done() {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    done()
}

fn character(marker: u8) -> [u8; 16] {
    let mut bytes = [marker; 16];
    bytes[6] = 0x70;
    bytes[8] = 0x80;
    bytes
}

#[test]
fn two_nodes_of_a_world_exchange_room_and_private_lines() -> TestResult {
    run_postgres_test(async {
        let (database, url) = relay_database("chat_relay_exchange", &all_pinned()).await?;
        let (aela, bryn) = (session_of(0x71), session_of(0x72));
        let first = node(&url, aela, "Aela", character(0x31));
        let second = node(&url, bryn, "Bryn", character(0x32));
        let shutdown = CancellationToken::new();
        // A window with no startup floor: the rules of the floor are tested in `chat::relay`.
        let listeners = async {
            let _ = first_of(
                relay_of(&first).run_from(Some(ReplayWindow::starting_at(0)), &first, &shutdown),
                relay_of(&second).run_from(Some(ReplayWindow::starting_at(0)), &second, &shutdown),
            )
            .await;
        };
        let exchange = async {
            assert!(
                wait_for(10, || relay_of(&first).is_ready()
                    && relay_of(&second).is_ready())
                .await,
                "both relays listen"
            );
            for (chat, session) in [(&first, aela), (&second, bryn)] {
                assert!(
                    chat.pre_gate(session, &ChatIntent::OpenRoom(ChatRoom::Help), BASE)
                        .is_some_and(|done| done.disposition == ChatDisposition::Ok)
                );
            }
            relay_of(&first)
                .send(
                    RelayDestination::Room {
                        room: ChatRoom::Help,
                    },
                    CharacterName::parse("Aela").expect("name"),
                    ChatText::parse("hello world").expect("text"),
                )
                .await
                .expect("sent");
            let mut heard = Vec::new();
            assert!(
                wait_for(10, || {
                    heard.extend(second.drain(bryn));
                    !heard.is_empty()
                })
                .await
            );
            assert_eq!(
                heard,
                vec![ChatLine::Room {
                    room: ChatRoom::Help,
                    speaker_name: "Aela".to_owned(),
                    text: "hello world".to_owned(),
                }]
            );
            // The sender's own listener delivers the line back to its session too.
            assert!(wait_for(10, || !first.drain(aela).is_empty()).await);

            let recipient =
                oteryn_protocol_oteryn::CharacterId::decode(&character(0x32)).expect("character");
            relay_of(&first)
                .send(
                    RelayDestination::Private { recipient },
                    CharacterName::parse("Aela").expect("name"),
                    ChatText::parse("psst").expect("text"),
                )
                .await
                .expect("sent");
            let mut heard = Vec::new();
            assert!(
                wait_for(10, || {
                    heard.extend(second.drain(bryn));
                    !heard.is_empty()
                })
                .await
            );
            assert_eq!(
                heard,
                vec![ChatLine::Private {
                    speaker_name: "Aela".to_owned(),
                    text: "psst".to_owned(),
                }]
            );
            // Only the recipient's node delivers a private line.
            tokio::time::sleep(Duration::from_millis(300)).await;
            assert!(first.drain(aela).is_empty());
        };
        let finished = first_of(Box::pin(exchange), Box::pin(listeners)).await;
        shutdown.cancel();
        drop((first, second));
        database.cleanup().await?;
        finished.ok_or("the relays stopped")?;
        Ok(())
    })
}

/// chsw (owner, 2026-11-17): World Chat is shared by every Channel of one World and never
/// reaches another World. Each Channel is its own node; the relay is keyed by the World only.
#[test]
fn world_chat_reaches_another_channel_of_the_world_and_never_another_world() -> TestResult {
    run_postgres_test(async {
        let (database, url) = relay_database("chat_relay_channels", &all_pinned()).await?;
        let mut other_world = WORLD;
        other_world[15] ^= 0x01;
        let (aela, bryn, cato) = (session_of(0x73), session_of(0x74), session_of(0x75));
        let channel_a = node_in(WORLD, &url, aela, "Aela", character(0x33));
        let channel_b = node_in(WORLD, &url, bryn, "Bryn", character(0x34));
        let elsewhere = node_in(other_world, &url, cato, "Cato", character(0x35));
        let shutdown = CancellationToken::new();
        let listeners = async {
            let window = || Some(ReplayWindow::starting_at(0));
            let _ = first_of(
                relay_of(&channel_a).run_from(window(), &channel_a, &shutdown),
                async {
                    let _ = first_of(
                        relay_of(&channel_b).run_from(window(), &channel_b, &shutdown),
                        async {
                            let _ = relay_of(&elsewhere)
                                .run_from(window(), &elsewhere, &shutdown)
                                .await;
                        },
                    )
                    .await;
                },
            )
            .await;
        };
        let exchange = async {
            assert!(
                wait_for(10, || [&channel_a, &channel_b, &elsewhere]
                    .iter()
                    .all(|chat| relay_of(chat).is_ready()))
                .await,
                "every relay listens"
            );
            for (chat, session) in [(&channel_a, aela), (&channel_b, bryn), (&elsewhere, cato)] {
                assert!(
                    chat.pre_gate(session, &ChatIntent::OpenRoom(ChatRoom::World), BASE)
                        .is_some_and(|done| done.disposition == ChatDisposition::Ok)
                );
            }
            relay_of(&channel_a)
                .send(
                    RelayDestination::Room {
                        room: ChatRoom::World,
                    },
                    CharacterName::parse("Aela").expect("name"),
                    ChatText::parse("trade at the depot").expect("text"),
                )
                .await
                .expect("sent");
            let mut heard = Vec::new();
            assert!(
                wait_for(10, || {
                    heard.extend(channel_b.drain(bryn));
                    !heard.is_empty()
                })
                .await,
                "the other Channel of the World hears the World Chat line"
            );
            assert_eq!(
                heard,
                vec![ChatLine::Room {
                    room: ChatRoom::World,
                    speaker_name: "Aela".to_owned(),
                    text: "trade at the depot".to_owned(),
                }]
            );
            // The sender's own Channel delivers it back, so the other World had the same time.
            assert!(wait_for(10, || !channel_a.drain(aela).is_empty()).await);
            assert!(
                elsewhere.drain(cato).is_empty(),
                "World Chat never reaches another World"
            );
        };
        let finished = first_of(Box::pin(exchange), Box::pin(listeners)).await;
        shutdown.cancel();
        drop((channel_a, channel_b, elsewhere));
        database.cleanup().await?;
        finished.ok_or("the relays stopped")?;
        Ok(())
    })
}

#[test]
fn a_listening_relay_stores_its_world_lease() -> TestResult {
    run_postgres_test(async {
        let (database, url) = relay_database("chat_relay_lease", &all_pinned()).await?;
        let chat = node(&url, session_of(0x71), "Aela", character(0x31));
        let shutdown = CancellationToken::new();
        let check = async {
            let mut connection = PgConnection::connect(&url).await.expect("connect");
            let mut leased = None;
            for _ in 0..100 {
                leased = sqlx::query_scalar(
                    "SELECT leased_until_micros FROM game_chat_relay_leases \
                     WHERE world_id = '01900a5d-ac96-7ab2-80e7-0123456789ab'",
                )
                .fetch_optional(&mut connection)
                .await
                .expect("lease query");
                if leased.is_some() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            let leased: i64 = leased.expect("lease row");
            // A fresh start is not ready before its floor, past the stored reading.
            assert!(!relay_of(&chat).is_ready());
            let now: i64 = sqlx::query_scalar(
                "SELECT floor(extract(epoch FROM clock_timestamp()) * 1000000)::bigint",
            )
            .fetch_one(&mut connection)
            .await
            .expect("clock");
            assert!(leased > now, "the lease runs ahead of the database clock");
        };
        let finished = first_of(
            Box::pin(check),
            Box::pin(relay_of(&chat).run(&chat, &shutdown)),
        )
        .await;
        shutdown.cancel();
        drop(chat);
        database.cleanup().await?;
        finished.ok_or("the relay stopped")?;
        Ok(())
    })
}

/// Without `GRANT SET ON PARAMETER` on every pinned setting that needs it the relay refuses to
/// start: it never becomes ready, answers `CHAT_UNAVAILABLE`, stops retrying and notifies nothing.
#[test]
fn a_relay_role_without_the_set_grant_fails_closed() -> TestResult {
    run_postgres_test(async {
        let mut cases: Vec<(&str, Vec<&str>)> = vec![("chat_relay_no_grant", Vec::new())];
        // `log_parameter_max_length_on_error` is user-settable: any role may pin it. The other
        // three need the grant, so a grant missing any one of them is refused.
        for missing in [
            "log_parameter_max_length",
            "log_statement",
            "log_min_duration_statement",
        ] {
            let granted = all_pinned()
                .into_iter()
                .filter(|setting| *setting != missing)
                .collect();
            cases.push(("chat_relay_partial_grant", granted));
        }
        for (test_name, granted) in cases {
            let (database, url) = relay_database(test_name, &granted).await?;
            let channel = channel_name(&uuid_text(&WORLD)).expect("channel");
            // Listening needs no parameter privilege: this listener sees anything the relay sends.
            let mut observer = PgListener::connect(&url).await?;
            observer.listen(&channel).await?;
            let chat = node(&url, session_of(0x71), "Aela", character(0x31));
            let shutdown = CancellationToken::new();
            let check = async {
                assert!(
                    wait_for(10, || relay_of(&chat).pin_refused()).await,
                    "a refused SET marks the relay refused ({granted:?})"
                );
                assert!(!wait_for(1, || relay_of(&chat).is_ready()).await);
                relay_of(&chat).force_ready(1);
                assert!(
                    !relay_of(&chat).is_ready(),
                    "a refused relay is never ready"
                );
                assert_eq!(
                    chat.pre_gate(
                        session_of(0x71),
                        &ChatIntent::Room {
                            room: ChatRoom::Help,
                            text: "x".to_owned(),
                        },
                        BASE,
                    )
                    .map(|done| done.disposition),
                    Some(ChatDisposition::ChatUnavailable)
                );
                assert_eq!(
                    relay_of(&chat)
                        .send(
                            RelayDestination::Room {
                                room: ChatRoom::Help,
                            },
                            CharacterName::parse("Aela").expect("name"),
                            ChatText::parse("hello").expect("text"),
                        )
                        .await,
                    Err(ChatDisposition::ChatUnavailable)
                );
                assert!(
                    wait_for(5, || relay_of(&chat).pool.is_closed()).await,
                    "a refused relay closes its pool and stops retrying"
                );
            };
            let finished = first_of(
                Box::pin(check),
                Box::pin(relay_of(&chat).run(&chat, &shutdown)),
            )
            .await;
            let heard = tokio::time::timeout(Duration::from_millis(300), observer.recv()).await;
            assert!(heard.is_err(), "nothing was notified");
            shutdown.cancel();
            drop((chat, observer));
            database.cleanup().await?;
            finished.ok_or("the relay check did not finish")?;
        }
        Ok(())
    })
}

/// Every connection the relay opens pins logging off in session scope, whatever the role's own
/// defaults say: the pool's connections and the listener's each run the pin when they connect.
#[test]
fn every_new_relay_connection_pins_logging_off() -> TestResult {
    run_postgres_test(async {
        let (database, url) = relay_database("chat_relay_pin", &all_pinned()).await?;
        provision_logging(&database, &LOG_EVERYTHING).await?;
        // A session without the pin inherits the defaults that would log the payload.
        let mut plain = PgConnection::connect(&url).await?;
        assert!(!logs_nothing(&mut plain).await?);
        drop(plain);

        let chat = node(&url, session_of(0x71), "Aela", character(0x31));
        let relay = relay_of(&chat);
        // The pinned values, each set in this session rather than taken from a default.
        let query = concat!(
            "SELECT pg_backend_pid(), ",
            logging_pinned_off!(),
            " AND (SELECT bool_and(source = 'session') FROM pg_settings WHERE name IN \
             ('log_parameter_max_length', 'log_parameter_max_length_on_error', \
              'log_statement', 'log_min_duration_statement'))"
        );
        let mut first_connection = relay.pool.acquire().await?;
        let mut second_connection = relay.pool.acquire().await?;
        let mut listener = PgListener::connect_with(&relay.pool).await?;
        let mut backends = Vec::new();
        for (pid, pinned) in [
            sqlx::query_as::<_, (i32, bool)>(query)
                .fetch_one(&mut *first_connection)
                .await?,
            sqlx::query_as::<_, (i32, bool)>(query)
                .fetch_one(&mut *second_connection)
                .await?,
            sqlx::query_as::<_, (i32, bool)>(query)
                .fetch_one(&mut listener)
                .await?,
        ] {
            assert!(pinned, "connection {pid} holds the pin in session scope");
            backends.push(pid);
        }
        backends.sort_unstable();
        backends.dedup();
        assert_eq!(backends.len(), 3, "three separate connections, each pinned");
        assert!(!relay.pin_refused());
        drop((first_connection, second_connection, listener));

        // A relay whose role would log everything still becomes ready: the listener's own session
        // is pinned, so every tick finds the pinned values. A window with no startup floor: the
        // rules of the floor are tested in `chat::relay`.
        let shutdown = CancellationToken::new();
        let check = async {
            assert!(
                wait_for(10, || relay.is_ready()).await,
                "the pinned relay listens"
            );
            assert!(!relay.pin_refused());
        };
        let listen = relay.run_from(Some(ReplayWindow::starting_at(0)), &chat, &shutdown);
        let finished = first_of(Box::pin(check), Box::pin(listen)).await;
        shutdown.cancel();
        drop(chat);
        database.cleanup().await?;
        finished.ok_or("the relay stopped")?;
        Ok(())
    })
}

#[test]
fn a_send_on_a_session_that_may_log_bind_parameters_sends_nothing() -> TestResult {
    run_postgres_test(async {
        let (database, url) = relay_database("chat_relay_notify_gate", &all_pinned()).await?;
        let channel = channel_name(&uuid_text(&WORLD)).expect("channel");
        let mut listener = PgListener::connect(&url).await?;
        listener.listen(&channel).await?;
        let quiet = [
            ("log_parameter_max_length", "0"),
            ("log_parameter_max_length_on_error", "0"),
            ("log_statement", "'none'"),
            ("log_min_duration_statement", "-1"),
        ];
        for (index, payload) in ["logged", "logged on error", "statement", "duration"]
            .into_iter()
            .enumerate()
        {
            let mut settings = quiet;
            settings[index].1 = LOG_EVERYTHING[index].1;
            provision_logging(&database, &settings).await?;
            let mut sender = PgConnection::connect(&url).await?;
            assert!(!notify_quietly(&mut sender, &channel, payload).await?);
            assert_eq!(
                sent_or_unavailable::<()>(Ok(notify_quietly(&mut sender, &channel, payload).await)),
                Err(ChatDisposition::ChatUnavailable),
                "no row means CHAT_UNAVAILABLE"
            );
        }
        provision_logging(&database, &quiet).await?;
        let mut sender = PgConnection::connect(&url).await?;
        assert!(notify_quietly(&mut sender, &channel, "quiet").await?);
        let received = tokio::time::timeout(Duration::from_secs(5), listener.recv()).await??;
        assert_eq!(
            received.payload(),
            "quiet",
            "only the quiet send was notified"
        );
        drop(listener);
        drop(sender);
        database.cleanup().await?;
        Ok(())
    })
}

/// `super::first` with a stop future that never ends on its own.
async fn first_of<T>(
    primary: impl Future<Output = T>,
    other: impl Future<Output = ()>,
) -> Option<T> {
    first(primary, other).await
}

/// A session of `chat` bound for Party and Guild chat on `channel` of `world`, as the composed
/// admission binds it (`connection/authority/composed.rs`).
fn bind_social(
    chat: &ChatRuntime,
    session: GameSessionId,
    world: [u8; 16],
    channel: [u8; 16],
    character: [u8; 16],
) -> Result<(), Box<dyn Error>> {
    use crate::foundation::{ChannelId, ConnectionGeneration, ExactActorRef, WorldId};
    let world_id = WorldId::decode(&world)?;
    let channel_id = ChannelId::decode(&channel)?;
    let continuity = super::super::connection::SessionContinuity::FRESH;
    let admitted = super::super::connection::AdmittedSession {
        game_session_id: session,
        world_id,
        channel_id,
        runtime_actor: Some(ExactActorRef::transport_fixture(world_id, channel_id)),
        first_entry: super::super::connection::FirstEntryOutcome::Positioned,
        controller: None,
        item_fence: Some(
            crate::durability::item_transfer::CurrentCharacterItemFence {
                character_id: crate::domain::CharacterId::from_bytes(character)
                    .map_err(|error| format!("{error:?}"))?,
                game_session_id: session,
                connection_generation: ConnectionGeneration::new(continuity.connection_generation)?,
                character_lease_generation: 1,
                runtime_scope: crate::foundation::RuntimeScopeRefV1::channel(world_id, channel_id),
                scope_ownership_generation: crate::foundation::ScopeOwnershipGeneration::new(1)?,
            },
        ),
        continuity,
    };
    chat.party.bind(admitted);
    chat.guild.bind(admitted);
    Ok(())
}

/// chsw (owner, 2026-11-17): Party chat, Guild chat and private messages reach a player on any
/// Channel of the same World and never another World. The relay is keyed by the World only, and
/// the egress custody reads Party and Guild membership per World
/// (`world_party::read_chat_membership_in_transaction`, `guild::read_current_guild_chat_data`).
#[test]
fn party_guild_and_private_lines_cross_channels_of_a_world_and_never_another_world() -> TestResult {
    run_postgres_test(async {
        let (database, url) = relay_database("chat_relay_social_channels", &all_pinned()).await?;
        let mut other_world = WORLD;
        other_world[15] ^= 0x01;
        let (aela, bryn, cato) = (session_of(0x76), session_of(0x77), session_of(0x78));
        let bryn_character = character(0x37);
        let channel_a = node_in(WORLD, &url, aela, "Aela", character(0x36));
        let channel_b = node_in(WORLD, &url, bryn, "Bryn", bryn_character);
        let elsewhere = node_in(other_world, &url, cato, "Cato", bryn_character);
        let mut channel_one = character(0x41);
        let mut channel_three = character(0x43);
        channel_one[0] = 0x01;
        channel_three[0] = 0x01;
        bind_social(&channel_b, bryn, WORLD, channel_three, bryn_character)?;
        bind_social(&elsewhere, cato, other_world, channel_one, bryn_character)?;
        let party_id = character(0x51);
        let guild_id = crate::domain::guild::GuildId::from_bytes(character(0x52))
            .map_err(|error| format!("{error:?}"))?;
        let shutdown = CancellationToken::new();
        let listeners = async {
            let window = || Some(ReplayWindow::starting_at(0));
            let _ = first_of(
                relay_of(&channel_a).run_from(window(), &channel_a, &shutdown),
                async {
                    let _ = first_of(
                        relay_of(&channel_b).run_from(window(), &channel_b, &shutdown),
                        async {
                            let _ = relay_of(&elsewhere)
                                .run_from(window(), &elsewhere, &shutdown)
                                .await;
                        },
                    )
                    .await;
                },
            )
            .await;
        };
        let exchange = async {
            assert!(
                wait_for(10, || [&channel_a, &channel_b, &elsewhere]
                    .iter()
                    .all(|chat| relay_of(chat).is_ready()))
                .await,
                "every relay listens"
            );
            let recipient =
                oteryn_protocol_oteryn::CharacterId::decode(&bryn_character).expect("id");
            for (destination, text) in [
                (RelayDestination::Party { party_id }, "party on channel one"),
                (
                    RelayDestination::Guild {
                        guild_id,
                        rank: crate::domain::guild::GuildRank::VICE,
                    },
                    "guild on channel one",
                ),
                (RelayDestination::Private { recipient }, "whisper across"),
            ] {
                relay_of(&channel_a)
                    .send(
                        destination,
                        CharacterName::parse("Aela").expect("name"),
                        ChatText::parse(text).expect("text"),
                    )
                    .await
                    .expect("sent");
            }
            let mut heard = Vec::new();
            assert!(
                wait_for(10, || {
                    heard.extend(channel_b.drain(bryn));
                    heard.len() >= 3
                })
                .await,
                "another Channel of the World hears Party, Guild and private lines: {heard:?}"
            );
            let texts: Vec<String> = heard
                .iter()
                .map(|line| match line {
                    ChatLine::Party { text, .. }
                    | ChatLine::Private { text, .. }
                    | ChatLine::Room { text, .. } => text.clone(),
                    other => format!("{other:?}"),
                })
                .collect();
            for text in [
                "party on channel one",
                "guild on channel one",
                "whisper across",
            ] {
                assert!(
                    texts.iter().any(|heard| heard.contains(text)),
                    "{text} missing from {texts:?}"
                );
            }
            assert!(
                elsewhere.drain(cato).is_empty(),
                "no Party, Guild or private line reaches another World"
            );
        };
        let finished = first_of(Box::pin(exchange), Box::pin(listeners)).await;
        shutdown.cancel();
        drop((channel_a, channel_b, elsewhere));
        database.cleanup().await?;
        finished.ok_or("the relays stopped")?;
        Ok(())
    })
}
