use super::*;

impl Broker {
    pub(super) fn action(
        &mut self,
        message: &HostMessage,
        deadline: Duration,
        source: Option<&FrameSource<'_>>,
    ) -> Result<BrokerMessage, Fault> {
        if self.disabled {
            return Err(Fault::Refused(
                "the plugin is disabled for this session".to_owned(),
            ));
        }
        let outcome = self.exchange(message, deadline, source);
        match outcome {
            Ok(BrokerMessage::Cancelled) => Ok(BrokerMessage::Cancelled),
            Ok(BrokerMessage::Failed { action, message }) => {
                self.strike(false);
                Err(Fault::Refused(format!("{action}: {message}")))
            }
            Ok(reply) => {
                let kept = matches!(
                    message,
                    HostMessage::ParamSnapshot { .. }
                        | HostMessage::CreateInstance { .. }
                        | HostMessage::FramesNeeded { .. }
                );
                if !(kept && self.lost) {
                    self.strikes = 0;
                    self.lost = false;
                }
                Ok(reply)
            }
            Err(fault) => {
                self.strike(true);
                Err(fault)
            }
        }
    }

    pub(super) fn exchange(
        &mut self,
        message: &HostMessage,
        deadline: Duration,
        source: Option<&FrameSource<'_>>,
    ) -> Result<BrokerMessage, Fault> {
        let mut expiry = Instant::now() + deadline;
        self.send(message).map_err(|_| Fault::Gone)?;
        let mut raised = false;
        loop {
            let left = expiry.saturating_duration_since(Instant::now());
            match self.wait_for(left.min(CANCEL_POLL)) {
                Err(Fault::Timeout) if !left.is_zero() => {
                    if !raised && lumit_core::fx::points::stepped::stopping() {
                        self.ring.raise_cancel();
                        raised = true;
                    }
                }
                Ok(BrokerMessage::NeedFrames { frames }) => {
                    self.ship(&frames, source)?;
                }
                Ok(BrokerMessage::Note { kind, text }) => self.note(kind, text),
                Ok(BrokerMessage::Ask { text }) => {
                    expiry += self.answer(message, text)?;
                }
                Ok(BrokerMessage::RingOpened) => self.ring.unlink_now_it_is_shared(),
                Ok(reply) => return Ok(reply),
                Err(fault) => return Err(fault),
            }
        }
    }

    fn ship(
        &mut self,
        wanted: &[FrameWanted],
        source: Option<&FrameSource<'_>>,
    ) -> Result<(), Fault> {
        let Some(source) = source else {
            return self
                .send(&HostMessage::Frames { frames: Vec::new() })
                .map_err(|_| Fault::Gone);
        };
        if wanted.len() > self.ring.slots() as usize {
            return self
                .send(&HostMessage::Frames { frames: Vec::new() })
                .map_err(|_| Fault::Gone);
        }

        let mut frames = Vec::with_capacity(wanted.len());
        for want in wanted {
            let Some(frame) = source(&want.clip, want.time) else {
                continue;
            };
            let bounds = RectI::sized(
                i32::try_from(frame.width()).unwrap_or(0),
                i32::try_from(frame.height()).unwrap_or(0),
            );
            let slot = self.take_slot();
            if self.ring.write_frame(slot, &frame, bounds, true).is_err() {
                continue;
            }
            frames.push(FrameRef {
                clip: want.clip.clone(),
                time: want.time,
                slot,
            });
        }
        self.shipments = self.shipments.saturating_add(1);
        self.send(&HostMessage::Frames { frames })
            .map_err(|_| Fault::Gone)
    }

    pub(super) fn send(&mut self, message: &HostMessage) -> Result<(), BrokerError> {
        let link = self.link.as_mut().ok_or(BrokerError::NoHandshake)?;
        pipe::send(&mut link.sender, message)?;
        Ok(())
    }

    pub(super) fn ring_is_shared(&mut self) -> bool {
        let expiry = Instant::now() + HANDSHAKE_TIMEOUT;
        loop {
            let left = expiry.saturating_duration_since(Instant::now());
            match self.wait_for(left) {
                Ok(BrokerMessage::Note { kind, text }) => self.note(kind, text),
                Ok(BrokerMessage::RingOpened) => {
                    self.ring.unlink_now_it_is_shared();
                    return true;
                }
                Ok(BrokerMessage::RingRefused) => return true,
                _ => return false,
            }
        }
    }

    pub(super) fn wait_for(&mut self, left: Duration) -> Result<BrokerMessage, Fault> {
        let Some(link) = self.link.as_ref() else {
            return Err(Fault::Gone);
        };
        match link.incoming.recv_timeout(left) {
            Ok(Incoming::Message(message)) => Ok(*message),
            Ok(Incoming::Connected(_)) => Err(Fault::Gone),
            Ok(Incoming::Gone) | Err(RecvTimeoutError::Disconnected) => Err(Fault::Gone),
            Err(RecvTimeoutError::Timeout) => Err(Fault::Timeout),
        }
    }
}
