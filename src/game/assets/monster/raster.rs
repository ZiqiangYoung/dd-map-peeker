//! Rasterize textured triangles at 3x resolution. Memory use depends on the
//! thumbnail size, never on the extent of a skeleton's world coordinates.
use super::{MARGIN, MAX_BODY, Page, Region, spine::Part};

const SAMPLES: usize = 3;
const SUBPIXEL: i64 = 256;
type Point = [i64; 2];

fn edge(a: Point, b: Point, p: Point) -> i64 {
    (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])
}

struct Canvas {
    width: usize,
    height: usize,
    pixels: Vec<[u8; 4]>,
    budget: usize,
}

impl Region<'_> {
    fn fits(&self, page: &Page) -> bool {
        let (w, h) = self.size;
        let (w, h) = if self.rotated { (h, w) } else { (w, h) };
        self.xy.0.checked_add(w).is_some_and(|x| x <= page.width)
            && self.xy.1.checked_add(h).is_some_and(|y| y <= page.height)
    }

    fn sample(&self, page: &Page, u: f32, v: f32) -> [u8; 4] {
        let (w, h) = self.size;
        let x = ((u * w as f32) as usize).min(w - 1);
        let y = ((v * h as f32) as usize).min(h - 1);
        // Packed regions are rotated counterclockwise in the texture.
        let (x, y) = if self.rotated { (y, w - 1 - x) } else { (x, y) };
        page.rgba.as_chunks::<4>().0[(self.xy.1 + y) * page.width + self.xy.0 + x]
    }
}

impl Canvas {
    fn triangle(
        &mut self,
        page: &Page,
        part: &Part<'_>,
        vertices: &[Point],
        indices: [u16; 3],
    ) -> Option<()> {
        let [a, b, c] = indices.map(usize::from);
        let (p, q, r) = (*vertices.get(a)?, *vertices.get(b)?, *vertices.get(c)?);
        let area = edge(p, q, r);
        if area == 0 {
            return Some(());
        }
        let range = |a: i64, b: i64, c: i64, limit: usize| {
            let lo = a.min(b).min(c) / SUBPIXEL;
            let hi = a.max(b).max(c) / SUBPIXEL + 1;
            lo as usize..(hi as usize).min(limit)
        };
        let xs = range(p[0], q[0], r[0], self.width);
        let ys = range(p[1], q[1], r[1], self.height);
        self.budget = self.budget.checked_sub(xs.len() * ys.len())?;

        // Include shared edges in just one triangle, including mirrored meshes.
        let sign = area.signum();
        let edges = [(q, r), (r, p), (p, q)].map(|(a, b)| if sign > 0 { (a, b) } else { (b, a) });
        let inv = 1.0 / area.abs() as f32;
        for y in ys {
            'pixel: for x in xs.clone() {
                let center = [x, y].map(|v| v as i64 * SUBPIXEL + SUBPIXEL / 2);
                let mut weights = [0.; 3];
                for (i, (a, b)) in edges.iter().copied().enumerate() {
                    let d = edge(a, b, center);
                    if d < 0 || (d == 0 && a > b) {
                        continue 'pixel;
                    }
                    weights[i] = d as f32 * inv;
                }
                let interp = |i: usize| {
                    weights[0] * part.uv[a][i]
                        + weights[1] * part.uv[b][i]
                        + weights[2] * part.uv[c][i]
                };
                let src = part.region.sample(page, interp(0), interp(1));
                if src[3] == 0 {
                    continue;
                }
                let dst = &mut self.pixels[y * self.width + x];
                // Game pages are premultiplied. Keep that representation
                // through source-over compositing and the final box filter.
                let opacity = u32::from(part.color[3]);
                let alpha = (u32::from(src[3]) * opacity + 127) / 255;
                for i in 0..4 {
                    let tint = if i == 3 {
                        255
                    } else {
                        u32::from(part.color[i])
                    };
                    let value = (u32::from(src[i]) * tint * opacity + 32512) / 65025;
                    dst[i] =
                        (value + (u32::from(dst[i]) * (255 - alpha) + 127) / 255).min(255) as u8;
                }
            }
        }
        Some(())
    }

    fn finish(self) -> Option<Page> {
        let (mut left, mut top, mut right, mut bottom) = (self.width, self.height, 0, 0);
        for (i, pixel) in self.pixels.iter().enumerate() {
            if pixel[3] != 0 {
                let (x, y) = (i % self.width, i / self.width);
                left = left.min(x);
                top = top.min(y);
                right = right.max(x + 1);
                bottom = bottom.max(y + 1);
            }
        }
        if right <= left {
            return None;
        }
        let width = (right - left).div_ceil(SAMPLES) + 2 * MARGIN;
        let height = (bottom - top).div_ceil(SAMPLES) + 2 * MARGIN;
        let mut rgba = vec![0; width * height * 4];
        for (y, sy) in (top..bottom).step_by(SAMPLES).enumerate() {
            for (x, sx) in (left..right).step_by(SAMPLES).enumerate() {
                let mut sum = [0u32; 4];
                for row in sy..(sy + SAMPLES).min(bottom) {
                    for col in sx..(sx + SAMPLES).min(right) {
                        let pixel = self.pixels[row * self.width + col];
                        for c in 0..4 {
                            sum[c] += u32::from(pixel[c]);
                        }
                    }
                }
                if let Some(alpha) = std::num::NonZeroU32::new(sum[3]) {
                    let index = ((y + MARGIN) * width + x + MARGIN) * 4;
                    for c in 0..3 {
                        rgba[index + c] = ((sum[c] * 255 + alpha.get() / 2) / alpha).min(255) as u8;
                    }
                    let n = (SAMPLES * SAMPLES) as u32;
                    rgba[index + 3] = ((alpha.get() + n / 2) / n) as u8;
                }
            }
        }
        Some(Page {
            width,
            height,
            rgba,
        })
    }
}

pub(super) fn render(page: &Page, parts: &[Part<'_>]) -> Option<Page> {
    let mut min = [f32::INFINITY; 2];
    let mut max = [f32::NEG_INFINITY; 2];
    for part in parts {
        if !part.region.fits(page) {
            return None;
        }
        for p in &part.positions {
            for i in 0..2 {
                if !p[i].is_finite() {
                    return None;
                }
                min[i] = min[i].min(p[i]);
                max[i] = max[i].max(p[i]);
            }
        }
    }
    let w = max[0] - min[0];
    let h = max[1] - min[1];
    if !w.is_finite() || !h.is_finite() || w <= 0. || h <= 0. {
        return None;
    }
    let scale = SAMPLES as f32 * (MAX_BODY as f32 / w.max(h)).min(1.);
    let dim = |size: f32| ((size * scale).ceil() as usize).min(MAX_BODY * SAMPLES);
    let (width, height) = (dim(w), dim(h));
    let mut canvas = Canvas {
        width,
        height,
        pixels: vec![[0; 4]; width * height],
        // Bound work even for malformed, heavily overlapping triangles.
        budget: 64 * (MAX_BODY * SAMPLES).pow(2),
    };
    for part in parts {
        // Convert from Spine's Y-up space and mirror the enemy to face left.
        let vertices: Vec<_> = part
            .positions
            .iter()
            .map(|p| [0, 1].map(|i| ((max[i] - p[i]) * scale * SUBPIXEL as f32).round() as i64))
            .collect();
        for &indices in &part.triangles {
            canvas.triangle(page, part, &vertices, indices)?;
        }
    }
    canvas.finish()
}
