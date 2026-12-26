//! Static combat poses from the game's Spine texture atlases.
use std::cmp::Reverse;
use std::fs;
use std::io::BufReader;
use std::path::Path;

use super::{AssetResolver, ResolvedAsset, is_safe_ident};
use crate::game::mash::{MONSTER_DIRS, canonical_monster_sprite_id};

#[cfg(test)]
mod tests;

const FALLBACK: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="96" height="96" viewBox="0 0 96 96">
  <path fill="#72190f" d="M6 70 22 39 14 9 45 26 84 5 75 48 91 84 52 72 29 90 31 67Z"/>
  <path fill="#191311" stroke="#070605" stroke-width="5" d="M12 81 29 54 25 31 49 19 69 31 84 80 61 70 55 86 36 72Z"/>
  <path fill="#cfb784" d="M21 43 34 29 56 33 60 48 50 57 46 70 41 64 36 72 32 63 27 68 26 57 17 54Z"/>
  <path fill="#130b08" d="M20 42 29 47 22 52 18 49ZM33 47 54 40 46 53 37 54ZM28 57 31 52 34 59Z"/>
  <path fill="#f3431f" d="m37 48 11-4-7 7Z"/>
</svg>"##;

impl AssetResolver {
    /// Resolve a tiered mash ID or a base monster ID to the same left-facing pose.
    pub fn monster_sprite(&self, monster_id: &str) -> Option<ResolvedAsset> {
        if !is_safe_ident(monster_id) {
            return None;
        }
        let base = canonical_monster_sprite_id(monster_id);
        if base.is_empty() {
            return None;
        }
        if let Ok(cache) = self.monster_cache.read()
            && let Some(asset) = cache.get(&base)
        {
            return Some(asset.clone());
        }

        // Only cache successful extractions. Arbitrary unknown IDs should not grow the cache.
        let bytes = self.game_dir().and_then(|root| {
            MONSTER_DIRS
                .iter()
                .find_map(|dir| extract_pose(&root.join(dir).join(&base).join("anim"), &base))
        });
        let Some(bytes) = bytes else {
            return Some(ResolvedAsset {
                bytes: FALLBACK.as_bytes().to_vec(),
                content_type: "image/svg+xml; charset=utf-8",
                is_original: false,
            });
        };
        let asset = ResolvedAsset {
            bytes,
            content_type: "image/png",
            is_original: true,
        };
        if let Ok(mut cache) = self.monster_cache.write() {
            cache.insert(base, asset.clone());
        }
        Some(asset)
    }
}

fn extract_pose(anim: &Path, base: &str) -> Option<Vec<u8>> {
    let prefix = format!("{base}.sprite.");
    let mut attacks: Vec<_> = fs::read_dir(anim)
        .ok()?
        .flatten()
        .filter_map(|entry| {
            let file = entry.file_name();
            let action = file
                .to_str()?
                .strip_prefix(&prefix)?
                .strip_suffix(".atlas")?;
            action.starts_with("attack").then(|| action.to_owned())
        })
        .collect();
    attacks.sort_unstable();

    attacks
        .iter()
        .map(String::as_str)
        .chain(["defend"])
        .find_map(|action| {
            let atlas = fs::read_to_string(anim.join(format!("{prefix}{action}.atlas"))).ok()?;
            let region = select_region(&atlas, action)?;
            let page = decode_page(&anim.join(region.page))?;
            render(&page, &region)
        })
}

struct Region<'a> {
    page: &'a str,
    name: &'a str,
    rotated: bool,
    xy: (usize, usize),
    size: (usize, usize),
}

fn pair(value: &str) -> Option<(usize, usize)> {
    let (x, y) = value.split_once(',')?;
    Some((x.trim().parse().ok()?, y.trim().parse().ok()?))
}

fn regions(atlas: &str) -> Vec<Region<'_>> {
    let mut regions = Vec::new();
    let mut page = None;
    let mut lines = atlas
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .peekable();
    while let Some(name) = lines.next() {
        if name.ends_with(".png") {
            // Page names must be local filenames, even for modded atlases.
            page = (!name.contains(['/', '\\', ':'])).then_some(name);
            continue;
        }
        if name.contains(':') {
            continue; // page metadata
        }
        let mut rotated = Some(false);
        let (mut xy, mut size) = (None, None);
        while let Some(line) = lines.next_if(|line| line.contains(':')) {
            let (key, value) = line.split_once(':').unwrap();
            match key.trim() {
                "rotate" => rotated = value.trim().parse().ok(),
                "xy" => xy = pair(value),
                "size" => size = pair(value),
                _ => {}
            }
        }
        if let (Some(page), Some(rotated), Some(xy), Some(size)) = (page, rotated, xy, size)
            && size.0 > 0
            && size.1 > 0
        {
            regions.push(Region {
                page,
                name,
                rotated,
                xy,
                size,
            });
        }
    }
    regions
}

