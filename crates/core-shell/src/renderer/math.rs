//! Pure-Rust 3D math primitives for projection, camera transforms, shading, and tone mapping.

use std::ops::{Add, Sub};

use chromaturm_core::Vec3;

/// Compact 3D float vector with algebraic helpers for the software rasterizer.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Vec3f {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl Vec3f {
    pub const ZERO: Self = Self::new(0.0, 0.0, 0.0);
    pub const ONE: Self = Self::new(1.0, 1.0, 1.0);
    pub const X: Self = Self::new(1.0, 0.0, 0.0);
    pub const Y: Self = Self::new(0.0, 1.0, 0.0);
    pub const Z: Self = Self::new(0.0, 0.0, 1.0);

    #[inline]
    pub const fn new(x: f32, y: f32, z: f32) -> Self {
        Self { x, y, z }
    }

    #[inline]
    pub const fn splat(v: f32) -> Self {
        Self { x: v, y: v, z: v }
    }

    #[inline]
    pub fn scale(self, s: f32) -> Self {
        Self::new(self.x * s, self.y * s, self.z * s)
    }

    #[inline]
    pub fn mul_comp(self, rhs: Self) -> Self {
        Self::new(self.x * rhs.x, self.y * rhs.y, self.z * rhs.z)
    }

    #[inline]
    pub fn dot(self, rhs: Self) -> f32 {
        self.x * rhs.x + self.y * rhs.y + self.z * rhs.z
    }

    #[inline]
    pub fn cross(self, rhs: Self) -> Self {
        Self::new(
            self.y * rhs.z - self.z * rhs.y,
            self.z * rhs.x - self.x * rhs.z,
            self.x * rhs.y - self.y * rhs.x,
        )
    }

    #[inline]
    pub fn length_sq(self) -> f32 {
        self.dot(self)
    }

    #[inline]
    pub fn length(self) -> f32 {
        self.length_sq().sqrt()
    }

    #[inline]
    pub fn normalize(self) -> Self {
        let len = self.length();
        if len > 1e-8 {
            self.scale(1.0 / len)
        } else {
            Self::ZERO
        }
    }

    #[inline]
    pub fn lerp(self, rhs: Self, t: f32) -> Self {
        Self::new(
            self.x + (rhs.x - self.x) * t,
            self.y + (rhs.y - self.y) * t,
            self.z + (rhs.z - self.z) * t,
        )
    }

    #[inline]
    pub fn clamp(self, min: f32, max: f32) -> Self {
        Self::new(
            self.x.clamp(min, max),
            self.y.clamp(min, max),
            self.z.clamp(min, max),
        )
    }

    #[inline]
    pub fn max_comp(self) -> f32 {
        self.x.max(self.y).max(self.z)
    }
}

impl Add for Vec3f {
    type Output = Self;

    #[inline]
    fn add(self, rhs: Self) -> Self::Output {
        Self::new(self.x + rhs.x, self.y + rhs.y, self.z + rhs.z)
    }
}

impl Sub for Vec3f {
    type Output = Self;

    #[inline]
    fn sub(self, rhs: Self) -> Self::Output {
        Self::new(self.x - rhs.x, self.y - rhs.y, self.z - rhs.z)
    }
}

impl From<Vec3> for Vec3f {
    #[inline]
    fn from(v: Vec3) -> Self {
        Self::new(v.x, v.y, v.z)
    }
}

impl From<[f32; 3]> for Vec3f {
    #[inline]
    fn from(v: [f32; 3]) -> Self {
        Self::new(v[0], v[1], v[2])
    }
}

/// Homogeneous 4D vector for clip-space transformations.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Vec4f {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub w: f32,
}

impl Vec4f {
    #[inline]
    pub const fn new(x: f32, y: f32, z: f32, w: f32) -> Self {
        Self { x, y, z, w }
    }

    #[inline]
    pub fn lerp(self, rhs: Self, t: f32) -> Self {
        Self::new(
            self.x + (rhs.x - self.x) * t,
            self.y + (rhs.y - self.y) * t,
            self.z + (rhs.z - self.z) * t,
            self.w + (rhs.w - self.w) * t,
        )
    }
}

/// Column-major 4x4 matrix matching `wgpu` / right-handed `[0, 1]` depth conventions.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mat4 {
    pub cols: [[f32; 4]; 4],
}

