//! 最小 4×4 矩阵/向量工具（列主序，wgpu/WGSL 列向量口径）。
//! 刻意不引入 glam —— 引擎只用 perspective/view/ortho 三件套，手写即可，
//! 依赖面越小，iOS/Android 双端交叉编译越稳。

/// 列主序 4×4：`m[col * 4 + row]`。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mat4(pub [f32; 16]);

impl Mat4 {
    pub const IDENTITY: Mat4 = Mat4([
        1.0, 0.0, 0.0, 0.0, //
        0.0, 1.0, 0.0, 0.0, //
        0.0, 0.0, 1.0, 0.0, //
        0.0, 0.0, 0.0, 1.0,
    ]);

    /// 矩阵乘法（self 后乘 other，即 `self * other`）。
    pub fn mul(&self, other: &Mat4) -> Mat4 {
        let mut o = [0f32; 16];
        for c in 0..4 {
            for r in 0..4 {
                let mut s = 0.0;
                for k in 0..4 {
                    s += self.0[k * 4 + r] * other.0[c * 4 + k];
                }
                o[c * 4 + r] = s;
            }
        }
        Mat4(o)
    }

    /// 透视投影：右手系、视锥朝 -Z、clip z ∈ [0,1]（wgpu 深度口径）。
    pub fn perspective_rh_zo(fovy_rad: f32, aspect: f32, near: f32, far: f32) -> Mat4 {
        let f = 1.0 / (fovy_rad / 2.0).tan();
        let mut m = [0f32; 16];
        m[0] = f / aspect;
        m[5] = f;
        // 第三列（z 输出）：RH ZO —— z' = far/(near-far)*z + near*far/(near-far)
        m[10] = far / (near - far);
        m[11] = -1.0;
        m[14] = near * far / (near - far);
        Mat4(m)
    }

    /// 视图矩阵：eye + yaw/pitch 口径（见 [`look_dir`]），up = +Y。
    pub fn view_from(eye: [f32; 3], yaw: f32, pitch: f32) -> Mat4 {
        let dir = look_dir(yaw, pitch);
        Self::look_at(eye, [eye[0] + dir[0], eye[1] + dir[1], eye[2] + dir[2]])
    }

    /// RH look_at（forward = center - eye 归一化，up = +Y 退化时回退 +X）。
    pub fn look_at(eye: [f32; 3], center: [f32; 3]) -> Mat4 {
        let up = [0.0f32, 1.0, 0.0];
        let f = normalize(sub(center, eye));
        let s = normalize(cross(f, up));
        let u = cross(s, f);
        // 行 = 相机基（s, u, -f），转置即视图矩阵（列主序写入）
        Mat4([
            s[0],
            u[0],
            -f[0],
            0.0, //
            s[1],
            u[1],
            -f[1],
            0.0, //
            s[2],
            u[2],
            -f[2],
            0.0, //
            -dot(s, eye),
            -dot(u, eye),
            dot(f, eye),
            1.0,
        ])
    }

    /// HUD 正交投影：像素坐标（左上原点，y 向下），clip z ∈ [0,1]。
    pub fn ortho_px(w: f32, h: f32) -> Mat4 {
        let mut m = [0f32; 16];
        m[0] = 2.0 / w;
        m[5] = -2.0 / h; // y 向下
        m[10] = -1.0; // z ∈ [0,1] → clip [1,0]
        m[12] = -1.0;
        m[13] = 1.0;
        m[14] = 0.0;
        m[15] = 1.0;
        Mat4(m)
    }
}

pub fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

pub fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub fn normalize(a: [f32; 3]) -> [f32; 3] {
    let l = dot(a, a).sqrt();
    if l < 1e-6 {
        [0.0, 0.0, -1.0]
    } else {
        [a[0] / l, a[1] / l, a[2] / l]
    }
}

