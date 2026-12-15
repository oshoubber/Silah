//! Narrow service interface for the two system fan outputs on the supported board.
use crate::{
    ite::{Drive, MODE, PWM},
    pawn::with_bus,
    sensor_wire as wire,
};
use std::ptr::null_mut;
use windows_sys::{Win32::System::Registry::*, w};

const CHANNELS: [usize; 2] = [1, 3];
pub fn owner_key() -> Option<Vec<u16>> {
    let mut data = [0u16; 192];
    let mut len = std::mem::size_of_val(&data) as u32;
    let result = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            w!("SOFTWARE\\Silah\\Sensor"),
            w!("ControllerSid"),
            RRF_RT_REG_SZ | RRF_SUBKEY_WOW6464KEY,
            null_mut(),
            data.as_mut_ptr().cast(),
            &mut len,
        )
    };
    if result != 0 {
        return None;
    }
    let sid = String::from_utf16_lossy(&data);
    let sid = sid.trim_end_matches('\0');
    if !sid.starts_with("S-1-5-21-") || !sid[2..].bytes().all(|c| c.is_ascii_digit() || c == b'-') {
        return None;
    }
    Some(
        format!(r"{}\{}", sid, wire::USER_KEY)
            .encode_utf16()
            .chain([0])
            .collect(),
    )
}

fn requests(value: u64, now: u64) -> [u8; 2] {
    wire::unpack(value, now, 12000)
        .filter(|v| {
            v.iter()
                .all(|&x| x == 0 || (wire::MIN_DUTY..=100).contains(&x))
        })
        .unwrap_or_default()
}

pub fn read(key: &[u16], now: u64) -> [u8; 2] {
    let mut value = 0u64;
    let mut len = 8;
    let result = unsafe {
        RegGetValueW(
            HKEY_USERS,
            key.as_ptr(),
            wire::REQUEST,
            RRF_RT_REG_QWORD | RRF_SUBKEY_WOW6464KEY,
            null_mut(),
            (&mut value as *mut u64).cast(),
            &mut len,
        )
    };
    if result == 0 && len == 8 {
        requests(value, now)
    } else {
        [0, 0]
    }
}

// Report actual mode and readback, never an assumed success.
fn status(d: &Drive, i: usize) -> Option<(u8, u8)> {
    with_bus(w!("Global\\Access_ISABUS.HTP.Method"), || {
        d.reader.valid()?;
        Some((d.reader.read(MODE[i])?, d.reader.read(PWM[i])?))
    })?
}

pub fn update(d: &mut Drive, desired: [u8; 2], rpm: [Option<u32>; 6]) -> [u8; 2] {
    if d.reader.chip != 0x8696 {
        return [0; 2];
    }
    std::array::from_fn(|slot| {
        let i = CHANNELS[slot];
        let want = desired[slot];
        let owned = d.saved[i].is_some();
        if want == 0 || rpm[i].is_none() {
            if owned && !d.duty(i, None) {
                return 3;
            }
            return match status(d, i) {
                Some((mode, _)) if mode & 128 != 0 => 1,
                Some(_) => 2,
                None => 0,
            };
        }
        let target = (2.55 * want as f32).round() as u8;
        let matches =
            |v: Option<(u8, u8)>| v.is_some_and(|(mode, pwm)| mode & 128 == 0 && pwm == target);
        if owned && matches(status(d, i)) {
            return want;
        }
        if d.duty(i, Some(want as f32)) && matches(status(d, i)) {
            want
        } else {
            d.duty(i, None);
            3
        }
    })
}

#[test]
fn only_fresh_bounded_speeds_or_release_are_accepted() {
    let at = 123456;
    for cmd in [[0, 0], [30, 100], [100, 0], [0, 50]] {
        let word = wire::pack(at, cmd);
        assert_eq!(requests(word, at + 11999), cmd);
        assert_eq!(requests(word, at + 12001), [0; 2]);
        assert_eq!(requests(word, at - 1), [0; 2]);
    }
    for bad in [[29, 100], [255, 0], [50, 101], [0, 1]] {
        assert_eq!(requests(wire::pack(at, bad), at), [0; 2]);
    }
}
