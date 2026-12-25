/// A pipeline compiling on the thread pool.
///
/// Compiling shaders is nearly all of what building an engine costs and no
/// pipeline waits on another, so an engine starts all of its own first and
/// collects them as it is put together.
pub(crate) struct Compiling<T> {
    done: std::sync::mpsc::Receiver<T>,
    compile: std::sync::Arc<dyn Fn() -> T + Send + Sync>,
}

impl<T: Send + 'static> Compiling<T> {
    pub(crate) fn start(compile: impl Fn() -> T + Send + Sync + 'static) -> Self {
        let compile: std::sync::Arc<dyn Fn() -> T + Send + Sync> = std::sync::Arc::new(compile);
        let (send, done) = std::sync::mpsc::channel();
        let job = std::sync::Arc::clone(&compile);
        // The browser build has no pool to compile on, so `wait` compiles it.
        #[cfg(not(target_arch = "wasm32"))]
        rayon::spawn(move || {
            let _ = send.send(job());
        });
        #[cfg(target_arch = "wasm32")]
        let _ = (send, job);
        Self { done, compile }
    }

    pub(crate) fn try_take(&self) -> Option<T> {
        match self.done.try_recv() {
            Ok(built) => Some(built),
            Err(std::sync::mpsc::TryRecvError::Empty) => None,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => Some((self.compile)()),
        }
    }

    pub(crate) fn wait(self) -> T {
        self.done.recv().unwrap_or_else(|_| (self.compile)())
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn wait_or(self, _stop: &dyn Fn() -> bool) -> Result<T, Self> {
        Ok(self.wait())
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn wait_or(self, stop: &dyn Fn() -> bool) -> Result<T, Self> {
        use std::sync::mpsc::RecvTimeoutError;
        loop {
            match self.done.recv_timeout(std::time::Duration::from_millis(20)) {
                Ok(made) => return Ok(made),
                Err(RecvTimeoutError::Disconnected) => return Ok((self.compile)()),
                Err(RecvTimeoutError::Timeout) if stop() => return Err(self),
                Err(RecvTimeoutError::Timeout) => {}
            }
        }
    }
}
