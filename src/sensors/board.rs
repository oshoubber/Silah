//! Direct fan control stays in the app and requires the user's explicit opt-in.
use crate::{
    ite::{MASK, Reader},
    model::Output,
    pawn::with_bus,
};
use windows_sys::w;
const MODE: [u8; 6] = [21, 22, 23, 127, 167, 175];
const PWM: [u8; 6] = [99, 107, 115, 123, 163, 171];

fn channel(chip: u16, i: usize) -> String {
    format!("/lpc/it{chip:x}e/0/control/{i}")
}

// Match only stored motherboard outputs. Other tach signals can mirror
// the USB pump, and a saved name alone is never a live measurement.
pub fn add_readings(
    state: &crate::model::State,
    sample: crate::sensor_wire::FanSample,
    out: &mut Vec<Output>,
) {
    for (i, rpm) in sample.rpm.into_iter().enumerate() {
        let id = channel(sample.chip, i);
        if rpm.is_some()
            && state
                .fan_aliases
                .get(&id)
                .is_some_and(|v| !v.trim().is_empty())
        {
            out.push(Output {
                id,
                name: format!("ITE {:04X}  ·  Fan {}", sample.chip, i + 1),
                rpm,
                read_only: true,
            });
        }
    }
}
impl Reader {
    fn set(&self, reg: u8, v: u8) -> Option<()> {
        self.port.put(self.base + 5, reg)?;
        self.port.put(self.base + 6, v)?;
        (self.read(reg)? == v).then_some(())
    }
}
pub struct Board {
    reader: Reader,
    saved: [Option<(u8, u8)>; 6],
}
impl Board {
    pub fn open() -> Option<Self> {
        Some(Self {
            reader: Reader::open()?,
            saved: [None; 6],
        })
    }
    pub fn collect(&self, outputs: &mut Vec<Output>) {
        with_bus(w!("Global\\Access_ISABUS.HTP.Method"), || {
            self.reader.valid()?;
            let enabled = self.reader.read(12)?;
            let main = self.reader.read(19)?;
            for (i, mask) in MASK.iter().enumerate() {
                if enabled & mask != *mask || i < 3 && main & (1 << i) == 0 {
                    continue;
                }
                let rpm = self.reader.tach(i);
                if rpm.is_some() || self.saved[i].is_some() {
                    outputs.push(Output {
                        read_only: false,
                        id: channel(self.reader.chip, i),
                        name: format!("ITE {:04X}  ·  Fan {}", self.reader.chip, i + 1),
                        rpm,
                    });
                }
            }
            Some(())
        });
    }
    fn restore(&mut self, i: usize) -> Option<()> {
        if let Some((mode, pwm)) = self.saved[i] {
            self.reader.set(PWM[i], pwm)?;
            self.reader.set(MODE[i], mode)?;
            self.saved[i] = None;
        }
        Some(())
    }
    pub fn duty(&mut self, id: &str, value: Option<f32>) -> bool {
        let Some(i) = (0..6).find(|i| channel(self.reader.chip, *i) == id) else {
            return false;
        };
        with_bus(w!("Global\\Access_ISABUS.HTP.Method"), || {
            self.reader.valid()?;
            let Some(duty) = value else {
                return self.restore(i);
            };
            if self.saved[i].is_none() {
                self.reader.tach(i)?;
                if self.reader.read(12)? & MASK[i] != MASK[i]
                    || i < 3 && self.reader.read(19)? & (1 << i) == 0
                {
                    return None;
                }
                self.saved[i] = Some((self.reader.read(MODE[i])?, self.reader.read(PWM[i])?));
            }
            let mode = if self.reader.chip == 0x8689 {
                127
            } else {
                self.saved[i]?.0 & 127
            };
            let speed = if self.reader.tach(i).is_some() {
                (2.55 * duty.clamp(20., 100.)).round() as u8
            } else {
                255
            };
            // Stage duty before switching out of automatic control. Roll back a failed pair.
            if self
                .reader
                .set(PWM[i], speed)
                .and_then(|()| self.reader.set(MODE[i], mode))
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
                let id = channel(self.reader.chip, i);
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
    fn identifier() {
        assert_eq!(channel(0x8689, 3), "/lpc/it8689e/0/control/3");
    }
}
