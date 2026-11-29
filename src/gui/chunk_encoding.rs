use std::io::Write;

use bytes::Bytes;
use flate2::{write::ZlibEncoder, Compression};

/// Test several parts of each chunk before spending CPU compressing the whole body.
pub(super) fn deflate_if_useful(raw: &[u8]) -> Option<Bytes> {
    const SAMPLE: usize = 4096;
    if raw.len() < 64 * 1024 {
        return None;
    }
    let mut probe = ZlibEncoder::new(Vec::new(), Compression::fast());
    for offset in [0, raw.len() / 2, raw.len() - SAMPLE] {
        probe.write_all(&raw[offset..offset + SAMPLE]).ok()?;
    }
    if probe.finish().ok()?.len() > 3 * SAMPLE * 7 / 8 {
        return None;
    }
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::fast());
    encoder.write_all(raw).ok()?;
    let encoded = encoder.finish().ok()?;
    (encoded.len() <= raw.len() * 7 / 8).then(|| Bytes::from(encoded))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::{RngCore, SeedableRng};
    use std::io::Read;

    #[test]
    fn skips_incompressible_data_and_round_trips_compressible_data() {
        let mut raw = vec![0; 1024 * 1024];
        let encoded = deflate_if_useful(&raw).unwrap();
        let mut decoded = Vec::new();
        flate2::read::ZlibDecoder::new(&encoded[..])
            .read_to_end(&mut decoded)
            .unwrap();
        assert_eq!(decoded, raw);
        rand::rngs::StdRng::seed_from_u64(42).fill_bytes(&mut raw);
        assert!(deflate_if_useful(&raw).is_none());
        assert!(deflate_if_useful(&raw[..32]).is_none());
    }
}
