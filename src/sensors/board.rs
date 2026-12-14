// Restricted primary ITE adapter for the X870E AORUS MASTER. Nothing probes the
// secondary EC. Header access requires explicit consent in the Rust settings.
// Register map checked against LibreHardwareMonitor 0.9.6 IT87XX and LpcIO.
use super::{Pawn, with_bus};
use crate::model::Output;
use std::{ffi::CStr, thread, time::Duration};
use windows_sys::{Win32::System::Registry::*, w};

const MODE: [u8; 6] = [21, 22, 23, 127, 167, 175];
const PWM: [u8; 6] = [99, 107, 115, 123, 163, 171];
const LOW: [u8; 6] = [13, 14, 15, 128, 130, 76];
const HIGH: [u8; 6] = [24, 25, 26, 129, 131, 77];
const MASK: [u8; 6] = [0, 0, 0, 16, 32, 4];
fn product() -> Option<String> {
    let mut buf = [0u16; 96];
    let mut len = std::mem::size_of_val(&buf) as u32;
    if unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            w!("HARDWARE\\DESCRIPTION\\System\\BIOS"),
            w!("BaseBoardProduct"),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            buf.as_mut_ptr().cast(),
            &mut len,
        )
    } != 0
    {
        return None;
    }
    Some(
        String::from_utf16_lossy(&buf)
            .trim_end_matches('\0')
            .trim()
            .into(),
    )
}
fn rpm(n: u16) -> Option<u32> {
    if (81..65535).contains(&n) {
        Some((675000. / n as f32).round() as u32)
    } else {
        None
    }
}
fn channel(chip: u16, i: usize) -> String {
    format!("/lpc/it{chip:x}e/0/control/{i}")
}
struct Port(Pawn);
impl Port {
    fn call(&self, cmd: &CStr, args: &[u64], n: usize) -> Option<u16> {
        let mut out = 0;
        let mut written = 0;
        let hr = unsafe {
            (self.0.execute)(
                self.0.handle,
                cmd.as_ptr().cast(),
                args.as_ptr(),
                args.len(),
                &mut out,
                n,
                &mut written,
            )
        };
        (hr >= 0 && written == n).then_some(out as u16)
    }
    fn put(&self, address: u16, value: u8) -> Option<()> {
        self.call(c"ioctl_pio_outb", &[address as u64, value as u64], 0)
            .map(drop)
    }
    fn get(&self, address: u16) -> Option<u8> {
        self.call(c"ioctl_pio_inb", &[address as u64], 1)
            .map(|v| v as u8)
    }
    fn identify(&self) -> Option<(u16, u16)> {
        self.call(c"ioctl_select_slot", &[0], 0)?;
        let result = (|| {
            for b in [135, 1, 85, 85] {
                self.put(46, b)?;
            }
            let chip = self.call(c"ioctl_superio_inw", &[32], 1)?;
            if !matches!(chip, 0x8689 | 0x8696) {
                return None;
            }
            self.call(c"ioctl_find_bars", &[], 0)?;
            self.call(c"ioctl_superio_outb", &[7, 4], 0)?;
            let base = self.call(c"ioctl_superio_inw", &[96], 1)?;
            thread::sleep(Duration::from_millis(1));
            if base != self.call(c"ioctl_superio_inw", &[96], 1)?
                || base < 256
                || base & 0xf007 != 0
            {
                return None;
            }
            Some((chip, base))
        })();
        self.put(46, 2)?;
        self.put(47, 2)?;
        result
    }
}
pub struct Board {
    port: Port,
    base: u16,
    chip: u16,
    saved: [Option<(u8, u8)>; 6],
}
impl Board {
    pub fn open() -> Option<Self> {
        if !product()?.eq_ignore_ascii_case("X870E AORUS MASTER") {
            return None;
        }
        let port = Port(Pawn::load(include_bytes!("../../assets/LpcIO.bin"))?);
        with_bus(w!("Global\\Access_ISABUS.HTP.Method"), || {
            let (chip, base) = port.identify()?;
            let dev = Self {
                port,
                base,
                chip,
                saved: [None; 6],
            };
            dev.valid()?;
            Some(dev)
        })?
    }
    fn read(&self, reg: u8) -> Option<u8> {
        self.port.put(self.base + 5, reg)?;
        let v = self.port.get(self.base + 6)?;
        (self.port.get(self.base + 5)? == reg).then_some(v)
    }
    fn set(&self, reg: u8, v: u8) -> Option<()> {
        self.port.put(self.base + 5, reg)?;
        self.port.put(self.base + 6, v)?;
        (self.read(reg)? == v).then_some(())
    }
    fn valid(&self) -> Option<()> {
        if !matches!(self.read(88)?, 144 | 127)
            || self.read(0)? & 0x10 == 0
            || self.chip == 0x8689 && self.read(6)? & 0x60 != 0
        {
            return None;
        }
        Some(())
    }
    fn tach(&self, i: usize) -> Option<u32> {
        rpm(u16::from_le_bytes([
            self.read(LOW[i])?,
            self.read(HIGH[i])?,
        ]))
    }
    pub fn collect(&self, outputs: &mut Vec<Output>) {
        with_bus(w!("Global\\Access_ISABUS.HTP.Method"), || {
            self.valid()?;
            let enabled = self.read(12)?;
            let main = self.read(19)?;
            for (i, mask) in MASK.iter().enumerate() {
                if enabled & mask != *mask || i < 3 && main & (1 << i) == 0 {
                    continue;
                }
                let rpm = self.tach(i);
                if rpm.is_some() || self.saved[i].is_some() {
                    outputs.push(Output {
                        id: channel(self.chip, i),
                        name: format!("ITE {:04X}  ·  Fan {}", self.chip, i + 1),
                        rpm,
                    });
                }
            }
            Some(())
        });
    }
    fn restore(&mut self, i: usize) -> Option<()> {
        if let Some((mode, pwm)) = self.saved[i] {
            self.set(PWM[i], pwm)?;
            self.set(MODE[i], mode)?;
            self.saved[i] = None;
        }
        Some(())
    }
    pub fn duty(&mut self, id: &str, value: Option<f32>) -> bool {
        let Some(i) = (0..6).find(|i| channel(self.chip, *i) == id) else {
            return false;
        };
        with_bus(w!("Global\\Access_ISABUS.HTP.Method"), || {
            self.valid()?;
            let Some(duty) = value else {
                return self.restore(i);
            };
            if self.saved[i].is_none() {
                self.tach(i)?;
                if self.read(12)? & MASK[i] != MASK[i] || i < 3 && self.read(19)? & (1 << i) == 0 {
                    return None;
                }
                self.saved[i] = Some((self.read(MODE[i])?, self.read(PWM[i])?));
            }
            let mode = if self.chip == 0x8689 {
                127
            } else {
                self.saved[i]?.0 & 127
            };
            let speed = if self.tach(i).is_some() {
                (2.55 * duty.clamp(20., 100.)).round() as u8
            } else {
                255
            };
            // Stage duty before switching out of automatic control. Roll back a failed pair.
            if self
                .set(PWM[i], speed)
                .and_then(|()| self.set(MODE[i], mode))
                .is_none()
            {
                self.restore(i)?;
                return None;
            }
            Some(())
        })
        .flatten()
        .is_some()
    }
}
impl Drop for Board {
    fn drop(&mut self) {
        for i in 0..6 {
            if self.saved[i].is_some() {
                let id = channel(self.chip, i);
                for _ in 0..3 {
                    if self.duty(&id, None) {
                        break;
                    }
                }
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tach_and_identifier() {
        assert_eq!(rpm(675), Some(1000));
        assert_eq!(rpm(0), None);
        assert_eq!(rpm(65535), None);
        assert_eq!(channel(0x8689, 3), "/lpc/it8689e/0/control/3");
    }
}
