pub const FORMATS: &[&str] = &["Super 8", "16 mm", "35 mm", "70 mm"];

pub const SUPER_8: u32 = 0;
const MM_35: u32 = 2;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Track {
    None,
    Light([f32; 2]),
    Stripes,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Film {
    pub width: f32,
    pub hole_pitch: f32,
    pub holes: u32,
    pub hole: [f32; 4],
    pub hole_phase: f32,
    pub gate: [f32; 4],
    pub sound_gate: Option<[f32; 3]>,
    pub wide: Option<(u32, f32)>,
    pub both_sides: bool,
    pub band: [f32; 2],
    pub right_band: Option<f32>,
    pub track: Track,
}

const FILMS: [Film; 4] = [
    Film {
        width: 7.975,
        hole_pitch: 4.234,
        holes: 1,
        hole: [0.914, 1.143, 0.13, 0.51],
        hole_phase: 0.5,
        gate: [4.37, 5.79, 4.01, 0.14],
        sound_gate: None,
        wide: None,
        both_sides: false,
        band: [0.36, 0.86],
        right_band: None,
        track: Track::None,
    },
    Film {
        width: 15.95,
        hole_pitch: 7.62,
        holes: 1,
        hole: [1.829, 1.27, 0.25, 0.9],
        hole_phase: 0.0,
        gate: [7.98, 10.26, 7.3, 0.18],
        sound_gate: None,
        wide: None,
        both_sides: true,
        band: [1.02, 1.2],
        right_band: Some(13.72),
        track: Track::Light([14.4, 0.78]),
    },
    Film {
        width: 34.975,
        hole_pitch: 4.75,
        holes: 4,
        hole: [2.794, 1.981, 0.51, 2.01],
        hole_phase: 0.5,
        gate: [17.49, 24.6, 18.2, 0.55],
        sound_gate: Some([19.0, 21.7, 16.0]),
        wide: None,
        both_sides: true,
        band: [0.28, 1.5],
        right_band: Some(33.2),
        track: Track::Light([6.35, 0.92]),
    },
    Film {
        width: 69.95,
        hole_pitch: 4.75,
        holes: 5,
        hole: [2.794, 1.981, 0.51, 5.46],
        hole_phase: 0.5,
        gate: [34.975, 52.63, 23.01, 0.6],
        sound_gate: Some([34.975, 48.56, 22.1]),
        wide: Some((15, 70.41)),
        both_sides: true,
        band: [1.35, 2.7],
        right_band: Some(65.9),
        track: Track::Stripes,
    },
];

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shape {
    pub film: Film,
    pub pitch: f32,
    pub holes: u32,
    pub gate: [f32; 4],
    pub both_sides: bool,
    pub right_band: Option<f32>,
    pub track: Track,
}

impl Shape {
    #[must_use]
    pub fn of(format: u32, across: bool, sound: bool) -> Self {
        let film = FILMS[(format as usize).min(FILMS.len() - 1)];
        let single = film.holes == 1;
        let track = match sound && !across {
            true => film.track,
            false => Track::None,
        };
        let sounds = track != Track::None;
        let [middle, wide, _, corner] = film.gate;
        let mut holes = film.holes;
        let mut gate = film.gate;
        if let Some([middle, wide, long]) = film.sound_gate.filter(|_| sounds) {
            gate = [middle, wide, long, corner];
        }
        if across {
            if let Some((wide_holes, length)) = film.wide {
                holes = wide_holes;
                gate = [middle, wide, length, corner];
            } else {
                let stills = format == MM_35;
                let tall = if stills { 24.0 } else { wide };
                holes = ((tall * 1.52 / film.hole_pitch).round() as u32).max(1);
                let pitch = holes as f32 * film.hole_pitch;
                gate = match stills {
                    true => [film.width / 2.0, tall, pitch - 2.0, corner * 0.5],
                    false => [middle, tall, pitch * 0.945, corner * 0.5],
                };
            }
        }
        Self {
            film,
            pitch: holes as f32 * film.hole_pitch,
            holes,
            gate,
            both_sides: film.both_sides && !(sounds && single),
            right_band: film.right_band.filter(|_| !(sounds && single)),
            track,
        }
    }

    #[must_use]
    pub fn gate_upright(&self, across: bool) -> [f32; 2] {
        let [_, wide, long, _] = self.gate;
        if across {
            [long, wide]
        } else {
            [wide, long]
        }
    }
}
