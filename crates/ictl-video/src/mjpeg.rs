//! JPEG helpers for ffmpeg's `mpjpeg` input: a frame wrapped as one multipart part, and a JPEG's size.

/// The part ffmpeg's `mpjpeg` input reads: its own boundary, the length, the JPEG
pub fn part(jpeg: &[u8]) -> Vec<u8> {
    let mut p = format!("--ictl\r\nContent-Type: image/jpeg\r\nContent-Length: {}\r\n\r\n", jpeg.len()).into_bytes();
    p.extend_from_slice(jpeg);
    p.extend_from_slice(b"\r\n");
    p
}

/// Width and height from a JPEG's frame header (SOF), without decoding it
pub fn jpeg_size(j: &[u8]) -> Option<(u32, u32)> {
    if j.get(..2)? != [0xFF, 0xD8] {
        return None;
    }
    let mut i = 2;
    while i + 4 <= j.len() {
        if j[i] != 0xFF {
            return None;
        }
        let m = j[i + 1];
        match m {
            // fill byte
            0xFF => i += 1,
            // markers without a length
            0x01 | 0xD0..=0xD7 => i += 2,
            // start of scan: the frame header comes before it
            0xDA => return None,
            0xC0..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF => {
                let s = j.get(i + 5..i + 9)?;
                let h = u16::from_be_bytes([s[0], s[1]]);
                let w = u16::from_be_bytes([s[2], s[3]]);
                return (w > 0 && h > 0).then_some((u32::from(w), u32::from(h)));
            }
            _ => i += 2 + usize::from(u16::from_be_bytes([j[i + 2], j[i + 3]])),
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A JPEG that is only the markers `jpeg_size` reads: SOI, an APP0 to skip, SOF0, SOS
    pub(crate) fn fake_jpeg(w: u16, h: u16, fill: u8) -> Vec<u8> {
        let mut j = vec![0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x04, fill, fill];
        j.extend_from_slice(&[0xFF, 0xC0, 0x00, 0x11, 0x08]);
        j.extend_from_slice(&h.to_be_bytes());
        j.extend_from_slice(&w.to_be_bytes());
        j.extend_from_slice(&[3, 1, 0x22, 0, 2, 0x11, 1, 3, 0x11, 1]);
        j.extend_from_slice(&[0xFF, 0xDA, 0x00, 0x02, 0xFF, 0xD9]);
        j
    }

    #[test]
    fn size_comes_from_the_frame_header() {
        assert_eq!(jpeg_size(&fake_jpeg(968, 2097, 0)), Some((968, 2097)));
        assert_eq!(jpeg_size(&fake_jpeg(2097, 968, 0)), Some((2097, 968)));
        assert_eq!(jpeg_size(b"not a jpeg"), None);
        assert_eq!(jpeg_size(&[0xFF, 0xD8, 0xFF, 0xDA, 0, 2]), None);
    }

    #[test]
    fn part_is_what_mpjpeg_reads() {
        let p = part(b"JPEG");
        assert_eq!(p, b"--ictl\r\nContent-Type: image/jpeg\r\nContent-Length: 4\r\n\r\nJPEG\r\n");
    }
}
