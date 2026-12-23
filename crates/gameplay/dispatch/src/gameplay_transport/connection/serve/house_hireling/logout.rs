//! LOGOUT-RL-01 over the same bounded House ingress, without a Channel session.
use super::*;

pub(in crate::gameplay_transport::connection::serve) struct Outcome {
    #[cfg(feature = "qualification-clock")]
    pub(in crate::gameplay_transport::connection::serve) release: Option<tokio::time::Instant>,
    pub(in crate::gameplay_transport::connection::serve) dispatch: Dispatch,
    pub(in crate::gameplay_transport::connection::serve) second: bool,
    pub(in crate::gameplay_transport::connection::serve) lost: bool,
}

impl Queue {
    async fn hold_logout_frame(
        &mut self,
        stream: &mut (impl AsyncWrite + Unpin),
        authority: &impl FreshAdmissionAuthority,
        ingress: &mut route::WaitingCommands<'_>,
        held: HeldFrame,
    ) -> Result<bool, ServeEnd> {
        match ingress
            .classify_logout_input(stream, authority, &held.frame)
            .await?
        {
            route::LogoutInput::Drop | route::LogoutInput::Consumed => Ok(false),
            route::LogoutInput::Hold { second } => {
                self.held.push_back(held);
                Ok(second)
            }
        }
    }

    pub(in crate::gameplay_transport::connection::serve) async fn logout<S, A>(
        &mut self,
        stream: &mut S,
        authority: &A,
        original: crate::gameplay_transport::PendingCommand,
        command_id: u64,
        mut ingress: route::WaitingCommands<'_>,
    ) -> Outcome
    where
        S: AsyncRead + AsyncWrite + Unpin,
        A: FreshAdmissionAuthority,
    {
        let mut second = false;
        let mut lost = false;
        for _ in 0..self.held.len() {
            let Some(held) = self.held.pop_front() else {
                break;
            };
            match self
                .hold_logout_frame(stream, authority, &mut ingress, held)
                .await
            {
                Ok(another) => second |= another,
                Err(_) => {
                    lost = true;
                    break;
                }
            }
        }
        let logout = crate::gameplay_transport::logout::with_logout_command(
            ingress.admitted.continuity.connection_generation,
            command_id,
            crate::gameplay_transport::logout::settled_logout_reply(
                authority.logout(*ingress.admitted),
            ),
        );
        #[cfg(feature = "qualification-clock")]
        let logout = step_clock_trace::observe_logout(logout);
        let mut logout = std::pin::pin!(logout);
        let reply = loop {
            let reading = !lost && self.held.len() < MAX_FRAMES_HELD_BEHIND_A_BUFFERED_STEP;
            let next = {
                let mut read = std::pin::pin!(self.frames.next(stream));
                std::future::poll_fn(|cx| {
                    if let std::task::Poll::Ready(reply) = logout.as_mut().poll(cx) {
                        return std::task::Poll::Ready(Ok(reply));
                    }
                    if reading && let std::task::Poll::Ready(frame) = read.as_mut().poll(cx) {
                        return std::task::Poll::Ready(Err(frame));
                    }
                    std::task::Poll::Pending
                })
                .await
            };
            match next {
                Ok(reply) => break reply,
                Err(Ok(frame)) => {
                    let held = HeldFrame {
                        frame,
                        arrived_while_buffered: false,
                        received_at: tokio::time::Instant::now(),
                    };
                    match self
                        .hold_logout_frame(stream, authority, &mut ingress, held)
                        .await
                    {
                        Ok(another) => second |= another,
                        Err(_) => lost = true,
                    }
                }
                Err(Err(_)) => lost = true,
            }
        };
        #[cfg(feature = "qualification-clock")]
        let (reply, release) = reply;
        Outcome {
            #[cfg(feature = "qualification-clock")]
            release,
            dispatch: Dispatch::logout(reply, original),
            second,
            lost,
        }
    }
}
