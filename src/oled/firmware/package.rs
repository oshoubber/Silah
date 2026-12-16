//! Only the reviewed, byte-identical vendor archive is accepted. No generic
//! extraction, filesystem paths from the ZIP or user-supplied USB destinations.
use super::{TARGET, error};
use flate2::read::DeflateDecoder;
use sha2::{Digest, Sha256};
use std::{
    io::{self, Read},
    path::Path,
};

const LEN: usize = 7_302_153;
const SHA256: &str = "f2e7a1530cdc6f8ef3c37073fff90ad27fd6844ea7ad31c0d519dd53d6f8c065";
pub(super) struct Part {
    pub name: String,
    pub data: Vec<u8>,
}
pub(super) struct Package {
    pub config: Vec<u8>,
    pub parts: Vec<Part>,
}

impl Package {
    pub fn open(path: &Path) -> io::Result<Self> {
        let file_error = |err: io::Error| error(format!("Couldn’t read the firmware ZIP. {err}"));
        let f = std::fs::File::open(path).map_err(file_error)?;
        if !f.metadata().map_err(file_error)?.is_file() {
            return Err(error("Choose the original firmware ZIP."));
        }
        let mut bytes = Vec::new();
        f.take(LEN as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(file_error)?;
        Self::verify(&bytes)
    }
    fn verify(bytes: &[u8]) -> io::Result<Self> {
        if bytes.len() != LEN || format!("{:x}", Sha256::digest(bytes)) != SHA256 {
            return Err(error(format!(
                "This file doesn't match Lian Li’s original OLED Curved {TARGET} ZIP."
            )));
        }
        // These local headers have known lengths and no data descriptors. Parse
        // only after the entire archive has passed the pinned SHA-256 check.
        let dir = format!("ota_v{TARGET}/");
        let mut files = bytes;
        let mut config = None;
        let mut parts = Vec::new();
        let invalid = || error("The verified package could not be unpacked.");
        while files.starts_with(b"PK\x03\x04") {
            let header = files.get(..30).ok_or_else(invalid)?;
            let short = |i: usize| u16::from_le_bytes([header[i], header[i + 1]]) as usize;
            let size = |i: usize| short(i) | (short(i + 2) << 16);
            let start = 30 + short(26) + short(28);
            let name = std::str::from_utf8(files.get(30..30 + short(26)).ok_or_else(invalid)?)
                .map_err(|_| invalid())?;
            let compressed = files.get(start..start + size(18)).ok_or_else(invalid)?;
            files = &files[start + size(18)..];
            if name == dir {
                continue;
            }
            if short(8) != 8 || size(22) > 1 << 20 || size(22) == 0 {
                return Err(invalid());
            }
            let mut data = Vec::with_capacity(size(22));
            DeflateDecoder::new(compressed)
                .take(size(22) as u64 + 1)
                .read_to_end(&mut data)?;
            if data.len() != size(22) {
                return Err(invalid());
            }
            if name == "ota_config.in" {
                config = Some(data);
            } else {
                let name = name.strip_prefix(&dir).ok_or_else(invalid)?;
                if !name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._".contains(&b))
                    || name.starts_with('.')
                {
                    return Err(invalid());
                }
                parts.push(Part {
                    name: name.into(),
                    data,
                });
            }
        }
        let config = config.ok_or_else(invalid)?;
        if parts.len() != 12
            || !config.starts_with(format!("current_version={TARGET}\n").as_bytes())
        {
            return Err(invalid());
        }
        Ok(Self { config, parts })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn file_access_errors_identify_the_zip() {
        let path = std::env::temp_dir().join(format!("silah-missing-{}.zip", std::process::id()));
        let err = Package::open(&path).err().unwrap();
        assert!(err.to_string().contains("firmware ZIP"));
    }
    #[test]
    fn reject_unknown_zip_before_parsing() {
        assert!(Package::verify(&vec![0; LEN]).is_err());
        assert!(Package::verify(b"PK\x03\x04").is_err());
    }
    #[test]
    #[ignore = "requires an original vendor ZIP via SILAH_OLED_ZIP, never opens a device"]
    fn official_package() {
        let path = std::env::var_os("SILAH_OLED_ZIP").unwrap();
        let image = Package::open(Path::new(&path)).unwrap();
        assert_eq!(
            image.parts.iter().map(|p| p.data.len()).sum::<usize>() + image.config.len(),
            7_324_617
        );
        let mut altered = std::fs::read(path).unwrap();
        altered[1024] ^= 1;
        assert!(Package::verify(&altered).is_err());
    }
}
