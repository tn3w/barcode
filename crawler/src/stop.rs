use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::Result;
use signal_hook::consts::{SIGINT, SIGTERM};
use signal_hook::flag;

const CHECK_INTERVAL: Duration = Duration::from_millis(500);

pub struct Stop {
    is_signalled: Arc<AtomicBool>,
    deadline: Instant,
}

impl Stop {
    pub fn after(minutes: u64) -> Result<Self> {
        let is_signalled = Arc::new(AtomicBool::new(false));
        for signal in [SIGTERM, SIGINT] {
            flag::register(signal, is_signalled.clone())?;
        }
        let deadline = Instant::now() + Duration::from_secs(minutes * 60);
        Ok(Self {
            is_signalled,
            deadline,
        })
    }

    pub fn is_due(&self) -> bool {
        self.is_signalled.load(Ordering::Relaxed) || Instant::now() >= self.deadline
    }

    pub fn wait_until(&self, moment: Instant) {
        while !self.is_due() && Instant::now() < moment {
            thread::sleep(CHECK_INTERVAL.min(moment - Instant::now()));
        }
    }
}
