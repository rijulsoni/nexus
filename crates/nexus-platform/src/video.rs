//! What the video of a Mac and that of a Windows PC have in common.
use std::time::Duration;
#[cfg(any(windows, test))]
use {nexus_control::Frame, std::iter::successors};

/// The longer side of the video at most. More takes a computer longer than a sixtieth of a second.
const LONGEST: f64 = 2560.;
/// The room for the picture until the viewer says how much it has.
pub const USUAL: Room = (1920, 1920, 0);
/// Width and height in pixels, and the number of the display.
pub type Room = (u16, u16, u8);
/// The number of a display that is added only for the viewer.
pub const EXTRA: u8 = u8::MAX;
pub const RATE: i32 = 60;
/// Bits a second for each pixel. With these, text looks the same before and after.
const BITS: f32 = 7.;
/// How often the last picture is sent again once the screen rests. It gets sharp that way, and
/// decoders that hold pictures back until more follow let go of it.
pub const AGAIN: u32 = 15;
pub const PAUSE: Duration = Duration::from_millis(33);
pub const START: [u8; 4] = [0, 0, 0, 1];

/// Bits a second for pictures of that size, when the network carries that share of the best.
pub fn bits((width, height): (i32, i32), share: f32) -> u32 {
    (BITS * share * (width * height) as f32) as u32
}

/// The size of the video, to fit into `room`. `dense` is how many pixels the display has at most
/// for each of `width`. Encoders want even numbers, and the viewer wants no more than it has room
/// for.
pub fn fit(width: f64, height: f64, dense: f64, room: Room) -> (i32, i32) {
    let room = (f64::from(room.0.max(320)), f64::from(room.1.max(200)));
    let scale = (LONGEST / width.max(height))
        .min(dense)
        .min(room.0 / width)
        .min(room.1 / height);
    let even = |side: f64| ((side * scale + 0.001) as i32 / 2 * 2).max(2);
    (even(width), even(height))
}

/// Which of the forms that a camera offers, each with its pictures a second, is the best for up to
/// 1280 × 720: smooth first, then large.
#[cfg(any(windows, test))]
pub fn form_for(forms: &[(u32, u32, u32)]) -> Option<usize> {
    let worth = |&(width, height, rate): &(u32, u32, u32)| {
        let fits = width <= 1280 && height <= 720;
        let pixels = i64::from(width) * i64::from(height);
        let pace = -i64::from(rate.abs_diff(30));
        (rate >= 20, fits, if fits { pixels } else { -pixels }, pace)
    };
    let all = forms.iter().enumerate();
    let usable = all.filter(|(_, form)| form.0 >= 160 && form.1 >= 120);
    Some(usable.max_by_key(|(_, form)| worth(form))?.0)
}

/// An NV12 picture without what fills up its rows. Absent when it is too short.
#[cfg(any(windows, test))]
pub fn packed(data: Vec<u8>, width: usize, height: usize, stride: usize) -> Option<Vec<u8>> {
    let whole = width * height * 3 / 2;
    if data.len() == whole || stride == width {
        return (data.len() >= whole).then(|| data[..whole].to_vec());
    }
    if stride < width {
        return None;
    }
    let rows = height * 3 / 2;
    let mut picture = Vec::with_capacity(whole);
    for row in 0..rows {
        picture.extend(data.get(row * stride..row * stride + width)?);
    }
    Some(picture)
}

#[cfg(any(windows, test))]
const WHOLE: u8 = 5;
#[cfg(any(windows, test))]
const SEQUENCE: u8 = 7;
#[cfg(any(windows, test))]
const PICTURE: u8 = 8;
#[cfg(any(windows, test))]
const DELIMITER: u8 = 9;

/// The units of H.264 between start codes of either length.
#[cfg(any(windows, test))]
fn units(data: &[u8]) -> impl Iterator<Item = &[u8]> {
    fn after_code(data: &[u8]) -> Option<&[u8]> {
        let at = data.windows(3).position(|three| three == [0, 0, 1])?;
        Some(&data[at + 3..])
    }
    successors(after_code(data), |rest| after_code(rest)).filter_map(|rest| {
        let end = rest.windows(3).position(|three| three == [0, 0, 1]);
        let unit = &rest[..end.unwrap_or(rest.len())];
        // No unit ends in a zero, so these belong to the next start code.
        let end = unit.iter().rposition(|byte| *byte != 0)?;
        Some(&unit[..=end])
    })
}

