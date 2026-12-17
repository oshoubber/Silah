//! Silah CPU Sensor v1. No drivers or executable commands cross this boundary.
//! Each timestamped registry value is volatile and written atomically.
use windows_sys::w;
pub const WAKE: *const u16 = w!("Global\\SilahCpuSensor.Demand.v1");
pub const FAST_WAKE: *const u16 = w!("Global\\SilahCpuSensor.FastDemand.v1");
pub const BACKGROUND_MS: u32 = 1200;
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

pub const FAN_WAKE: *const u16 = w!("Global\\SilahCpuSensor.FanDemand.v1");
pub const FAN_VALUE: *const u16 = w!("FanRPMv1");
pub const FAN_BYTES: usize = 22;
#[derive(Debug, PartialEq)]
pub struct FanSample {
    pub chip: u16,
    pub rpm: [Option<u32>; 6],
}

impl FanSample {
    pub fn decode(bytes: &[u8; FAN_BYTES], now: u64) -> Option<Self> {
        let time = u64::from_le_bytes(bytes[..8].try_into().ok()?);
        let word = |i| u16::from_le_bytes([bytes[i], bytes[i + 1]]);
        let chip = word(8);
        if now.checked_sub(time)? > 1800 || !matches!(chip, 0x8696 | 0x8689) {
            return None;
        }
        let rpm = std::array::from_fn(|i| {
            let value = u32::from(word(10 + 2 * i));
            (1..=8400).contains(&value).then_some(value)
        });
        Some(Self { chip, rpm })
    }
}

// Two fixed header slots. No path, register, bus or arbitrary payload.
pub const STATUS: *const u16 = w!("HeaderStatusV1");
pub const REQUEST: *const u16 = w!("RadiatorV1");
pub const USER_KEY: &str = r"Software\Silah\CoolingSession";
pub const MIN_DUTY: u8 = 30;
pub fn pack(now: u64, pair: [u8; 2]) -> u64 {
    (now << 16) | u64::from(u16::from_le_bytes(pair))
}
pub fn unpack(word: u64, now: u64, age: u64) -> Option<[u8; 2]> {
    (now.checked_sub(word >> 16)? <= age).then(|| (word as u16).to_le_bytes())
}
