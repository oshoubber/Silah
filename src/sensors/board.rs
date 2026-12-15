//! Local adapter for direct, administrator-enabled control.
use crate::{
    ite::{Drive, MASK},
    model::Output,
    pawn::with_bus,
};
use windows_sys::w;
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
pub struct Board(Drive);
impl Board {
    pub fn open() -> Option<Self> {
        Drive::open().map(Self)
    }
    pub fn collect(&self, outputs: &mut Vec<Output>) {
        with_bus(w!("Global\\Access_ISABUS.HTP.Method"), || {
            self.0.reader.valid()?;
            let enabled = self.0.reader.read(12)?;
            let main = self.0.reader.read(19)?;
            for (i, mask) in MASK.iter().enumerate() {
                if enabled & mask != *mask || i < 3 && main & (1 << i) == 0 {
                    continue;
                }
                let rpm = self.0.reader.tach(i);
                if rpm.is_some() || self.0.saved[i].is_some() {
                    outputs.push(Output {
                        read_only: false,
                        id: channel(self.0.reader.chip, i),
                        name: format!("ITE {:04X}  ·  Fan {}", self.0.reader.chip, i + 1),
                        rpm,
                    });
                }
            }
            Some(())
        });
    }
    pub fn duty(&mut self, id: &str, value: Option<f32>) -> bool {
        (0..6)
            .find(|i| channel(self.0.reader.chip, *i) == id)
            .is_some_and(|i| self.0.duty(i, value))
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
