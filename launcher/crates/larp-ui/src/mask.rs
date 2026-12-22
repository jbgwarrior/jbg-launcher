//! Slanted shapes rasterized to coverage for the glyph atlas.

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MaskKind {
    /// Filled parallelogram with rounded corners.
    Slant,
    /// Its outline, `stroke` pixels wide.
    Ring { stroke: u32 },
    /// A striped setting sun inside the parallelogram. `cell` is the size in
    /// pixels of its blocks; larger cells look lower resolution.
    Sun { cell: u32 },
}

/// All lengths are physical pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Mask {
    pub kind: MaskKind,
    pub w: u32,
    pub h: u32,
    pub skew: u32,
    pub radius: u32,
}

const SAMPLES: u32 = 4;

impl Mask {
    /// Signed distance to the edge, negative inside, in sheared space.
    fn distance(&self, x: f32, y: f32) -> f32 {
        let (w, h) = (self.w as f32, self.h as f32);
        let skew = (self.skew as f32).min(w * 0.5);
        let x = x - skew * (1.0 - y / h);
        let (hw, hh) = ((w - skew) * 0.5, h * 0.5);
        let r = (self.radius as f32).min(hw).min(hh);
        let qx = (x - hw).abs() - hw + r;
        let qy = (y - hh).abs() - hh + r;
        qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r
    }

    fn inside(&self, x: f32, y: f32) -> bool {
        let d = self.distance(x, y);
        match self.kind {
            MaskKind::Slant => d <= 0.0,
            MaskKind::Ring { stroke } => d <= 0.0 && d > -(stroke as f32),
            MaskKind::Sun { cell } => d <= 0.0 && self.sun(x, y, cell),
        }
    }

    fn sun(&self, x: f32, y: f32, cell: u32) -> bool {
        let (w, h) = (self.w as f32, self.h as f32);
        let c = cell.max(1) as f32;
        let snap = |v: f32| ((v / c).floor() + 0.5) * c;
        let (sx, sy) = (snap(x), snap(y));
        let radius = h * 0.62;
        let (dx, dy) = (sx - (w - h * 0.78), sy - h * 0.72);
        if dx.hypot(dy) > radius {
            return false;
        }
        // Stripes thicken toward the horizon.
        let t = (dy + radius) / (2.0 * radius);
        t < 0.36 || (t * 11.0).fract() > (t - 0.30) * 0.95
    }

    pub fn coverage(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity((self.w * self.h) as usize);
        let step = 1.0 / SAMPLES as f32;
        let flat = matches!(self.kind, MaskKind::Slant);
        for y in 0..self.h {
            for x in 0..self.w {
                if flat && self.distance(x as f32 + 0.5, y as f32 + 0.5) < -2.0 {
                    out.push(255);
                    continue;
                }
                let mut hit = 0;
                for sy in 0..SAMPLES {
                    for sx in 0..SAMPLES {
                        let px = x as f32 + (sx as f32 + 0.5) * step;
                        let py = y as f32 + (sy as f32 + 0.5) * step;
                        hit += u32::from(self.inside(px, py));
                    }
                }
                out.push((hit * 255 / (SAMPLES * SAMPLES)) as u8);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mask(kind: MaskKind) -> Mask {
        Mask {
            kind,
            w: 100,
            h: 40,
            skew: 12,
            radius: 6,
        }
    }

    #[test]
    fn slant_leans_right_and_fills_the_middle() {
        let c = mask(MaskKind::Slant).coverage();
        let at = |x: usize, y: usize| c[y * 100 + x];
        assert_eq!(at(50, 20), 255);
        assert_eq!((at(2, 2), at(97, 37)), (0, 0), "cut corners");
        assert!(at(92, 4) == 255 && at(7, 35) == 255, "leaning corners");
    }

    #[test]
    fn ring_is_hollow_and_the_sun_stays_inside_the_slant() {
        let ring = mask(MaskKind::Ring { stroke: 2 }).coverage();
        assert_eq!(ring[20 * 100 + 50], 0);
        assert!(ring[50] > 200);
        let slant = mask(MaskKind::Slant).coverage();
        for cell in [1, 3, 6] {
            let sun = mask(MaskKind::Sun { cell }).coverage();
            assert!(sun.iter().any(|&v| v == 255));
            assert!(sun.iter().zip(&slant).all(|(s, f)| s <= f));
        }
    }
}
