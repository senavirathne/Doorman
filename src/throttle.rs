//! Holds data back, so that it goes no faster than a speed limit.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::time::{Instant, sleep_until};

use crate::{Speed, SpeedLimit};

/// A busy Mac wakes a connection too late, again and again. The data makes up for so much each time. After a longer break,
/// it starts anew, because it would rush otherwise.
const LATENESS: Duration = Duration::from_millis(250);

/// The connections under one speed limit take turns here.
pub(crate) struct Throttle {
    bytes_per_second: f64,
    /// When all data so far has had its time.
    free: Mutex<Instant>,
}

impl Throttle {
    fn new(speed: Speed) -> Self {
        Self { bytes_per_second: speed.bits_per_second() as f64 / 8.0, free: Mutex::new(Instant::now()) }
    }

    /// When so many bytes have had their time, after those before them.
    fn pass(&self, bytes: usize) -> Instant {
        let mut free = self.free.lock().unwrap();
        let now = Instant::now();
        let start = if *free + LATENESS < now { now } else { *free };
        *free = start + Duration::from_secs_f64(bytes as f64 / self.bytes_per_second);
        *free
    }

    /// What a tenth of a second has room for, so that the data flows evenly.
    fn portion(&self) -> usize {
        (self.bytes_per_second / 10.0).max(1024.0) as usize
    }
}

/// The throttles that open connections use.
#[derive(Default)]
pub(crate) struct Throttles(Vec<(SpeedLimit, Arc<Throttle>)>);

impl Throttles {
    pub(crate) fn get(&mut self, limit: &SpeedLimit) -> Arc<Throttle> {
        self.0.retain(|(_, throttle)| Arc::strong_count(throttle) > 1);
        if let Some((_, throttle)) = self.0.iter().find(|(other, _)| other == limit) {
            return throttle.clone();
        }
        let throttle = Arc::new(Throttle::new(limit.speed));
        self.0.push((limit.clone(), throttle.clone()));
        throttle
    }
}

/// How fast a connection may be: no faster than each of its limits. That can change while it is open.
#[derive(Default)]
pub(crate) struct Pace(Mutex<Vec<Arc<Throttle>>>);

impl Pace {
    pub(crate) fn set(&self, throttles: Vec<Arc<Throttle>>) {
        *self.0.lock().unwrap() = throttles;
    }

    pub(crate) async fn pass(&self, bytes: usize) {
        let free = self.0.lock().unwrap().iter().map(|throttle| throttle.pass(bytes)).max();
        if let Some(free) = free {
            sleep_until(free).await;
        }
    }

    /// How many bytes to pass at once.
    pub(crate) fn portion(&self) -> usize {
        self.0.lock().unwrap().iter().map(|throttle| throttle.portion()).min().unwrap_or(usize::MAX)
    }
}
