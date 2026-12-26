use super::*;
use std::io::Cursor;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

struct Fixture {
    root: PathBuf,
    anim: PathBuf,
    base: &'static str,
    resolver: AssetResolver,
}

impl Fixture {
    fn new(dir: &str, base: &'static str) -> Self {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("dd-sprite-{}-{nonce}", std::process::id()));
        let anim = root.join(dir).join(base).join("anim");
        fs::create_dir_all(&anim).unwrap();
        let resolver = AssetResolver {
            game_dir: Some(root.clone()),
            monster_cache: Default::default(),
        };
        Self {
            root,
            anim,
            base,
            resolver,
        }
    }

    fn atlas(&self, action: &str, blocks: &str) {
        let path = self
            .anim
            .join(format!("{}.sprite.{action}.atlas", self.base));
        fs::write(
            path,
            format!("\npage.png\nformat: RGBA8888\nfilter: Linear,Linear\n{blocks}"),
        )
        .unwrap();
    }

    fn page(&self, width: u32, pixels: &[[u8; 4]]) {
        let file = fs::File::create(self.anim.join("page.png")).unwrap();
        let mut encoder = png::Encoder::new(file, width, pixels.len() as u32 / width);
        encoder.set_color(png::ColorType::Rgba);
        encoder
            .write_header()
            .unwrap()
            .write_image_data(pixels.as_flattened())
            .unwrap();
    }

    fn sprite(&self) -> Page {
        let asset = self.resolver.monster_sprite(self.base).unwrap();
        assert!(asset.is_original, "{}", self.base);
        assert_eq!(asset.content_type, "image/png");
        let mut reader = png::Decoder::new(Cursor::new(asset.bytes))
            .read_info()
            .unwrap();
        let mut rgba = vec![0; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut rgba).unwrap();
        assert_eq!(info.color_type, png::ColorType::Rgba);
        assert_eq!(info.bit_depth, png::BitDepth::Eight);
        Page {
            width: info.width as usize,
            height: info.height as usize,
            rgba,
        }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.root).unwrap();
    }
}

fn block(name: &str, x: usize, y: usize, w: usize, h: usize, rotated: bool) -> String {
    format!("{name}\n  rotate: {rotated}\n  xy: {x}, {y}\n  size: {w}, {h}\n  index: -1\n")
}

fn color(n: u8) -> [u8; 4] {
    [n, 10, 30, 255]
}

impl Page {
    fn pixel(&self, x: usize, y: usize) -> [u8; 4] {
        self.rgba.as_chunks::<4>().0[y * self.width + x]
    }
}

#[test]
fn crops_offset_region_and_faces_left_with_or_without_spine_rotation() {
    for (rotated, expected) in [
        (false, [[3, 2, 1], [6, 5, 4]]),
        (true, [[1, 3, 5], [2, 4, 6]]),
    ] {
        let f = Fixture::new("monsters", "ghoul");
        let mut page = [color(99); 6 * 5];
        let stride = if rotated { 2 } else { 3 };
        for i in 0..6 {
            page[(1 + i / stride) * 6 + 2 + i % stride] = color(i as u8 + 1);
        }
        f.page(6, &page);
        f.atlas("defend", &block("defend", 2, 1, 3, 2, rotated));
        let sprite = f.sprite();
        assert_eq!((sprite.width, sprite.height), (7, 6));
        for y in 0..6 {
            for x in 0..7 {
                let want = if (2..5).contains(&x) && (2..4).contains(&y) {
                    color(expected[y - 2][x - 2])
                } else {
                    [0; 4]
                };
                assert_eq!(sprite.pixel(x, y), want, "rotate={rotated} at ({x},{y})");
            }
        }
    }
}

#[test]
fn chooses_first_unified_attack_then_prefers_exact_action_name() {
    let f = Fixture::new("monsters", "ghoul");
    f.page(3, &[color(1), color(2), color(3)]);
    f.atlas("defend", &block("defend", 0, 0, 1, 1, false));
    f.atlas("attack_smash", &block("attack_smash", 1, 0, 1, 1, false));
    f.atlas(
        "attack_claw",
        &(block("attack_other", 1, 0, 1, 1, false) + &block("attack_claw", 2, 0, 1, 1, false)),
    );
    f.atlas(
        "attack_bite",
        &(block("body", 0, 0, 1, 1, false) + &block("attack_bite_fx", 1, 0, 1, 1, false)),
    );
    assert_eq!(f.sprite().pixel(2, 2), color(3));
}

#[test]
fn multipart_attack_uses_defend_without_shadow_or_effects() {
    let f = Fixture::new("monsters", "collector_battle");
    f.page(3, &[color(1), color(2), color(3)]);
    f.atlas(
        "attack_melee",
        &(block("body", 0, 0, 1, 1, false)
            + &block("eye_glow", 0, 0, 1, 1, false)
            + &block("attack_shadow", 0, 0, 1, 1, false)),
    );
    f.atlas(
        "defend",
        &(block("shadow", 0, 0, 2, 1, false) + &block("defend", 2, 0, 1, 1, false)),
    );
    assert_eq!(f.sprite().pixel(2, 2), color(3));
}

#[test]
fn selects_largest_non_shadow_defend_region() {
    let f = Fixture::new(MONSTER_DIRS[1], "pyre_empty");
    f.page(
        6,
        &[color(1), color(2), color(2), color(3), color(3), color(3)],
    );
    f.atlas(
        "defend",
        &(block("spark", 0, 0, 1, 1, false)
            + &block("pyre", 1, 0, 2, 1, false)
            + &block("shadow", 3, 0, 3, 1, false)),
    );
    let sprite = f.sprite();
    assert_eq!((sprite.width, sprite.height), (6, 5));
    assert_eq!(sprite.pixel(2, 2), color(2));
}

