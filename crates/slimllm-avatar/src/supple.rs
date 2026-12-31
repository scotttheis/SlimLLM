//! Skin that smooths itself where bones pull it different ways (see `docs/AVATAR_MODELS.md`).
//!
//! For each point and bone it keeps the average, over the skin around the point, of that bone's
//! hold times the place held. The bones move these averages to where the smoothed skin goes, and
//! the point sits on that as it did at rest. At rest nothing changes, and where nothing is
//! averaged it is the plain way. Only for a file that asks for it.

use std::collections::{BTreeSet, HashMap};

use glam::{Mat4, Vec3, Vec4};

use crate::json::Root;
use crate::model::{Model, Part};

/// The mark in the file, with `reach`: how far the skin is averaged, in metres.
const MARK: &str = "SLIMLLM_supple_skin";
const MOST_REACH: f32 = 0.03;
/// Bones for each point.
pub const HOLDS: usize = 6;
const STEP: f32 = 0.5;
const STEPS: (f32, f32) = (1.0, 60.0);
/// The bones whose skin is averaged. Face, hands and feet stay crisp.
const CENTRE: [&str; 5] = ["hips", "spine", "chest", "upperChest", "neck"];
const SIDES: [&str; 5] = ["Shoulder", "UpperArm", "LowerArm", "UpperLeg", "LowerLeg"];

/// How one point is held.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Held {
    /// Places in the skin's `joints`.
    pub joints: [u16; HOLDS],
    /// The averaged place times the hold, and the hold. The holds add up to one.
    pub shares: [[f32; 4]; HOLDS],
}

impl Held {
    /// Where `point` goes, as the graphics card works it out.
    #[must_use]
    pub fn place(&self, joints: &[Mat4], point: Vec3) -> Vec3 {
        let (mut held, mut smooth, mut rest) = (Mat4::ZERO, Vec4::ZERO, Vec3::ZERO);
        for (joint, share) in self.joints.iter().zip(self.shares) {
            let share = Vec4::from_array(share);
            let bone = joints[usize::from(*joint)];
            held += bone * share.w;
            smooth += bone * share;
            rest += share.truncate();
        }
        smooth.truncate() + held.transform_vector3(point - rest)
    }
}

/// What the file asks for.
pub(crate) fn reach(root: &Root) -> Option<f32> {
    let reach = root.extensions[MARK]["reach"].as_f64()? as f32;
    (reach > 0.0).then_some(reach.min(MOST_REACH))
}

/// Works out the parts from number `first` on.
pub(crate) fn add(model: &mut Model, first: usize) {
    let Some(reach) = model.supple else { return };
    let mut soft: BTreeSet<usize> = CENTRE
        .iter()
        .filter_map(|name| model.bones.get(*name).copied())
        .collect();
    for side in ["left", "right"] {
        let bones = SIDES.iter().map(|name| format!("{side}{name}"));
        soft.extend(bones.filter_map(|name| model.bones.get(&name).copied()));
    }
    soft.extend(model.extras.twists.iter().map(|twist| twist.node));
    soft.extend(model.extras.soft.iter().map(|bone| bone.node));
    for (at, skin) in model.skins.iter().enumerate() {
        let own = model.parts.iter_mut().skip(first);
        let soft: Vec<bool> = skin.joints.iter().map(|node| soft.contains(node)).collect();
        // Hair, eyes and teeth have nothing to smooth.
        let bends = |part: &Part| {
            let mut points = part.joints.iter().zip(&part.weights);
            points.any(|(joints, holds)| freedom(joints.iter().zip(holds), &soft) > 0.0)
        };
        let own = own.filter(|part| part.skin == Some(at) && bends(part));
        let mut parts: Vec<&mut Part> = own.collect();
        let held = Skin::new(&parts, &soft).held(reach);
        let mut held = held.into_iter();
        for part in &mut parts {
            part.supple = held.by_ref().take(part.positions.len()).collect();
        }
    }
}

