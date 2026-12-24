use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::stop::Stop;

pub struct Pace {
    interval: Duration,
    next_turn: Mutex<Instant>,
}

impl Pace {
    pub fn new(interval: Duration) -> Self {
        let next_turn = Mutex::new(Instant::now());
        Self {
            interval,
            next_turn,
        }
    }

    pub fn wait_for_turn(&self, stop: &Stop) {
        let turn = {
            let mut next_turn = self.next_turn.lock().expect("no worker panicked");
            let turn = Instant::now().max(*next_turn);
            *next_turn = turn + self.interval;
            turn
        };
        stop.wait_until(turn);
    }

    pub fn pause(&self, duration: Duration) {
        let mut next_turn = self.next_turn.lock().expect("no worker panicked");
        *next_turn = (*next_turn).max(Instant::now() + duration);
    }
}
