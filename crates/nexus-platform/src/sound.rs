//! Sound on its way to another computer: 48,000 times a second a value of two bytes for the left
//! and one for the right, the low byte first. Nothing is sent while it is silent.

pub const RATE: u32 = 48_000;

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