/// How much a point is averaged, 0 to 1, by how much of it the soft bones hold.
fn freedom<'a>(holds: impl Iterator<Item = (&'a u16, &'a f32)>, soft: &[bool]) -> f32 {
    let held = holds.filter(|(joint, _)| soft[usize::from(**joint)]);
    let part = (2.0 * held.map(|(_, hold)| hold).sum::<f32>() - 1.0).clamp(0.0, 1.0);
    part * part * (3.0 - 2.0 * part)
}

/// The skin of several parts as one: points in the same place are one point.
struct Skin {
    /// For each point of the parts, its one here.
    same: Vec<usize>,
    points: Vec<Vec3>,
    holds: Vec<Vec<(u16, f32)>>,
    /// How much each is averaged, 0 to 1.
    free: Vec<f32>,
    /// Neighbours, and where each point's own begin.
    beside: Vec<u32>,
    begins: Vec<usize>,
    joints: usize,
}

impl Skin {
    fn new(parts: &[&mut Part], soft: &[bool]) -> Self {
        let mut known: HashMap<[u32; 3], usize> = HashMap::new();
        let (mut same, mut points, mut holds) = (Vec::new(), Vec::new(), Vec::new());
        let mut pairs: Vec<[u32; 2]> = Vec::new();
        for part in parts {
            let start = same.len();
            for (i, point) in part.positions.iter().enumerate() {
                // Adding zero makes both zeros the same one.
                let key = point.to_array().map(|n| (n + 0.0).to_bits());
                same.push(*known.entry(key).or_insert_with(|| {
                    let pairs = part.joints[i].into_iter().zip(part.weights[i]);
                    points.push(*point);
                    holds.push(pairs.filter(|(_, hold)| *hold > 0.0).collect::<Vec<_>>());
                    points.len() - 1
                }));
            }
            for corners in part.indices.as_chunks::<3>().0 {
                let at = |i: usize| same[start + corners[i] as usize] as u32;
                for (a, b) in [(at(0), at(1)), (at(1), at(2)), (at(2), at(0))] {
                    if a != b {
                        pairs.extend([[a, b], [b, a]]);
                    }
                }
            }
        }
        pairs.sort_unstable();
        pairs.dedup();
        let mut begins = vec![0; points.len() + 1];
        for [from, _] in &pairs {
            begins[*from as usize + 1] += 1;
        }
        for i in 1..begins.len() {
            begins[i] += begins[i - 1];
        }
        let free = holds.iter().map(|holds: &Vec<(u16, f32)>| {
            freedom(holds.iter().map(|(joint, hold)| (joint, hold)), soft)
        });
        Self {
            free: free.collect(),
            same,
            points,
            holds,
            beside: pairs.into_iter().map(|[_, to]| to).collect(),
            begins,
            joints: soft.len(),
        }
    }

    fn beside(&self, at: usize) -> &[u32] {
        &self.beside[self.begins[at]..self.begins[at + 1]]
    }

    /// How many small steps average as far as `reach` on this skin.
    fn steps(&self, reach: f32) -> usize {
        let (mut long, mut count) = (0.0_f64, 0_u32);
        for at in (0..self.points.len()).filter(|at| self.free[*at] > 0.5) {
            for to in self.beside(at) {
                long += f64::from(self.points[at].distance(self.points[*to as usize]));
                count += 1;
            }
        }
        if count == 0 {
            return 0;
        }
        let edge = (long / f64::from(count)) as f32;
        let steps = (reach / edge.max(1e-6)).powi(2) / STEP;
        steps.clamp(STEPS.0, STEPS.1).round() as usize
    }

