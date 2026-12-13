use super::settings::Settings;

mod map;
mod overall;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PanelForce {
    pub kind: u32,
    pub offset: [f32; 3],
    pub direction: f32,
    pub tilt: f32,
    pub strength: f32,
    pub radius: f32,
    pub length: f32,
    pub falloff: f32,
    pub hold: f32,
    pub jitter: f32,
    pub draw_in: f32,
    pub rise: f32,
    pub fan: f32,
    pub swirl_size: f32,
    pub core: f32,
}

impl PanelForce {
    pub const DEFAULT: Self = Self {
        kind: 0,
        offset: [0.0; 3],
        direction: 0.0,
        tilt: 0.0,
        strength: 3000.0,
        radius: 300.0,
        length: 0.0,
        falloff: 100.0,
        hold: 0.0,
        jitter: 0.0,
        draw_in: 0.0,
        rise: 0.0,
        fan: 0.0,
        swirl_size: 33.333_332,
        core: 30.0,
    };

    #[must_use]
    pub fn gather(inline: &[Self], placed: &[Self]) -> [Self; 8] {
        let mut out = [Self::DEFAULT; 8];
        let all = inline.iter().chain(placed);
        for (slot, f) in out.iter_mut().zip(all.filter(|f| f.kind != 0)) {
            *slot = *f;
        }
        out
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PanelEvent {
    pub kind: u32,
    pub age: f32,
    pub count: f32,
    pub speed: f32,
    pub inherit: f32,
    pub size: f32,
    pub heat: f32,
    pub life: f32,
}

impl PanelEvent {
    pub const DEFAULT: Self = Self {
        kind: 0,
        age: 0.5,
        count: 3.0,
        speed: 600.0,
        inherit: 30.0,
        size: 60.0,
        heat: 0.0,
        life: 0.0,
    };
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Panel {
    pub scale: f32,
    pub amount: f32,
    pub launch_speed: f32,
    pub life_scale: f32,
    pub spread_scale: f32,
    pub particle_size: f32,
    pub colours: u32,
    pub hue: f32,
    pub heat_shift: f32,
    pub brightness_shift: f32,
    pub stir: f32,
    pub swirl_size: f32,
    pub lift: f32,
    pub calm: f32,
    pub coupling: f32,
    pub material: u32,
    pub rate: f32,
    pub start: f32,
    pub duration: f32,
    pub shape: u32,
    pub emitter_size: f32,
    pub box_size: [f32; 3],
    pub direction: f32,
    pub tilt: f32,
    pub spread: f32,
    pub fan_thickness: f32,
    pub speed: f32,
    pub speed_jitter: f32,
    pub inherit: f32,
    pub circle_spin: f32,
    pub circle_push: f32,
    pub opening_time: f32,
    pub opening_turns: f32,
    pub converge: bool,
    pub converge_distance: f32,
    pub converge_spiral: f32,
    pub shot_time: f32,
    pub shot_wobble: f32,
    pub shot_launch_burst: f32,
    pub shot_impact_burst: f32,
    pub shot_burst_speed: f32,
    pub emitter_speed: [f32; 3],
    pub orbit_radius: f32,
    pub life: f32,
    pub life_jitter: f32,
    pub size: f32,
    pub size_jitter: f32,
    pub size_at_birth: f32,
    pub size_at_death: f32,
    pub fade_in: f32,
    pub fade_out: f32,
    pub soft_edge: bool,
    pub ribbon_length: f32,
    pub ribbon_brightness: f32,
    pub ribbon_breadth: f32,
    pub ribbon_narrowing: f32,
    pub grain_trail_speed: f32,
    pub branch_speed: f32,
    pub ramp: [[f32; 3]; 4],
    pub ramp_at: [f32; 2],
    pub heat: f32,
    pub burning_offset: f32,
    pub cooling: f32,
    pub flame_tint: [f32; 3],
    pub tint_amount: f32,
    pub brightness: f32,
    pub white_core: f32,
    pub twinkle: f32,
    pub speed_tint_amount: f32,
    pub slow_colour: [f32; 3],
    pub fast_colour: [f32; 3],
    pub speed_brightness: f32,
    pub slow_speed: f32,
    pub fast_speed: f32,
    pub weight: f32,
    pub gravity: f32,
    pub wind_speed: f32,
    pub wind_direction: f32,
    pub wind_tilt: f32,
    pub turbulence: f32,
    pub turbulence_size: f32,
    pub turbulence_evolve: f32,
    pub turbulence_detail: f32,
    pub turbulence_curl: f32,
    pub turbulence_ramp: f32,
    pub rise_speed: f32,
    pub updraft_width: f32,
    pub emitter_swirl: f32,
    pub forces: [PanelForce; 8],
    pub simulated: bool,
    pub fit_box: bool,
    pub cells: f32,
    pub air_box: [f32; 3],
    pub atmos_shift: [f32; 3],
    pub box_follows: bool,
    pub blast: f32,
    pub blast_radius: f32,
    pub blast_time: f32,
    pub heat_source: f32,
    pub heat_source_size: f32,
    pub rise_strength: f32,
    pub heat_with_emitter: bool,
    pub swirls: f32,
    pub stirring: f32,
    pub stirring_size: f32,
    pub fine_detail: f32,
    pub fine_detail_size: f32,
    pub push: f32,
    pub atmos_heat: f32,
    pub wake: f32,
    pub damping: f32,
    pub atmos_cooling: f32,
    pub stirring_decay: f32,
    pub heat_flicker: f32,
    pub floor: bool,
    pub bounce: f32,
    pub bounce_jitter: f32,
    pub friction: f32,
    pub roughness: f32,
    pub shatter: f32,
    pub fragments: f32,
    pub reflections: bool,
    pub reflect_in: u32,
    pub reflection: f32,
    pub fresnel: f32,
    pub reflection_falloff: f32,
    pub reflection_blur: f32,
    pub map_affects: u32,
    pub invert_map: bool,
    pub show_only: u32,
    pub events: [PanelEvent; 2],
    pub time_speed: f32,
    pub real_time_blur: f32,
    pub warm_up: f32,
    pub show_flow: u32,
    pub flow_length: f32,
    pub flow_lines: f32,
}

impl Default for Panel {
    fn default() -> Self {
        Self {
            scale: 600.0,
            amount: 100.0,
            launch_speed: 100.0,
            life_scale: 100.0,
            spread_scale: 100.0,
            particle_size: 100.0,
            colours: 0,
            hue: 0.0,
            heat_shift: 0.0,
            brightness_shift: 0.0,
            stir: 100.0,
            swirl_size: 100.0,
            lift: 100.0,
            calm: 100.0,
            coupling: 100.0,
            material: 0,
            rate: 400.0,
            start: 0.0,
            duration: 0.0,
            shape: 0,
            emitter_size: 100.0,
            box_size: [100.0; 3],
            direction: 0.0,
            tilt: 0.0,
            spread: 180.0,
            fan_thickness: 100.0,
            speed: 300.0,
            speed_jitter: 30.0,
            inherit: 0.0,
            circle_spin: 0.0,
            circle_push: 15.0,
            opening_time: 0.0,
            opening_turns: 2.5,
            converge: false,
            converge_distance: 900.0,
            converge_spiral: 0.0,
            shot_time: 0.25,
            shot_wobble: 0.0,
            shot_launch_burst: 0.0,
            shot_impact_burst: 0.0,
            shot_burst_speed: 3600.0,
            emitter_speed: [0.0; 3],
            orbit_radius: 0.0,
            life: 3.0,
            life_jitter: 15.0,
            size: 4.0,
            size_jitter: 20.0,
            size_at_birth: 100.0,
            size_at_death: 100.0,
            fade_in: 0.0,
            fade_out: 20.0,
            soft_edge: false,
            ribbon_length: 0.0,
            ribbon_brightness: 60.0,
            ribbon_breadth: 100.0,
            ribbon_narrowing: 1.2,
            grain_trail_speed: 300.0,
            branch_speed: 3000.0,
            ramp: [
                [1.0, 0.75, 0.3],
                [1.0, 0.6, 0.2],
                [1.0, 0.45, 0.1],
                [1.0, 0.3, 0.05],
            ],
            ramp_at: [33.0, 66.0],
            heat: 60.0,
            burning_offset: 300.0,
            cooling: 50.0,
            flame_tint: [1.0, 0.08, 0.05],
            tint_amount: 0.0,
            brightness: 0.0,
            white_core: 0.0,
            twinkle: 0.0,
            speed_tint_amount: 0.0,
            slow_colour: [1.0, 0.22, 0.04],
            fast_colour: [0.55, 0.8, 1.0],
            speed_brightness: 0.0,
            slow_speed: 300.0,
            fast_speed: 3000.0,
            weight: 60.0,
            gravity: 0.0,
            wind_speed: 0.0,
            wind_direction: 90.0,
            wind_tilt: 0.0,
            turbulence: 0.0,
            turbulence_size: 300.0,
            turbulence_evolve: 0.4,
            turbulence_detail: 2.0,
            turbulence_curl: 0.0,
            turbulence_ramp: 0.0,
            rise_speed: 0.0,
            updraft_width: 300.0,
            emitter_swirl: 0.0,
            forces: [PanelForce::DEFAULT; 8],
            simulated: false,
            fit_box: true,
            cells: 96.0,
            air_box: [2400.0; 3],
            atmos_shift: [0.0; 3],
            box_follows: false,
            blast: 0.0,
            blast_radius: 300.0,
            blast_time: 0.15,
            heat_source: 0.0,
            heat_source_size: 120.0,
            rise_strength: 1.0,
            heat_with_emitter: false,
            swirls: 0.35,
            stirring: 900.0,
            stirring_size: 210.0,
            fine_detail: 0.0,
            fine_detail_size: 30.0,
            push: 1.0,
            atmos_heat: 1.0,
            wake: 0.0,
            damping: 0.05,
            atmos_cooling: 0.4,
            stirring_decay: 0.0,
            heat_flicker: 0.6,
            floor: false,
            bounce: 35.0,
            bounce_jitter: 50.0,
            friction: 40.0,
            roughness: 30.0,
            shatter: 25.0,
            fragments: 3.0,
            reflections: false,
            reflect_in: 0,
            reflection: 30.0,
            fresnel: 80.0,
            reflection_falloff: 900.0,
            reflection_blur: 10.0,
            map_affects: 0,
            invert_map: false,
            show_only: 0,
            events: [PanelEvent::DEFAULT; 2],
            time_speed: 100.0,
            real_time_blur: 0.0,
            warm_up: 0.0,
            show_flow: 0,
            flow_length: 0.3,
            flow_lines: 100.0,
        }
    }
}

impl Panel {
    pub fn apply(&self, s: &mut Settings) {
        self.map(s);
        self.overall(s);
    }
}

fn px_per_metre(scale: f32) -> f64 {
    let s = f64::from(scale);
    if s > 0.001 {
        s
    } else {
        0.001
    }
}

fn at_least(v: f64, floor: f64) -> f64 {
    if v <= floor {
        floor
    } else {
        v
    }
}

fn at_most(v: f64, ceiling: f64) -> f64 {
    if ceiling <= v {
        ceiling
    } else {
        v
    }
}

fn round_half_away(v: f64) -> i32 {
    if v.is_finite() {
        v.round().clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32
    } else {
        0
    }
}

fn direction(angle: f32, tilt: f32) -> [f32; 3] {
    let a = f64::from(angle) * std::f64::consts::PI / 180.0;
    let t = f64::from(tilt) * std::f64::consts::PI / 180.0;
    let snap = |v: f64| if v.abs() < 1e-6 { 0.0 } else { v as f32 };
    [
        snap(a.sin() * t.cos()),
        snap(a.cos() * t.cos()),
        snap(t.sin()),
    ]
}
