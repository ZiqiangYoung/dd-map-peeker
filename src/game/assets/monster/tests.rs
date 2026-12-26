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

// Build tiny 2.1 exports in memory. No installed game or extracted art needed.
fn string(out: &mut Vec<u8>, value: &str) {
    assert!(value.len() < 127);
    out.push(value.len() as u8 + 1);
    out.extend(value.as_bytes());
}

fn floats(out: &mut Vec<u8>, values: &[f32]) {
    out.extend(values.iter().flat_map(|value| value.to_be_bytes()));
}

fn skeleton(keys: &[&str]) -> Vec<u8> {
    let mut out = vec![0]; // null hash
    string(&mut out, "2.1.27");
    floats(&mut out, &[0.; 2]);
    out.extend([0, 2]); // no editor data, two bones
    for (name, parent, x) in [("root", 0, 0.), ("child", 1, 4.)] {
        string(&mut out, name);
        out.push(parent);
        floats(&mut out, &[x, 0., 1., 1., 0., 1.]);
        out.extend([0, 0, 1, 1]);
    }
    out.extend([0, keys.len() as u8]); // no IK, slot count
    for key in keys {
        string(&mut out, key);
        out.push(0);
        out.extend([255; 4]);
        string(&mut out, key);
        out.push(0);
    }
    out.push(keys.len() as u8); // default skin
    out
}

