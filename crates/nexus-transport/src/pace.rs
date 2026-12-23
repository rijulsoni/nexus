//! How much video a connection can carry, told by how long pictures take to be shown. On a slow
//! network smaller pictures arrive soon, where good ones would each be late.
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

/// Less than this is hard to read, and then late pictures are better.
const LEAST: f32 = 0.1;
/// How long to look before deciding, and how many pictures it takes.
const WINDOW: Duration = Duration::from_millis(500);
const ENOUGH: usize = 5;
/// This much later than the fastest pictures is late.
const LATE: Duration = Duration::from_millis(60);
/// How long everything must be on time before trying more. Longer each time that was too much.
const CALM: Duration = Duration::from_secs(3);
const LONGEST_CALM: Duration = Duration::from_secs(40);

pub(crate) struct Pace {
    /// When those pictures were sent that nobody has seen yet.
    sent: VecDeque<Instant>,
    delays: Vec<Duration>,
    fastest: Duration,
    since: Instant,
    /// When it last changed or something was late.
    settled: Instant,
    calm: Duration,
    rising: bool,
    share: f32,
}

impl Pace {
    pub(crate) fn new(now: Instant) -> Self {
        Self {
            sent: VecDeque::new(),
            delays: Vec::new(),
            fastest: Duration::MAX,
            since: now,
            settled: now,
            calm: CALM,
            rising: false,
            share: 1.,
        }
    }
    pub(crate) fn sent(&mut self, now: Instant) {
        self.sent.push_back(now);
    }
    /// So many more pictures were shown. Returns the new share of the best quality if it changes.
    pub(crate) fn shown(&mut self, count: usize, now: Instant) -> Option<f32> {
        for sent in self.sent.drain(..count.min(self.sent.len())) {
            let delay = now.duration_since(sent);
            self.fastest = self.fastest.min(delay);
            self.delays.push(delay);
        }
        if now.duration_since(self.since) < WINDOW || self.delays.len() < ENOUGH {
            return None;
        }
        self.since = now;
        // The middle one, because a single large picture says little.
        self.delays.sort();
        let usual = self.delays[self.delays.len() / 2];
        self.delays.clear();
        let before = self.share;
        if usual > self.fastest * 2 + LATE {
            if self.rising {
                self.calm = (self.calm * 2).min(LONGEST_CALM);
            }
            self.rising = false;
            self.settled = now;
            self.share = (self.share * 0.7).max(LEAST);
        } else if self.share < 1. && now.duration_since(self.settled) >= self.calm {
            self.rising = true;
            self.settled = now;
            self.share = (self.share * 1.2).min(1.);
        }
        (self.share != before).then_some(self.share)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Sends full pictures of `bits` at the best quality over a network that carries `speed` bits
    /// a second, as the screen is sent: with four on the way at most. Returns the delay of the
    /// last picture and how many were shown a second.
    fn watch(pace: &mut Pace, now: &mut Instant, speed: f32, seconds: u64) -> (Duration, u64) {
        let (bits, trip) = (240_000., Duration::from_millis(20));
        let end = *now + Duration::from_secs(seconds);
        // When each one on the way is shown.
        let mut under_way = VecDeque::<(Instant, Instant)>::new();
        let mut free = *now;
        let (mut last, mut shown) = (Duration::ZERO, 0);
        while *now < end {
            while under_way.front().is_some_and(|(_, there)| there <= now) {
                let (sent, there) = under_way.pop_front().unwrap();
                last = there - sent;
                shown += 1;
                pace.shown(1, *now);
            }
            if under_way.len() < 4 {
                pace.sent(*now);
                let takes = Duration::from_secs_f32(bits * pace.share / speed);
                free = free.max(*now) + takes;
                under_way.push_back((*now, free + trip));
            }
            *now += Duration::from_micros(16_667);
        }
        // Whatever is left arrives before the next network begins.
        for (_, there) in under_way {
            *now = (*now).max(there);
            pace.shown(1, *now);
        }
        (last, shown / seconds)
    }

    #[test]
    fn a_fast_network_keeps_the_best_quality() {
        let mut now = Instant::now();
        let mut pace = Pace::new(now);
        let (_, shown) = watch(&mut pace, &mut now, 100e6, 20);
        assert!(pace.share == 1. && shown > 50, "{} {shown}", pace.share);
    }

    #[test]
    fn a_slow_network_gets_smaller_pictures_in_time_and_recovers() {
        let mut now = Instant::now();
        let mut pace = Pace::new(now);
        watch(&mut pace, &mut now, 100e6, 5);
        // At the best quality this one carries 12 pictures a second, each 340 ms late.
        let (late, shown) = watch(&mut pace, &mut now, 3e6, 30);
        assert!(late < Duration::from_millis(150), "{late:?}");
        assert!(shown > 24, "{shown}");
        assert!(pace.share < 0.6 && pace.share > LEAST);
        watch(&mut pace, &mut now, 100e6, 120);
        assert_eq!(pace.share, 1.);
        // However slow it is, something can still be seen.
        watch(&mut pace, &mut now, 0.1e6, 60);
        assert_eq!(pace.share, LEAST);
    }

    #[test]
    fn a_single_large_picture_and_a_far_computer_change_nothing() {
        let start = Instant::now();
        let mut pace = Pace::new(start);
        for index in 0..200u64 {
            let sent = start + Duration::from_millis(index * 100);
            pace.sent(sent);
            let delay = if index % 20 == 0 { 700 } else { 90 };
            let changed = pace.shown(1, sent + Duration::from_millis(delay));
            assert!(changed.is_none(), "{index}");
        }
        // More shown than sent is nonsense from the viewer, and harmless.
        assert!(pace.shown(5, start + Duration::from_secs(60)).is_none());
    }
}
