//! Render standing combat poses on demand from the local game installation.
mod playback;
mod pose;
mod raster;
mod spine;

use std::fs;
use std::io::{BufReader, Read};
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
                .find_map(|dir| extract(&root.join(dir).join(&base).join("anim"), &base, false))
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

    pub fn monster_animation(&self, monster_id: &str) -> Option<ResolvedAsset> {
        if !is_safe_ident(monster_id) {
            return None;
        }
        let base = canonical_monster_sprite_id(monster_id);
        if base.is_empty() {
            return None;
        }
        let root = self.game_dir()?;
        let bytes = MONSTER_DIRS
            .iter()
            .find_map(|dir| extract(&root.join(dir).join(&base).join("anim"), &base, true))?;
        Some(ResolvedAsset {
            bytes,
            content_type: "application/octet-stream",
            is_original: true,
        })
    }
}

fn extract(anim: &Path, base: &str, animated: bool) -> Option<Vec<u8>> {
    let prefix = format!("{base}.sprite.combat");
    let read = |ext: &str, limit: u64| {
        let file = fs::File::open(anim.join(format!("{prefix}.{ext}"))).ok()?;
        let mut data = Vec::new();
        file.take(limit + 1).read_to_end(&mut data).ok()?;
        (data.len() <= limit as usize).then_some(data)
    };
    let atlas = String::from_utf8(read("atlas", 256 * 1024)?).ok()?;
    let regions = regions(&atlas);
    let skeleton = read("skel", 4 * 1024 * 1024)?;
    if animated {
        let rig = spine::load(&skeleton, &regions)?;
        // Only embed the matching combat texture, never an arbitrary atlas path.
        let name = format!("{prefix}.png");
        if regions.iter().any(|r| r.page != name) {
            return None;
        }
        if rig.duration() == 0. {
            return None;
        }
        let png = read("png", 16 * 1024 * 1024)?;
        // The browser decodes the texture. Only its dimensions are needed
        // here to validate packed regions and normalize texture coordinates.
        let mut decoder = png::Decoder::new(std::io::Cursor::new(&png));
        let (w, h) = decoder.read_header_info().ok()?.size();
        if !valid_page_size(w, h) {
            return None;
        }
        return playback::build(&rig, (w as usize, h as usize), &png);
    }
    let parts = spine::parse(&skeleton, &regions)?;
    // DD packs each combat skin onto one page.
    let name = parts.first()?.region.page;
    if parts.iter().any(|p| p.region.page != name) {
        return None;
    }
    let page = decode_page(&anim.join(name))?;
    let sprite = raster::render(&page, &parts)?;
    encode(&sprite)
}

struct Region<'a> {
    page: &'a str,
    name: &'a str,
    rotated: bool,
    xy: (usize, usize),
    size: (usize, usize),
}

impl Region<'_> {
    fn fits(&self, width: usize, height: usize) -> bool {
        let (w, h) = self.size;
        let (w, h) = if self.rotated { (h, w) } else { (w, h) };
        self.xy.0.checked_add(w).is_some_and(|x| x <= width)
            && self.xy.1.checked_add(h).is_some_and(|y| y <= height)
    }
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

struct Page {
    width: usize,
    height: usize,
    rgba: Vec<u8>,
}

fn valid_page_size(w: u32, h: u32) -> bool {
    w != 0 && h != 0 && w as u64 * h as u64 <= (png::Limits::default().bytes / 4) as u64
}

fn decode_page(path: &Path) -> Option<Page> {
    let mut decoder = png::Decoder::new(BufReader::new(fs::File::open(path).ok()?));
    // Expand palettes, tRNS and low bit depths, and add opaque alpha when absent.
    decoder.set_transformations(png::Transformations::ALPHA | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().ok()?;
    let (w, h) = reader.info().size();
    // Bound the output allocation separately from the decoder’s internal buffers.
    if !valid_page_size(w, h) {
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

fn encode(sprite: &Page) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, sprite.width as u32, sprite.height as u32);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().ok()?;
    writer.write_image_data(&sprite.rgba).ok()?;
    writer.finish().ok()?;
    Some(bytes)
}
