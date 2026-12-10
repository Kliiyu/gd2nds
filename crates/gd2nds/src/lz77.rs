//! lz77.rs
//! The LZ77 variant the DS BIOS decompresses (type 0x10), so the runtime
//! can unpack scenes with libnds `decompress(src, dst, LZ77)`.
//!
//! Format: a 4-byte header (0x10, then the unpacked size in 24 bits), then
//! groups of a flag byte and 8 items, most significant flag bit first.
//! A 0 bit is one literal byte. A 1 bit is a 2-byte back-reference:
//! length - 3 in the top 4 bits, then distance - 1 in 12 bits.

const MIN_MATCH: usize = 3;
const MAX_MATCH: usize = 18;
const WINDOW: usize = 4096;
/// How many earlier positions with the same 3-byte prefix to try.
const MAX_CHAIN: usize = 128;

/// Compress `data`. Panics if it is 16 MiB or more, which the header can't hold.
pub fn compress(data: &[u8]) -> Vec<u8> {
    assert!(data.len() < 1 << 24, "LZ77 data must be under 16 MiB");
    let mut out = Vec::with_capacity(data.len() / 2 + 16);
    out.push(0x10);
    out.extend_from_slice(&(data.len() as u32).to_le_bytes()[..3]);

    // Hash chains over 3-byte prefixes: head[h] is the latest position with
    // hash h, prev[i] the one before position i with the same hash.
    let mut head = vec![usize::MAX; 1 << 13];
    let mut prev = vec![usize::MAX; data.len()];
    let hash = |i: usize| {
        let v = (data[i] as usize) << 16 | (data[i + 1] as usize) << 8 | data[i + 2] as usize;
        (v.wrapping_mul(2654435761) >> 19) & ((1 << 13) - 1)
    };
    let insert = |i: usize, head: &mut Vec<usize>, prev: &mut Vec<usize>| {
        if i + MIN_MATCH <= data.len() {
            let h = hash(i);
            prev[i] = head[h];
            head[h] = i;
        }
    };

    let mut pos = 0;
    while pos < data.len() {
        let flag_index = out.len();
        out.push(0);
        for bit in 0..8 {
            if pos >= data.len() {
                break;
            }
            let (len, dist) = best_match(data, pos, &head, &prev, hash);
            if len >= MIN_MATCH {
                out[flag_index] |= 0x80 >> bit;
                let d = dist - 1;
                out.push((((len - MIN_MATCH) << 4) | (d >> 8)) as u8);
                out.push((d & 0xff) as u8);
                for i in pos..pos + len {
                    insert(i, &mut head, &mut prev);
                }
                pos += len;
            } else {
                out.push(data[pos]);
                insert(pos, &mut head, &mut prev);
                pos += 1;
            }
        }
    }

    while out.len() % 4 != 0 {
        out.push(0);
    }
    out
}

fn best_match(
    data: &[u8],
    pos: usize,
    head: &[usize],
    prev: &[usize],
    hash: impl Fn(usize) -> usize,
) -> (usize, usize) {
    if pos + MIN_MATCH > data.len() {
        return (0, 0);
    }
    let max_len = MAX_MATCH.min(data.len() - pos);
    let (mut best_len, mut best_dist) = (0, 0);
    let mut candidate = head[hash(pos)];
    let mut tries = 0;
    while candidate != usize::MAX && tries < MAX_CHAIN {
        let dist = pos - candidate;
        if dist > WINDOW {
            break;
        }
        let len = (0..max_len)
            .take_while(|&k| data[candidate + k] == data[pos + k])
            .count();
        if len > best_len {
            best_len = len;
            best_dist = dist;
            if len == max_len {
                break;
            }
        }
        candidate = prev[candidate];
        tries += 1;
    }
    (best_len, best_dist)
}

/// Decompress data made by `compress`; used by tests and `dump-scene`.
pub fn decompress(packed: &[u8]) -> Option<Vec<u8>> {
    if packed.len() < 4 || packed[0] != 0x10 {
        return None;
    }
    let size = u32::from_le_bytes([packed[1], packed[2], packed[3], 0]) as usize;
    let mut out = Vec::with_capacity(size);
    let mut i = 4;
    while out.len() < size {
        let flags = *packed.get(i)?;
        i += 1;
        for bit in 0..8 {
            if out.len() >= size {
                break;
            }
            if flags & (0x80 >> bit) == 0 {
                out.push(*packed.get(i)?);
                i += 1;
            } else {
                let (b0, b1) = (*packed.get(i)? as usize, *packed.get(i + 1)? as usize);
                i += 2;
                let len = (b0 >> 4) + MIN_MATCH;
                let dist = ((b0 & 0xf) << 8 | b1) + 1;
                let start = out.len().checked_sub(dist)?;
                for k in 0..len {
                    let b = out[start + k];
                    out.push(b);
                }
            }
        }
    }
    out.truncate(size);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round_trip(data: &[u8]) {
        let packed = compress(data);
        assert_eq!(packed.len() % 4, 0);
        assert_eq!(decompress(&packed).as_deref(), Some(data));
    }

    #[test]
    fn round_trips() {
        round_trip(b"");
        round_trip(b"a");
        round_trip(b"abcabcabcabcabcabcabcabcabcabc");
        round_trip(&[0u8; 10_000]);
        let noisy: Vec<u8> = (0..20_000u32)
            .map(|i| (i.wrapping_mul(2654435761) >> 13) as u8)
            .collect();
        round_trip(&noisy);
    }

    #[test]
    fn compresses_repeats() {
        let packed = compress(&[7u8; 4096]);
        assert!(packed.len() < 600, "{}", packed.len());
    }

    #[test]
    fn header_holds_the_size() {
        let packed = compress(&[1, 2, 3, 4, 5]);
        assert_eq!(&packed[..4], &[0x10, 5, 0, 0]);
    }
}
