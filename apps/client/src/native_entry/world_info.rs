use oteryn_platform_client::native_login::{GameEndpoint, parse_uuid_v7};
use oteryn_session::{daily_boost::login as wire, read_frame, write_frame};
use rustls::pki_types::CertificateDer;
use std::time::Duration;

const TIMEOUT: Duration = Duration::from_secs(2);

pub(super) async fn probe(
    world_id: &str,
    endpoint: &GameEndpoint,
    root: &CertificateDer<'static>,
) -> String {
    let result = tokio::time::timeout(TIMEOUT, exchange(world_id, endpoint, root)).await;
    match result {
        Ok(Ok(info)) => {
            let population = lfmt!("Players online: {}", info.players_online);
            let boost = info.boost.map_or_else(
                || tr!("No daily boost is available.").to_owned(),
                |boost| {
                    lfmt!(
                        "Boosted creature: {} · Boosted boss: {}",
                        boost.creature.name,
                        boost.boss.name
                    )
                },
            );
            format!("{population} · {boost}")
        }
        Ok(Err(message)) => message.into(),
        Err(_) => tr!("The selected World’s information request timed out.").into(),
    }
}

async fn exchange(
    world_id: &str,
    endpoint: &GameEndpoint,
    root: &CertificateDer<'static>,
) -> Result<wire::WorldInfo, &'static str> {
    let world =
        parse_uuid_v7(world_id).ok_or(tr!("The Gateway returned an invalid World identifier."))?;
    let addresses = tokio::net::lookup_host((endpoint.host.as_str(), endpoint.port))
        .await
        .map_err(|_| tr!("The selected World’s game endpoint could not be resolved."))?
        .collect::<Vec<_>>();
    let mut stream =
        oteryn_session_tcp::connection::connect_any(&addresses, &endpoint.tls_server_name, root)
            .await
            .ok_or(tr!(
                "Could not establish a secure connection for World information."
            ))?;
    write_frame(&mut stream, &wire::encode_request(world))
        .await
        .map_err(|_| tr!("Could not send the selected World’s information request."))?;
    let bytes = read_frame(&mut stream).await.map_err(|_| {
        tr!("The selected World closed the information connection without a reply.")
    })?;
    let reply = wire::decode_reply(&bytes).ok_or(tr!(
        "The game endpoint returned an invalid World information reply."
    ))?;
    if reply.world_id != world {
        return Err(tr!(
            "The game endpoint returned information for a different World."
        ));
    }
    reply.info.ok_or(tr!(
        "The game endpoint has no information for the selected World."
    ))
}
