use bytemuck::{Pod, Zeroable};

use super::emit_plan::Pose;
use super::settings::Settings;
use crate::camera::Place;

type V = [f32; 3];

#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Default, Pod, Zeroable)]
pub struct Rows(pub [[f32; 4]; 3]);

impl Rows {
    #[must_use]
    pub fn metres(p: &Place, ppm: f64) -> Self {
        const SIDE: [f64; 3] = [1.0, -1.0, -1.0];
        let t = [p.t.0, p.t.1, p.t.2];
        Self([0, 1, 2].map(|r| {
            let across = [0, 1, 2].map(|c| (SIDE[r] * p.m[r][c] * SIDE[c]) as f32);
            let by = (SIDE[r] * t[r] / ppm.max(1e-6)) as f32;
            [across[0], across[1], across[2], by]
        }))
    }

    #[must_use]
    pub fn vector(&self, v: V) -> V {
        self.0.map(|r| r[0] * v[0] + r[1] * v[1] + r[2] * v[2])
    }

    #[must_use]
    pub fn point(&self, p: V) -> V {
        self.0
            .map(|r| r[0] * p[0] + r[1] * p[1] + r[2] * p[2] + r[3])
    }

    fn direction(&self, v: V) -> V {
        let v = self.vector(v);
        let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        if len > 0.0 {
            v.map(|c| c / len)
        } else {
            v
        }
    }

    fn scale(&self) -> f32 {
        let side = |c: usize| self.0.iter().map(|r| r[c] * r[c]).sum::<f32>().sqrt();
        (side(0) + side(1) + side(2)) / 3.0
    }
}

impl Settings {
    pub fn carried_by(&mut self, [from, to]: [Rows; 2]) {
        self.carried = 1;
        self.carry_from = from;
        self.carry_to = to;
        for slot in self.force_slots.iter_mut().filter(|f| f.what != 0) {
            slot.at = from.point(slot.at);
            slot.towards = from.direction(slot.towards);
        }
    }

    pub fn carried_over(&mut self, at: f64, over: f64) {
        self.carry_at = at as f32;
        self.carry_over = over as f32;
    }

    fn carry_when(&self, t: f64) -> Option<Rows> {
        if self.carried == 0 {
            return None;
        }
        let f = if self.carry_over > 0.0 {
            ((t - f64::from(self.carry_at)) / f64::from(self.carry_over)).clamp(-1.0, 1.0) as f32
        } else {
            0.0
        };
        let (a, b) = (self.carry_from.0, self.carry_to.0);
        Some(Rows([0, 1, 2].map(|r| {
            [0, 1, 2, 3].map(|c| a[r][c] + (b[r][c] - a[r][c]) * f)
        })))
    }

    #[must_use]
    pub fn carried_pose(&self, t: f64, p: Pose) -> Pose {
        let Some(by) = self.carry_when(t) else {
            return p;
        };
        Pose {
            pos: by.point(p.pos),
            dir: by.direction(p.dir),
            axis: by.direction(p.axis),
            end: by.point(p.end),
        }
    }

    #[must_use]
    pub fn emitter(&self) -> V {
        if self.carried == 0 {
            self.origin
        } else {
            self.carry_from.point(self.origin)
        }
    }

    #[must_use]
    pub fn carried_line(&self, line: &[[f32; 4]]) -> Option<Vec<[f32; 4]>> {
        if self.carried == 0 {
            return None;
        }
        let k = self.carry_from.scale();
        let put = |&[x, y, z, along]: &[f32; 4]| {
            let [x, y, z] = self.carry_from.point([x, y, z]);
            [x, y, z, along * k]
        };
        Some(line.iter().map(put).collect())
    }
}
