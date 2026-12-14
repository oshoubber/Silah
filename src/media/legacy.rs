// The WPF v3 cache key uses System.Text.Json's property order, numbers and
// seven-place UTC file times. A miss simply goes through the native cache.
use super::*;
use std::os::windows::fs::MetadataExt;
use windows_sys::Win32::{Foundation::FILETIME, System::Time::FileTimeToSystemTime};
fn stamp(ticks: u64) -> Option<String> {
    let ft = FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    let mut st = Default::default();
    if unsafe { FileTimeToSystemTime(&ft, &mut st) } == 0 {
        return None;
    }
    let mut s = format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}",
        st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute, st.wSecond
    );
    let sub = ticks % 10_000_000;
    if sub > 0 {
        s.push('.');
        s.push_str(format!("{sub:07}").trim_end_matches('0'));
    }
    s.push('Z');
    Some(s)
}
pub(super) fn lookup(layers: &[&Layer]) -> Option<PathBuf> {
    let parent = home().join("media-cache");
    if !parent.is_dir() {
        return None;
    }
    let mut ids = vec![];
    for l in layers {
        let path = Path::new(l.path()?);
        if !path.is_absolute() {
            return None;
        }
        let m = fs::metadata(path).ok()?;
        let full = serde_json::to_string(path).ok()?;
        let modified = stamp(m.last_write_time())?;
        ids.push(format!(r#"{{"FullName":{full},"Length":{},"LastWriteTimeUtc":"{modified}","MediaRegion":{},"MediaZoom":{},"MediaOffsetX":{},"MediaOffsetY":{}}}"#,m.len(),l.media_region,l.media_zoom,l.media_offset_x,l.media_offset_y));
    }
    let json = format!(r#"{{"Version":3,"Fps":60,"Layers":[{}]}}"#, ids.join(","));
    let key = Sha256::digest(json.as_bytes());
    let path = parent.join(format!("cached-animation-{key:X}.h264"));
    path.metadata()
        .is_ok_and(|m| m.is_file() && m.len() > 0)
        .then_some(path)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ticks() {
        assert_eq!(
            stamp(116444736001020000).unwrap(),
            "1970-01-01T00:00:00.102Z"
        );
    }
}
