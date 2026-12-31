//! Movements with a meaning, such as a wave or a bow: which there are, how long each takes, and
//! where the body wants to be at every moment of it. `playing.rs` makes that a smooth movement.
//!
//! Directions are the character's own, as it stands straight: out (away from the body, for
//! either arm), up and forward.

use glam::{Mat3, Quat, Vec3};

use crate::female;
use crate::fit::Fit;

/// Something the character can do with its body when asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Gesture {
    Wave,
    Nod,
    Shake,
    Shrug,
    Think,
    Point,
    Bow,
    ArmsCrossed,
}

/// In which way it is done.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Style {
    #[default]
    Male,
    /// Smaller and softer, the elbows closer to the body.
    Female,
}

/// The last part of each gesture is for going back to standing at ease.
const BACK: f32 = 0.75;
/// With both arms before the body the left one goes there first and leaves last, by this much:
/// they do not go through each other.
const AFTER: f32 = 0.22;

impl Gesture {
    pub const ALL: [Self; 8] = [
        Self::Wave,
        Self::Nod,
        Self::Shake,
        Self::Shrug,
        Self::Think,
        Self::Point,
        Self::Bow,
        Self::ArmsCrossed,
    ];

    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Wave => "wave",
            Self::Nod => "nod",
            Self::Shake => "shake",
            Self::Shrug => "shrug",
            Self::Think => "think",
            Self::Point => "point",
            Self::Bow => "bow",
            Self::ArmsCrossed => "arms-crossed",
        }
    }

    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|gesture| gesture.name() == name)
    }

    /// From the first movement until it stands at ease again.
    pub(crate) fn seconds(self, style: Style) -> f32 {
        let after = if self.both_before(style) { AFTER } else { 0.0 };
        self.holds(style) + BACK + after
    }

    /// Both arms lie before the body, one on the other.
    fn both_before(self, style: Style) -> bool {
        matches!(self, Self::Think | Self::ArmsCrossed)
            || (self, style) == (Self::Bow, Style::Female)
    }

    /// After this many seconds it can be seen best, for pictures.
    #[must_use]
    pub fn full(self, style: Style) -> f32 {
        (0.9 * self.holds(style)).min(2.0)
    }

    /// Until it starts to go back.
    fn holds(self, style: Style) -> f32 {
        match self {
            Self::Wave => 2.4,
            Self::Nod => 1.2,
            Self::Shake => 1.35,
            Self::Shrug => 1.2,
            Self::Think => 4.0,
            Self::Point => 1.9,
            Self::Bow if style == Style::Female => 2.2,
            Self::Bow => 1.7,
            Self::ArmsCrossed => 5.0,
        }
    }
}

/// Where an arm wants to be. In directions, so it suits short and long arms.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Arm {
    /// How much of this shows, from 0 (it hangs as it did) to 1.
    pub level: f32,
    pub upper: Vec3,
    pub fore: Vec3,
    /// See [`palm`].
    pub palm: Quat,
    /// Index to little finger: -1 is straight, 0 as at ease, 1 a fist.
    pub curl: [f32; 4],
}

/// Where the whole body wants to be; angles in degrees.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Aim {
    /// Forward, to its left, tipped to its right.
    pub back: [f32; 3],
    pub head: [f32; 3],
    /// The shoulders go up.
    pub rise: f32,
    /// Forward from the hips.
    pub bow: f32,
    /// Left and right.
    pub arms: [Arm; 2],
}

/// How many numbers an [`Aim`] is: the body first, then each arm.
pub(crate) const BODY: usize = 8;
pub(crate) const ARM: usize = 15;
pub(crate) type Numbers = [f32; BODY + 2 * ARM];

impl Aim {
    pub fn numbers(&self) -> Numbers {
        let mut out = [0.0; BODY + 2 * ARM];
        out[..3].copy_from_slice(&self.back);
        out[3..6].copy_from_slice(&self.head);
        out[6..BODY].copy_from_slice(&[self.rise, self.bow]);
        for (arm, out) in self.arms.iter().zip(out[BODY..].as_chunks_mut::<ARM>().0) {
            out[0] = arm.level;
            out[1..4].copy_from_slice(&arm.upper.to_array());
            out[4..7].copy_from_slice(&arm.fore.to_array());
            out[7..11].copy_from_slice(&arm.palm.to_array());
            out[11..].copy_from_slice(&arm.curl);
        }
        out
    }

    pub fn from_numbers(all: &Numbers) -> Self {
        let arm = |at: usize| {
            let n = &all[BODY + at * ARM..][..ARM];
            let turn = Quat::from_xyzw(n[7], n[8], n[9], n[10]);
            Arm {
                level: n[0].clamp(0.0, 1.0),
                upper: Vec3::new(n[1], n[2], n[3]),
                fore: Vec3::new(n[4], n[5], n[6]),
                palm: if turn.length_squared() > 1e-6 {
                    turn.normalize()
                } else {
                    Quat::IDENTITY
                },
                curl: [n[11], n[12], n[13], n[14]],
            }
        };
        Self {
            back: [all[0], all[1], all[2]],
            head: [all[3], all[4], all[5]],
            rise: all[6],
            bow: all[7],
            arms: [arm(0), arm(1)],
        }
    }
}