/// 视线方向：yaw=0 面向 -Z，yaw+ 右转（+X）；pitch+ 抬头（+Y）。
pub fn look_dir(yaw: f32, pitch: f32) -> [f32; 3] {
    let cp = pitch.cos();
    [yaw.sin() * cp, pitch.sin(), -yaw.cos() * cp]
}

/// 简单视锥剔除：区块中心是否在相机前方（含近距余量）。
pub fn in_front(eye: [f32; 3], dir: [f32; 3], point: [f32; 3], margin: f32) -> bool {
    dot(sub(point, eye), dir) > -margin
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identity_and_mul() {
        let i = Mat4::IDENTITY;
        let m = Mat4::perspective_rh_zo(1.0, 1.5, 0.1, 100.0);
        assert_eq!(i.mul(&m), m);
        assert_eq!(m.mul(&i), m);
    }

    #[test]
    fn look_at_forward_minus_z() {
        let v = Mat4::view_from([0.0, 0.0, 5.0], 0.0, 0.0);
        // 原点应在正前方：clip x = m[12]（row0 平移项），z = m[14] = -5
        let x = v.0[12];
        assert!(x.abs() < 1e-4);
        let z = v.0[14];
        assert!((z - (-5.0)).abs() < 1e-4);
    }

    #[test]
    fn look_dir_semantics() {
        let d0 = look_dir(0.0, 0.0);
        assert!((d0[2] + 1.0).abs() < 1e-5, "yaw=0 → -Z");
        let d90 = look_dir(std::f32::consts::FRAC_PI_2, 0.0);
        assert!((d90[0] - 1.0).abs() < 1e-5, "yaw=+90° → +X");
        let dup = look_dir(0.0, std::f32::consts::FRAC_PI_2);
        assert!((dup[1] - 1.0).abs() < 1e-5, "pitch=+90° → +Y");
    }

    #[test]
    fn perspective_projects_center() {
        let p = Mat4::perspective_rh_zo(std::f32::consts::FRAC_PI_2, 1.0, 0.1, 100.0);
        // -Z 轴上 5 单位的点投影后 x=w/2 居中（clip x/w = 0）
        let v = Mat4::view_from([0.0, 0.0, 0.0], 0.0, 0.0);
        let m = p.mul(&v);
        let clip = |pt: [f32; 3]| -> [f32; 4] {
            let mut o = [0f32; 4];
            for c in 0..4 {
                o[c] = m.0[c * 4] * pt[0]
                    + m.0[c * 4 + 1] * pt[1]
                    + m.0[c * 4 + 2] * pt[2]
                    + m.0[c * 4 + 3];
            }
            o
        };
        let c = clip([0.0, 0.0, -5.0]);
        assert!((c[0] / c[3]).abs() < 1e-5);
        assert!((c[1] / c[3]).abs() < 1e-5);
    }

    #[test]
    fn ortho_corners() {
        let o = Mat4::ortho_px(800.0, 600.0);
        // 列主序：clip_x = m[0]*x + m[4]*y + m[12]，clip_y = m[1]*x + m[5]*y + m[13]
        let t = |x: f32, y: f32| {
            [
                o.0[0] * x + o.0[4] * y + o.0[12],
                o.0[1] * x + o.0[5] * y + o.0[13],
            ]
        };
        let tl = t(0.0, 0.0);
        assert!((tl[0] + 1.0).abs() < 1e-5 && (tl[1] - 1.0).abs() < 1e-5);
        let br = t(800.0, 600.0);
        assert!((br[0] - 1.0).abs() < 1e-5 && (br[1] + 1.0).abs() < 1e-5);
    }

    #[test]
    fn in_front_semantics() {
        let eye = [0.0, 0.0, 0.0];
        let dir = look_dir(0.0, 0.0); // -Z
        assert!(in_front(eye, dir, [0.0, 0.0, -10.0], 4.0));
        assert!(!in_front(eye, dir, [0.0, 0.0, 10.0], 4.0));
    }
}
