//! Holds data back, so that it goes no faster than a speed limit.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::time::{Instant, sleep_until};

use crate::{Speed, SpeedLimit};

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

    /// Waits for as long as so many bytes take, after those before them.
    async fn pass(&self, bytes: usize) {
        let free = {
            let mut free = self.free.lock().unwrap();
            *free = (*free).max(Instant::now()) + Duration::from_secs_f64(bytes as f64 / self.bytes_per_second);
            *free
        };
        sleep_until(free).await;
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

/// How fast a connection may be. That can change while it is open.
#[derive(Default)]
pub(crate) struct Pace(Mutex<Option<Arc<Throttle>>>);

impl Pace {
    pub(crate) fn set(&self, throttle: Option<Arc<Throttle>>) {
        *self.0.lock().unwrap() = throttle;
    }

    pub(crate) async fn pass(&self, bytes: usize) {
        let throttle = self.0.lock().unwrap().clone();
        if let Some(throttle) = throttle {
            throttle.pass(bytes).await;
        }
    }

    /// How many bytes to pass at once.
    pub(crate) fn portion(&self) -> usize {
        self.0.lock().unwrap().as_ref().map_or(usize::MAX, |throttle| throttle.portion())
    }
}
