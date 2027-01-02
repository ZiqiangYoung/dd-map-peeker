//! Spine 2.1 timelines. Keep sparse deformation data in the input buffer.
use super::{Bone, Ik, Point, Reader, Slot};

#[derive(Clone, Copy)]
enum Curve {
    Linear,
    Stepped,
    Bezier([f32; 4]),
}

impl Curve {
    fn ease(self, t: f32) -> f32 {
        match self {
            Self::Linear => t,
            Self::Stepped => 0.,
            Self::Bezier([x1, y1, x2, y2]) => {
                // Time is the X coordinate of the cubic, not its parameter.
                let cubic = |u: f32, a: f32, b: f32| {
                    let v = 1. - u;
                    3. * u * v * (v * a + u * b) + u * u * u
                };
                let (mut lo, mut hi) = (0., 1.);
                for _ in 0..12 {
                    let mid = (lo + hi) * 0.5;
                    if cubic(mid, x1, x2) < t {
                        lo = mid;
                    } else {
                        hi = mid;
                    }
                }
                cubic((lo + hi) * 0.5, y1, y2)
            }
        }
    }
}

struct Key<T> {
    time: f32,
    value: T,
    curve: Curve,
}

struct Track<T>(Vec<Key<T>>);

impl<T: Copy> Track<T> {
    fn at(&self, time: f32) -> Option<(T, T, f32)> {
        let i = self.0.partition_point(|k| k.time <= time);
        let a = self.0.get(i.checked_sub(1)?)?;
        if time == a.time || i == self.0.len() {
            return Some((a.value, a.value, 0.));
        }
        let b = &self.0[i];
        let t = a.curve.ease((time - a.time) / (b.time - a.time));
        Some((a.value, b.value, t))
    }
}

fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

#[derive(Clone, Copy)]
struct Offsets<'a> {
    start: usize,
    data: &'a [u8],
}

impl Offsets<'_> {
    fn add(&self, positions: &mut [Point], weight: f32) -> Option<()> {
        if weight != 0. {
            let mut r = Reader(self.data);
            for index in self.start..self.start + self.data.len() / 4 {
                positions.get_mut(index / 2)?[index % 2] += weight * r.float()?;
            }
        }
        Some(())
    }
}

enum Channel {
    Scale(Track<Point>),
    Rotation(Track<f32>),
    Translation(Track<Point>),
    Flip(usize, Track<bool>),
}

#[derive(Default)]
pub(super) struct Animation<'a> {
    pub duration: f32,
    bones: Vec<(usize, Channel)>,
    constraints: Vec<(usize, Track<Point>)>,
    colors: Vec<(usize, Track<[u8; 4]>)>,
    deforms: Vec<(usize, Track<Offsets<'a>>)>,
}

