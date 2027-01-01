use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;

use glam::Vec3;
use lumit_ingress::Limits;

use crate::pose::pose;
use crate::{ModelScene, SceneError};

mod alembic;
mod by_name;
mod collada;
mod usd;

const SMALL: Limits = Limits {
    bytes: 32 << 20,
    items: 20_000,
    depth: 64,
    work: 50_000_000,
};

fn read_within(name: &str, bytes: &[u8], limits: Limits) -> Result<ModelScene, SceneError> {
    let dir = tempfile::tempdir().unwrap();
    let own = dir.path().join("own");
    std::fs::create_dir(&own).unwrap();
    let path = own.join(name);
    std::fs::write(&path, bytes).unwrap();
    crate::read_native(&path, limits, &AtomicBool::new(false))
}

fn read(name: &str, bytes: &[u8]) -> ModelScene {
    read_within(name, bytes, Limits::MODEL).unwrap()
}

fn refused(name: &str, bytes: &[u8]) -> String {
    match read_within(name, bytes, SMALL) {
        Ok(_) => panic!("{name} opened"),
        Err(e) => e.to_string(),
    }
}

fn at(scene: &ModelScene, seconds: f64, node: usize, vertex: usize) -> Vec3 {
    let take = scene.clips.first().map(|c| (c, seconds));
    let pose = pose(scene, take, &[]);
    let mesh = &scene.meshes[scene.nodes[node].mesh.unwrap()];
    let mover = pose.mover(scene, node);
    mover.vertex(&mesh.primitives[0], vertex).unwrap()
}

fn close(a: Vec3, b: [f32; 3]) {
    assert!(a.abs_diff_eq(b.into(), 1e-3), "{a} is not {b:?}");
}

fn picture() -> Vec<u8> {
    let mut picture =
        b"BM\x3a\0\0\0\0\0\0\0\x36\0\0\0\x28\0\0\0\x01\0\0\0\x01\0\0\0\x01\0\x18".to_vec();
    picture.resize(54, 0);
    picture.extend([10, 20, 30, 0]);
    picture
}

fn stl(triangles: &[[[f32; 3]; 3]]) -> Vec<u8> {
    let mut file = vec![b' '; 80];
    file.extend((triangles.len() as u32).to_le_bytes());
    for t in triangles {
        file.extend([0; 12]);
        file.extend(t.iter().flatten().flat_map(|f| f.to_le_bytes()));
        file.extend([0; 2]);
    }
    file
}

const WALL: [[f32; 3]; 3] = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 2.0]];

#[test]
fn both_kinds_of_stl_open_standing_up() {
    let line = [[0.0; 3], [0.0; 3], [1.0; 3]];
    let text = b"solid wall\nfacet normal 0 0 0\nouter loop\nvertex 0 0 0\nvertex 1 0 0\n\
        vertex 0 0 2\nendloop\nendfacet\nendsolid";
    for file in [stl(&[WALL, line]), text.to_vec()] {
        let scene = read("wall.stl", &file);
        assert_eq!(scene.nodes[0].name, "wall");
        let p = &scene.meshes[0].primitives[0];
        assert_eq!(p.indices, [0, 1, 2]);
        assert_eq!(p.positions[2], [0.0, 2.0, 0.0]);
        assert_eq!(p.normals[0], [0.0, 0.0, 1.0]);
    }
}

const PLY: &str = "element vertex 5\nproperty float x\nproperty float y\nproperty float z\n\
    property uchar red\nproperty uchar green\nproperty uchar blue\nproperty float s\n\
    property float t\nelement face 1\nproperty list uchar int vertex_indices\nend_header\n";

fn ply(big: bool) -> Vec<u8> {
    let kind = if big { "big" } else { "little" };
    let mut file = format!("ply\nformat binary_{kind}_endian 1.0\n{PLY}").into_bytes();
    let mut put = |bytes: &[u8], turn: bool| {
        let each = bytes.iter().copied();
        match turn {
            true => file.extend(each.rev()),
            false => file.extend(each),
        }
    };
    for [x, y] in ARROW {
        for f in [x, y, 0.0] {
            put(&f.to_le_bytes(), big);
        }
        put(&[255, 0, 188], false);
        put(&x.to_le_bytes(), big);
        put(&y.to_le_bytes(), big);
    }
    put(&[5], false);
    for k in 0..5i32 {
        put(&k.to_le_bytes(), big);
    }
    file
}

