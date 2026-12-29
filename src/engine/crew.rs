//! The threads that the connections work on.
//!
//! Each connection stays on one thread, with everything that belongs to it. When any thread may take the next step, the
//! bytes wander from one core to the next, and that costs half as much work again. A slow processor still needs all of
//! its cores to decrypt, so there is a thread for each.

use std::{
    future::pending,
    sync::{
        OnceLock,
        atomic::{AtomicUsize, Ordering},
    },
};

use tokio::runtime::{Builder, Handle};

/// No line needs more.
const MOST: usize = 8;

/// Where the next connection works. They sleep when nothing is there to do, and end with the program.
pub fn next() -> Handle {
    static CREW: OnceLock<Vec<Handle>> = OnceLock::new();
    static TURN: AtomicUsize = AtomicUsize::new(0);
    let crew = CREW.get_or_init(|| {
        let cores = std::thread::available_parallelism().map_or(1, usize::from);
        (0..cores.min(MOST)).filter_map(|_| begin()).collect()
    });
    if crew.is_empty() {
        // The system gives no more threads. It works on the one that asks, only slower.
        return Handle::current();
    }
    crew[TURN.fetch_add(1, Ordering::Relaxed) % crew.len()].clone()
}

fn begin() -> Option<Handle> {
    let runtime = Builder::new_current_thread().enable_all().build().ok()?;
    let handle = runtime.handle().clone();
    let thread = std::thread::Builder::new().name("connections".into());
    thread.spawn(move || runtime.block_on(pending::<()>())).ok()?;
    Some(handle)
}
