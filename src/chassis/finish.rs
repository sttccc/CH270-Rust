//! One physical finish per surface for the viewport, CPU fallback and GLB.
//! Recolour the original drawing palette without changing face IDs or opacity.
use super::{BLACK, DARK, EDGE, FRONT_GLASS, Face, Part, SILVER, WHITE};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Finish {
    pub base: u32,
    pub metal: u8,
    /// Index of the GGX-prefiltered studio layer, from polished to matte.
    pub layer: u8,
}
impl Finish {
    const fn new(base: u32, metal: u8, layer: u8) -> Self {
        Self { base, metal, layer }
    }
    pub fn roughness(self) -> f32 {
        0.18 + self.layer as f32 * 0.16
    }
}
impl Face {
    pub fn finish(&self) -> Finish {
        use Finish as F;
        let c = self.color;
        if c >> 24 != 0 {
            return match c {
                FRONT_GLASS => F::new(0x0bb7d8de, 0, 0),
                0x456286a7 => F::new(0x404a606f, 0, 2),
                _ => F::new(c, 0, 2),
            };
        }
        // Paint and moulded plastics are dielectrics even on metal panels.
        if self.rotor.is_some() {
            return match c {
                0xb8d0df => F::new(0xc0cdda, 0, 2),
                _ => F::new(c, 0, 2),
            };
        }
        match (self.part, c) {
            (_, 0xebb870 | 0xd8ad65 | 0xd4ac63) => F::new(0xffc96d, 245, 1),
            (_, BLACK) => F::new(0x0b1118, 0, 4),
            (_, DARK) => F::new(0x26313e, 0, 3),
            (Part::Case, 0xccdae7) => F::new(0xe0e6eb, 37, 2),
            (Part::Case | Part::Display | Part::Psu, WHITE) => F::new(0xf6f7f7, 0, 2),
            (Part::Case | Part::Display | Part::Psu, SILVER) => F::new(0xd9dee3, 22, 2),
            (Part::Display, 0x071921) => F::new(0x04151a, 0, 0),
            (Part::Cpu, WHITE) => F::new(0xf6f7f7, 40, 2),
            // Air gaps expose the two recessed faces of each cooler fin.
            // Keep the thin outer edges light and shade the interior equally
            // on every fin, independent of its index in the stack.
            (Part::Cpu, SILVER) if self.normal.2.abs() > 0.99 => F::new(0x697989, 162, 3),
            (Part::Cpu, SILVER) => F::new(0xe2eaf0, 132, 2),
            (Part::Cpu | Part::Gpu, EDGE) => F::new(0x6b7a88, 192, 2),
            (Part::CpuLid, _) | (_, 0xb4c8d1 | 0xb6c7ce | 0x91a7bd) => F::new(c, 218, 1),
            (Part::GpuPcb, 0x192f42) => F::new(0x101e2b, 0, 3),
            (Part::GpuPcb, 0x10212e | 0x243442) => F::new(c, 0, 4),
            (Part::GpuPcb | Part::CpuPackage, _) if self.zone.is_some() => F::new(c, 124, 0),
            (Part::Board, 0xd3dae1) => F::new(0xe0e4e7, 0, 3),
            (_, WHITE) => F::new(0xf1f3f6, 0, 2),
            (Part::Fan | Part::Top | Part::Side | Part::Bottom, SILVER) => F::new(0xd5dde4, 0, 3),
            (_, SILVER) => F::new(0xc5ced8, 183, 2),
            (_, EDGE) => F::new(0x738599, 68, 3),
            _ => F::new(c, 0, 3),
        }
    }

    /// Do not paint the cooler housing or GPU fans as if they were sensors.
    /// Only accent the vent pattern, trim and fins in the assembly. Chip
    /// inspection uses a stronger tint on the area with an actual reading.
    pub fn thermal_weight(&self) -> u8 {
        match (self.zone, self.part) {
            (None, _) => 0,
            (_, Part::Cpu) => 155,
            (_, Part::Gpu) => 80,
            (_, Part::Memory) => 62,
            (_, Part::CpuLid) => 84,
            _ => 129,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hardware_finishes_preserve_render_pass_and_accent_only_the_vents() {
        let scene = super::super::case();
        let mut accents = 0;
        let mut enamel = 0;
        for face in &scene.faces {
            let f = face.finish();
            assert!(f.layer < 5);
            let pass = |c: u32| matches!(c >> 24, 0 | 255);
            assert_eq!(pass(f.base), pass(face.color));
            if face.color >> 24 == 255 {
                assert_eq!(face.color, f.base);
            }
            if face.part == Part::Cpu {
                if face.color == WHITE {
                    assert_eq!(face.thermal_weight(), 0);
                    enamel += 1;
                }
                if face.thermal_weight() > 0 {
                    accents += 1;
                }
            }
            if face.rotor.is_some() {
                assert_eq!(face.thermal_weight(), 0);
            }
        }
        assert!(accents > 0 && enamel > 0);
    }
}
