//! Transfers need tokio, the window has its own executor. This runs work on the first and hands the result to the
//! second.

use anyhow::Result;
use gpui_kit::{App, Global};

pub struct Runtime(tokio::runtime::Runtime);

impl Global for Runtime {}

impl Runtime {
    pub fn handle(&self) -> tokio::runtime::Handle {
        self.0.handle().clone()
    }
}

pub fn build() -> Result<Runtime> {
    // Two, so that one connection that decrypts does not hold up the others.
    Ok(Runtime(tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build()?))
}

/// For calls that block, such as moving a file to the trash.
pub fn spawn_blocking<T, Work>(cx: &App, work: Work) -> impl Future<Output = Result<T>> + use<T, Work>
where
    T: Send + 'static,
    Work: FnOnce() -> Result<T> + Send + 'static,
{
    let running = cx.global::<Runtime>().0.spawn_blocking(work);
    async move { running.await? }
}
