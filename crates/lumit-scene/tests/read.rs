#![allow(clippy::unwrap_used)]

use std::sync::atomic::AtomicBool;

use base64::Engine;
use lumit_ingress::Limits;

fn folder(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("lumit-scene-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn bitmap(blue_green_red: [u8; 3]) -> Vec<u8> {
    let head = b"BM\x3a\0\0\0\0\0\0\0\x36\0\0\0\x28\0\0\0\x01\0\0\0\x01\0\0\0\x01\0\x18";
    let mut file = head.to_vec();
    file.resize(54, 0);
    file.extend(blue_green_red);
    file.push(0);
    file
}

#[test]
fn a_gltf_triangle_opens() {
    let floats: [f32; 9] = [0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0];
    let bytes: Vec<u8> = floats.iter().flat_map(|f| f.to_le_bytes()).collect();
    let data = base64::engine::general_purpose::STANDARD.encode(&bytes);
    let json = format!(
        r#"{{"asset":{{"version":"2.0"}},"scenes":[{{"nodes":[0]}}],
        "nodes":[{{"mesh":0,"translation":[0,0,-2]}}],
        "meshes":[{{"primitives":[{{"attributes":{{"POSITION":0}}}}]}}],
        "accessors":[{{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3",
            "min":[0,0,0],"max":[1,1,0]}}],
        "animations":[{{"samplers":[{{"input":0,"output":0}}],"channels":[
            {{"sampler":0,"target":{{"path":"pointer"}}}}]}}],
        "bufferViews":[{{"buffer":0,"byteLength":36}}],
        "buffers":[{{"byteLength":36,"uri":"data:application/octet-stream;base64,{data}"}}]}}"#
    );
    let dir = folder("gltf");
    let path = dir.join("triangle.gltf");
    std::fs::write(&path, json).unwrap();

    let scene =
        lumit_scene::read(&path, false, Limits::MODEL, &dir, &AtomicBool::new(false)).unwrap();
    assert_eq!(scene.roots, vec![0]);
    assert_eq!(scene.meshes[0].primitives[0].indices, vec![0, 1, 2]);
    assert_eq!(scene.bounds.min, [0.0, 0.0, -2.0]);
    assert_eq!(scene.bounds.max, [1.0, 1.0, -2.0]);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn each_side_of_a_mirrored_uv_seam_keeps_its_own_tangents() {
    let xs = [-1.0f32, 0.0, 1.0];
    let at = || {
        [0.0f32, 1.0]
            .into_iter()
            .flat_map(move |y| xs.map(|x| (x, y)))
    };
    let positions = at().flat_map(|(x, y)| [x, y, 0.0]);
    let normals = at().flat_map(|_| [0.0, 0.0, 1.0]);
    let uvs = at().flat_map(|(x, y)| [x.abs(), y]);
    let mut bytes: Vec<u8> = positions
        .chain(normals)
        .chain(uvs)
        .flat_map(f32::to_le_bytes)
        .collect();
    let indices: [u16; 12] = [0, 1, 4, 0, 4, 3, 1, 2, 5, 1, 5, 4];
    bytes.extend(indices.into_iter().flat_map(u16::to_le_bytes));
    let data = base64::engine::general_purpose::STANDARD.encode(&bytes);
    let json = format!(
        r#"{{"asset":{{"version":"2.0"}},"scenes":[{{"nodes":[0]}}],"nodes":[{{"mesh":0}}],
        "meshes":[{{"primitives":[{{"material":0,"indices":3,
            "attributes":{{"POSITION":0,"NORMAL":1,"TEXCOORD_0":2}}}}]}}],
        "materials":[{{"normalTexture":{{"index":0}}}}],"textures":[{{"source":0}}],
        "images":[{{"uri":"bumps.png"}}],
        "accessors":[
            {{"bufferView":0,"componentType":5126,"count":6,"type":"VEC3",
                "min":[-1,0,0],"max":[1,1,0]}},
            {{"bufferView":1,"componentType":5126,"count":6,"type":"VEC3"}},
            {{"bufferView":2,"componentType":5126,"count":6,"type":"VEC2"}},
            {{"bufferView":3,"componentType":5123,"count":12,"type":"SCALAR"}}],
        "bufferViews":[{{"buffer":0,"byteLength":72}},
            {{"buffer":0,"byteOffset":72,"byteLength":72}},
            {{"buffer":0,"byteOffset":144,"byteLength":48}},
            {{"buffer":0,"byteOffset":192,"byteLength":24}}],
        "buffers":[{{"byteLength":216,"uri":"data:application/octet-stream;base64,{data}"}}]}}"#
    );
    let dir = folder("seam");
    let path = dir.join("seam.gltf");
    std::fs::write(&path, json).unwrap();

    let scene =
        lumit_scene::read(&path, false, Limits::MODEL, &dir, &AtomicBool::new(false)).unwrap();
    let p = &scene.meshes[0].primitives[0];
    for face in p.indices.chunks_exact(3) {
        let side: f32 = face.iter().map(|&i| p.positions[i as usize][0]).sum();
        for &i in face {
            let [tangent, _, _, way] = p.tangents[i as usize];
            assert_eq!(way, -side.signum(), "up a normal map is against v");
            assert!((tangent - side.signum()).abs() < 1e-4, "{face:?} {tangent}");
        }
    }
    let n = p.positions.len();
    assert_eq!((n, p.normals.len(), p.uv0.len()), (8, 8, 8));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn an_obj_finds_its_mtl_by_name_and_says_what_is_missing() {
    let dir = folder("obj");
    let model = dir.join("model");
    let mats = dir.join("mats");
    std::fs::create_dir_all(&model).unwrap();
    std::fs::create_dir_all(&mats).unwrap();
    // The MTL is named by a path from another machine, and sits in a folder
    // beside the model's.
    std::fs::write(
        model.join("quad.obj"),
        "mtllib C:\\Users\\someone\\quad.mtl\nv 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nusemtl red\nf 1 2 3 4\nusemtl plain\nf 1 3 4\n",
    )
    .unwrap();
    std::fs::write(
        mats.join("quad.mtl"),
        "newmtl red\nKd 1 0 0\nmap_Kd paint.png\nnewmtl plain\nmap_Kd plain.png\n",
    )
    .unwrap();
    let path = model.join("quad.obj");

    let scene =
        lumit_scene::read(&path, false, Limits::MODEL, &dir, &AtomicBool::new(false)).unwrap();
    let triangles: usize = scene
        .meshes
        .iter()
        .flat_map(|m| &m.primitives)
        .map(|p| p.indices.len() / 3)
        .sum();
    assert_eq!(triangles, 3);
    let colour = |name: &str| {
        let m = scene.materials.iter().find(|m| m.name == name).unwrap();
        m.base_colour[..3].to_vec()
    };
    assert_eq!(colour("red"), [1.0, 0.0, 0.0]);
    assert_eq!(colour("plain"), [1.0, 1.0, 1.0]);
    assert_eq!(scene.missing, ["paint.png", "plain.png"]);
    assert_eq!(lumit_scene::dependants(&path), vec![mats.join("quad.mtl")]);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_targa_and_a_bitmap_reach_the_material_that_names_them() {
    let dir = folder("targa");
    let path = dir.join("quad.obj");
    std::fs::write(
        &path,
        "mtllib quad.mtl\nv 0 0 0\nv 1 0 0\nv 1 1 0\nusemtl a\nf 1 2 3\nusemtl b\nf 1 3 2\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("quad.mtl"),
        "newmtl \nKd 1 1 1\nnewmtl a\nmap_Kd paint.TGA\nnewmtl b\nmap_Kd paint.bmp\n",
    )
    .unwrap();
    let targa = [0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 1, 0, 24, 32];
    let blue_green_red = [30u8, 20, 10];
    std::fs::write(
        dir.join("paint.TGA"),
        [&targa[..], &blue_green_red].concat(),
    )
    .unwrap();
    std::fs::write(dir.join("paint.bmp"), bitmap(blue_green_red)).unwrap();

    let scene =
        lumit_scene::read(&path, false, Limits::MODEL, &dir, &AtomicBool::new(false)).unwrap();
    assert_eq!(scene.missing, Vec::<String>::new());
    for m in scene
        .materials
        .iter()
        .filter(|m| ["a", "b"].contains(&m.name.as_str()))
    {
        let texture = m.base_colour_texture.unwrap().texture;
        let image = scene.textures[texture].image.as_ref().unwrap();
        assert_eq!(image.rgba8, [10, 20, 30, 255], "{}", m.name);
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_gltf_draws_the_scene_it_opens_on_and_no_other() {
    let dir = folder("scenes");
    let path = dir.join("scenes.gltf");
    std::fs::write(
        &path,
        r#"{"asset":{"version":"2.0"},"scene":1,
        "scenes":[{"nodes":[0]},{"nodes":[1]}],
        "nodes":[{"mesh":0},{"children":[2]},{"mesh":0}],"meshes":[{"primitives":[]}]}"#,
    )
    .unwrap();
    let scene =
        lumit_scene::read(&path, false, Limits::MODEL, &dir, &AtomicBool::new(false)).unwrap();
    let drawn: Vec<_> = scene.nodes.iter().map(|n| n.mesh).collect();
    assert_eq!(drawn, [None, None, Some(0)]);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn an_obj_tiles_its_picture_and_cuts_it_with_another() {
    let dir = folder("tiled");
    let path = dir.join("quad.obj");
    std::fs::write(
        &path,
        "mtllib quad.mtl\nv 0 0 0\nv 1 0 0\nv 1 1 0\nusemtl a\nf 1 2 3\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("quad.mtl"),
        "newmtl a\nmap_Kd -s 4 2 -o 0.5 0.25 paint.bmp\nmap_d mask.bmp\nmap_Bump step.tga\n",
    )
    .unwrap();
    std::fs::write(dir.join("paint.bmp"), bitmap([30, 20, 10])).unwrap();
    std::fs::write(dir.join("mask.bmp"), bitmap([90, 90, 90])).unwrap();
    let mut step = vec![0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 3, 0, 1, 0, 24, 32];
    step.extend([0u8, 0, 0, 0, 0, 0, 255, 255, 255]);
    std::fs::write(dir.join("step.tga"), step).unwrap();

    let scene =
        lumit_scene::read(&path, false, Limits::MODEL, &dir, &AtomicBool::new(false)).unwrap();
    let m = scene.materials.iter().find(|m| m.name == "a").unwrap();
    let paint = m.base_colour_texture.unwrap();
    let placed = paint.transform.unwrap();
    assert_eq!((placed.scale, placed.offset), ([4.0, 2.0], [0.5, -1.25]));
    let image = scene.textures[paint.texture].image.as_ref().unwrap();
    assert_eq!(image.rgba8, [10, 20, 30, 90]);
    let slopes = m.normal_texture.unwrap().texture;
    let slopes = &scene.textures[slopes].image.as_ref().unwrap().rgba8;
    assert_eq!(slopes[..8], [242, 128, 185, 255, 13, 128, 185, 255]);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn an_fbx_keeps_a_held_pose_and_each_copys_own_material() {
    let dir = folder("fbx");
    let path = dir.join("copies.fbx");
    std::fs::write(
        &path,
        r#"; FBX 7.4.0 project file
FBXHeaderExtension:  {
	FBXVersion: 7400
}
Objects:  {
	Geometry: 10, "Geometry::g", "Mesh" {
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
		Layer: 0 {
			LayerElement:  {
				Type: "LayerElementMaterial"
				TypedIndex: 0
			}
		}
	}
	Model: 20, "Model::A", "Mesh" {
	}
	Model: 21, "Model::B", "Mesh" {
	}
	Material: 30, "Material::red", "" {
	}
	Material: 31, "Material::blue", "" {
	}
	AnimationStack: 40, "AnimStack::Take", "" {
	}
	AnimationLayer: 41, "AnimLayer::Base", "" {
	}
	AnimationCurveNode: 42, "AnimCurveNode::T", "" {
		Properties70:  {
			P: "d|X", "Number", "", "A",5
		}
	}
	AnimationCurve: 43, "AnimCurve::", "" {
		KeyTime: *2 {
			a: 0,46186158000
		}
		KeyValueFloat: *2 {
			a: 5,5
		}
		KeyAttrFlags: *1 {
			a: 24836
		}
		KeyAttrDataFloat: *4 {
			a: 0,0,0,0
		}
		KeyAttrRefCount: *1 {
			a: 2
		}
	}
}
Connections:  {
	C: "OO",20,0
	C: "OO",21,0
	C: "OO",10,20
	C: "OO",10,21
	C: "OO",30,20
	C: "OO",31,21
	C: "OO",41,40
	C: "OO",42,41
	C: "OP",42,20, "Lcl Translation"
	C: "OP",43,42, "d|X"
}
"#,
    )
    .unwrap();

    let scene =
        lumit_scene::read(&path, false, Limits::MODEL, &dir, &AtomicBool::new(false)).unwrap();
    let node = |name: &str| scene.nodes.iter().position(|n| n.name == name).unwrap();
    let material = |name: &str| {
        let mesh = &scene.meshes[scene.nodes[node(name)].mesh.unwrap()];
        scene.materials[mesh.primitives[0].material.unwrap()]
            .name
            .clone()
    };
    assert_eq!([material("A"), material("B")], ["red", "blue"]);
    let held = &scene.clips[0].channels;
    assert!(held
        .iter()
        .any(|c| c.node == node("A") && c.path == lumit_scene::Path::Translation));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_model_lists_only_files_it_could_use() {
    let dir = folder("listed");
    let model = dir.join("model");
    std::fs::create_dir_all(&model).unwrap();
    for file in [
        "own",
        "own.txt",
        "own.bin",
        "model/notes.txt",
        "model/scene.bin",
    ] {
        std::fs::write(dir.join(file), "words").unwrap();
    }
    for file in ["paint.bmp", "model/inside.bmp"] {
        std::fs::write(dir.join(file), bitmap([1, 2, 3])).unwrap();
    }
    let targa = [
        &[0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 1, 0, 24, 0][..],
        &[1, 2, 3],
    ];
    let pictures: [(&str, &[u8]); 5] = [
        ("a.dds", b"DDS |"),
        ("a.exr", b"\x76\x2f\x31\x01"),
        ("a.hdr", b"#?RADIANCE\n"),
        ("a.ktx2", b"\xABKTX 20\xBB\r\n\x1A\n"),
        ("a.tga", &targa.concat()),
    ];
    let words: [(&str, &[u8]); 4] = [
        ("words.tga", b"hi\ntell them now of the day"),
        ("words.png", b"words"),
        ("words.bmp", b"BMW is a car"),
        ("words.ppm", b"P3 is a road"),
    ];
    for (file, bytes) in pictures.iter().chain(&words) {
        std::fs::write(model.join(file), bytes).unwrap();
    }
    let named = |names: &[&str]| {
        let all = names.iter();
        let all = all.map(|name| format!(r#"{{"byteLength":1,"uri":"{name}"}}"#));
        all.collect::<Vec<_>>().join(",")
    };
    let gltf = model.join("scene.gltf");
    let buffers = named(&["scene.bin", "../own.bin", "../own.txt", "notes.txt"]);
    let mut images = vec![
        "inside.bmp",
        "../paint.bmp",
        "../own",
        "../own.txt",
        "notes.txt",
    ];
    images.extend(pictures.iter().chain(&words).map(|(file, _)| file));
    let images = named(&images);
    std::fs::write(
        &gltf,
        format!(r#"{{"asset":{{"version":"2.0"}},"buffers":[{buffers}],"images":[{images}]}}"#),
    )
    .unwrap();
    let mut used = vec!["../paint.bmp"];
    used.extend(pictures.map(|(file, _)| file));
    used.extend(["inside.bmp", "scene.bin"]);
    let used: Vec<_> = used.iter().map(|name| model.join(name)).collect();
    assert_eq!(lumit_scene::dependants(&gltf), used);

    let obj = model.join("scene.obj");
    std::fs::write(
        &obj,
        "mtllib ../own.txt\nmtllib scene.mtl\nv 0 0 0\nv 1 0 0\nv 1 1 0\nusemtl a\nf 1 2 3\n",
    )
    .unwrap();
    std::fs::write(
        model.join("scene.mtl"),
        "newmtl a\nKd 1 1 1\nmap_Kd ../own.txt\nmap_Ke inside.bmp\n",
    )
    .unwrap();
    assert_eq!(
        lumit_scene::dependants(&obj),
        ["inside.bmp", "scene.mtl"].map(|name| model.join(name))
    );
    std::fs::remove_dir_all(dir).unwrap();
}
