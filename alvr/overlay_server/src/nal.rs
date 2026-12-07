use alvr_session::CodecType;

/// Parsed Annex-B frame output separating parameter-set config (`csd-0`) from video slice NALs.
#[derive(Debug, PartialEq, Eq)]
pub struct ParsedNalFrame {
    pub csd_0: Option<Vec<u8>>,
    pub payload: Vec<u8>,
    pub is_idr: bool,
}

/// Finds all Annex-B start-code positions `(start_code_offset, nal_body_offset)` in `data`.
fn find_annex_b_nals(data: &[u8]) -> Vec<(usize, usize)> {
    let mut positions = Vec::new();
    let mut i = 0;
    while i + 3 < data.len() {
        if data[i] == 0 && data[i + 1] == 0 {
            if data[i + 2] == 1 {
                positions.push((i, i + 3));
                i += 3;
                continue;
            } else if i + 4 < data.len() && data[i + 2] == 0 && data[i + 3] == 1 {
                positions.push((i, i + 4));
                i += 4;
                continue;
            }
        }
        i += 1;
    }
    positions
}

/// Splits an Annex-B bitstream from NVENC into `csd_0` (SPS/PPS or VPS/SPS/PPS) and frame payload.
///
/// Stateless and thread-safe (no global caches).
pub fn parse_annex_b_frame(codec: CodecType, data: &[u8]) -> ParsedNalFrame {
    let starts = find_annex_b_nals(data);
    if starts.is_empty() {
        return ParsedNalFrame {
            csd_0: None,
            payload: data.to_vec(),
            is_idr: false,
        };
    }

    let mut csd = Vec::new();
    let mut payload = Vec::with_capacity(data.len());
    let mut is_idr = false;

    for (idx, &(sc_start, body_start)) in starts.iter().enumerate() {
        let end = starts.get(idx + 1).map_or(data.len(), |&(next_sc, _)| next_sc);
        if body_start >= end {
            continue;
        }
        let slice = &data[sc_start..end];
        let first_byte = data[body_start];

        let (is_config, is_key) = match codec {
            CodecType::H264 => {
                let nal_type = first_byte & 0x1F;
                (matches!(nal_type, 7 | 8), nal_type == 5)
            }
            CodecType::Hevc => {
                let nal_type = (first_byte >> 1) & 0x3F;
                (matches!(nal_type, 32 | 33 | 34), matches!(nal_type, 19 | 20))
            }
            CodecType::AV1 => (false, false),
        };

        if is_config {
            csd.extend_from_slice(slice);
        }
        if is_key {
            is_idr = true;
        }
        // Keep SPS/PPS inline with IDR frames as well so Android MediaCodec handles mid-stream
        // resolution/IDR transitions reliably, while also returning `csd_0` for initial configure.
        payload.extend_from_slice(slice);
    }

    ParsedNalFrame {
        csd_0: (!csd.is_empty()).then_some(csd),
        payload,
        is_idr,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_h264_sps_pps_and_idr() {
        // SPS (type 7), PPS (type 8), IDR slice (type 5)
        let stream = [
            0, 0, 0, 1, 0x67, 0x42, 0x00, 0x1E, // SPS
            0, 0, 0, 1, 0x68, 0xCE, 0x38, 0x80, // PPS
            0, 0, 0, 1, 0x65, 0x88, 0x84, 0x21, // IDR
        ];
        let parsed = parse_annex_b_frame(CodecType::H264, &stream);
        assert!(parsed.is_idr);
        assert_eq!(
            parsed.csd_0.as_deref(),
            Some(&stream[0..16])
        );
        assert_eq!(parsed.payload, stream);
    }

    #[test]
    fn parses_hevc_vps_sps_pps_and_p_frame() {
        // VPS (type 32 -> 0x40), SPS (type 33 -> 0x42), PPS (type 34 -> 0x44), TRAIL_R (type 1 -> 0x02)
        let stream = [
            0, 0, 0, 1, 0x40, 0x01, 0xAA, // VPS
            0, 0, 0, 1, 0x42, 0x01, 0xBB, // SPS
            0, 0, 0, 1, 0x44, 0x01, 0xCC, // PPS
            0, 0, 1, 0x02, 0x01, 0xDD, // P-frame
        ];
        let parsed = parse_annex_b_frame(CodecType::Hevc, &stream);
        assert!(!parsed.is_idr);
        assert_eq!(parsed.csd_0.as_deref(), Some(&stream[0..21]));
        assert_eq!(parsed.payload, stream);
    }
}
