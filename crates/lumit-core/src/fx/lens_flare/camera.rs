use super::coating::{
    cauchy_from_abbe, fresnel_cos, stack_reflectance, CoatingDesign, FlareSurface, Prescription,
    COATING_AS_FILE, MAX_COATING_LAYERS, MGF2_N,
};

pub const BODY_DIGITAL: u32 = 1;
pub const BODY_FILM: u32 = 2;
pub const BODY_OPTIONS: &[&str] = &["Lens only", "Digital", "Film"];

pub const LAYERS_SENSOR: f32 = -1.0;
pub const LAYERS_IR_CUT: f32 = -2.0;
pub const LAYERS_CAMERA_AR: f32 = -3.0;
pub const LAYERS_EMULSION: f32 = -4.0;

const COAT_RESIDUAL: f32 = 0.003;
const COAT_LAMBDA0: f32 = 550.0;
const COAT_HIGH_INDEX: f32 = 2.05;
const IR_CUT_STOP: f32 = 0.9;
const IR_CUT_WIDTH: f32 = 12.0;
const IR_CUT_SHIFT_INDEX: f32 = 1.8;
const IR_ABSORB_NM: f32 = 640.0;
const IR_ABSORB_WIDTH: f32 = 25.0;
const EMULSION_INDEX: f32 = 1.53;
const COVER_GLASS_THICKNESS: f32 = 2.0;
const COVER_GLASS_GAP: f32 = 1.0;
const COVER_GLASS_CLEARANCE: f32 = 0.5;
const COVER_GLASS_N: f32 = 1.5168;
const COVER_GLASS_ABBE: f32 = 64.17;
const CAMERA_SEMI: f32 = 1.0e4;

pub const DIGITAL_IR_CUT_NM: f32 = 650.0;
pub const DIGITAL_SENSOR_R: f32 = 0.02;

pub fn is_camera(s: &FlareSurface) -> bool {
    s.coating_layers < -0.5
}

fn broadband(n1: f32, n2: f32, nm: f32, cos_i: f32) -> f32 {
    let root = COAT_RESIDUAL.clamp(0.0, 0.05).sqrt();
    let admittance = (1.0 + root) / (1.0 - root);
    let mid = MGF2_N * (n1.max(n2) / admittance).sqrt();
    let mut stack = [(0.0, 0.0); MAX_COATING_LAYERS];
    stack[0] = (MGF2_N, 1.0);
    stack[1] = (COAT_HIGH_INDEX, 2.0);
    stack[2] = (mid, 1.0);
    let design = CoatingDesign {
        stack,
        design_nm: COAT_LAMBDA0,
    };
    stack_reflectance(cos_i, n1, n2, &design, nm)
}

pub fn camera_reflectance(layers: f32, n1: f32, n2: f32, nm: f32, cos_i: f32) -> f32 {
    let built = if layers > -1.5 {
        DIGITAL_SENSOR_R
    } else if layers < -3.5 {
        fresnel_cos(cos_i, 1.0, EMULSION_INDEX)
    } else {
        let coated = broadband(n1, n2, nm, cos_i);
        if layers > -2.5 {
            let sin2 = (1.0 - cos_i * cos_i).max(0.0);
            let edge = DIGITAL_IR_CUT_NM
                * (1.0 - sin2 / (IR_CUT_SHIFT_INDEX * IR_CUT_SHIFT_INDEX))
                    .max(0.0)
                    .sqrt();
            let s = 1.0 / (1.0 + (-(nm - edge) / IR_CUT_WIDTH).exp());
            let t = 1.0 / (1.0 + ((nm - IR_ABSORB_NM) / IR_ABSORB_WIDTH).exp());
            coated + (IR_CUT_STOP * t * t - coated) * s
        } else {
            coated
        }
    };
    built.clamp(0.0, 1.0)
}

pub fn add_camera_stack(lens: &mut Prescription, body: u32) {
    if body != BODY_DIGITAL && body != BODY_FILM {
        return;
    }
    let z_last = lens.surfaces.last().map_or(0.0, |s| s.z_mm);
    let image_z = lens.sensor_z_mm;
    let plane = |z_mm: f32, n: f32, abbe: f32, layers: f32| {
        let (cauchy_a, cauchy_b) = cauchy_from_abbe(n, abbe);
        FlareSurface {
            radius_mm: 0.0,
            z_mm,
            semi_ap_mm: CAMERA_SEMI,
            cauchy_a,
            cauchy_b,
            coating_layers: layers,
            is_stop: 0.0,
            coating_design: COATING_AS_FILE as f32,
        }
    };
    let mut sensor_z = image_z;
    let mut sensor_layers = LAYERS_EMULSION;
    if body == BODY_DIGITAL {
        sensor_layers = LAYERS_SENSOR;
        let t = COVER_GLASS_THICKNESS;
        let moved = image_z + t * (1.0 - 1.0 / COVER_GLASS_N);
        let glass_z = moved - COVER_GLASS_GAP - t;
        if glass_z - z_last >= COVER_GLASS_CLEARANCE {
            lens.surfaces.push(plane(
                glass_z,
                COVER_GLASS_N,
                COVER_GLASS_ABBE,
                LAYERS_IR_CUT,
            ));
            lens.surfaces
                .push(plane(glass_z + t, 1.0, 0.0, LAYERS_CAMERA_AR));
            sensor_z = moved;
        }
    }
    lens.surfaces.push(plane(sensor_z, 1.0, 0.0, sensor_layers));
    lens.sensor_z_mm = sensor_z;
}
