//! Lossless library import for ordinary, self-contained MP4 files. Build and
//! validate the entire copy plan before emitting any bytes. Never rebuild
//! timestamps from decoder output or discard samples before an edit point.
use std::{
    io::{self, BufRead, BufReader, Read, Seek, SeekFrom},
    ops::Range,
};

pub(super) fn word(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(
        data.get(at..at.checked_add(4)?)?.try_into().ok()?,
    ))
}

pub(super) fn boxes(mut data: &[u8]) -> impl Iterator<Item = (&[u8], &[u8])> {
    std::iter::from_fn(move || {
        let len = word(data, 0)? as usize;
        let payload = data.get(8..len)?;
        let name = &data[4..8];
        data = &data[len..];
        Some((name, payload))
    })
}

pub(super) fn child<'a>(data: &'a [u8], name: &[u8; 4]) -> Option<&'a [u8]> {
    let mut found = boxes(data).filter(|(k, _)| *k == name);
    let (_, value) = found.next()?;
    found.next().is_none().then_some(value)
}

// Keep movie metadata (including rotation and edit lists) except for sound
// tracks and iTunes-style cover art. Reject fragmented or ambiguous movies.
fn filter(data: &[u8], parent: &[u8], out: &mut Vec<u8>) -> Option<()> {
    let mut left = data.len();
    for (kind, payload) in boxes(data) {
        left -= 8 + payload.len();
        if parent == b"moov" {
            match kind {
                b"trak" => {
                    let handler = child(child(payload, b"mdia")?, b"hdlr")?.get(8..12)?;
                    match handler {
                        b"soun" => continue,
                        b"vide" if child(payload, b"tref").is_none() => {}
                        _ => return None,
                    }
                }
                b"mvhd" | b"udta" | b"meta" | b"free" => {}
                _ => return None,
            }
        }
        if parent == b"ilst" && kind == b"covr" {
            continue;
        }
        let pos = out.len();
        out.extend_from_slice(&[0; 4]);
        out.extend_from_slice(kind);
        match (parent, kind) {
            (b"moov", b"udta") | (b"meta", b"ilst") => filter(payload, kind, out)?,
            (b"udta" | b"moov", b"meta") => {
                out.extend_from_slice(payload.get(..4)?);
                filter(&payload[4..], kind, out)?;
            }
            _ => out.extend_from_slice(payload),
        }
        let size = (out.len() - pos) as u32;
        out[pos..pos + 4].copy_from_slice(&size.to_be_bytes());
    }
    (left == 0).then_some(())
}

pub(crate) struct VideoCopy {
    header: Vec<u8>,
    chunks: Vec<Range<u64>>,
}

impl VideoCopy {
    pub(crate) fn plan(ext: &str, input: &mut (impl Read + Seek), len: u64) -> Option<Self> {
        if !matches!(ext, "mp4" | "m4v" | "mov") || len > u32::MAX as u64 {
            return None;
        }
        let mut header = Vec::new();
        let mut media = None;
        let mut movie_start = None;
        let mut pos = 0;
        for _ in 0..128 {
            if pos == len {
                break;
            }
            let mut prefix = [0; 8];
            input.read_exact(&mut prefix).ok()?;
            let size = word(&prefix, 0)? as usize;
            let end = pos + size as u64;
            if size < 8 || end > len {
                return None;
            }
            match &prefix[4..] {
                b"ftyp" if pos == 0 && size <= 4096 => {
                    header.extend_from_slice(&prefix);
                    header.resize(size, 0);
                    input.read_exact(&mut header[8..]).ok()?;
                }
                b"moov"
                    if movie_start.is_none() && !header.is_empty() && size <= 4 * 1024 * 1024 =>
                {
                    let mut movie = vec![0; size - 8];
                    input.read_exact(&mut movie).ok()?;
                    let start = header.len();
                    movie_start = Some(start + 8);
                    header.extend_from_slice(&prefix);
                    filter(&movie, b"moov", &mut header)?;
                    let new_size = header.len() - start;
                    if new_size == size {
                        return None;
                    }
                    header[start..start + 4].copy_from_slice(&(new_size as u32).to_be_bytes());
                }
                b"mdat" if media.is_none() => {
                    media = Some(pos + 8..end);
                    input.seek(SeekFrom::Start(end)).ok()?;
                }
                b"free" | b"skip" | b"wide" => {
                    input.seek(SeekFrom::Start(end)).ok()?;
                }
                _ => return None,
            }
            pos = end;
        }
        if pos != len {
            return None;
        }
        let movie = &header[movie_start?..];
        child(movie, b"mvhd")?;
        let track = child(movie, b"trak")?;
        let minf = child(child(track, b"mdia")?, b"minf")?;
        let refs = child(child(minf, b"dinf")?, b"dref")?;
        if word(refs, 4)? != 1 || word(child(&refs[8..], b"url ")?, 0)? != 1 {
            return None;
        }
        let table = child(minf, b"stbl")?;
        let desc = child(table, b"stsd")?;
        if word(desc, 4)? != 1
            || !matches!(
                desc.get(12..16)?,
                b"avc1" | b"avc3" | b"hvc1" | b"hev1" | b"av01" | b"vp09"
            )
            || boxes(table).any(|(k, _)| matches!(k, b"co64" | b"saio" | b"senc" | b"stz2"))
        {
            return None;
        }
        let offsets = child(table, b"stco")?;
        let chunks = video_chunks(
            offsets,
            child(table, b"stsc")?,
            child(table, b"stsz")?,
            media?,
        )?;
        // The offset table is a subslice of the retained track in header.
        let at = offsets.as_ptr() as usize - header.as_ptr() as usize + 8;
        let mut dest = header.len() as u64 + 8;
        let first = dest;
        for (i, chunk) in chunks.iter().enumerate() {
            header[at + i * 4..at + i * 4 + 4]
                .copy_from_slice(&u32::try_from(dest).ok()?.to_be_bytes());
            dest += chunk.end - chunk.start;
        }
        if dest >= len {
            return None;
        }
        header.extend_from_slice(&((dest - first + 8) as u32).to_be_bytes());
        header.extend_from_slice(b"mdat");
        Some(Self { header, chunks })
    }

