use std::sync::mpsc::Receiver;

pub(super) struct Soon<T>(Receiver<T>);

impl<T: Send + 'static> Soon<T> {
    pub(super) fn start(make: impl FnOnce() -> T + Send + 'static) -> Self {
        let (send, done) = std::sync::mpsc::channel();
        #[cfg(not(target_arch = "wasm32"))]
        let _ = std::thread::Builder::new()
            .name("lumit-phys-compile".into())
            .spawn(move || {
                let _ = send.send(make());
            });
        #[cfg(target_arch = "wasm32")]
        let _ = send.send(make());
        Self(done)
    }

    #[cfg(target_arch = "wasm32")]
    pub(super) fn wait(self) -> Result<Option<T>, Self> {
        Ok(self.0.try_recv().ok())
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn wait(self) -> Result<Option<T>, Self> {
        use std::sync::mpsc::RecvTimeoutError;
        loop {
            match self.0.recv_timeout(std::time::Duration::from_millis(20)) {
                Ok(made) => return Ok(Some(made)),
                Err(RecvTimeoutError::Disconnected) => return Ok(None),
                Err(RecvTimeoutError::Timeout) if crate::cancel::requested() => return Err(self),
                Err(RecvTimeoutError::Timeout) => {}
            }
        }
    }
}
