//! Where the viewer stands: turns around the character, and comes closer to its face.

use slimllm_avatar::glam::camera::rh::{proj::opengl::perspective, view::look_at_mat4};
use slimllm_avatar::glam::{Mat4, Quat, Vec3};
use slimllm_avatar::{Bounds, Travel};

/// Narrow, so faces keep their shape.
const VIEW_ANGLE: f32 = 25.0;
pub const MAX_TILT: f32 = 60.0;
/// Where the one light is, for the viewer: in front, above their right shoulder.
const LIGHT: Vec3 = Vec3::new(0.35, 0.6, 0.75);
pub const ZOOM: std::ops::RangeInclusive<f32> = 0.5..=6.0;
/// The narrowest picture that still holds both shoulders, as width by height.
const BODY_SHAPE: f32 = 0.55;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    /// Degrees around the character; 0 is its front, positive shows more of its left side.
    pub turn: f32,
    /// Degrees above level.
    pub tilt: f32,
    /// 1 shows head to knees; more is closer to the face, less shows the feet.
    pub zoom: f32,
    /// Where the character stands in the picture, away from the middle: 1 is half the
    /// picture's width to the right, or half its height up.
    pub shift: [f32; 2],
}

/// What the renderer needs to know about the viewer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub matrix: Mat4,
    pub eye: Vec3,
    /// From the character towards the light. It goes around with the viewer, so the side
    /// that is seen is never the dark one.
    pub light: Vec3,
    /// The viewer's right, up and back, in the room.
    pub facing: [Vec3; 3],
    /// Height of what is seen one metre away.
    pub span: f32,
    /// See [`Camera::shift`].
    pub shift: [f32; 2],
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            turn: 0.0,
            tilt: 0.0,
            zoom: 1.0,
            shift: [0.0; 2],
        }
    }
}

impl Camera {
    /// A drag of this many points; the character follows the pointer.
    pub fn drag(&mut self, x: f32, y: f32) {
        self.set(Some(self.turn - x * 0.5), Some(self.tilt + y * 0.3), None);
    }

    /// Moves the character over the picture, in parts of [`Camera::shift`].
    pub fn slide(&mut self, by: [f32; 2]) {
        self.place([0, 1].map(|side| Some(self.shift[side] + by[side])));
    }

    /// Puts the character there. Its middle stays inside the picture; from close by it may
    /// go further, so that every part of it can be brought into view.
    pub fn place(&mut self, at: [Option<f32>; 2]) {
        let most = self.farthest();
        for (now, new) in self.shift.iter_mut().zip(at) {
            let new = new.filter(|new| new.is_finite()).unwrap_or(*now);
            *now = new.clamp(-most, most);
        }
    }

    fn farthest(&self) -> f32 {
        self.zoom.max(1.0).powf(1.5)
    }

    /// Wheel movement in points.
    pub fn wheel(&mut self, by: f32) {
        self.set(None, None, Some(self.zoom * (by * 0.003).exp()));
    }

    /// Changes what is given, within the limits.
    pub fn set(&mut self, turn: Option<f32>, tilt: Option<f32>, zoom: Option<f32>) {
        let good = |value: Option<f32>, now: f32| value.filter(|v| v.is_finite()).unwrap_or(now);
        self.turn = (good(turn, self.turn) + 180.0).rem_euclid(360.0) - 180.0;
        self.tilt = good(tilt, self.tilt).clamp(-MAX_TILT, MAX_TILT);
        self.zoom = good(zoom, self.zoom).clamp(*ZOOM.start(), *ZOOM.end());
        self.place([None; 2]);
    }

    /// How far the character went in the room, for the viewer, since `before`; `view` is the
    /// one now, for a picture of this shape.
    pub fn moved(&self, before: &Self, view: &View, head: Vec3, shape: f32) -> Travel {
        let half = view.span * 0.5 * view.eye.distance(head);
        let [x, y] = [0, 1].map(|side| (self.shift[side] - before.shift[side]) * half);
        let right = Quat::from_rotation_y(self.turn.to_radians()) * Vec3::X;
        // The viewer going around it one way is the character turning the other way.
        let turn = (before.turn - self.turn + 180.0).rem_euclid(360.0) - 180.0;
        Travel {
            along: right * x * shape + Vec3::Y * y,
            turn: turn.to_radians(),
        }
    }

    /// How the viewer is turned around the character.
    pub fn around(&self) -> Quat {
        Quat::from_rotation_y(self.turn.to_radians())
    }

