//! A stream-copy trim can keep an earlier keyframe for decoding. On some
//! AVC files Media Foundation emits that preroll and gives later frames
//! timestamps that jump forward and backward. Use the track's original
//! presentation order when we can unambiguously match the decoder to it.
use super::mp4::{boxes, child, word};
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::Path,
};

const MAX_SAMPLES: usize = 16_384;
const SECOND: i64 = 10_000_000;

// Restrict parsing to simple, non-fragmented MP4s. Skip the media payload
// entirely. Unsupported box sizes and layouts retain native playback.
fn metadata(path: &Path) -> Option<Vec<u8>> {
    if !path.extension()?.eq_ignore_ascii_case("mp4") {
        return None;
    }
    let mut file = File::open(path).ok()?;
    for _ in 0..128 {
        let mut header = [0u8; 8];
        file.read_exact(&mut header).ok()?;
        let len = word(&header, 0)?.checked_sub(8)?;
        if &header[4..] == b"moov" {
            if len > 4 * 1024 * 1024 {
                return None;
            }
            let mut payload = vec![0; len as usize];
            file.read_exact(&mut payload).ok()?;
            return Some(payload);
        }
        file.seek(SeekFrom::Current(i64::from(len))).ok()?;
    }
    None
}

fn expand(table: &[u8]) -> Option<Vec<u32>> {
    let entries = word(table, 4)? as usize;
    if word(table, 0)? != 0 || entries > MAX_SAMPLES || table.len() != 8 + entries * 8 {
        return None;
    }
    let mut values = Vec::new();
    for row in table[8..].as_chunks::<8>().0 {
        let count = word(row, 0)? as usize;
        if count == 0 || count > MAX_SAMPLES - values.len() {
            return None;
        }
        values.resize(values.len() + count, word(row, 4)?);
    }
    Some(values)
}

pub(super) struct Timeline {
    first: i64,
    times: Vec<i64>,
}
impl Timeline {
    pub(super) fn read(path: &Path) -> Option<Self> {
        Self::parse(&metadata(path)?)
    }

    fn parse(movie: &[u8]) -> Option<Self> {
        if child(movie, b"mvex").is_some() {
            return None;
        }
        let mut videos = boxes(movie).filter_map(|(kind, track)| {
            if kind != b"trak" {
                return None;
            }
            let media = child(track, b"mdia")?;
            (child(media, b"hdlr")?.get(8..12)? == b"vide").then_some((track, media))
        });
        let (track, media) = videos.next()?;
        if videos.next().is_some() {
            return None;
        }
        let edit = child(child(track, b"edts")?, b"elst")?;
        if edit.len() != 20
            || word(edit, 0)? != 0
            || word(edit, 4)? != 1
            || word(edit, 16)? != 0x10000
        {
            return None;
        }
        let start = i64::from(word(edit, 12)? as i32);
        if start <= 0 {
            return None;
        }
        let mdhd = child(media, b"mdhd")?;
        let scale = i64::from(word(mdhd, 12)?);
        if mdhd[0] != 0 || scale == 0 {
            return None;
        }
        let table = child(child(media, b"minf")?, b"stbl")?;
        let desc = child(table, b"stsd")?;
        if word(desc, 4)? != 1 || desc.get(12..16)? != b"avc1" {
            return None;
        }
        let steps = expand(child(table, b"stts")?)?;
        let offsets = expand(child(table, b"ctts")?)?;
        if steps.len() != offsets.len() || steps.len() != word(child(table, b"stsz")?, 8)? as usize
        {
            return None;
        }
        let mut decoded = 0_i64;
        let mut times = Vec::with_capacity(steps.len());
        for (step, offset) in steps.into_iter().zip(offsets) {
            times.push(decoded + i64::from(offset));
            decoded += i64::from(step);
        }
        times.sort_unstable();
        let raw = *times.first()?;
        let skip = times.partition_point(|&t| t < start);
        // Avoid shifting normal encoder delay or guessing at ambiguous timelines.
        if !(2..=1024).contains(&skip) || times.windows(2).any(|v| v[0] == v[1]) {
            return None;
        }
        let origin = *times.get(skip)?;
        for time in &mut times {
            *time = (*time - origin).checked_mul(SECOND)? / scale;
        }
        Some(Self {
            first: raw.checked_mul(SECOND)? / scale,
            times,
        })
    }

    pub(super) fn matches(&self, time: i64) -> bool {
        self.first.abs_diff(time) <= 1
    }
    pub(super) fn at(&self, index: usize) -> Option<i64> {
        self.times.get(index).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn atom(tag: &[u8; 4], data: &[u8]) -> Vec<u8> {
        [
            &((8 + data.len()) as u32).to_be_bytes(),
            tag.as_slice(),
            data,
        ]
        .concat()
    }

    fn fields(tag: &[u8; 4], words: &[u32]) -> Vec<u8> {
        atom(
            tag,
            &words
                .iter()
                .flat_map(|n| n.to_be_bytes())
                .collect::<Vec<_>>(),
        )
    }

    fn edited_track(start: u32) -> Vec<u8> {
        // Decode order 1, 5, 2, 3, 4, 7. The final gap is intentional.
        let table = [
            fields(b"stsd", &[0, 1, 8, u32::from_be_bytes(*b"avc1")]),
            fields(b"stsz", &[0, 1, 6]),
            fields(b"stts", &[0, 1, 6, 512]),
            fields(b"ctts", &[0, 4, 1, 512, 1, 2048, 3, 0, 1, 1024]),
        ]
        .concat();
        let media = [
            fields(b"hdlr", &[0, 0, u32::from_be_bytes(*b"vide")]),
            fields(b"mdhd", &[0, 0, 0, 12288]),
            atom(b"minf", &atom(b"stbl", &table)),
        ]
        .concat();
        let edit = fields(b"elst", &[0, 1, 210, start, 0x10000]);
        atom(
            b"trak",
            &[atom(b"edts", &edit), atom(b"mdia", &media)].concat(),
        )
    }

    #[test]
    fn trimmed_avc_uses_presentation_order_and_keeps_real_gaps() {
        let timeline = Timeline::parse(&edited_track(1500)).unwrap();
        assert!(timeline.matches(416667));
        assert!(!timeline.matches(0));
        assert_eq!(
            timeline.times,
            [-833333, -416666, 0, 416666, 833333, 1666666]
        );
        assert_eq!(timeline.at(6), None);
    }

    #[test]
    fn ordinary_ambiguous_and_malformed_tracks_fall_back() {
        assert!(Timeline::parse(&edited_track(512)).is_none());
        let track = edited_track(1500);
        assert!(Timeline::parse(&track.repeat(2)).is_none());
        for end in 0..track.len() {
            assert!(Timeline::parse(&track[..end]).is_none());
        }
        assert!(expand(&fields(b"stts", &[0, 1, u32::MAX, 1])[8..]).is_none());
        assert!(boxes(&[0; 8]).next().is_none());
    }
}
