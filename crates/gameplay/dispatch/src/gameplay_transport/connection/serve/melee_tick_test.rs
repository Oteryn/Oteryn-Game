//! Drive production connection phases one turn at a time and collect their actual frames.
use super::*;
use crate::gameplay_transport::tcp_tls::read_frame;
use tokio::io::DuplexStream;

type TestResult<T> = Result<T, Box<dyn std::error::Error>>;

pub(in crate::gameplay_transport) struct CombatConnection<'a, A> {
    authority: &'a A,
    state: ServeState,
    server: DuplexStream,
    client: DuplexStream,
}

impl<'a, A: FreshAdmissionAuthority> CombatConnection<'a, A> {
    pub(in crate::gameplay_transport) async fn join(
        authority: &'a A,
        mut admitted: AdmittedSession,
    ) -> TestResult<Self> {
        let actor = admitted.runtime_actor.ok_or("admitted actor")?;
        let (mut server, mut client) = tokio::io::duplex(1 << 20);
        let baseline = authority.observe(actor).await.ok_or("melee baseline")?;
        let state = setup::prepare(
            &mut server,
            &mut admitted,
            authority,
            IDLE_LIVENESS,
            actor,
            baseline,
            integrity::Integrity::default(),
        )
        .await
        .map_err(|_| "melee join snapshot")?;
        loop {
            let bytes = tokio::time::timeout(COMBAT_REFRESH, read_frame(&mut client)).await??;
            if decode_wire_envelope(&bytes)?.message_type() == MessageType::SnapshotCommit {
                break;
            }
        }
        Ok(Self {
            authority,
            state,
            server,
            client,
        })
    }

    pub(in crate::gameplay_transport) async fn command(
        &mut self,
        command_type: u32,
        payload: &[u8],
    ) -> TestResult<Vec<Vec<u8>>> {
        let before = self.state.sequence;
        let frame = oteryn_protocol_oteryn::encode_client_command(
            self.state.generation,
            &oteryn_protocol_oteryn::ClientCommandValue {
                command_id: self.state.admitted.continuity.next_command_id,
                command_type,
                payload,
            },
        )?;
        let now = tokio::time::Instant::now();
        command::execute(
            &mut self.server,
            self.authority,
            &mut self.state,
            inbound::Input {
                frame,
                arrived_while_buffered: false,
                buffered_original: false,
                received_at: now,
                dispatched_at: now,
                deadline: now + crate::gameplay_transport::COMMAND_HOLDER_WINDOW,
                admission: None,
                holder_waiter: None,
                park: None,
                write: crate::gameplay_transport::WriteState::not_issued(),
            },
        )
        .await
        .map_err(|_| "melee command execution")?;
        self.frames_after(before).await
    }

    pub(in crate::gameplay_transport) async fn tick(&mut self) -> TestResult<Vec<Vec<u8>>> {
        let before = self.state.sequence;
        inbound::receive(
            &mut self.server,
            self.authority,
            &mut self.state,
            poll::Next::Combat,
        )
        .await
        .map_err(|_| "melee combat tick")?;
        self.refresh_visibility().await?;
        analyser::emit(&mut self.server, self.authority, &mut self.state)
            .await
            .map_err(|_| "melee analyser publication")?;
        self.frames_after(before).await
    }

    pub(in crate::gameplay_transport) async fn visibility(&mut self) -> TestResult<Vec<Vec<u8>>> {
        let before = self.state.sequence;
        self.refresh_visibility().await?;
        self.frames_after(before).await
    }

    async fn refresh_visibility(&mut self) -> TestResult<()> {
        inbound::receive(
            &mut self.server,
            self.authority,
            &mut self.state,
            poll::Next::Visibility,
        )
        .await
        .map_err(|_| "melee visibility tick")?;
        Ok(())
    }

    async fn frames_after(&mut self, sequence: u64) -> TestResult<Vec<Vec<u8>>> {
        let mut frames = Vec::new();
        for _ in sequence..self.state.sequence {
            frames.push(tokio::time::timeout(COMBAT_REFRESH, read_frame(&mut self.client)).await??);
        }
        Ok(frames)
    }
}
