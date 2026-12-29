//! The threads that the connections work on.
//!
//! Each connection stays on one thread, with everything that belongs to it. When any thread may take the next step, the
//! bytes wander from one core to the next, and that costs half as much work again. A slow processor still needs all of
//! its cores to decrypt, so there is a thread for each.

use std::{future::pending, sync::Mutex};

use tokio::runtime::{Builder, Handle};

/// No line needs more.
const MOST: usize = 8;

struct Crew {
    /// A process that was forked, as Python does it, has a copy of this but none of the threads.
    process: u32,
    threads: Vec<Handle>,
    turn: usize,
}

static CREW: Mutex<Option<Crew>> = Mutex::new(None);

/// Where the next connection works. They sleep when nothing is there to do, and end with the program.
pub fn next() -> Handle {
    // Without more threads from the system it works on the one that asks, only slower.
    find().unwrap_or_else(Handle::current)
}

/// None when the system gives no threads.
pub fn find() -> Option<Handle> {
    let mut crew = CREW.lock().unwrap();
    let process = std::process::id();
    if crew.as_ref().is_none_or(|crew| crew.process != process) {
        let cores = std::thread::available_parallelism().map_or(1, usize::from);
        let threads = (0..cores.min(MOST)).filter_map(|_| begin()).collect();
        // Those of the other process are not ours to end.
        std::mem::forget(crew.replace(Crew { process, threads, turn: 0 }));
    }
    let crew = crew.as_mut()?;
    crew.turn += 1;
    crew.threads.get(crew.turn % crew.threads.len().max(1)).cloned()
}

fn begin() -> Option<Handle> {
    let runtime = Builder::new_current_thread().enable_all().build().ok()?;
    let handle = runtime.handle().clone();
    let thread = std::thread::Builder::new().name("connections".into());
    thread.spawn(move || runtime.block_on(pending::<()>())).ok()?;
    Some(handle)
}