const ARROW: [[f32; 2]; 5] = [[0.0, 0.0], [2.0, 0.0], [2.0, 2.0], [1.0, 0.5], [0.0, 2.0]];

#[test]
fn every_kind_of_ply_opens_with_its_colours_and_its_hollows() {
    let mut text = format!("ply\nformat ascii 1.0\ncomment made by hand\n{PLY}");
    for [x, y] in ARROW {
        text += &format!("{x} {y} 0 255 0 188 {x} {y}\n");
    }
    text += "5 0 1 2 3 4\n";
    for file in [text.into_bytes(), ply(false), ply(true)] {
        let scene = read("arrow.ply", &file);
        let p = &scene.meshes[0].primitives[0];
        assert_eq!(p.indices.len(), 9);
        let area: f32 = (p.indices.chunks(3))
            .map(|t| {
                let [a, b, c] = [t[0], t[1], t[2]].map(|i| Vec3::from(p.positions[i as usize]));
                (b - a).cross(c - a).y / 2.0
            })
            .sum();
        assert!((area - 2.5).abs() < 1e-5, "{area}");
        assert_eq!(p.normals[0], [0.0, 1.0, 0.0]);
        for (at, uv) in p.positions.iter().zip(&p.uv0) {
            assert_eq!(*uv, [at[0], 1.0 + at[2]]);
        }
        let [red, green, blue, alpha] = p.colours[0];
        assert_eq!((red, green, alpha), (1.0, 0.0, 1.0));
        assert!((blue - 0.5029).abs() < 1e-3, "{blue}");
    }
}

#[test]
fn a_file_that_lies_about_its_size_is_refused() {
    let mut long = stl(&[WALL]);
    long[80..84].fill(0xff);
    refused("long.stl", &long);
    let head = "ply\nformat ascii 1.0\nelement vertex";
    let vertex = "property float x\nproperty float y\nproperty float z\n";
    let face = "element face 1\nproperty list uint int vertex_indices\nend_header\n";
    for (body, why) in [
        (
            format!("{head} 4000000000\n{vertex}{face}0 0 0\n"),
            "shorter",
        ),
        (
            format!("{head} 1\n{vertex}{face}0 0 0\n4000000000 0 0 0"),
            "shorter",
        ),
        (
            format!("{head} 1\n{vertex}{face}0 0 0\n3 0 0 9"),
            "past its own",
        ),
        (
            format!("{head} 1\n{vertex}{face}0 0 0\n3 0 0 -1"),
            "past its own",
        ),
        (format!("{head} 1\n{vertex}end_header\n0 0 0\n"), "no faces"),
        (format!("{head} 1\n{vertex}"), "header"),
    ] {
        let told = refused("lies.ply", body.as_bytes());
        assert!(told.contains(why), "{told}");
    }
}

static PANICS: AtomicUsize = AtomicUsize::new(0);
static HOOKED: Mutex<()> = Mutex::new(());

fn never_panics(name: &str, whole: &[u8]) {
    let _one = HOOKED.lock();
    let before = std::panic::take_hook();
    let mine = std::thread::current().id();
    std::panic::set_hook(Box::new(move |info| {
        match std::thread::current().id() == mine {
            true => {
                PANICS.fetch_add(1, Ordering::Relaxed);
            }
            false => eprintln!("{info}"),
        }
    }));
    PANICS.store(0, Ordering::Relaxed);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(name);
    let mut broken = Vec::new();
    let mut seed = 1u32;
    for round in 0..1500usize {
        broken.clear();
        broken.extend_from_slice(whole);
        for _ in 0..=round % 4 {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let spot = (seed >> 8) as usize % whole.len();
            match round % 3 {
                0 => broken[spot] = (seed >> 3) as u8,
                1 => broken[spot] ^= 1 << (seed >> 28 & 7),
                _ => broken.truncate(spot.max(1)),
            }
            if broken.len() < whole.len() {
                break;
            }
        }
        std::fs::write(&path, &broken).unwrap();
        let _ = crate::read_native(&path, SMALL, &AtomicBool::new(false));
        if PANICS.load(Ordering::Relaxed) > 0 {
            break;
        }
    }
    std::panic::set_hook(before);
    let panics = PANICS.load(Ordering::Relaxed);
    let kept = std::env::temp_dir().join(format!("broken-{name}"));
    if panics > 0 {
        std::fs::write(&kept, &broken).unwrap();
    }
    assert_eq!(panics, 0, "{}", kept.display());
}