#[test]
fn alternate_attack_and_defend_names_respect_pose_priority() {
    for (action, names, expected) in [
        (
            "attack_feed",
            &["attack_feed_fx", "attack_feed_body"][..],
            "attack_feed_body",
        ),
        ("defend", &["defend_human", "defend"], "defend"),
        ("defend", &["defend_beast", "defend_human"], "defend_human"),
        (
            "defend",
            &["defend_submerged", "defend_land"],
            "defend_land",
        ),
        ("defend", &["spark", "defend_beast"], "defend_beast"),
    ] {
        let atlas = format!(
            "page.png\n{}{}",
            block(names[0], 0, 0, 2, 2, false),
            block(names[1], 0, 0, 1, 1, false)
        );
        assert_eq!(select_region(&atlas, action).unwrap().name, expected);
    }
}

#[test]
fn trims_then_downscales_with_transparent_margin_and_alpha_weighted_color() {
    let f = Fixture::new(MONSTER_DIRS[2], "snake_big_adder");
    let mut pixels = vec![[0; 4]; 450 * 120];
    for y in 5..113 {
        for x in 8..440 {
            pixels[y * 450 + x] = if x % 2 == 0 { color(20) } else { color(40) };
        }
    }
    pixels[5 * 450 + 8] = [0, 255, 0, 0];
    f.page(450, &pixels);
    f.atlas("defend", &block("defend", 0, 0, 450, 120, false));
    let sprite = f.sprite();
    assert_eq!((sprite.width, sprite.height), (220, 58));
    assert_eq!(sprite.pixel(217, 2), [33, 10, 30, 191]);
    assert_eq!(sprite.pixel(2, 55), color(30));
    assert_eq!(sprite.pixel(1, 55), [0; 4]);
    assert_eq!(sprite.pixel(2, 56), [0; 4]);
}

#[test]
fn canonical_cache_is_shared_by_clones_after_source_disappears() {
    let f = Fixture::new(MONSTER_DIRS[3], "thing");
    f.page(1, &[color(77)]);
    f.atlas("defend", &block("defend", 0, 0, 1, 1, false));
    let other = f.resolver.clone();
    let asset = f.resolver.monster_sprite("thing_C").unwrap();
    assert!(asset.is_original);
    fs::remove_file(f.anim.join("page.png")).unwrap();
    for id in ["thing", "thing_B"] {
        assert_eq!(other.monster_sprite(id).unwrap().bytes, asset.bytes);
    }
    assert_eq!(other.monster_cache.read().unwrap().len(), 1);
}

#[test]
fn rejects_traversal_before_falling_back_without_an_install() {
    let resolver = AssetResolver {
        game_dir: None,
        monster_cache: Default::default(),
    };
    for bad in ["", "../ghoul_B", "a/b", r"a\b", "bad%20id", &"a".repeat(65)] {
        assert!(resolver.monster_sprite(bad).is_none());
    }
    let asset = resolver.monster_sprite("ghoul_B").unwrap();
    assert!(!asset.is_original);
    assert_eq!(asset.content_type, "image/svg+xml; charset=utf-8");
    assert!(asset.bytes.starts_with(b"<svg"));
}

#[test]
fn broken_pages_and_empty_or_out_of_bounds_regions_fall_back_safely() {
    let f = Fixture::new("monsters", "ghoul");
    f.atlas("defend", &block("defend", 0, 0, 1, 1, false));
    fs::write(f.anim.join("page.png"), b"broken").unwrap();
    assert!(!f.resolver.monster_sprite("ghoul").unwrap().is_original);
    f.page(1, &[[0; 4]]);
    assert!(!f.resolver.monster_sprite("ghoul").unwrap().is_original);
    f.page(1, &[color(7)]);
    f.atlas("defend", &block("defend", usize::MAX, 0, 1, 1, true));
    assert!(!f.resolver.monster_sprite("ghoul").unwrap().is_original);
    let atlas = format!("../page.png\n{}", block("defend", 0, 0, 1, 1, false));
    assert!(select_region(&atlas, "defend").is_none());
}

#[test]
fn expands_rgb_grayscale_and_palette_transparency_to_rgba() {
    use png::ColorType::*;
    let f = Fixture::new("monsters", "ghoul");
    f.atlas("defend", &block("defend", 0, 0, 1, 1, false));
    for (color_type, input, expected) in [
        (Rgb, &[1, 2, 3][..], [1, 2, 3, 255]),
        (Grayscale, &[4], [4, 4, 4, 255]),
        (GrayscaleAlpha, &[5, 6], [5, 5, 5, 6]),
        (Indexed, &[0], [7, 8, 9, 10]),
    ] {
        let file = fs::File::create(f.anim.join("page.png")).unwrap();
        let mut encoder = png::Encoder::new(file, 1, 1);
        encoder.set_color(color_type);
        if color_type == Indexed {
            encoder.set_palette(vec![7, 8, 9]);
            encoder.set_trns(vec![10]);
        }
        encoder
            .write_header()
            .unwrap()
            .write_image_data(input)
            .unwrap();
        assert_eq!(f.sprite().pixel(2, 2), expected);
        f.resolver.monster_cache.write().unwrap().clear();
    }
}
