//! Getting the sample into the shape the decoder insists on.
//!
//! The H.264 decoder accepts Annex-B: NAL units each preceded by a start code (00 00 01 or
//! 00 00 00 01). Android's encoder normally emits exactly that, but some devices emit the
//! length-prefixed form instead (each NAL preceded by its length). Guessing wrong produces a
//! black window with no explanation, so the shape is detected rather than assumed.

/// Does this look like Annex-B already?
pub fn has_start_codes(payload: &[u8]) -> bool {
    payload.starts_with(&[0, 0, 1]) || payload.starts_with(&[0, 0, 0, 1])
}

/// Turn either shape into Annex-B. An input that is already Annex-B is returned unchanged.
pub fn to_annex_b(payload: &[u8]) -> Vec<u8> {
    if payload.is_empty() || has_start_codes(payload) {
        return payload.to_vec();
    }
    let mut out = Vec::with_capacity(payload.len() + 16);
    let mut at = 0usize;
    while at + 4 <= payload.len() {
        let length =
            u32::from_be_bytes([payload[at], payload[at + 1], payload[at + 2], payload[at + 3]]) as usize;
        at += 4;
        // A length that runs past the end, or is zero, means this was never length-prefixed.
        if length == 0 || at + length > payload.len() {
            return payload.to_vec();
        }
        out.extend_from_slice(&[0, 0, 0, 1]);
        out.extend_from_slice(&payload[at..at + length]);
        at += length;
    }
    if at != payload.len() {
        // Trailing bytes that are not a whole NAL: leave the sample alone rather than corrupt it.
        return payload.to_vec();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn annex_b_is_left_alone() {
        let payload = [0, 0, 0, 1, 0x67, 0x42, 0, 0, 1, 0x68, 0xce];
        assert!(has_start_codes(&payload));
        assert_eq!(to_annex_b(&payload), payload.to_vec());
    }

    #[test]
    fn length_prefixed_nals_become_annex_b() {
        // Two NALs: 3 bytes then 2 bytes, each preceded by its length.
        let payload = [0, 0, 0, 3, 0x67, 0x42, 0x00, 0, 0, 0, 2, 0x68, 0xce];
        let converted = to_annex_b(&payload);
        assert_eq!(
            converted,
            vec![0, 0, 0, 1, 0x67, 0x42, 0x00, 0, 0, 0, 1, 0x68, 0xce]
        );
    }

    #[test]
    fn nonsense_is_passed_through_rather_than_mangled() {
        let payload = [0, 0, 0, 99, 1, 2, 3];
        assert_eq!(to_annex_b(&payload), payload.to_vec());
        assert_eq!(to_annex_b(&[]), Vec::<u8>::new());
    }

    #[test]
    fn a_zero_length_nal_does_not_loop_forever() {
        let payload = [0, 0, 0, 0, 1, 2, 3];
        assert_eq!(to_annex_b(&payload), payload.to_vec());
    }
}