impl<'a> Animation<'a> {
    fn track<T>(
        &mut self,
        r: &mut Reader<'a>,
        curved: bool,
        mut read: impl FnMut(&mut Reader<'a>) -> Option<T>,
    ) -> Option<Track<T>> {
        let n = r.varint()?;
        let mut keys = Vec::new();
        let mut last = 0.;
        for i in 0..n {
            let time = r.float()?;
            if time < last {
                return None;
            }
            last = time;
            let value = read(r)?;
            let curve = if curved && i + 1 < n {
                match r.byte()? {
                    0 => Curve::Linear,
                    1 => Curve::Stepped,
                    2 => Curve::Bezier([r.float()?, r.float()?, r.float()?, r.float()?]),
                    _ => return None,
                }
            } else {
                Curve::Stepped
            };
            keys.push(Key { time, value, curve });
        }
        self.duration = self.duration.max(last);
        Some(Track(keys))
    }

    pub fn read(r: &mut Reader<'a>, slots: &[Slot<'a>]) -> Option<Self> {
        let mut clip = Self::default();
        for _ in 0..r.varint()? {
            let index = r.varint()?;
            for _ in 0..r.varint()? {
                match r.byte()? {
                    4 => {
                        let colors = clip.track(r, true, Reader::color)?;
                        clip.colors.push((index, colors));
                    }
                    3 => {
                        clip.track(r, false, Reader::string)?;
                    } // no swaps in DD combat
                    _ => return None,
                }
            }
        }
        for _ in 0..r.varint()? {
            let index = r.varint()?;
            for _ in 0..r.varint()? {
                let channel = match r.byte()? {
                    0 => Channel::Scale(clip.track(r, true, Reader::point)?),
                    1 => Channel::Rotation(clip.track(r, true, Reader::float)?),
                    2 => Channel::Translation(clip.track(r, true, Reader::point)?),
                    kind @ (5 | 6) => Channel::Flip(
                        (kind - 5) as usize,
                        clip.track(r, false, |r| Some(r.byte()? != 0))?,
                    ),
                    _ => return None,
                };
                clip.bones.push((index, channel));
            }
        }
        for _ in 0..r.varint()? {
            let index = r.varint()?;
            let keys = clip.track(r, true, |r| Some([r.float()?, r.byte()? as i8 as f32]))?;
            clip.constraints.push((index, keys));
        }
        for _ in 0..r.varint()? {
            let skin = r.varint()?;
            for _ in 0..r.varint()? {
                let index = r.varint()?;
                for _ in 0..r.varint()? {
                    let name = r.string()?;
                    let keys = clip.track(r, true, |r| {
                        let n = r.count(524288)?;
                        let start = if n == 0 { 0 } else { r.count(524288)? };
                        Some(Offsets {
                            start,
                            data: r.take(4 * n)?,
                        })
                    })?;
                    if skin == 0 && name == slots.get(index)?.key {
                        clip.deforms.push((index, keys));
                    }
                }
            }
        }
        // Combat exports normally draw in setup order.
        for _ in 0..r.varint()? {
            for _ in 0..r.varint()? {
                r.varint()?;
                r.varint()?;
            }
            clip.duration = clip.duration.max(r.float()?);
        }
        r.count(0)?; // no events
        Some(clip)
    }

    pub fn apply(
        &self,
        time: f32,
        bones: &mut [Bone],
        ik: &mut [Ik],
        colors: &mut [[u8; 4]],
        deforms: &mut [Vec<Point>],
    ) -> Option<()> {
        for (index, channel) in &self.bones {
            let bone = bones.get_mut(*index)?;
            match channel {
                Channel::Scale(keys) => {
                    if let Some((a, b, t)) = keys.at(time) {
                        for i in 0..2 {
                            bone.scale[i] *= mix(a[i], b[i], t);
                        }
                    }
                }
                Channel::Rotation(keys) => {
                    if let Some((a, b, t)) = keys.at(time) {
                        let delta = (b - a + 180.).rem_euclid(360.) - 180.;
                        bone.rotation += (a + delta * t).to_radians();
                    }
                }
                Channel::Translation(keys) => {
                    if let Some((a, b, t)) = keys.at(time) {
                        for i in 0..2 {
                            bone.position[i] += mix(a[i], b[i], t);
                        }
                    }
                }
                Channel::Flip(axis, keys) => {
                    if let Some((flip, _, _)) = keys.at(time) {
                        bone.flip[*axis] = flip;
                    }
                }
            }
        }
        for (index, keys) in &self.constraints {
            if let Some((a, b, t)) = keys.at(time) {
                let constraint = ik.get_mut(*index)?;
                constraint.mix = mix(a[0], b[0], t);
                constraint.bend = a[1];
            }
        }
        for (index, keys) in &self.colors {
            if let Some((a, b, t)) = keys.at(time) {
                *colors.get_mut(*index)? =
                    [0, 1, 2, 3].map(|i| mix(a[i] as f32, b[i] as f32, t).round() as u8);
            }
        }
        for (index, keys) in &self.deforms {
            if let Some((a, b, t)) = keys.at(time) {
                let offsets = deforms.get_mut(*index)?;
                if !offsets.is_empty() {
                    a.add(offsets, 1. - t)?;
                    b.add(offsets, t)?;
                }
            }
        }
        Some(())
    }
}
