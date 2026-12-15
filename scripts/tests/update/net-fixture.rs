use std::io::{self, Read, Write};
pub(super) fn get(
    resource: &str,
    limit: u64,
    output: &mut dyn Write,
    progress: &mut dyn FnMut(u64),
) -> io::Result<u64> {
    let root = std::path::PathBuf::from(std::env::var_os("SILAH_QA").unwrap());
    let mut file = std::fs::File::open(root.join(resource))?;
    let mut total = 0;
    let mut buf = vec![0; 131072];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            return Ok(total);
        }
        total += n as u64;
        if total > limit {
            return Err(io::Error::other("too large"));
        }
        output.write_all(&buf[..n])?;
        progress(total);
        if n >= 8192 {
            std::thread::sleep(std::time::Duration::from_millis(12));
        }
    }
}
