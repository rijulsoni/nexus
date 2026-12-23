//! Brings a picture of any size into that of the camera, with dark bars where it does not fill.
use crate::{dark, HEIGHT, WIDTH};

/// NV12 as a decoder hands it over: rows may be longer than the picture, and there may be more.
pub struct Picture<'a> {
    pub data: &'a [u8],
    pub width: usize,
    pub height: usize,
    /// Bytes from one row to the next.
    pub stride: usize,
    /// Rows of brightness before the colours begin.
    pub rows: usize,
}

impl Picture<'_> {
    /// Absent if the picture is not as large as it says.
    pub fn fitted(&self) -> Option<Vec<u8>> {
        // Colours are shared by two in each direction.
        let (width, height) = (self.width & !1, self.height & !1);
        let start = self.stride.checked_mul(self.rows)?;
        let need = start.checked_add(self.stride.checked_mul(height / 2)?)?;
        if width == 0
            || height == 0
            || width > self.stride
            || height > self.rows
            || self.data.len() < need
        {
            return None;
        }
        let (mut wide, mut high) = (WIDTH, WIDTH * height / width);
        if high > HEIGHT {
            (wide, high) = (HEIGHT * width / height, HEIGHT);
        }
        let (wide, high) = ((wide & !1).max(2), (high & !1).max(2));
        // Bars begin at a multiple of two, for the colours.
        let left = ((WIDTH - wide) / 2) & !1;
        let top = ((HEIGHT - high) / 2) & !1;
        let mut out = dark();
        let (light, colour) = out.split_at_mut(WIDTH * HEIGHT);
        let (from_light, from_colour) = self.data.split_at(start);
        scale::<1>(
            (from_light, self.stride, width, height),
            (&mut light[top * WIDTH + left..], wide, high),
        );
        scale::<2>(
            (from_colour, self.stride, width / 2, height / 2),
            (&mut colour[top / 2 * WIDTH + left..], wide / 2, high / 2),
        );
        Some(out)
    }
}

/// Where a place in the result lies in the source: two neighbours, and how much of the second
/// one there is out of 256.
fn places(from: usize, to: usize) -> Vec<(usize, usize, u32)> {
    let place = |at: usize| {
        let middle = ((2 * at + 1) * from * 128 / to).saturating_sub(128);
        let first = (middle / 256).min(from - 1);
        (first, (first + 1).min(from - 1), (middle % 256) as u32)
    };
    (0..to).map(place).collect()
}

/// One plane whose points have `N` values each.
fn scale<const N: usize>(
    (from, stride, width, height): (&[u8], usize, usize, usize),
    (to, wide, high): (&mut [u8], usize, usize),
) {
    if (width, height) == (wide, high) {
        for (to, from) in to.chunks_mut(WIDTH).zip(from.chunks(stride)).take(high) {
            to[..wide * N].copy_from_slice(&from[..wide * N]);
        }
        return;
    }
    let columns = places(width, wide);
    for (to, (upper, lower, down)) in to.chunks_mut(WIDTH).zip(places(height, high)) {
        let upper = &from[upper * stride..][..width * N];
        let lower = &from[lower * stride..][..width * N];
        for (at, &(left, right, across)) in columns.iter().enumerate() {
            for value in 0..N {
                let mix = |row: &[u8]| {
                    let (left, right) = (row[left * N + value], row[right * N + value]);
                    u32::from(left) * (256 - across) + u32::from(right) * across
                };
                let sum = mix(upper) * (256 - down) + mix(lower) * down;
                to[at * N + value] = ((sum + (1 << 15)) >> 16) as u8;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PICTURE;

    fn plain(width: usize, height: usize, stride: usize, rows: usize) -> Vec<u8> {
        let mut data = vec![0; stride * rows * 3 / 2];
        for row in data[..stride * height].chunks_mut(stride) {
            row[..width].fill(200);
        }
        for row in data[stride * rows..].chunks_mut(stride).take(height / 2) {
            for point in row[..width].chunks_mut(2) {
                point.copy_from_slice(&[90, 160]);
            }
        }
        data
    }
    fn fitted(width: usize, height: usize, stride: usize, rows: usize) -> Vec<u8> {
        let data = plain(width, height, stride, rows);
        let picture = Picture {
            data: &data,
            width,
            height,
            stride,
            rows,
        };
        picture.fitted().unwrap()
    }
    fn at(picture: &[u8], x: usize, y: usize) -> [u8; 3] {
        let colour = WIDTH * HEIGHT + y / 2 * WIDTH + (x & !1);
        [picture[y * WIDTH + x], picture[colour], picture[colour + 1]]
    }
    const FULL: [u8; 3] = [200, 90, 160];
    const BAR: [u8; 3] = [16, 128, 128];

    #[test]
    fn the_same_size_is_kept_without_what_lies_beyond() {
        let picture = fitted(1280, 720, 1344, 736);
        assert_eq!(picture.len(), PICTURE);
        for (x, y) in [(0, 0), (1279, 0), (0, 719), (1279, 719), (640, 360)] {
            assert_eq!(at(&picture, x, y), FULL);
        }
    }

    #[test]
    fn other_shapes_get_bars_and_no_wrong_colours_at_the_edges() {
        // 4:3 becomes 960 wide.
        for (width, height) in [(640, 480), (1600, 1200)] {
            let picture = fitted(width, height, width + 32, height + 8);
            for (x, y) in [(160, 0), (1119, 0), (160, 719), (1119, 719)] {
                assert_eq!(at(&picture, x, y), FULL, "{width} at {x}, {y}");
            }
            for (x, y) in [(159, 0), (1120, 0), (0, 719), (1279, 719)] {
                assert_eq!(at(&picture, x, y), BAR, "{width} at {x}, {y}");
            }
        }
        // Wider than the camera.
        let picture = fitted(1000, 250, 1000, 250);
        assert_eq!(at(&picture, 640, 199), BAR);
        assert_eq!(at(&picture, 640, 200), FULL);
        assert_eq!(at(&picture, 640, 519), FULL);
        assert_eq!(at(&picture, 640, 520), BAR);
    }

    #[test]
    fn a_picture_that_is_too_short_is_refused() {
        let data = plain(64, 64, 64, 64);
        let picture = |data, width, height, stride, rows| Picture {
            data,
            width,
            height,
            stride,
            rows,
        };
        assert!(picture(&data, 64, 64, 64, 64).fitted().is_some());
        assert!(picture(&data[1..], 64, 64, 64, 64).fitted().is_none());
        assert!(picture(&data, 65 + 1, 64, 64, 64).fitted().is_none());
        assert!(picture(&data, 64, 66, 64, 64).fitted().is_none());
        assert!(picture(&data, 0, 64, 64, 64).fitted().is_none());
        assert!(picture(&data, 64, 64, usize::MAX, 64).fitted().is_none());
    }
}
