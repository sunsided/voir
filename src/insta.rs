//! Insta360 One dual-fisheye calibration. Keep the original lens pixels intact.
use eframe::egui::{Pos2, Vec2, pos2, vec2};

#[derive(Clone, Copy, Debug)]
pub struct DualFisheye {
    pub centers: [Pos2; 2],
    pub radii: [Vec2; 2],
}

impl DualFisheye {
    pub fn read(data: &[u8], w: u32, h: u32) -> Option<Self> {
        // The two circles are side-by-side in INSP and stacked in One X DNGs.
        let side = w.min(h);
        if side == 0 || w.max(h) != side.checked_mul(2)? {
            return None;
        }
        let size = vec2(w as f32, h as f32);
        let centers = if w > h {
            [pos2(0.25, 0.5), pos2(0.75, 0.5)]
        } else {
            [pos2(0.5, 0.25), pos2(0.5, 0.75)]
        };
        let fallback = Self {
            centers,
            radii: [Vec2::splat(side as f32 * 0.454) / size; 2],
        };
        // Version 2 offset strings contain two sets of six lens parameters,
        // followed by the dimensions for which the calibration was measured.
        let tail = &data[data.len().saturating_sub(64 * 1024)..];
        let calibrated = tail
            .split(|b| !matches!(b, b'0'..=b'9' | b'.' | b'-' | b'_'))
            .find_map(|field| {
                let text = std::str::from_utf8(field.strip_prefix(b"2_")?).ok()?;
                let mut values = text.split('_');
                let mut lenses = fallback;
                for i in 0..2 {
                    let radius = values.next()?.parse::<f32>().ok()?;
                    let x = values.next()?.parse::<f32>().ok()?;
                    let y = values.next()?.parse::<f32>().ok()?;
                    let center = pos2(x / w as f32, y / h as f32);
                    if !(0.42..=0.52).contains(&(radius / side as f32))
                        || !(0.0..0.04).contains(&center.distance(centers[i]))
                    {
                        return None;
                    }
                    lenses.centers[i] = center;
                    // The shared 90° horizon lies inside the calibrated circle.
                    lenses.radii[i] = Vec2::splat(radius * 0.93) / size;
                    for _ in 0..3 {
                        values.next()?;
                    }
                }
                (values.next()?.parse::<u32>().ok()? == w
                    && values.next()?.parse::<u32>().ok()? == h)
                    .then_some(lenses)
            });
        Some(calibrated.unwrap_or(fallback))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calibration_must_match_the_photo_and_both_lenses() {
        let data = b"\xff2_49_49_51_0_0_0_48_151_49_0_0_180_200_100_123\x00";
        let lenses = DualFisheye::read(data, 200, 100).unwrap();
        assert_eq!(lenses.centers, [pos2(0.245, 0.51), pos2(0.755, 0.49)]);
        assert!((lenses.radii[0].x * 200. - 49. * 0.93).abs() < 0.001);

        for invalid in [
            &b"2_49_49_51_0_0_0_48_151_49_0_0_180_201_100_"[..],
            &b"2_49_49_51_0_0_0_48_10_49_0_0_180_200_100_"[..],
            &b"2_49_49_51_0_0_0"[..],
        ] {
            let lenses = DualFisheye::read(invalid, 200, 100).unwrap();
            assert_eq!(lenses.centers, [pos2(0.25, 0.5), pos2(0.75, 0.5)]);
        }
        let stacked = DualFisheye::read(data, 100, 200).unwrap();
        assert_eq!(stacked.centers, [pos2(0.5, 0.25), pos2(0.5, 0.75)]);
        assert!(DualFisheye::read(data, 200, 150).is_none());
    }
}
