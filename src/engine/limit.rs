//! One speed limit that all connections share.

use std::{sync::Mutex, time::Duration};

use tokio::time::Instant;

pub struct Limiter {
    state: Mutex<State>,
}

struct State {
    /// Bytes in a second. Zero is no limit.
    rate: u64,
    /// When the bytes given out so far are paid for.
    paid_at: Instant,
}

impl Limiter {
    pub fn new(rate: u64) -> Self {
        Self { state: Mutex::new(State { rate, paid_at: Instant::now() }) }
    }

    pub fn set_rate(&self, rate: u64) {
        let mut state = self.state.lock().unwrap();
        if state.rate != rate {
            // Nobody pays the debt of the old limit.
            *state = State { rate, paid_at: Instant::now() };
        }
    }

    pub fn is_on(&self) -> bool {
        self.state.lock().unwrap().rate != 0
    }

    /// Waits until this many bytes that have just arrived fit the limit.
    pub async fn pay(&self, bytes: usize) {
        let until = {
            let mut state = self.state.lock().unwrap();
            if state.rate == 0 {
                return;
            }
            let cost = Duration::from_secs_f64(bytes as f64 / state.rate as f64);
            state.paid_at = state.paid_at.max(Instant::now()) + cost;
            state.paid_at
        };
        tokio::time::sleep_until(until).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn connections_share_the_limit() {
        let limiter = Limiter::new(100_000);
        let start = Instant::now();
        let pay = || async {
            for _ in 0..5 {
                limiter.pay(2_000).await;
            }
        };
        tokio::join!(pay(), pay());
        let took = start.elapsed();
        assert!(took >= Duration::from_millis(195), "{took:?}");
        limiter.set_rate(0);
        limiter.pay(usize::MAX).await;
    }
}
