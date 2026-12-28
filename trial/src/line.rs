//! One direction of a network line, such as 100 Mbit/s with a delay of 10 ms.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// So long a packet waits for its turn at most, as in a good router.
const LONGEST_WAIT: Duration = Duration::from_millis(50);

pub struct Line {
    bits_per_second: u64,
    delay: Duration,
    /// When all packets so far have had their time.
    free: Option<Instant>,
    packets: VecDeque<(Instant, Vec<u8>)>,
    lost: u64,
}

impl Line {
    pub fn new(bits_per_second: u64, delay: Duration) -> Self {
        Self { bits_per_second, delay, free: None, packets: VecDeque::new(), lost: 0 }
    }

    pub fn enter(&mut self, packet: Vec<u8>, now: Instant) {
        let start = self.free.map_or(now, |free| free.max(now));
        if start - now > LONGEST_WAIT {
            self.lost += 1;
            return;
        }
        let free = start + Duration::from_nanos(packet.len() as u64 * 8 * 1_000_000_000 / self.bits_per_second);
        self.free = Some(free);
        self.packets.push_back((free + self.delay, packet));
    }

    /// The next packet that has arrived by now.
    pub fn leave(&mut self, now: Instant) -> Option<Vec<u8>> {
        self.packets.pop_front_if(|(due, _)| *due <= now).map(|(_, packet)| packet)
    }

    /// When the next packet arrives.
    pub fn due(&self) -> Option<Instant> {
        self.packets.front().map(|(due, _)| *due)
    }

    pub fn waiting(&self) -> usize {
        self.packets.len()
    }

    pub fn lost(&self) -> u64 {
        self.lost
    }
}