/// Encoders of video chips differ in what they put before a picture. The viewer wants a whole one
/// to begin with what the decoder has to know, which some give only in `header`.
#[cfg(any(windows, test))]
pub fn tidy(data: &[u8], header: &[u8]) -> Option<Frame> {
    let kind = |unit: &&[u8]| unit[0] & 0x1F;
    let key = units(data).any(|unit| kind(&unit) == WHOLE);
    let mut tidied = Vec::with_capacity(data.len() + header.len() + 16);
    let mut add = |unit: &[u8]| {
        tidied.extend(START);
        tidied.extend(unit);
    };
    if key {
        for wanted in [SEQUENCE, PICTURE] {
            let mut found = units(data).filter(|unit| kind(unit) == wanted).peekable();
            if found.peek().is_some() {
                found.for_each(&mut add);
            } else {
                let mut found = units(header).filter(|unit| kind(unit) == wanted).peekable();
                found.peek()?;
                found.for_each(&mut add);
            }
        }
    }
    units(data)
        .filter(|unit| !matches!(kind(unit), SEQUENCE | PICTURE | DELIMITER))
        .for_each(add);
    (!tidied.is_empty()).then_some(Frame { key, data: tidied })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_video_keeps_the_shape_of_the_display() {
        for (display, dense, room, wanted) in [
            ((1470., 956.), 2., USUAL, (1920, 1248)),
            // Never more than the viewer has room for, on either side.
            ((1470., 956.), 2., (1920, 1080, 0), (1660, 1080)),
            ((1470., 956.), 2., (1060, 700, 0), (1060, 688)),
            ((1080., 1920.), 2., (1920, 1080, 0), (606, 1080)),
            // Nor more than there is, or than is fast enough.
            ((800., 600.), 2., (3840, 2160, 0), (1600, 1200)),
            ((1366., 768.), 1., (2940, 1912, 0), (1366, 768)),
            ((3840., 2160.), 1., (3840, 2160, 0), (2560, 1440)),
            ((1470., 956.), 2., (0, 0, 0), (306, 200)),
        ] {
            let (width, height) = display;
            let size = fit(width, height, dense, room);
            assert_eq!(size, wanted, "{display:?} {room:?}");
        }
    }

    #[test]
    fn the_camera_is_smooth_before_it_is_large() {
        let forms = [
            (1920, 1080, 30),
            (1280, 720, 10),
            (640, 480, 30),
            (1280, 720, 60),
            (1280, 720, 30),
        ];
        assert_eq!(form_for(&forms), Some(4));
        assert_eq!(form_for(&forms[..3]), Some(2));
        assert_eq!(form_for(&forms[..2]), Some(0));
        assert_eq!(form_for(&forms[1..2]), Some(0));
        assert_eq!(form_for(&[(80, 60, 30)]), None);
    }

    #[test]
    fn rows_lose_what_fills_them_up() {
        let padded = vec![1, 2, 0, 3, 4, 0, 5, 6, 0];
        let packed_up = vec![1, 2, 3, 4, 5, 6];
        assert_eq!(packed(padded.clone(), 2, 2, 3), Some(packed_up.clone()));
        // Windows may have done it already.
        assert_eq!(packed(packed_up.clone(), 2, 2, 3), Some(packed_up));
        assert_eq!(packed(padded, 4, 4, 5), None);
        assert_eq!(packed(vec![1], 2, 2, 2), None);
    }

    #[test]
    fn a_whole_picture_begins_with_what_a_decoder_needs() {
        // A delimiter, a note, both descriptions and the picture, with start codes of both lengths.
        let data = [
            0, 0, 0, 1, 0x09, 0xF0, 0, 0, 1, 0x06, 5, 0, 0, 0, 1, 0x67, 100, 0, 31, 0, 0, 1, 0x68,
            7, 0, 0, 1, 0x65, 1, 0, 2,
        ];
        let wanted = [
            0, 0, 0, 1, 0x67, 100, 0, 31, 0, 0, 0, 1, 0x68, 7, 0, 0, 0, 1, 0x06, 5, 0, 0, 0, 1,
            0x65, 1, 0, 2,
        ];
        let frame = tidy(&data, &[]).unwrap();
        assert!(frame.key);
        assert_eq!(frame.data, wanted);

        // Some give the descriptions only once, beside the video.
        let header = [0, 0, 0, 1, 0x67, 100, 0, 31, 0, 0, 0, 1, 0x68, 7];
        let frame = tidy(&[0, 0, 1, 0x65, 1], &header).unwrap();
        assert_eq!(frame.data[..14], header);
        assert_eq!(frame.data[14..], [0, 0, 0, 1, 0x65, 1]);
        assert!(tidy(&[0, 0, 1, 0x65, 1], &[]).is_none());
    }

    #[test]
    fn other_pictures_stay_as_they_are() {
        let frame = tidy(&[0, 0, 0, 1, 0x09, 0xF0, 0, 0, 0, 1, 0x41, 3], &[]).unwrap();
        assert!(!frame.key);
        assert_eq!(frame.data, [0, 0, 0, 1, 0x41, 3]);
        assert!(tidy(&[], &[]).is_none());
        assert!(tidy(&[0, 0, 1], &[]).is_none());
        assert!(tidy(&[4, 5, 6], &[]).is_none());
    }
}
