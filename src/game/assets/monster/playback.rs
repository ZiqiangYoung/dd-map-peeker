//! Compact GPU buffers for one loop. Indices and UVs never change. Sample
//! positions and tints after applying IK and deformation, so the browser
//! doesn't need its own Spine runtime or a bitmap for every frame.
use super::spine::Rig;

pub(super) fn build(rig: &Rig<'_>, (width, height): (usize, usize), png: &[u8]) -> Option<Vec<u8>> {
    let duration = rig.duration();
    if !(0.01..=60.).contains(&duration) {
        return None;
    }
    let setup = rig.sample(0.)?;
    let vertices: usize = setup.iter().map(|p| p.uv.len()).sum();
    let indices: usize = setup.iter().map(|p| p.triangles.len() * 3).sum();
    if vertices == 0 || vertices > u16::MAX as usize || indices == 0 {
        return None;
    }
    // Limit temporary allocations on large or modded rigs.
    let steps = ((duration * 24.).ceil() as usize)
        .clamp(2, 240)
        .min(1_500_000 / vertices);
    let mut frames = Vec::with_capacity(steps * vertices);
    let mut min = [f32::INFINITY; 2];
    let mut max = [f32::NEG_INFINITY; 2];
    for i in 0..steps {
        let parts = rig.sample(duration * i as f32 / steps as f32)?;
        for part in parts {
            for pos in part.positions {
                for axis in 0..2 {
                    if !pos[axis].is_finite() {
                        return None;
                    }
                    // Hidden forms and offscreen effects must not shrink the sprite.
                    if part.color[3] > 0 {
                        min[axis] = min[axis].min(pos[axis]);
                        max[axis] = max[axis].max(pos[axis]);
                    }
                }
                frames.push((pos, part.color));
            }
        }
    }
    let [w, h] = [0, 1].map(|i| max[i] - min[i]);
    if !w.is_finite() || !h.is_finite() || w <= 0. || h <= 0. {
        return None;
    }

    // DDM1 layout, little-endian. Header, u16 indices, normalized u16 UVs,
    // interleaved frame data (i16 XY, u8 RGBA), then the combat PNG.
    let mut out =
        Vec::with_capacity(28 + indices * 2 + vertices * 4 + frames.len() * 8 + png.len());
    out.extend(b"DDM1");
    for value in [vertices, indices, steps] {
        out.extend((value as u32).to_le_bytes());
    }
    for value in [duration, w, h] {
        out.extend(value.to_le_bytes());
    }

    let mut base = 0;
    for part in &setup {
        for &index in part.triangles.as_flattened() {
            if index as usize >= part.uv.len() {
                return None;
            }
            out.extend((base + index).to_le_bytes());
        }
        base += part.uv.len() as u16;
    }
    for part in &setup {
        let region = part.region;
        if !region.fits(width, height) {
            return None;
        }
        let (x, y) = region.xy;
        let (w, h) = region.size;
        for &[u, v] in &part.uv {
            let u = u.clamp(0., 1.) * w as f32;
            let v = v.clamp(0., 1.) * h as f32;
            let (u, v) = if region.rotated {
                (v, w as f32 - u)
            } else {
                (u, v)
            };
            let uv = [
                (x as f32 + u) / width as f32,
                (y as f32 + v) / height as f32,
            ];
            for value in uv {
                out.extend(((value * 65535.).round() as u16).to_le_bytes());
            }
        }
    }
    // One fixed viewport across the whole cycle prevents bobbing or zoom
    // from per-frame cropping. Mirror X so the enemies face the adventurers.
    for ([x, y], color) in frames {
        let xy = [1. - 2. * ((x - min[0]) / w), 2. * ((y - min[1]) / h) - 1.];
        for value in xy {
            out.extend(((value * 32767.).round() as i16).to_le_bytes());
        }
        out.extend(color);
    }
    out.extend(png);
    Some(out)
}
