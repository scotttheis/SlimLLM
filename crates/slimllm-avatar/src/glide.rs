//! On the way from one value to another: gently, and without a stop at the places in between.

use glam::{Quat, Vec3};

/// A value that can be on its way: seen from it another one lies so far in these directions.
pub trait Glide: Copy {
    fn off(self, other: Self) -> [f32; 4];
    fn by(self, off: [f32; 4]) -> Self;

    fn mix(self, other: Self, part: f32) -> Self {
        self.by(self.off(other).map(|off| off * part))
    }
}

impl Glide for f32 {
    fn off(self, other: Self) -> [f32; 4] {
        [other - self, 0.0, 0.0, 0.0]
    }

    fn by(self, off: [f32; 4]) -> Self {
        self + off[0]
    }
}

impl Glide for Quat {
    fn off(self, other: Self) -> [f32; 4] {
        let turn = (self.inverse() * other).normalize();
        // The short way round.
        let turn = if turn.w < 0.0 { -turn } else { turn };
        let [x, y, z] = turn.to_scaled_axis().to_array();
        [x, y, z, 0.0]
    }

    fn by(self, [x, y, z, _]: [f32; 4]) -> Self {
        (self * Self::from_scaled_axis(Vec3::new(x, y, z))).normalize()
    }
}

/// Where the whole character stands: metres, and radians around itself.
pub type Stand = (Vec3, f32);

impl Glide for Stand {
    fn off(self, other: Self) -> [f32; 4] {
        (other.0 - self.0).extend(other.1 - self.1).to_array()
    }

    fn by(self, [x, y, z, turn]: [f32; 4]) -> Self {
        (self.0 + Vec3::new(x, y, z), self.1 + turn)
    }
}

/// On its way from one value to another; `None` is back to what the character does itself.
#[derive(Clone, Debug)]
pub struct Way<T> {
    pub from: T,
    pub to: Option<T>,
    /// It leaves towards the first and comes in from the second; without them it starts and
    /// stops there.
    pub leaves: Option<T>,
    pub comes: Option<T>,
    pub since: f32,
    pub long: f32,
    pub gentle: bool,
}

impl<T: Glide> Way<T> {
    /// Lets go: back to what the character does itself.
    pub fn back(from: T, long: f32) -> Self {
        Self {
            from,
            to: None,
            leaves: None,
            comes: None,
            since: 0.0,
            long,
            gentle: true,
        }
    }

    pub fn part(&self) -> f32 {
        (self.since / self.long.max(1e-4)).min(1.0)
    }

    pub fn done(&self) -> bool {
        self.since >= self.long
    }

    /// Gone back completely.
    pub fn over(&self) -> bool {
        self.to.is_none() && self.done()
    }

    pub fn now(&self, own: T) -> T {
        let (part, to) = (self.part(), self.to.unwrap_or(own));
        if part >= 1.0 {
            return to;
        }
        if !self.gentle {
            return self.from.mix(to, part);
        }
        // A curve through both ends (de Casteljau).
        let [a, b] = [self.leaves.unwrap_or(self.from), self.comes.unwrap_or(to)];
        let middle = a.mix(b, part);
        let first = self.from.mix(a, part).mix(middle, part);
        first.mix(middle.mix(b.mix(to, part), part), part)
    }

    /// Where the next way of `long` seconds leaves towards, to go on as fast as this one ends.
    pub fn goes_on(&self, long: f32) -> Option<T> {
        let (to, comes) = (self.to?, self.comes?);
        let by = long / self.long.max(1e-4);
        Some(to.by(comes.off(to).map(|off| off * by)))
    }
}

/// Where a way from `before` to `here` comes in from when it goes on to `after` without a stop.
/// Whatever turns round here stops here: nothing goes further than it was told to.
pub fn comes<T: Glide>(before: T, here: T, after: T, [long, next]: [f32; 2]) -> T {
    let ahead = here.off(after);
    // Seen from `here`, so that both are in the same directions.
    let behind = here.off(before);
    let mut back = [0.0; 4];
    for (back, (ahead, behind)) in back.iter_mut().zip(ahead.into_iter().zip(behind)) {
        let (came, goes) = (-behind / long, ahead / next);
        if came * goes > 0.0 {
            *back = -2.0 * came * goes / (came + goes) * long / 3.0;
        }
    }
    here.by(back)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Through four places on a circle and back, the speed never jumps and never is nothing.
    #[test]
    fn a_way_through_several_places_does_not_stop_at_them() {
        let places = [0.0_f32, 0.4, 1.0, 1.3].map(Quat::from_rotation_y);
        let long = 0.3;
        let mut last: Option<Way<Quat>> = None;
        let mut speeds = Vec::new();
        let mut at = places[0];
        for step in 1..places.len() {
            let here = places[step];
            let after = places.get(step + 1);
            let way = Way {
                from: places[step - 1],
                to: Some(here),
                leaves: last.as_ref().and_then(|way| way.goes_on(long)),
                comes: after.map(|after| comes(places[step - 1], here, *after, [long; 2])),
                since: 0.0,
                long,
                gentle: true,
            };
            for frame in 1..=30 {
                let mut way = way.clone();
                way.since = long * frame as f32 / 30.0;
                let now = way.now(here);
                speeds.push(at.angle_between(now) / (long / 30.0));
                at = now;
            }
            last = Some(way);
        }
        assert!(at.angle_between(places[3]) < 1e-3);
        let inner = &speeds[10..80];
        assert!(inner.iter().all(|speed| *speed > 0.8), "{inner:?}");
        let jump = speeds.windows(2).map(|two| (two[0] - two[1]).abs());
        assert!(jump.fold(0.0, f32::max) < 0.5, "{speeds:?}");
    }
}
