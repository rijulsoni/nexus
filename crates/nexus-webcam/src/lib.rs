//! A camera that programs on Windows 11 can choose, with pictures that NEXUS hands over.
//! Windows loads this library into its camera service, not into the programs. The service runs
//! as another user, so the pictures come over a pipe.
pub mod fit;
#[cfg(windows)]
mod source;
#[cfg(windows)]
pub use source::DllGetClassObject;

/// One size for every program. NV12: brightness, then colours at half the size.
pub const WIDTH: usize = 1280;
pub const HEIGHT: usize = 720;
pub const PICTURE: usize = WIDTH * HEIGHT * 3 / 2;
pub const RATE: u32 = 30;

/// Whole pictures, one after the other, from NEXUS to the service.
pub const PIPE: &str = r"\\.\pipe\nexus-webcam";

/// The name under which Windows finds the library.
pub const CLASS: u128 = 0x5c1f0b0e_7d3a_4f0b_9a57_2f6f3f7c9e41;
pub const CLASS_NAME: &str = "{5C1F0B0E-7D3A-4F0B-9A57-2F6F3F7C9E41}";

/// What the camera shows without NEXUS.
pub fn dark() -> Vec<u8> {
    let mut picture = vec![16; WIDTH * HEIGHT];
    picture.resize(PICTURE, 128);
    picture
}

#[cfg(test)]
mod tests {
    #[test]
    fn both_names_are_the_same() {
        let digits = super::CLASS_NAME.replace(['{', '}', '-'], "");
        assert_eq!(u128::from_str_radix(&digits, 16), Ok(super::CLASS));
    }
}