/// The turn for a hand whose fingers point `along` and whose palm looks to `facing`.
pub(crate) fn palm(along: Vec3, facing: Vec3) -> Quat {
    let along = along.normalize_or(Vec3::NEG_Y);
    let facing = facing - facing.project_onto_normalized(along);
    let facing = facing.normalize_or(along.any_orthonormal_vector());
    Quat::from_mat3(&Mat3::from_cols(along, facing, along.cross(facing)))
}

/// The springs in `playing.rs` follow a quick movement only in part: this much more is asked.
pub(crate) fn swing(since: f32, each_second: f32) -> f32 {
    let speed = std::f32::consts::TAU * each_second;
    let spring = 1.0 + (speed / crate::playing::QUICK).powi(2);
    let soft = (1.0 + (speed / crate::playing::SOFT).powi(2)).sqrt();
    spring * soft * (speed * since.max(0.0)).sin()
}

/// What `gesture` wants after `since` seconds, for the body in `fit`. Thinking still needs the right hand put to the chin.
pub(crate) fn aim(gesture: Gesture, style: Style, since: f32, fit: &Fit) -> Aim {
    let mut aim = match style {
        Style::Male => male(gesture, since, fit),
        Style::Female => female::aim(gesture, since, fit),
    };
    if since >= gesture.holds(style) {
        let left = aim.arms[0];
        aim = Aim::default();
        if since < gesture.seconds(style) - BACK {
            aim.arms[0] = left;
        }
    } else if gesture.both_before(style) && since < AFTER {
        aim.arms[1].level = 0.0;
    }
    aim
}

fn male(gesture: Gesture, since: f32, fit: &Fit) -> Aim {
    let mut aim = Aim::default();
    let arm = |upper: Vec3, fore: Vec3, along: Vec3, facing: Vec3, curl: [f32; 4]| Arm {
        level: 1.0,
        upper,
        fore,
        palm: palm(along, facing),
        curl,
    };
    // To its right, where `x` is out for the right arm.
    let right = |x: f32, y: f32, z: f32| Vec3::new(-x, y, z);
    match gesture {
        Gesture::Wave => {
            let to = 0.42 * swing(since - 0.35, 1.6);
            aim.head = [0.0, -2.0, 5.0];
            aim.back = [0.0, 0.0, -1.5];
            aim.arms[1] = arm(
                right(0.68, -0.5, 0.32),
                right(0.24 + to, 0.95, 0.24),
                right(0.12 + 1.15 * to, 1.0, 0.06),
                right(-0.1, 0.0, 1.0),
                [-0.9, -0.95, -0.9, -0.8],
            );
        }
        Gesture::Nod => aim.head = [5.0 + 9.0 * swing(since, 1.7), 0.0, 0.0],
        Gesture::Shake => aim.head = [2.0, 15.0 * swing(since, 1.5), 0.0],
        Gesture::Shrug => {
            aim.rise = 13.0;
            aim.head = [2.0, 0.0, 8.0];
            aim.back = [-2.0, 0.0, 0.0];
            for (side, out) in [1.0, -1.0].into_iter().enumerate() {
                let to = |x: f32, y: f32, z: f32| Vec3::new(x * out, y, z);
                aim.arms[side] = arm(
                    to(0.36, -0.93, 0.02),
                    to(0.62, 0.12, 0.72),
                    to(0.86, -0.02, 0.5),
                    to(0.05, 1.0, 0.2),
                    [-0.75, -0.6, -0.5, -0.4],
                );
            }
        }
        Gesture::Think => {
            aim.head = [3.0, -4.0, 6.0];
            aim.arms = fit.before;
            aim.arms[1].curl = [0.12, 0.75, 0.85, 0.9];
        }
        Gesture::Point => {
            aim.head = [0.0, -6.0, 0.0];
            aim.back = [0.0, 5.0, 0.0];
            aim.arms[1] = arm(
                right(0.5, -0.3, 0.8),
                right(0.34, 0.12, 0.93),
                right(0.34, 0.1, 0.93),
                right(-0.45, -0.9, 0.0),
                [-1.0, 0.95, 1.0, 1.0],
            );
        }
        Gesture::Bow => {
            aim.bow = 36.0;
            aim.head = [11.0, 0.0, 0.0];
        }
        Gesture::ArmsCrossed => {
            aim.back = [-2.0, 0.0, 0.0];
            aim.head = [2.0, 0.0, -1.5];
            aim.arms = fit.folded[Style::Male as usize];
        }
    }
    aim
}
