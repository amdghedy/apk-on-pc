//! NV12 to something a Win32 window can blit.

/// Convert NV12 (full-size luma plane, then interleaved half-size chroma) to BGRA, top down.
///
/// BGRA is what a 32-bit Windows bitmap wants, so the blit is a straight copy.
pub fn to_bgra(nv12: &[u8], width: u32, height: u32) -> Vec<u8> {
    let width = width as usize;
    let height = height as usize;
    let mut out = vec![0u8; width * height * 4];
    if width == 0 || height == 0 || nv12.len() < width * height + width * height / 2 {
        return out;
    }

    let luma = nv12;
    let chroma = &nv12[width * height..];
    for y in 0..height {
        for x in 0..width {
            let l = luma[y * width + x] as f32;
            let c_index = (y / 2) * width + (x / 2) * 2;
            let u = chroma[c_index] as f32 - 128.0;
            let v = chroma[c_index + 1] as f32 - 128.0;

            let r = l + 1.402 * v;
            let g = l - 0.344_136 * u - 0.714_136 * v;
            let b = l + 1.772 * u;

            let at = (y * width + x) * 4;
            out[at] = clamp(b);
            out[at + 1] = clamp(g);
            out[at + 2] = clamp(r);
            out[at + 3] = 255;
        }
    }
    out
}

fn clamp(value: f32) -> u8 {
    if value <= 0.0 {
        0
    } else if value >= 255.0 {
        255
    } else {
        value as u8
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn black_and_white_survive_the_conversion() {
        // A 2x2 picture: all luma 0 with neutral chroma is black, all 255 is white.
        let black = vec![0u8, 0, 0, 0, 128, 128];
        let bgra = to_bgra(&black, 2, 2);
        assert_eq!(&bgra[0..4], &[0, 0, 0, 255]);

        let white = vec![255u8, 255, 255, 255, 128, 128];
        let bgra = to_bgra(&white, 2, 2);
        assert_eq!(&bgra[0..4], &[255, 255, 255, 255]);
    }

    #[test]
    fn a_short_buffer_gives_a_black_picture_rather_than_a_panic() {
        let bgra = to_bgra(&[1, 2, 3], 4, 4);
        assert_eq!(bgra.len(), 4 * 4 * 4);
        assert!(bgra.iter().all(|byte| *byte == 0));
    }

    #[test]
    fn chroma_moves_the_colour_the_right_way() {
        // One 2x2 picture, mid luma, chroma pushed towards blue (U high, V low).
        let nv12 = vec![128u8, 128, 128, 128, 200, 60];
        let bgra = to_bgra(&nv12, 2, 2);
        let b = bgra[0];
        let r = bgra[2];
        assert!(b > r, "blue {b} should be above red {r}");
    }
}