fn region(out: &mut Vec<u8>, index: u8, key: &str, x: f32, w: f32, h: f32) {
    out.extend([index, 1]);
    string(out, key);
    out.extend([0, 0, 0]); // implicit name, region, implicit path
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
fn first_human_frame_hides_other_form_and_rotates_body() {
    let f = Fixture::new(MONSTER_DIRS[1], "courtesan");
    f.page(3, &[color(1), color(2), color(3)]);
    f.atlas(
        "combat",
        &(block("body", 0, 0, 2, 1, false) + &block("beast", 2, 0, 1, 1, false)),
    );
    let mut bytes = skeleton(&["body", "beast"]);
    region(&mut bytes, 0, "body", 0., 2., 1.);
    region(&mut bytes, 1, "beast", 0., 9., 9.);
    bytes.extend([0, 0, 2]); // skins, events, clips
    for (name, hidden) in [("combat_beast", 0), ("combat_human", 1)] {
        string(&mut bytes, name);
        bytes.extend([1, hidden, 1, 4, 1]); // slot color
        floats(&mut bytes, &[0.]);
        bytes.extend([255, 255, 255, 0]);
        bytes.extend([1, 0, 1, 1, 2]); // root rotation, two keys
        floats(&mut bytes, &[0., 90.]);
        bytes.push(0); // linear
        floats(&mut bytes, &[1., 0.]);
        bytes.extend([0; 4]); // IK, FFD, draw order, events
    }
    f.skel(&bytes);
    let sprite = f.sprite();
    assert_eq!((sprite.width, sprite.height), (5, 6));
    assert_eq!(sprite.pixel(2, 2), color(2));
    assert_eq!(sprite.pixel(2, 3), color(1));
}

#[test]
fn mesh_vertices_use_bone_weights_and_frame_zero_deformation() {
    let atlas = regions("page.png\nbody\nxy: 0,0\nsize: 1,1");
    for kind in [2, 3] {
        let mut bytes = skeleton(&["body"]);
        bytes.extend([0, 1]);
        string(&mut bytes, "body");
        bytes.extend([0, kind, 0, 6]);
        floats(&mut bytes, &[0., 0., 1., 0., 0., 1.]);
        bytes.extend([3, 0, 0, 0, 1, 0, 2]);
        bytes.push(if kind == 2 { 6 } else { 27 });
        for [x, y] in [[0., 1.], [1., 1.], [0., 0.]] {
            if kind == 2 {
                floats(&mut bytes, &[x, y]);
            } else {
                floats(&mut bytes, &[2., 0., x, y, 0.25, 1., x, y, 0.75]);
            }
        }
        bytes.extend([255; 4]);
        bytes.extend([3, 0, 0, 1]); // hull, skins, events, clips
        string(&mut bytes, "combat");
        bytes.extend([0, 0, 0, 1, 0, 1, 0, 1]);
        string(&mut bytes, "body");
        bytes.push(1);
        floats(&mut bytes, &[0.]);
        bytes.extend([1, 1]); // first influence, Y only
        floats(&mut bytes, &[4.]);
        bytes.extend([0, 0]);
        let parts = spine::parse(&bytes, &atlas).unwrap();
        let expected = if kind == 2 {
            [[0., 5.], [1., 1.], [0., 0.]]
        } else {
            [[3., 2.], [4., 1.], [3., 0.]]
        };
        assert_eq!(parts[0].positions, expected);
        assert_eq!(parts[0].triangles, [[0, 1, 2]]);

        let page = Page {
            width: 1,
            height: 1,
            rgba: vec![255; 4],
        };
        let mut parts = parts;
        parts[0].triangles[0][2] = u16::MAX;
        assert!(raster::render(&page, &parts).is_none());
    }
}

#[test]
fn ik_rotates_a_chain_and_updates_its_attachments() {
    use pose::{Bone, Ik};
    let bone = |parent, position| Bone {
        parent,
        position,
        scale: [1.; 2],
        rotation: 0.,
        length: 1.,
        flip: [false; 2],
        inherit_scale: true,
        inherit_rotation: true,
    };
    for (second, target) in [(None, [0., 1.]), (Some(1), [1., 1.])] {
        let mut bones = [
            bone(0, [0., 0.]),
            bone(1, [1., 0.]),
            bone(2, [1., 0.]),
            bone(0, target),
        ];
        let ik = Ik {
            first: 0,
            second,
            target: 3,
            mix: 1.,
            bend: -1.,
        };
        let world = pose::solve(&mut bones, &[ik]).unwrap();
        let tip = world[if second.is_some() { 2 } else { 1 }].transform([0., 0.]);
        assert!((tip[0] - target[0]).hypot(tip[1] - target[1]) < 0.0001);
    }
}

#[test]
fn trims_and_downscales_with_transparent_margin() {
    let f = Fixture::new(MONSTER_DIRS[2], "snake_big_adder");
    let mut pixels = vec![[0; 4]; 432 * 120];
    pixels[6 * 432..114 * 432].fill(color(30));
    f.page(432, &pixels);
    f.single(0, 0, 432, 120, false);
    let sprite = f.sprite();
    assert_eq!((sprite.width, sprite.height), (220, 58));
    assert_eq!(sprite.pixel(217, 2), color(30));
    assert_eq!(sprite.pixel(2, 55), color(30));
    assert_eq!(sprite.pixel(1, 55), [0; 4]);
    assert_eq!(sprite.pixel(2, 56), [0; 4]);
}

#[test]
fn malformed_skeletons_and_attack_only_fall_back_without_caching() {
    let f = Fixture::new("monsters", "ghoul");
    f.page(1, &[color(1)]);
    f.atlas("attack_bite", &block("attack_bite", 0, 0, 1, 1, false));
    assert!(!f.resolver.monster_sprite("ghoul").unwrap().is_original);
    f.atlas("combat", &block("body", 0, 0, 1, 1, false));
    let mut bytes = skeleton(&["body"]);
    region(&mut bytes, 0, "body", 0., 1., 1.);
    let atlas = regions("page.png\nbody\nxy: 0,0\nsize: 1,1");
    for end in 0..bytes.len() {
        assert!(spine::parse(&bytes[..end], &atlas).is_none());
    }
    bytes[2] = b'4';
    f.skel(&bytes);
    assert!(!f.resolver.monster_sprite("ghoul").unwrap().is_original);
    f.skel(&[255; 10]);
    assert!(!f.resolver.monster_sprite("ghoul").unwrap().is_original);
    assert!(f.resolver.monster_cache.read().unwrap().is_empty());
}

#[test]
fn canonical_cache_is_shared_by_clones_after_source_disappears() {
    let f = Fixture::new(MONSTER_DIRS[3], "thing");
    f.page(1, &[color(77)]);
    f.single(0, 0, 1, 1, false);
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
    f.single(0, 0, 1, 1, false);
    fs::write(f.anim.join("page.png"), b"broken").unwrap();
    assert!(!f.resolver.monster_sprite("ghoul").unwrap().is_original);
    f.page(1, &[[0; 4]]);
    assert!(!f.resolver.monster_sprite("ghoul").unwrap().is_original);
    f.page(1, &[color(7)]);
    f.single(usize::MAX, 0, 1, 1, true);
    assert!(!f.resolver.monster_sprite("ghoul").unwrap().is_original);
    let atlas = format!("../page.png\n{}", block("body", 0, 0, 1, 1, false));
    assert!(regions(&atlas).is_empty());
}

#[test]
fn expands_rgb_grayscale_and_palette_transparency_to_rgba() {
    use png::ColorType::*;
    let f = Fixture::new("monsters", "ghoul");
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
        assert_eq!(
            decode_page(&f.anim.join("page.png")).unwrap().pixel(0, 0),
            expected
        );
    }
}