fn select_region<'a>(atlas: &'a str, action: &str) -> Option<Region<'a>> {
    let regions = regions(atlas).into_iter();
    if action == "defend" {
        return regions
            .filter(|r| r.name != "shadow")
            .min_by_key(|r| match r.name {
                "defend" => (0, Reverse(0)),
                "defend_human" | "defend_land" => (1, Reverse(0)),
                name if name.starts_with("defend") => (2, Reverse(0)),
                // Unnamed poses such as pyre_empty use the largest remaining region.
                _ => (3, Reverse(r.size.0.saturating_mul(r.size.1))),
            });
    }

    // A multipart attack with no standalone pose must fall through to the next atlas.
    regions
        .filter(|r| r.name == action || r.name.starts_with("attack_"))
        .filter(|r| {
            !r.name.split('_').any(|part| {
                matches!(
                    part.trim_end_matches(|c: char| c.is_ascii_digit()),
                    "shadow" | "fx" | "vfx" | "effect" | "effects" | "wing" | "wings"
                )
            })
        })
        .min_by_key(|r| r.name != action)
}

struct Page {
    width: usize,
    height: usize,
    rgba: Vec<u8>,
}

fn decode_page(path: &Path) -> Option<Page> {
    let mut decoder = png::Decoder::new(BufReader::new(fs::File::open(path).ok()?));
    // Expand palettes, tRNS and low bit depths, and add opaque alpha when absent.
    decoder.set_transformations(png::Transformations::ALPHA | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().ok()?;
    let (w, h) = reader.info().size();
    // Bound the output allocation separately from the decoder’s internal buffers.
    if w as u64 * h as u64 > (png::Limits::default().bytes / 4) as u64 {
        return None;
    }
    let mut buf = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buf).ok()?;
    let rgba = match info.color_type {
        png::ColorType::Rgba => buf,
        png::ColorType::GrayscaleAlpha => buf
            .as_chunks::<2>()
            .0
            .iter()
            .flat_map(|&[gray, alpha]| [gray, gray, gray, alpha])
            .collect(),
        _ => return None,
    };
    Some(Page {
        width: info.width as usize,
        height: info.height as usize,
        rgba,
    })
}

const MARGIN: usize = 2;
const MAX_BODY: usize = 220 - 2 * MARGIN;

fn render(page: &Page, region: &Region<'_>) -> Option<Vec<u8>> {
    let (x, y) = region.xy;
    let (w, h) = region.size;
    let (sw, sh) = if region.rotated { (h, w) } else { (w, h) };
    if x.checked_add(sw)? > page.width || y.checked_add(sh)? > page.height {
        return None;
    }

    // Find the visible rectangle within the selected body only, in packed coordinates.
    let pixels = page.rgba.as_chunks::<4>().0;
    let (mut left, mut top, mut right, mut bottom) = (x + sw, y + sh, x, y);
    for sy in y..y + sh {
        for sx in x..x + sw {
            if pixels[sy * page.width + sx][3] != 0 {
                left = left.min(sx);
                top = top.min(sy);
                right = right.max(sx + 1);
                bottom = bottom.max(sy + 1);
            }
        }
    }
    if right <= left {
        return None;
    }

    // Resize in packed coordinates so we never need a second full-size bitmap.
    let (bw, bh) = (right - left, bottom - top);
    let scale = (MAX_BODY as f64 / bw.max(bh) as f64).min(1.0);
    let scaled = |n| ((n as f64 * scale).round() as usize).max(1);
    let (sw, sh) = (scaled(bw), scaled(bh));
    let (w, h) = if region.rotated { (sh, sw) } else { (sw, sh) };
    let (width, height) = (w + 2 * MARGIN, h + 2 * MARGIN);
    let mut out = vec![[0u8; 4]; width * height];
    let x_edge = |i: usize| left as f64 + (i * bw) as f64 / sw as f64;
    let y_edge = |i: usize| top as f64 + (i * bh) as f64 / sh as f64;
    for sy in 0..sh {
        for sx in 0..sw {
            // Spine stores rotated regions counterclockwise. Undo that, then face left.
            let (dx, dy) = if region.rotated {
                (sh - 1 - sy, sx)
            } else {
                (sx, sy)
            };
            let dx = w - 1 - dx;
            out[(dy + MARGIN) * width + dx + MARGIN] =
                page.average(x_edge(sx), y_edge(sy), x_edge(sx + 1), y_edge(sy + 1));
        }
    }

    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, width as u32, height as u32);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().ok()?;
    writer.write_image_data(out.as_flattened()).ok()?;
    writer.finish().ok()?;
    Some(bytes)
}

impl Page {
    /// Area filter in premultiplied alpha so transparent texels cannot tint the edges.
    fn average(&self, x0: f64, y0: f64, x1: f64, y1: f64) -> [u8; 4] {
        let pixels = self.rgba.as_chunks::<4>().0;
        let mut rgb = [0.0; 3];
        let mut alpha = 0.0;
        for y in y0 as usize..y1.ceil() as usize {
            let dy = y1.min((y + 1) as f64) - y0.max(y as f64);
            for x in x0 as usize..x1.ceil() as usize {
                let pixel = pixels[y * self.width + x];
                let dx = x1.min((x + 1) as f64) - x0.max(x as f64);
                let weight = pixel[3] as f64 * dx * dy;
                alpha += weight;
                for c in 0..3 {
                    rgb[c] += pixel[c] as f64 * weight;
                }
            }
        }
        if alpha == 0.0 {
            return [0; 4];
        }
        let [r, g, b] = rgb.map(|v| (v / alpha).round() as u8);
        let a = (alpha / ((x1 - x0) * (y1 - y0))).round() as u8;
        [r, g, b, a]
    }
}