#[test]
fn a_damaged_file_is_refused_without_a_panic() {
    never_panics("wall.stl", &stl(&[WALL; 4]));
    never_panics("arrow.ply", &ply(false));
    never_panics("flag.abc", &alembic::flag());
    never_panics("arm.dae", collada::ARM.as_bytes());
}

#[test]
fn an_obj_sent_without_its_materials_isnt_black() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("alone.obj");
    std::fs::write(
        &path,
        "mtllib gone.mtl\nv 0 0 0\nv 1 0 0\nv 0 1 0\nusemtl Skin\nf 1 2 3\n",
    )
    .unwrap();
    let scene = crate::read(
        &path,
        true,
        lumit_ingress::Limits::MODEL,
        dir.path(),
        &AtomicBool::new(false),
    )
    .unwrap();
    let used = scene.meshes[0].primitives[0].material;
    assert!(used.is_none_or(|m| scene.materials[m].base_colour[0] > 0.5));
}

#[test]
fn a_model_in_an_old_project_keeps_its_converted_copy() {
    if crate::blender::find().is_some() {
        eprintln!("there is a converter on this machine, nothing checked");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("wall.stl");
    std::fs::write(&path, stl(&[WALL])).unwrap();
    let cache = dir.path().join("cache");
    let read = |ours| {
        let stop = AtomicBool::new(false);
        crate::read(&path, ours, Limits::MODEL, &cache, &stop).unwrap()
    };
    assert!(read(true).ours && read(false).ours);
    let turned = crate::blender::to_glb(&path, &cache, &AtomicBool::new(false));
    assert!(matches!(turned, Err(crate::SceneError::NoBlender { .. })));
    assert_eq!(crate::blender::state(&path), None, "it needs no addon");
    assert!(!crate::blender::converted(&path, &cache));

    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut place = DefaultHasher::new();
    path.as_path().hash(&mut place);
    let json = br#"{"asset":{"version":"2.0"},"scene":0,"scenes":[{"nodes":[0]}],"nodes":[{"name":"copy"}]}  "#;
    let mut copy = b"glTF\x02\0\0\0".to_vec();
    copy.extend((json.len() as u32 + 20).to_le_bytes());
    copy.extend((json.len() as u32).to_le_bytes());
    copy.extend(b"JSON");
    copy.extend(json);
    std::fs::create_dir_all(&cache).unwrap();
    let kept = cache.join(format!("{:016x}-0.glb", place.finish()));
    std::fs::write(kept, copy).unwrap();
    assert!(crate::blender::converted(&path, &cache));
    assert_eq!(read(false).nodes[0].name, "copy");
    assert_eq!(read(true).nodes[0].name, "wall");

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let newer = dir.path().join("newer");
        let script = "#!/bin/sh\n[ \"$1\" = --version ] || exit 3\necho Blender 9.0.0\n";
        std::fs::write(&newer, script).unwrap();
        std::fs::set_permissions(&newer, std::fs::Permissions::from_mode(0o755)).unwrap();
        crate::set_file_access(|_| true, |_| true);
        crate::blender::choose(Some(newer.clone()));
        assert_eq!(crate::blender::find().unwrap().exe, newer);
        let scene = read(false);
        crate::blender::choose(None);
        assert_eq!(scene.nodes[0].name, "copy", "a converter that can't");
    }
}

#[test]
fn an_obj_wound_inside_out_still_shows() {
    let dir = tempfile::tempdir().unwrap();
    for named in ["", "usemtl Skin\n"] {
        let path = dir.path().join("inside.obj");
        let text = format!("v 0 0 0\nv 1 0 0\nv 0 1 0\n{named}f 3 2 1\n");
        std::fs::write(&path, text).unwrap();
        let scene = crate::read_here(&path, Limits::MODEL, &AtomicBool::new(false)).unwrap();
        let used = scene.meshes[0].primitives[0].material.unwrap();
        assert!(scene.materials[used].double_sided);
    }
}