fn moving_body(curve: u8) -> Vec<u8> {
    let mut bytes = skeleton(&["body"]);
    region(&mut bytes, 0, "body", 0., 2., 1.);
    bytes.extend([0, 0, 1]);
    string(&mut bytes, "combat");
    bytes.extend([1, 0, 1, 4, 2]); // slot color
    floats(&mut bytes, &[0.]);
    bytes.extend([255; 4]);
    bytes.push(0);
    floats(&mut bytes, &[1.]);
    bytes.extend([255, 255, 255, 0]);
    bytes.extend([1, 0, 1, 2, 2]); // root translation
    floats(&mut bytes, &[0., 0., 0.]);
    bytes.push(curve);
    if curve == 2 {
        // x(t) = t, y(t) = t^3
        floats(&mut bytes, &[1. / 3., 0., 2. / 3., 0.]);
    }
    floats(&mut bytes, &[1., 8., 0.]);
    bytes.extend([0; 4]);
    bytes
}

#[test]
fn timeline_sampling_is_independent_and_respects_curves() {
    let atlas = regions("page.png\nbody\nxy: 0,0\nsize: 2,1");
    for (curve, halfway) in [(0, 4.), (1, 0.), (2, 1.)] {
        let bytes = moving_body(curve);
        let rig = spine::load(&bytes, &atlas).unwrap();
        assert_eq!(rig.duration(), 1.);
        let end = rig.sample(1.).unwrap();
        assert_eq!(end[0].color[3], 0);
        assert_eq!(end[0].positions[0][0], 7.);
        let half = rig.sample(0.5).unwrap();
        assert_eq!(half[0].color[3], 128);
        assert!((half[0].positions[0][0] - (halfway - 1.)).abs() < 0.001);
        let start = rig.sample(0.).unwrap();
        assert_eq!(start[0].positions[0][0], -1.);
        assert_eq!(start[0].color[3], 255);
    }
}

#[test]
fn animated_asset_has_shared_topology_and_a_fixed_viewport() {
    let f = Fixture::new("monsters", "ghoul");
    f.page(2, &[color(1), color(2)]);
    f.skel(&moving_body(0));
    f.atlas("combat", &block("body", 0, 0, 2, 1, false));
    // Don't let a mod redirect the animation endpoint to another file.
    assert!(f.resolver.monster_animation("ghoul").is_none());
    let name = "ghoul.sprite.combat.png";
    fs::rename(f.anim.join("page.png"), f.anim.join(name)).unwrap();
    fs::write(
        f.anim.join("ghoul.sprite.combat.atlas"),
        format!("{name}\n{}", block("body", 0, 0, 2, 1, false)),
    )
    .unwrap();

    let clip = f.resolver.monster_animation("ghoul_B").unwrap();
    assert_eq!(clip.content_type, "application/octet-stream");
    let bytes = &clip.bytes;
    assert_eq!(&bytes[..4], b"DDM1");
    let word = |i: usize| u32::from_le_bytes(bytes[i..i + 4].try_into().unwrap());
    let (v, n, frames) = (word(4) as usize, word(8) as usize, word(12) as usize);
    assert_eq!((v, n), (4, 6));
    assert_eq!(f32::from_bits(word(16)), 1.);
    let first = 28 + n * 2 + v * 4;
    let stride = v * 8;
    let middle = first + frames / 2 * stride;
    let x = |i: usize| i16::from_le_bytes(bytes[i..i + 2].try_into().unwrap());
    assert!(x(first) > x(middle)); // left-facing, constant bounds throughout
    assert_eq!((bytes[first + 7], bytes[middle + 7]), (255, 128));
    assert_eq!(
        &bytes[first + frames * stride..],
        fs::read(f.anim.join(name)).unwrap()
    );
    assert!(f.resolver.monster_cache.read().unwrap().is_empty());
}