    pub(crate) fn write(
        self,
        input: &mut BufReader<impl Read + Seek>,
        mut emit: impl FnMut(&[u8]) -> io::Result<()>,
    ) -> io::Result<()> {
        emit(&self.header)?;
        input.rewind()?;
        let mut pos = 0;
        for chunk in self.chunks {
            input.seek_relative((chunk.start - pos) as i64)?;
            pos = chunk.start;
            while pos < chunk.end {
                let buf = input.fill_buf()?;
                if buf.is_empty() {
                    return Err(io::ErrorKind::UnexpectedEof.into());
                }
                let n = buf.len().min((chunk.end - pos) as usize);
                emit(&buf[..n])?;
                input.consume(n);
                pos += n as u64;
            }
        }
        Ok(())
    }
}

// stsc gives runs of chunks with the same number of samples. stsz gives
// each sample's exact encoded length, excluding interleaved audio bytes.
fn video_chunks(
    offsets: &[u8],
    runs: &[u8],
    sizes: &[u8],
    media: Range<u64>,
) -> Option<Vec<Range<u64>>> {
    let count = word(offsets, 4)? as usize;
    let entries = word(runs, 4)? as usize;
    let samples = word(sizes, 8)? as usize;
    let fixed = word(sizes, 4)?;
    if count == 0
        || count > 262_144
        || offsets.len() != 8 + count * 4
        || entries == 0
        || entries > count
        || runs.len() != 8 + entries * 12
        || sizes.len() != 12 + if fixed == 0 { samples * 4 } else { 0 }
        || word(runs, 8)? != 1
    {
        return None;
    }
    let mut result = Vec::with_capacity(count);
    let mut index = 0;
    let mut prev = media.start;
    for run in 0..entries {
        let row = 8 + run * 12;
        let per = word(runs, row + 4)? as usize;
        let end = if run + 1 == entries {
            count
        } else {
            (word(runs, row + 12)? as usize).checked_sub(1)?
        };
        if per == 0 || word(runs, row + 8)? != 1 || end <= result.len() || end > count {
            return None;
        }
        for i in result.len()..end {
            let start = u64::from(word(offsets, 8 + i * 4)?);
            if start < prev || per > samples - index {
                return None;
            }
            let mut length = u64::from(fixed) * per as u64;
            if fixed == 0 {
                for j in index..index + per {
                    length += u64::from(word(sizes, 12 + j * 4)?);
                }
            }
            if length == 0 || length > media.end.checked_sub(start)? {
                return None;
            }
            prev = start + length;
            result.push(start..prev);
            index += per;
        }
    }
    (index == samples).then_some(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(values: &[u32]) -> Vec<u8> {
        values.iter().flat_map(|n| n.to_be_bytes()).collect()
    }

    #[test]
    fn audio_gaps_and_variable_samples_per_chunk() {
        let offsets = words(&[0, 3, 8, 20, 30]);
        let runs = words(&[0, 2, 1, 2, 1, 3, 1, 1]);
        let sizes = words(&[0, 0, 5, 4, 1, 3, 4, 2]);
        let ranges = video_chunks(&offsets, &runs, &sizes, 8..32).unwrap();
        assert_eq!(ranges, [8..13, 20..27, 30..32]);
        assert!(video_chunks(&offsets, &runs, &sizes, 8..31).is_none());
        assert!(video_chunks(&offsets, &runs, &sizes, 9..32).is_none());
        assert!(video_chunks(&offsets, &runs, &sizes[..28], 8..32).is_none());
        assert!(video_chunks(&offsets, &runs, &words(&[0, 7, 5]), 8..50).is_none());
        assert!(video_chunks(&offsets, &words(&[0, 1, 1, u32::MAX, 1]), &sizes, 8..32).is_none());
    }

    #[test]
    fn malformed_or_fragmented_metadata_never_gets_rewritten() {
        for data in [
            b"\0\0\0\x08mvex".as_slice(),
            b"\0\0\0\x07trak",
            b"\0\0\0\x08udta?",
            b"\0\0\0\x08meta",
        ] {
            assert!(filter(data, b"moov", &mut Vec::new()).is_none());
        }
    }
}
