//! Reader for the Spine 2.1 combat exports shipped with Darkest Dungeon.
mod animation;
use super::Region;
use super::pose::{self, Bone, Ik, Point};
use animation::Animation;
use std::collections::HashMap;

#[derive(Clone)]
pub(super) struct Part<'a> {
    pub region: &'a Region<'a>,
    pub color: [u8; 4],
    pub positions: Vec<Point>,
    pub uv: Vec<Point>,
    pub triangles: Vec<[u16; 3]>,
}

struct Influence {
    bone: usize,
    position: Point,
    weight: f32,
}

struct Mesh<'a> {
    part: Part<'a>,
    counts: Vec<usize>,
    influences: Vec<Influence>,
}

struct Slot<'a> {
    bone: usize,
    color: [u8; 4],
    key: &'a str,
    mesh: Option<Mesh<'a>>,
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, len: usize) -> Option<&'a [u8]> {
        let (head, tail) = self.0.split_at_checked(len)?;
        self.0 = tail;
        Some(head)
    }

    fn byte(&mut self) -> Option<u8> {
        Some(self.take(1)?[0])
    }

    fn float(&mut self) -> Option<f32> {
        let x = f32::from_be_bytes(self.take(4)?.try_into().ok()?);
        x.is_finite().then_some(x)
    }

    // Weighted meshes in 2.1 store even counts and bone indices as floats.
    fn mesh_index(&mut self) -> Option<usize> {
        let x = self.float()?;
        (x >= 0.0 && x.fract() == 0.0).then_some(x as usize)
    }

    fn point(&mut self) -> Option<Point> {
        Some([self.float()?, self.float()?])
    }

    fn color(&mut self) -> Option<[u8; 4]> {
        self.take(4)?.try_into().ok()
    }

    fn varint(&mut self) -> Option<usize> {
        let mut result = 0;
        for shift in (0..=28).step_by(7) {
            let b = self.byte()?;
            if shift == 28 && b > 15 {
                return None;
            }
            result |= usize::from(b & 127) << shift;
            if b < 128 {
                return Some(result);
            }
        }
        None
    }

    fn count(&mut self, max: usize) -> Option<usize> {
        let n = self.varint()?;
        (n <= max).then_some(n)
    }

    fn string(&mut self) -> Option<&'a str> {
        let len = self.varint()?.saturating_sub(1);
        std::str::from_utf8(self.take(len)?).ok()
    }

    fn bone(&mut self) -> Option<Bone> {
        self.string()?;
        Some(Bone {
            parent: self.varint()?,
            position: self.point()?,
            scale: self.point()?,
            rotation: self.float()?.to_radians(),
            length: self.float()?,
            flip: [self.byte()? != 0, self.byte()? != 0],
            inherit_scale: self.byte()? != 0,
            inherit_rotation: self.byte()? != 0,
        })
    }

    fn ik(&mut self) -> Option<Ik> {
        self.string()?;
        let count = self.varint()?;
        let first = self.varint()?;
        let second = match count {
            1 => None,
            2 => Some(self.varint()?),
            _ => return None,
        };
        Some(Ik {
            first,
            second,
            target: self.varint()?,
            mix: self.float()?,
            bend: self.byte()? as i8 as f32,
        })
    }

    fn slot(&mut self) -> Option<Slot<'a>> {
        self.string()?;
        let bone = self.varint()?;
        let color = self.color()?;
        let key = self.string()?;
        self.byte()?; // blend mode (normal in the combat exports)
        Some(Slot {
            bone,
            color,
            key,
            mesh: None,
        })
    }

    fn mesh(&mut self, kind: u8, bone: usize, region: &'a Region<'a>) -> Option<Mesh<'a>> {
        let mut uv = Vec::new();
        let mut triangles = Vec::new();
        let mut influences = Vec::new();
        let mut counts = Vec::new();
        if kind == 0 {
            let [x, y] = self.point()?;
            let [sx, sy] = self.point()?;
            let (sin, cos) = self.float()?.to_radians().sin_cos();
            let [w, h] = self.point()?;
            uv = vec![[0., 0.], [1., 0.], [1., 1.], [0., 1.]];
            triangles = vec![[0, 1, 2], [0, 2, 3]];
            for &[u, v] in &uv {
                let dx = w * sx * (u - 0.5);
                let dy = h * sy * (0.5 - v);
                let position = [x + dx * cos - dy * sin, y + dx * sin + dy * cos];
                counts.push(1);
                influences.push(Influence {
                    bone,
                    position,
                    weight: 1.0,
                });
            }
        } else {
            let n = self.count(32768)?;
            if !n.is_multiple_of(2) {
                return None;
            }
            for _ in 0..n / 2 {
                uv.push(self.point()?);
            }
            let indices = self.count(98304)?;
            if !indices.is_multiple_of(3) {
                return None;
            }
            for _ in 0..indices / 3 {
                let mut triangle = [0; 3];
                for index in &mut triangle {
                    *index = u16::from_be_bytes(self.take(2)?.try_into().ok()?);
                }
                triangles.push(triangle);
            }
            // Free-form deformation offsets refer to each influence separately.
            let floats = self.count(262144)?;
            let mut vertices = Reader(self.take(floats * 4)?);
            for _ in &uv {
                let count = match kind {
                    2 => 1,
                    3 => vertices.mesh_index()?,
                    _ => return None,
                };
                if count == 0 {
                    return None;
                }
                counts.push(count);
                for _ in 0..count {
                    let bone = if kind == 3 {
                        vertices.mesh_index()?
                    } else {
                        bone
                    };
                    let position = vertices.point()?;
                    let weight = if kind == 3 { vertices.float()? } else { 1.0 };
                    influences.push(Influence {
                        bone,
                        position,
                        weight,
                    });
                }
            }
            if !vertices.0.is_empty() {
                return None;
            }
        }
        let color = self.color()?;
        if kind != 0 {
            self.varint()?; // hull length
        }
        let part = Part {
            region,
            color,
            positions: Vec::new(),
            uv,
            triangles,
        };
        Some(Mesh {
            part,
            counts,
            influences,
        })
    }

    fn skin(
        &mut self,
        slots: &mut [Slot<'a>],
        regions: &HashMap<&str, &'a Region<'a>>,
    ) -> Option<()> {
        for _ in 0..self.count(slots.len())? {
            let slot = slots.get_mut(self.varint()?)?;
            for _ in 0..self.varint()? {
                let key = self.string()?;
                let name = self.string()?;
                let kind = self.byte()?;
                if kind == 1 {
                    // non-drawing bounding box
                    let n = self.count(32768)?;
                    self.take(n * 4)?;
                    continue;
                }
                let path = [self.string()?, name, key]
                    .into_iter()
                    .find(|s| !s.is_empty())?;
                let mesh = self.mesh(kind, slot.bone, regions.get(path)?)?;
                if key == slot.key && path != "shadow" && !path.ends_with("_shadow") {
                    slot.mesh = Some(mesh);
                }
            }
        }
        Some(())
    }
}