    /// One bone's averages, where it has any.
    fn spread(&self, joint: usize, steps: usize) -> Vec<(u32, Vec4)> {
        let mut now = vec![Vec4::ZERO; self.points.len()];
        let mut there = vec![false; self.points.len()];
        let mut list: Vec<u32> = Vec::new();
        for (at, holds) in self.holds.iter().enumerate() {
            for (_, hold) in holds.iter().filter(|(j, _)| usize::from(*j) == joint) {
                now[at] += self.points[at].extend(1.0) * *hold;
                if !std::mem::replace(&mut there[at], true) {
                    list.push(at as u32);
                }
            }
        }
        let mut next = Vec::new();
        let mut edge = 0;
        for _ in 0..steps {
            // It reaches one point further with every step.
            let end = list.len();
            for i in edge..end {
                for &to in self.beside(list[i] as usize) {
                    if self.free[to as usize] > 0.0
                        && !std::mem::replace(&mut there[to as usize], true)
                    {
                        list.push(to);
                    }
                }
            }
            edge = end;
            next.clear();
            next.extend(list.iter().map(|&at| {
                let at = at as usize;
                let (own, beside) = (now[at], self.beside(at));
                let by = STEP * self.free[at];
                if by == 0.0 || beside.is_empty() {
                    return own;
                }
                let sum: Vec4 = beside.iter().map(|&to| now[to as usize]).sum();
                own + (sum / beside.len() as f32 - own) * by
            }));
            for (at, value) in list.iter().zip(&next) {
                now[*at as usize] = *value;
            }
        }
        list.into_iter().map(|at| (at, now[at as usize])).collect()
    }

    /// For every point of the parts, in their order.
    fn held(&self, reach: f32) -> Vec<Held> {
        let steps = self.steps(reach);
        let mut used = vec![false; self.joints];
        for (joint, _) in self.holds.iter().flatten() {
            used[usize::from(*joint)] = true;
        }
        let used: Vec<usize> = (0..self.joints).filter(|joint| used[*joint]).collect();
        let workers = std::thread::available_parallelism().map_or(1, |n| n.get().min(8));
        let next = std::sync::atomic::AtomicUsize::new(0);
        let work = || {
            let mut done = Vec::new();
            loop {
                let at = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some(&joint) = used.get(at) else {
                    return done;
                };
                done.push((joint, self.spread(joint, steps)));
            }
        };
        let mut spread: Vec<(usize, Vec<(u32, Vec4)>)> = std::thread::scope(|scope| {
            let all: Vec<_> = (0..workers).map(|_| scope.spawn(work)).collect();
            all.into_iter()
                .flat_map(|one| one.join().unwrap_or_default())
                .collect()
        });
        spread.sort_unstable_by_key(|(joint, _)| *joint);
        let mut shares: Vec<Vec<(u16, Vec4)>> = vec![Vec::new(); self.points.len()];
        for (joint, values) in spread {
            for (at, value) in values.into_iter().filter(|(_, value)| value.w > 0.0) {
                shares[at as usize].push((joint as u16, value));
            }
        }
        let held: Vec<Held> = shares.into_iter().map(strongest).collect();
        self.same.iter().map(|at| held[*at]).collect()
    }
}

/// The strongest bones. The rest fade out: cut off, they would leave ledges in the skin.
fn strongest(mut shares: Vec<(u16, Vec4)>) -> Held {
    shares.sort_by(|a, b| b.1.w.total_cmp(&a.1.w));
    let least = shares.get(HOLDS).map_or(0.0, |(_, share)| share.w);
    let mut held = Held::default();
    let kept = shares.iter().take(HOLDS);
    let whole: f32 = kept.clone().map(|(_, share)| share.w - least).sum();
    // With all alike there is nothing to fade.
    let (least, whole) = if whole > 1e-4 {
        (least, whole)
    } else {
        (0.0, kept.clone().map(|(_, share)| share.w).sum::<f32>())
    };
    for (i, (joint, share)) in kept.enumerate() {
        held.joints[i] = *joint;
        held.shares[i] = (*share * ((share.w - least) / share.w / whole)).to_array();
    }
    held
}
