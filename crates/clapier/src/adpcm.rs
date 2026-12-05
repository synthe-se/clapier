//! IMA ADPCM as the rabbit's codec records it (a VS1003: 4 bits a
//! sample, mono): blocks of 256 bytes, each its first sample (16 bits,
//! little-endian), its step index, a byte unused, then 252 bytes of two
//! samples each, the low four bits first. 505 samples a block. What
//! nabgcc's `decode_block` reads, and what a WAV of format 0x11 holds.

/// A block's bytes, and the samples it gives.
pub const BLOCK: usize = 256;
pub const SAMPLES: usize = 505;

const STEPS: [i32; 89] = [
    7, 8, 9, 10, 11, 12, 13, 14, 16, 17, 19, 21, 23, 25, 28, 31, 34, 37, 41, 45, 50, 55, 60, 66,
    73, 80, 88, 97, 107, 118, 130, 143, 157, 173, 190, 209, 230, 253, 279, 307, 337, 371, 408, 449,
    494, 544, 598, 658, 724, 796, 876, 963, 1060, 1166, 1282, 1411, 1552, 1707, 1878, 2066, 2272,
    2499, 2749, 3024, 3327, 3660, 4026, 4428, 4871, 5358, 5894, 6484, 7132, 7845, 8630, 9493,
    10442, 11487, 12635, 13899, 15289, 16818, 18500, 20350, 22385, 24623, 27086, 29794, 32767,
];

const MOVES: [i32; 8] = [-1, -1, -1, -1, 2, 4, 6, 8];

/// The samples of whole blocks; `None` for anything else (no block, a
/// part of one): never guessed at.
pub fn decode(blocks: &[u8]) -> Option<Vec<i16>> {
    if blocks.is_empty() || !blocks.len().is_multiple_of(BLOCK) {
        return None;
    }
    let mut out = Vec::with_capacity(blocks.len() / BLOCK * SAMPLES);
    for block in blocks.as_chunks::<BLOCK>().0 {
        let mut sample = i16::from_le_bytes([block[0], block[1]]) as i32;
        let mut index = (block[2] as i32).min(88);
        out.push(sample as i16);
        for byte in &block[4..] {
            for code in [byte & 15, byte >> 4] {
                let step = STEPS[index as usize];
                let mut diff = step >> 3;
                if code & 1 != 0 {
                    diff += step >> 2;
                }
                if code & 2 != 0 {
                    diff += step >> 1;
                }
                if code & 4 != 0 {
                    diff += step;
                }
                sample = if code & 8 != 0 {
                    sample - diff
                } else {
                    sample + diff
                }
                .clamp(i16::MIN as i32, i16::MAX as i32);
                index = (index + MOVES[(code & 7) as usize]).clamp(0, 88);
                out.push(sample as i16);
            }
        }
    }
    Some(out)
}

/// The blocks of `samples`, as the codec would have made them: for the
/// tests, which need a voice to send.
pub fn encode(samples: &[i16]) -> Vec<u8> {
    let mut out = Vec::with_capacity(samples.len() / SAMPLES * BLOCK);
    let mut index = 0i32;
    for chunk in samples.as_chunks::<SAMPLES>().0 {
        let mut sample = chunk[0] as i32;
        out.extend_from_slice(&chunk[0].to_le_bytes());
        out.extend_from_slice(&[index as u8, 0]);
        let mut low = 0u8;
        for (n, &want) in chunk[1..].iter().enumerate() {
            let step = STEPS[index as usize];
            let mut delta = want as i32 - sample;
            let mut code = 0u8;
            if delta < 0 {
                code = 8;
                delta = -delta;
            }
            let mut diff = step >> 3;
            for (bit, part) in [(4u8, step), (2, step >> 1), (1, step >> 2)] {
                if delta >= part {
                    code |= bit;
                    delta -= part;
                    diff += part;
                }
            }
            sample = if code & 8 != 0 {
                sample - diff
            } else {
                sample + diff
            }
            .clamp(i16::MIN as i32, i16::MAX as i32);
            index = (index + MOVES[(code & 7) as usize]).clamp(0, 88);
            if n % 2 == 0 {
                low = code;
            } else {
                out.push(low | code << 4);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_block_by_hand() {
        // first sample 1000, step index 0 (a step of 7): the code 7 adds
        // 7/8 + 7/4 + 7/2 + 7 = 0 + 1 + 3 + 7, and moves the index to 8
        // (a step of 16); the code 8 then takes 16/8 away
        let mut block = [0u8; BLOCK];
        block[..2].copy_from_slice(&1000i16.to_le_bytes());
        block[4] = 0x87;
        let pcm = decode(&block).unwrap();
        assert_eq!(pcm.len(), SAMPLES);
        assert_eq!(pcm[..3], [1000, 1011, 1009]);
    }

    #[test]
    fn only_whole_blocks() {
        assert_eq!(decode(&[]), None);
        assert_eq!(decode(&[0; BLOCK - 1]), None);
        assert_eq!(decode(&[0; BLOCK + 1]), None);
        assert_eq!(decode(&[0; 2 * BLOCK]).map(|p| p.len()), Some(2 * SAMPLES));
    }

    #[test]
    fn a_tone_comes_back_close() {
        // 440 Hz at 8 kHz, two seconds: what was encoded is heard again
        let tone: Vec<i16> = (0..32 * SAMPLES)
            .map(|i| ((i as f64 * 440.0 * std::f64::consts::TAU / 8000.0).sin() * 12000.0) as i16)
            .collect();
        let back = decode(&encode(&tone)).unwrap();
        assert_eq!(back.len(), tone.len());
        // past the first block, where the step finds its size
        let worst = tone[SAMPLES..]
            .iter()
            .zip(&back[SAMPLES..])
            .map(|(a, b)| (*a as i32 - *b as i32).abs())
            .max()
            .unwrap();
        assert!(worst < 1500, "the worst sample is {worst} away");
    }
}