pub(super) struct Rig<'a> {
    bones: Vec<Bone>,
    ik: Vec<Ik>,
    slots: Vec<Slot<'a>>,
    animation: Animation<'a>,
}

pub(super) fn load<'a>(data: &'a [u8], atlas: &'a [Region<'a>]) -> Option<Rig<'a>> {
    let mut r = Reader(data);
    r.string()?; // hash
    if !r.string()?.starts_with("2.1.") {
        return None;
    }
    r.point()?; // setup bounds
    if r.byte()? != 0 {
        // editor-only data
        return None;
    }
    let bones = (0..r.count(2048)?)
        .map(|_| r.bone())
        .collect::<Option<Vec<_>>>()?;
    let ik = (0..r.count(256)?)
        .map(|_| r.ik())
        .collect::<Option<Vec<_>>>()?;
    let mut slots = (0..r.count(1024)?)
        .map(|_| r.slot())
        .collect::<Option<Vec<_>>>()?;
    let regions = atlas.iter().map(|r| (r.name, r)).collect();
    r.skin(&mut slots, &regions)?;

    let mut animation = Animation::default();
    if !r.0.is_empty() {
        r.count(0)?; // additional skins
        r.count(0)?; // event definitions
        for _ in 0..r.varint()? {
            let idle = matches!(
                r.string()?,
                "combat"
                    | "combat_human"
                    | "combat_land"
                    | "combat_normal"
                    | "combat_onscreen"
                    | "idle"
            );
            let clip = Animation::read(&mut r, &slots)?;
            if idle {
                animation = clip;
                break;
            }
        }
    }

    Some(Rig {
        bones,
        ik,
        slots,
        animation,
    })
}

impl<'a> Rig<'a> {
    pub fn duration(&self) -> f32 {
        self.animation.duration
    }

    pub fn sample(&self, time: f32) -> Option<Vec<Part<'a>>> {
        let mut bones = self.bones.clone();
        let mut ik = self.ik.clone();
        let mut colors: Vec<_> = self.slots.iter().map(|s| s.color).collect();
        let mut local: Vec<Vec<Point>> = self
            .slots
            .iter()
            .map(|s| {
                s.mesh
                    .iter()
                    .flat_map(|m| m.influences.iter().map(|v| v.position))
                    .collect()
            })
            .collect();
        self.animation
            .apply(time, &mut bones, &mut ik, &mut colors, &mut local)?;
        let world = pose::solve(&mut bones, &ik)?;
        let mut parts = Vec::new();
        for (i, slot) in self.slots.iter().enumerate() {
            let Some(mesh) = &slot.mesh else { continue };
            let mut part = mesh.part.clone();
            for (c, tint) in part.color.iter_mut().zip(colors[i]) {
                *c = (u16::from(*c) * u16::from(tint) / 255) as u8;
            }
            let mut influences = mesh.influences.iter().zip(&local[i]);
            for &count in &mesh.counts {
                let mut point = [0.; 2];
                for (influence, position) in influences.by_ref().take(count) {
                    let [x, y] = world.get(influence.bone)?.transform(*position);
                    point[0] += influence.weight * x;
                    point[1] += influence.weight * y;
                }
                part.positions.push(point);
            }
            parts.push(part);
        }
        Some(parts)
    }
}

pub(super) fn parse<'a>(data: &'a [u8], atlas: &'a [Region<'a>]) -> Option<Vec<Part<'a>>> {
    let mut parts = load(data, atlas)?.sample(0.)?;
    parts.retain(|part| part.color[3] != 0);
    Some(parts)
}
