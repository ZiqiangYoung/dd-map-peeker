//! Spine 2.1 accumulates rotation and scale separately. The parent's full
//! transform applies to the child's origin even when inheritance is disabled.
pub(super) type Point = [f32; 2];

#[derive(Clone)]
pub(super) struct Bone {
    pub parent: usize, // One-based, with an implicit identity at zero.
    pub position: Point,
    pub scale: Point,
    pub rotation: f32,
    pub length: f32,
    pub flip: [bool; 2],
    pub inherit_scale: bool,
    pub inherit_rotation: bool,
}

#[derive(Clone, Copy)]
pub(super) struct World {
    origin: Point,
    scale: Point,
    angle: f32,
    flip: [bool; 2],
    x_axis: Point,
    y_axis: Point,
}

impl World {
    pub fn transform(&self, [x, y]: Point) -> Point {
        [
            self.origin[0] + self.x_axis[0] * x + self.y_axis[0] * y,
            self.origin[1] + self.x_axis[1] * x + self.y_axis[1] * y,
        ]
    }

    fn child(&self, bone: &Bone) -> Self {
        let mut scale = bone.scale;
        let mut angle = bone.rotation;
        let mut flip = bone.flip;
        for i in 0..2 {
            if bone.inherit_scale {
                scale[i] *= self.scale[i];
            }
            flip[i] ^= self.flip[i];
        }
        if bone.inherit_rotation {
            angle += self.angle;
        }
        let (sin, cos) = angle.sin_cos();
        let sx = if flip[0] { -1.0 } else { 1.0 };
        let sy = if flip[1] { -1.0 } else { 1.0 };
        Self {
            origin: self.transform(bone.position),
            scale,
            angle,
            flip,
            x_axis: [cos * scale[0] * sx, sin * scale[0] * sy],
            y_axis: [-sin * scale[1] * sx, cos * scale[1] * sy],
        }
    }
}

#[derive(Clone)]
pub(super) struct Ik {
    pub first: usize,
    pub second: Option<usize>,
    pub target: usize,
    pub mix: f32,
    pub bend: f32,
}

fn delta(from: Point, to: Point) -> Point {
    [to[0] - from[0], to[1] - from[1]]
}

fn angle([x, y]: Point) -> f32 {
    y.atan2(x)
}

fn turn(bone: &mut Bone, radians: f32, mix: f32) {
    // Interpolate along the shorter arc.
    bone.rotation += radians.sin().atan2(radians.cos()) * mix;
}

impl Ik {
    fn apply(&self, bones: &mut [Bone], world: &[World]) -> Option<()> {
        let first = world.get(self.first)?;
        let target = delta(first.origin, world.get(self.target)?.origin);
        let Some(second) = self.second else {
            turn(
                &mut bones[self.first],
                angle(target) - first.angle,
                self.mix,
            );
            return Some(());
        };

        // Solve a two-link chain in the plane of the combat rig. The second
        // bone's origin need not lie exactly on the first bone's X axis.
        let child = world.get(second)?;
        let joint = delta(first.origin, child.origin);
        let a = joint[0].hypot(joint[1]);
        let b = bones[second].length * child.scale[0];
        if a * b < 0.0001 {
            return Some(());
        }
        let d2 = target[0] * target[0] + target[1] * target[1];
        let cos = ((d2 - a * a - b * b) / (2.0 * a * b)).clamp(-1.0, 1.0);
        let elbow = self.bend * cos.acos();
        let shoulder = angle(target) - (b * elbow.sin()).atan2(a + b * cos);
        turn(&mut bones[self.first], shoulder - angle(joint), self.mix);
        turn(
            &mut bones[second],
            elbow + angle(joint) - child.angle,
            self.mix,
        );
        Some(())
    }
}

pub(super) fn solve(bones: &mut [Bone], constraints: &[Ik]) -> Option<Vec<World>> {
    let identity = World {
        origin: [0.0; 2],
        scale: [1.0; 2],
        angle: 0.0,
        flip: [false; 2],
        x_axis: [1.0, 0.0],
        y_axis: [0.0, 1.0],
    };
    let mut world = Vec::with_capacity(bones.len());
    let update = |world: &mut Vec<World>, bones: &[Bone]| {
        for bone in &bones[world.len()..] {
            let parent = match bone.parent {
                0 => &identity,
                n => world.get(n - 1)?,
            };
            world.push(parent.child(bone));
        }
        Some(())
    };
    update(&mut world, bones)?;
    for ik in constraints {
        ik.apply(bones, &world)?;
        world.truncate(ik.first);
        update(&mut world, bones)?;
    }
    Some(world)
}
