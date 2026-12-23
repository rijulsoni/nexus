//! Sound on its way to another computer: 48,000 times a second a value of two bytes for the left
//! and one for the right, the low byte first. Nothing is sent while it is silent.

use std::collections::VecDeque;

pub const RATE: u32 = 48_000;

/// How much of the sound of a microphone waits before it is played, so that pieces which come a
/// little late leave no gap: 60 milliseconds.
const AHEAD: usize = RATE as usize * 6 / 100;
/// With more than that waiting it would be heard too late: a quarter of a second.
const LATE: usize = RATE as usize / 4;

/// The sound of a microphone on its way to the speakers, one value after another.
#[derive(Default)]
pub struct Waiting {
    values: VecDeque<i16>,
    going: bool,
}
impl Waiting {
    pub fn add(&mut self, bytes: &[u8]) {
        let (values, _) = bytes.as_chunks();
        self.values
            .extend(values.iter().map(|two| i16::from_le_bytes(*two)));
        if self.values.len() > LATE {
            self.values.drain(..self.values.len() - AHEAD);
        }
    }
    /// Puts in what comes next, or silence until enough waits.
    pub fn fill(&mut self, to: &mut [i16]) {
        self.going |= self.values.len() >= AHEAD;
        for value in to {
            let next = if self.going {
                self.values.pop_front()
            } else {
                None
            };
            self.going &= next.is_some();
            *value = next.unwrap_or(0);
        }
    }
    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.values.len()
    }
}

/// Absent when there is nothing to hear.
pub fn heard(values: impl Iterator<Item = i16>) -> Option<Vec<u8>> {
    let mut loud = false;
    let bytes = values.flat_map(|value| {
        loud |= value != 0;
        value.to_le_bytes()
    });
    let bytes: Vec<u8> = bytes.collect();
    loud.then_some(bytes)
}

/// Left and right one after another in `data`, or in turns, as numbers from -1 to 1.
#[cfg(target_os = "macos")]
pub fn from_floats(data: &[u8], apart: bool) -> Option<Vec<u8>> {
    let all: Vec<i16> = data
        .as_chunks()
        .0
        .iter()
        .map(|four| f32::from_ne_bytes(*four))
        .map(|value| (value.clamp(-1., 1.) * 32767.) as i16)
        .collect();
    if !apart {
        return heard(all.into_iter());
    }
    let (left, right) = all.split_at(all.len() / 2);
    heard(left.iter().zip(right).flat_map(|(l, r)| [*l, *r]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_microphone_is_heard_without_gaps_and_never_late() {
        let bytes = |count: usize, value: i16| {
            vec![value; count]
                .into_iter()
                .flat_map(i16::to_le_bytes)
                .collect::<Vec<_>>()
        };
        let mut waiting = Waiting::default();
        let mut to = [9; 480];
        waiting.add(&bytes(AHEAD - 1, 5));
        waiting.fill(&mut to);
        // Not yet, and nothing gets lost meanwhile.
        assert!(to == [0; 480] && waiting.len() == AHEAD - 1);
        waiting.add(&bytes(1, 5));
        for _ in 0..AHEAD / 480 {
            waiting.fill(&mut to);
            assert_eq!(to, [5; 480]);
        }
        // It ran out, so it waits for enough again.
        waiting.fill(&mut to);
        waiting.add(&bytes(480, 6));
        waiting.fill(&mut to);
        assert_eq!(to, [0; 480]);
        // After a break of the network everything comes at once. Only the newest is played.
        waiting.add(&bytes(LATE, 7));
        waiting.fill(&mut to);
        assert!(to == [7; 480] && waiting.len() == AHEAD - 480);
    }

    #[test]
    fn silence_is_left_out() {
        assert_eq!(heard([0, 0].into_iter()), None);
        assert_eq!(heard([1, -2].into_iter()), Some(vec![1, 0, 254, 255]));
        assert_eq!(heard([].into_iter()), None);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn both_sides_come_in_turns() {
        let bytes = |values: [f32; 4]| values.map(f32::to_ne_bytes).concat();
        let wanted = heard([32767, -32767, 0, 16383].into_iter());
        // The first is louder than there are numbers for.
        assert_eq!(from_floats(&bytes([1.5, 0., -1., 0.5]), true), wanted);
        assert_eq!(from_floats(&bytes([1.5, -1., 0., 0.5]), false), wanted);
    }
}