impl Mat4 {
    /// Right-handed perspective projection matrix mapping view depth `[near, far]` to `[0, 1]`.
    pub fn perspective_rh(fov_y_rad: f32, aspect: f32, near: f32, far: f32) -> Self {
        let f = 1.0 / (fov_y_rad * 0.5).tan();
        let inv_range = 1.0 / (near - far);
        Self {
            cols: [
                [f / aspect, 0.0, 0.0, 0.0],
                [0.0, f, 0.0, 0.0],
                [0.0, 0.0, far * inv_range, -1.0],
                [0.0, 0.0, far * near * inv_range, 0.0],
            ],
        }
    }

    /// Right-handed camera view matrix looking from `eye` toward `target` with world `up`.
    pub fn look_at_rh(eye: Vec3f, target: Vec3f, up: Vec3f) -> Self {
        let f = target.sub(eye).normalize();
        let s = f.cross(up).normalize();
        let u = s.cross(f);

        Self {
            cols: [
                [s.x, u.x, -f.x, 0.0],
                [s.y, u.y, -f.y, 0.0],
                [s.z, u.z, -f.z, 0.0],
                [-s.dot(eye), -u.dot(eye), f.dot(eye), 1.0],
            ],
        }
    }

    #[inline]
    pub fn mul_mat4(self, rhs: Self) -> Self {
        let mut out = [[0.0_f32; 4]; 4];
        for (c, out_col) in out.iter_mut().enumerate() {
            let b = rhs.cols[c];
            for r in 0..4 {
                out_col[r] = self.cols[0][r] * b[0]
                    + self.cols[1][r] * b[1]
                    + self.cols[2][r] * b[2]
                    + self.cols[3][r] * b[3];
            }
        }
        Self { cols: out }
    }

    #[inline]
    pub fn mul_vec4(self, v: Vec4f) -> Vec4f {
        Vec4f::new(
            self.cols[0][0] * v.x
                + self.cols[1][0] * v.y
                + self.cols[2][0] * v.z
                + self.cols[3][0] * v.w,
            self.cols[0][1] * v.x
                + self.cols[1][1] * v.y
                + self.cols[2][1] * v.z
                + self.cols[3][1] * v.w,
            self.cols[0][2] * v.x
                + self.cols[1][2] * v.y
                + self.cols[2][2] * v.z
                + self.cols[3][2] * v.w,
            self.cols[0][3] * v.x
                + self.cols[1][3] * v.y
                + self.cols[2][3] * v.z
                + self.cols[3][3] * v.w,
        )
    }
}

/// Narkowicz ACES filmic tone-mapping approximation for linear HDR RGB.
#[inline]
pub fn aces_tonemap(hdr: Vec3f) -> Vec3f {
    let map = |x: f32| {
        let x = x.max(0.0);
        let num = x * (2.51 * x + 0.03);
        let den = x * (2.43 * x + 0.59) + 0.14;
        (num / den).clamp(0.0, 1.0)
    };
    Vec3f::new(map(hdr.x), map(hdr.y), map(hdr.z))
}

/// Converts a linear `[0, 1]` channel to sRGB-encoded `u8`.
#[inline]
pub fn linear_to_srgb_u8(linear: f32) -> u8 {
    let c = linear.clamp(0.0, 1.0);
    let srgb = if c <= 0.003_130_8 {
        12.92 * c
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    };
    (srgb * 255.0 + 0.5).clamp(0.0, 255.0) as u8
}

#[inline]
pub fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn perspective_maps_near_to_zero_and_far_to_one() {
        let proj = Mat4::perspective_rh(60.0_f32.to_radians(), 16.0 / 9.0, 0.5, 100.0);
        let near_clip = proj.mul_vec4(Vec4f::new(0.0, 0.0, -0.5, 1.0));
        let far_clip = proj.mul_vec4(Vec4f::new(0.0, 0.0, -100.0, 1.0));

        assert!((near_clip.z / near_clip.w).abs() < 1e-5);
        assert!((far_clip.z / far_clip.w - 1.0).abs() < 1e-5);
    }

    #[test]
    fn look_at_places_target_in_front_of_camera() {
        let view = Mat4::look_at_rh(
            Vec3f::new(10.0, 8.0, 10.0),
            Vec3f::new(0.0, 0.0, 0.0),
            Vec3f::Y,
        );
        let p = view.mul_vec4(Vec4f::new(0.0, 0.0, 0.0, 1.0));
        assert!(p.x.abs() < 1e-4);
        assert!(p.y.abs() < 1e-4);
        assert!(p.z < -10.0);
    }
}
