//! Silah CPU Sensor v1. No drivers or executable commands cross this boundary.
//! One atomic registry value is kept only in memory, never a file on disk.
use windows_sys::w;
pub const WAKE: *const u16 = w!("Global\\SilahCpuSensor.Demand.v1");
pub const KEY: *const u16 = w!("SOFTWARE\\SilahCpuSensor");
pub const VALUE: *const u16 = w!("SampleV1");

pub fn decode(sample: u64, now: u64) -> Option<f32> {
    let timestamp = sample >> 16;
    let centi = sample as u16;
    if now.checked_sub(timestamp)? > 1800 || !(1..=14500).contains(&centi) {
        return None;
    }
    Some(centi as f32 / 100.)
}
#[test]
fn reject_stale_future_empty_and_implausible_samples() {
    let v = (10000u64 << 16) | 5250;
    assert_eq!(decode(v, 10100), Some(52.5));
    assert_eq!(decode(v, 9999), None);
    assert_eq!(decode(v, 11801), None);
    assert_eq!(decode(10000 << 16, 10100), None);
    assert_eq!(decode((10000 << 16) | 14501, 10100), None);
}