#[test]
fn an_fbx_picture_isnt_tinted_by_the_colour_it_stands_in_for() {
    let text = r#"; FBX 7.4.0 project file
FBXHeaderExtension:  {
	FBXVersion: 7400
}
Objects:  {
	Geometry: 10, "Geometry::Sheet", "Mesh" {
		Vertices: *9 {
			a: 0,0,0,1,0,0,0,1,0
		}
		PolygonVertexIndex: *3 {
			a: 0,1,-3
		}
		LayerElementMaterial: 0 {
			MappingInformationType: "AllSame"
			ReferenceInformationType: "IndexToDirect"
			Materials: *1 {
				a: 0
			}
		}
	}
	Model: 20, "Model::Sheet", "Mesh" {
	}
	Material: 30, "Material::Shell", "" {
		ShadingModel: "lambert"
		Properties70:  {
			P: "DiffuseColor", "Color", "", "A",0.8,0.4,0
		}
	}
	Texture: 40, "Texture::Paint", "" {
		FileName: "paint.bmp"
		RelativeFilename: "paint.bmp"
	}
}
Connections:  {
	C: "OO",20,0
	C: "OO",10,20
	C: "OO",30,20
	C: "OP",40,30, "DiffuseColor"
}
"#;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("shell.fbx");
    std::fs::write(&path, text).unwrap();
    let colour = || {
        let stop = AtomicBool::new(false);
        let scene = crate::read_here(&path, Limits::MODEL, &stop).unwrap();
        scene.materials[0].base_colour
    };
    assert_eq!(colour(), [0.8, 0.4, 0.0, 1.0], "no picture to show");
    std::fs::write(dir.path().join("paint.bmp"), picture()).unwrap();
    assert_eq!(colour(), [1.0; 4]);
}

#[test]
fn an_fbx_that_lets_no_light_through_isnt_glass() {
    let material = |shading: &str, values: &[&str], picture: bool| {
        let values = values.join("\n\t\t\tP: ");
        let picture = match picture {
            true => "C: \"OP\",40,30, \"TransparentColor\"",
            false => "",
        };
        let text = format!(
            r#"; FBX 7.4.0 project file
FBXHeaderExtension:  {{
	FBXVersion: 7400
}}
Objects:  {{
	Geometry: 10, "Geometry::Sheet", "Mesh" {{
		Vertices: *9 {{
			a: 0,0,0,1,0,0,0,1,0
		}}
		PolygonVertexIndex: *3 {{
			a: 0,1,-3
		}}
		LayerElementMaterial: 0 {{
			MappingInformationType: "AllSame"
			ReferenceInformationType: "IndexToDirect"
			Materials: *1 {{
				a: 0
			}}
		}}
	}}
	Model: 20, "Model::Sheet", "Mesh" {{
	}}
	Material: 30, "Material::Shell", "" {{
		ShadingModel: "{shading}"
		Properties70:  {{
			P: {values}
		}}
	}}
	Texture: 40, "Texture::Mask", "" {{
		FileName: "mask.png"
		RelativeFilename: "mask.png"
	}}
}}
Connections:  {{
	C: "OO",20,0
	C: "OO",10,20
	C: "OO",30,20
	{picture}
}}
"#
        );
        read("shell.fbx", text.as_bytes()).materials[0].transmission
    };
    let colour = |c: &str| format!(r#""TransparentColor", "Color", "", "A",{c}"#);
    let factor = |f: &str| format!(r#""TransparencyFactor", "Number", "", "A",{f}"#);
    let (black, white, full) = (colour("0,0,0"), colour("1,1,1"), factor("1"));
    for shading in ["lambert", "phong", "unknown"] {
        let of = |values: &[&str]| material(shading, values, false);
        assert_eq!(of(&[&black, &full]), 0.0, "{shading}");
        assert_eq!(of(&[&white, &full]), 1.0, "{shading}");
        assert_eq!(of(&[&colour("0.25,0,0"), &full]), 0.25, "{shading}");
        assert_eq!(of(&[&full]), 1.0, "{shading} with no colour");
        assert_eq!(of(&[&black, &factor("0.5")]), 0.5, "{shading} in part");
        assert_eq!(of(&[&black, &factor("0")]), 0.0, "{shading} with none");
        let faint = r#""Opacity", "double", "Number", "",0.25"#;
        assert_eq!(of(&[&black, &full, faint]), 0.75, "{shading} faint");
        assert_eq!(material(shading, &[&black, &full], true), 1.0, "{shading}");
    }
    let max = [
        r#""3dsMax|ClassIDa", "int", "Integer", "",1030429932"#,
        r#""3dsMax|ClassIDb", "int", "Integer", "",3735928833"#,
        r#""3dsMax|Parameters|transparency", "Float", "", "A",1"#,
        r#""3dsMax|Parameters|trans_color", "ColorAndAlpha", "", "A",0,0,0,1"#,
    ];
    assert_eq!(material("unknown", &max, false), 1.0, "a tinted glass");
}