    /// The view for a picture of this shape (width by height).
    pub fn view(&self, bounds: &Bounds, shape: f32) -> View {
        let top = bounds.max.y;
        // A little room above the hair.
        let height = (top - bounds.knees).max(0.1) * 1.12;
        let middle = (top + bounds.knees) * 0.5;
        let aim = if self.zoom >= 1.0 {
            let face = (bounds.head.y + top) * 0.5;
            middle + (face - middle) * (1.0 - self.zoom.powf(-1.5))
        } else {
            let whole = (top + bounds.min.y) * 0.5;
            let out = (1.0 - self.zoom) / (1.0 - ZOOM.start());
            middle + (whole - middle) * out
        };
        let target = Vec3::new(0.0, aim, 0.0);
        let angle = VIEW_ANGLE.to_radians();
        let shape = shape.max(0.05);
        let narrow = (BODY_SHAPE / shape).max(1.0);
        let away = height * 0.5 / (angle * 0.5).tan() * narrow / self.zoom;
        let turn = Quat::from_rotation_y(self.turn.to_radians());
        let around = turn * Quat::from_rotation_x(-self.tilt.to_radians());
        let eye = target + around * Vec3::new(0.0, 0.0, away);
        let near = (away * 0.05).max(0.01);
        View {
            matrix: Mat4::from_translation(Vec3::new(self.shift[0], self.shift[1], 0.0))
                * perspective(angle, shape, near, away + 20.0)
                * look_at_mat4(eye, target, Vec3::Y),
            eye,
            light: turn * LIGHT.normalize(),
            facing: [around * Vec3::X, around * Vec3::Y, around * Vec3::Z],
            span: 2.0 * (angle * 0.5).tan(),
            shift: self.shift,
        }
    }
}

