//! transform.rs
//! Godot's 2D transform: two axis columns and an origin, the same layout
//! as `Transform2D` in Godot. A point maps to `x * p.0 + y * p.1 + origin`.

use std::ops::Mul;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Transform2D {
    pub x: (f64, f64),
    pub y: (f64, f64),
    pub origin: (f64, f64),
}

/// 20.12 fixed point, the format the runtime uses (`fx32`).
pub const FX_ONE: i32 = 1 << 12;

pub fn to_fx(v: f64) -> i32 {
    (v * FX_ONE as f64).round() as i32
}

impl Transform2D {
    pub const IDENTITY: Transform2D = Transform2D {
        x: (1.0, 0.0),
        y: (0.0, 1.0),
        origin: (0.0, 0.0),
    };

    /// Godot's `Transform2D(rotation, scale, skew, position)`. Angles are
    /// in radians, as Godot stores them in .tscn files.
    pub fn new(rotation: f64, scale: (f64, f64), skew: f64, position: (f64, f64)) -> Self {
        Transform2D {
            x: (rotation.cos() * scale.0, rotation.sin() * scale.0),
            y: (
                -(rotation + skew).sin() * scale.1,
                (rotation + skew).cos() * scale.1,
            ),
            origin: position,
        }
    }

    pub fn apply(&self, p: (f64, f64)) -> (f64, f64) {
        (
            self.x.0 * p.0 + self.y.0 * p.1 + self.origin.0,
            self.x.1 * p.0 + self.y.1 * p.1 + self.origin.1,
        )
    }

    /// The same transform without its translation.
    pub fn linear(&self) -> Transform2D {
        Transform2D {
            origin: (0.0, 0.0),
            ..*self
        }
    }

    /// The four linear entries as 20.12 fixed point: x.0, x.1, y.0, y.1.
    pub fn linear_fx(&self) -> [i32; 4] {
        [
            to_fx(self.x.0),
            to_fx(self.x.1),
            to_fx(self.y.0),
            to_fx(self.y.1),
        ]
    }

    /// True when the transform only moves things: no rotation, scale or skew,
    /// once rounded to the fixed point the DS uses.
    pub fn is_translation(&self) -> bool {
        self.linear_fx() == [FX_ONE, 0, 0, FX_ONE]
    }
}

impl Mul for Transform2D {
    type Output = Transform2D;

    /// `self * rhs` applies `rhs` first, like Godot's `parent * child`.
    fn mul(self, rhs: Transform2D) -> Transform2D {
        let lin = |v: (f64, f64)| {
            (
                self.x.0 * v.0 + self.y.0 * v.1,
                self.x.1 * v.0 + self.y.1 * v.1,
            )
        };
        Transform2D {
            x: lin(rhs.x),
            y: lin(rhs.y),
            origin: self.apply(rhs.origin),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::FRAC_PI_2;

    fn close(a: (f64, f64), b: (f64, f64)) -> bool {
        (a.0 - b.0).abs() < 1e-9 && (a.1 - b.1).abs() < 1e-9
    }

    #[test]
    fn rotation_turns_clockwise_on_screen() {
        // Godot's y axis points down, so +90 degrees turns +x into +y.
        let t = Transform2D::new(FRAC_PI_2, (1.0, 1.0), 0.0, (0.0, 0.0));
        assert!(close(t.apply((1.0, 0.0)), (0.0, 1.0)));
    }

    #[test]
    fn parent_then_child() {
        let parent = Transform2D::new(FRAC_PI_2, (1.0, 1.0), 0.0, (64.0, 140.0));
        let child = Transform2D::new(0.0, (1.0, 1.0), 0.0, (32.0, 0.0));
        assert!(close((parent * child).origin, (64.0, 172.0)));
    }

    #[test]
    fn scale_and_skew() {
        let t = Transform2D::new(0.0, (2.0, 3.0), 0.0, (0.0, 0.0));
        assert!(close(t.apply((1.0, 1.0)), (2.0, 3.0)));
        let s = Transform2D::new(0.0, (1.0, 1.0), 0.5, (0.0, 0.0));
        assert!(close(s.y, (-(0.5f64).sin(), (0.5f64).cos())));
    }

    #[test]
    fn translation_only() {
        assert!(Transform2D::new(0.0, (1.0, 1.0), 0.0, (5.0, 5.0)).is_translation());
        assert!(!Transform2D::new(0.1, (1.0, 1.0), 0.0, (5.0, 5.0)).is_translation());
    }
}
