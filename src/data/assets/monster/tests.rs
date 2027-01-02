use super::*;
use std::io::Cursor;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

struct Fixture {
    root: PathBuf,
    anim: PathBuf,
    base: &'static str,
    store: AssetStore,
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
        let store = AssetStore::new(Some(root.clone()));
        Self {
            root,
            anim,
            base,
            store,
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

    fn skel(&self, bytes: &[u8]) {
        fs::write(
            self.anim.join(format!("{}.sprite.combat.skel", self.base)),
            bytes,
        )
        .unwrap();
    }

    fn single(&self, x: usize, y: usize, w: usize, h: usize, rotated: bool) {
        self.atlas("combat", &block("body", x, y, w, h, rotated));
        let mut skel = skeleton(&["body"]);
        region(&mut skel, 0, "body", 0., w as f32, h as f32);
        self.skel(&skel);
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
        let asset = self.store.monster_sprite(self.base).unwrap();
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

fn string(out: &mut Vec<u8>, value: &str) {
    assert!(value.len() < 127);
    out.push(value.len() as u8 + 1);
    out.extend(value.as_bytes());
}

fn floats(out: &mut Vec<u8>, values: &[f32]) {
    out.extend(values.iter().flat_map(|value| value.to_be_bytes()));
}

fn skeleton(keys: &[&str]) -> Vec<u8> {
    let mut out = vec![0];
    string(&mut out, "2.1.27");
    floats(&mut out, &[0.; 2]);
    out.extend([0, 2]);
    for (name, parent, x) in [("root", 0, 0.), ("child", 1, 4.)] {
        string(&mut out, name);
        out.push(parent);
        floats(&mut out, &[x, 0., 1., 1., 0., 1.]);
        out.extend([0, 0, 1, 1]);
    }
    out.extend([0, keys.len() as u8]);
    for key in keys {
        string(&mut out, key);
        out.push(0);
        out.extend([255; 4]);
        string(&mut out, key);
        out.push(0);
    }
    out.push(keys.len() as u8);
    out
}

fn region(out: &mut Vec<u8>, index: u8, key: &str, x: f32, w: f32, h: f32) {
    out.extend([index, 1]);
    string(out, key);
    out.extend([0, 0, 0]);
    floats(out, &[x, 0., 1., 1., 0., w, h]);
    out.extend([255; 4]);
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
        f.single(2, 1, 3, 2, rotated);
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
fn combat_uses_slot_order_and_premultiplied_alpha_without_ground_shadow() {
    let f = Fixture::new(MONSTER_DIRS[1], "esquire");
    f.page(3, &[[0, 0, 200, 255], [100, 0, 0, 128], color(99)]);
    f.atlas("attack_feed", &block("attack_feed", 2, 0, 1, 1, false));
    f.atlas(
        "combat",
        &(block("body", 0, 0, 1, 1, false)
            + &block("arm", 1, 0, 1, 1, false)
            + &block("shadow", 2, 0, 1, 1, false)),
    );
    let mut bytes = skeleton(&["shadow", "body", "arm"]);
    region(&mut bytes, 2, "arm", 1., 1., 1.);
    region(&mut bytes, 1, "body", 0., 3., 1.);
    region(&mut bytes, 0, "shadow", 0., 100., 100.);
    f.skel(&bytes);
    let sprite = f.sprite();
    assert_eq!((sprite.width, sprite.height), (7, 5));
    assert_eq!(sprite.pixel(2, 2), [100, 0, 100, 255]);
    assert_eq!(sprite.pixel(3, 2), [0, 0, 200, 255]);
}

#[test]
fn malformed_skeletons_and_attack_only_fall_back_without_caching() {
    let f = Fixture::new("monsters", "ghoul");
    f.page(1, &[color(1)]);
    f.atlas("attack_bite", &block("attack_bite", 0, 0, 1, 1, false));
    assert!(!f.store.monster_sprite("ghoul").unwrap().is_original);
    f.atlas("combat", &block("body", 0, 0, 1, 1, false));
    let mut bytes = skeleton(&["body"]);
    region(&mut bytes, 0, "body", 0., 1., 1.);
    bytes[2] = b'4';
    f.skel(&bytes);
    assert!(!f.store.monster_sprite("ghoul").unwrap().is_original);
    assert!(f.store.sprite_cache.read().unwrap().is_empty());
}

#[test]
fn rejects_traversal_before_falling_back_without_an_install() {
    let store = AssetStore::new(None);
    for bad in ["", "../ghoul_B", "a/b", r"a\b", "bad%20id", &"a".repeat(65)] {
        assert!(store.monster_sprite(bad).is_none());
        assert!(store.monster_idle_clip(bad).is_none());
    }
    let asset = store.monster_sprite("ghoul_B").unwrap();
    assert!(!asset.is_original);
    assert_eq!(asset.content_type, "image/svg+xml; charset=utf-8");
}

fn moving_body(curve: u8) -> Vec<u8> {
    let mut bytes = skeleton(&["body"]);
    region(&mut bytes, 0, "body", 0., 2., 1.);
    bytes.extend([0, 0, 1]);
    string(&mut bytes, "combat");
    bytes.extend([1, 0, 1, 4, 2]);
    floats(&mut bytes, &[0.]);
    bytes.extend([255; 4]);
    bytes.push(0);
    floats(&mut bytes, &[1.]);
    bytes.extend([255, 255, 255, 0]);
    bytes.extend([1, 0, 1, 2, 2]);
    floats(&mut bytes, &[0., 0., 0.]);
    bytes.push(curve);
    if curve == 2 {
        floats(&mut bytes, &[1. / 3., 0., 2. / 3., 0.]);
    }
    floats(&mut bytes, &[1., 8., 0.]);
    bytes.extend([0; 4]);
    bytes
}

#[test]
fn animated_asset_has_shared_topology_fixed_viewport_and_memory_cache() {
    let f = Fixture::new("monsters", "ghoul");
    f.page(2, &[color(1), color(2)]);
    f.skel(&moving_body(0));
    f.atlas("combat", &block("body", 0, 0, 2, 1, false));
    assert!(f.store.monster_idle_clip("ghoul").is_none());

    let name = "ghoul.sprite.combat.png";
    fs::rename(f.anim.join("page.png"), f.anim.join(name)).unwrap();
    fs::write(
        f.anim.join("ghoul.sprite.combat.atlas"),
        format!("{name}\n{}", block("body", 0, 0, 2, 1, false)),
    )
    .unwrap();

    let clip = f.store.monster_idle_clip("ghoul_B").unwrap();
    assert_eq!(clip.content_type, "application/octet-stream");
    assert_eq!(&clip.bytes[..4], b"DDM1");
    assert_eq!(f.store.clip_cache.read().unwrap().len(), 1);

    // Subsequent tiered requests hit the in-memory DDM1 cache even if disk file disappears.
    fs::remove_file(f.anim.join(name)).unwrap();
    assert_eq!(
        f.store.monster_idle_clip("ghoul_A").unwrap().bytes,
        clip.bytes
    );
}