impl View {
    /// The place in the room under a point of the picture (-1 to 1, bottom to top), as far
    /// in front of `head` as half of what is seen there is high. So looking at the edge of
    /// the picture is the same turn of the eyes from close by and from far away.
    pub fn in_front(&self, head: Vec3, [x, y]: [f32; 2]) -> Vec3 {
        let back = self.matrix.inverse();
        let ahead = |x: f32, y: f32| back.project_point3(Vec3::new(x, y, 0.5)) - self.eye;
        let [middle_x, middle_y] = self.shift;
        let forward = ahead(middle_x, middle_y).normalize_or(Vec3::NEG_Z);
        let ray = ahead(x, y);
        let depth = (head - self.eye).dot(forward);
        let away = depth * (1.0 - self.span * 0.5);
        self.eye + ray * (away / ray.dot(forward).max(1e-6))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bounds() -> Bounds {
        Bounds {
            min: Vec3::new(-0.3, 0.0, -0.2),
            max: Vec3::new(0.3, 1.6, 0.2),
            head: Vec3::new(0.0, 1.4, 0.0),
            knees: 0.45,
        }
    }

    fn seen(camera: Camera, shape: f32, x: f32, y: f32) -> Vec3 {
        camera
            .view(&bounds(), shape)
            .matrix
            .project_point3(Vec3::new(x, y, 0.0))
    }

    #[test]
    fn it_opens_from_head_to_knees_in_any_shape_of_panel() {
        for shape in [0.3, 0.6, 1.0, 2.5] {
            let camera = Camera::default();
            let top = seen(camera, shape, 0.0, 1.6).y;
            assert!((0.2..1.0).contains(&top), "{shape}: {top}");
            assert!(seen(camera, shape, 0.0, 0.46).y > -1.0, "{shape}");
            assert!(seen(camera, shape, 0.28, 1.2).x < 1.0, "{shape}");
        }
    }

    #[test]
    fn closer_finds_the_face_and_further_the_feet() {
        let mut camera = Camera::default();
        camera.wheel(10_000.0);
        assert_eq!(camera.zoom, 6.0);
        assert!(seen(camera, 1.0, 0.0, 1.45).y.abs() < 0.6);
        camera.wheel(-10_000.0);
        assert_eq!(camera.zoom, 0.5);
        assert!(seen(camera, 1.0, 0.0, 0.0).y > -1.0);
    }

    #[test]
    fn a_drag_to_the_right_moves_the_front_to_the_right() {
        let mut camera = Camera::default();
        camera.drag(60.0, 0.0);
        let nose = camera
            .view(&bounds(), 1.0)
            .matrix
            .project_point3(Vec3::new(0.0, 1.4, 0.2));
        assert!(nose.x > 0.0);
        camera.drag(720.0, 9_999.0);
        assert!((-180.0..180.0).contains(&camera.turn));
        assert_eq!(camera.tilt, MAX_TILT);
        camera.set(Some(f32::NAN), None, None);
        assert!(camera.turn.is_finite());
    }

    #[test]
    fn sliding_moves_it_over_the_picture_and_never_out_of_it() {
        let mut camera = Camera::default();
        camera.set(Some(30.0), Some(10.0), None);
        let before = seen(camera, 0.7, 0.0, 1.0);
        camera.slide([0.5, -0.25]);
        let moved = seen(camera, 0.7, 0.0, 1.0) - before;
        assert!((moved - Vec3::new(0.5, -0.25, 0.0)).length() < 1e-4);
        camera.slide([f32::NAN, 9.0]);
        assert_eq!(camera.shift, [0.5, 1.0]);
        // Close by, the feet can be brought into view; further away it comes back in.
        camera.set(None, None, Some(6.0));
        camera.slide([0.0, 99.0]);
        assert!(seen(camera, 0.7, 0.0, 0.0).y > -1.0);
        camera.set(None, None, Some(1.0));
        assert_eq!(camera.shift, [0.5, 1.0]);
    }

    #[test]
    fn a_move_over_the_picture_is_a_move_in_the_room() {
        let before = Camera::default();
        let moved = |change: fn(&mut Camera)| {
            let mut camera = before;
            change(&mut camera);
            let head = bounds().head;
            camera.moved(&before, &camera.view(&bounds(), 0.7), head, 0.7)
        };
        assert_eq!(moved(|_| {}), Travel::default());
        let slid = moved(|camera| camera.slide([0.5, -0.5])).along;
        assert!((0.1..0.5).contains(&slid.x) && slid.y < -0.2, "{slid}");
        assert!(slid.z.abs() < 1e-6);
        // Seen from its left, the viewer's right is behind the character.
        let mut side = before;
        side.set(Some(90.0), None, None);
        let mut slid = side;
        slid.slide([0.5, 0.0]);
        let view = slid.view(&bounds(), 0.7);
        let along = slid.moved(&side, &view, bounds().head, 0.7).along;
        assert!(along.z < -0.1 && along.x.abs() < 1e-6, "{along}");
        // Dragged to the right its front goes to the right, and past the back it goes on.
        assert!(moved(|camera| camera.drag(20.0, 0.0)).turn > 0.1);
        let mut back = before;
        back.set(Some(179.0), None, None);
        let mut past = back;
        past.drag(-4.0, 0.0);
        let view = past.view(&bounds(), 0.7);
        let turn = past.moved(&back, &view, bounds().head, 0.7).turn;
        assert!((turn.to_degrees() + 2.0).abs() < 0.01, "{turn}");
    }

    #[test]
    fn a_point_of_the_picture_is_found_in_front_of_the_head() {
        let mut camera = Camera::default();
        for (turn, zoom) in [(0.0, 1.0), (40.0, 6.0), (-90.0, 0.5)] {
            camera.set(Some(turn), Some(10.0), Some(zoom));
            camera.place([Some(0.3), Some(-0.2)]);
            let view = camera.view(&bounds(), 0.7);
            let head = bounds().head;
            for at in [[0.0, 0.0], [0.8, -0.5], [-3.0, 1.0]] {
                let place = view.in_front(head, at);
                let seen = view.matrix.project_point3(place);
                assert!((seen.x - at[0]).abs() < 0.01 && (seen.y - at[1]).abs() < 0.01);
                assert!(view.eye.distance(place) > 0.0);
            }
            let middle = view.in_front(head, [0.3, -0.2]);
            assert!(
                middle.distance(view.eye) < head.distance(view.eye),
                "in front"
            );
        }
    }

    #[test]
    fn the_light_goes_around_with_the_viewer() {
        for turn in [0.0, 90.0, 180.0] {
            let mut camera = Camera::default();
            camera.set(Some(turn), None, None);
            let view = camera.view(&bounds(), 1.0);
            let towards = (view.eye - Vec3::new(0.0, view.eye.y, 0.0)).normalize();
            assert!(towards.dot(view.light) > 0.7, "{turn}");
            assert!(view.light.y > 0.5, "{turn}: still from above");
        }
    }
}
