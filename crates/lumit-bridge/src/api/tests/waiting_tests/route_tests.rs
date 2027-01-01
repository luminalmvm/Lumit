use super::*;
use crate::api::export::finished::{export_queue_files, export_queue_picture};
use crate::api::export::session::export_queue_carry_on;
use crate::api::export::{self, BridgeCaptionsOut, BridgeExportQueueState};
use crate::api::footage::{BridgeFootageTrim, BridgeSourceDrag, BridgeSourceStreams};
use crate::api::otio::OtioTransfer;
use crate::api::place::prepare_timeline_media;
use crate::api::template::media_library::{
    library_media_info, library_thumbnail, source_waveform, LibrarySave,
};
use lumit_project::library_home::delivery_dir;

const SHARED: &str = r"\\host.invalid/guarded";
const LEFT: &str = ".lumit-export-guarded";

pub(super) const MODELS_READ: [&str; 5] = [
    "guarded-shape.obj",
    "guarded-shape.stl",
    "guarded-shape.ply",
    "guarded-shape.dae",
    "guarded-shape.usda",
];

pub(super) fn write_models(near: &Path) {
    for name in MODELS_READ {
        let file = near.join(name);
        let ext = file.extension().unwrap().to_str().unwrap();
        std::fs::write(&file, model(ext, "guarded-none.png")).unwrap();
    }
}

fn model(ext: &str, picture: &str) -> String {
    match ext {
        "obj" => {
            "mtllib model.mtl\nv 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nusemtl m\nf 1/1 2/1 3/1\n".into()
        }
        "mtl" => format!("newmtl m\nmap_Kd {picture}\n"),
        "stl" => "solid a\nfacet normal 0 0 1\nouter loop\nvertex 0 0 0\nvertex 1 0 0\n\
            vertex 0 1 0\nendloop\nendfacet\nendsolid a\n"
            .into(),
        "ply" => "ply\nformat ascii 1.0\nelement vertex 3\nproperty float x\nproperty float y\n\
            property float z\nelement face 1\nproperty list uchar int vertex_indices\nend_header\n\
            0 0 0\n1 0 0\n0 1 0\n3 0 1 2\n"
            .into(),
        "dae" => format!(
            r##"<COLLADA version="1.4.1"><library_images><image id="i"><init_from>{picture}</init_from></image></library_images>
<library_effects><effect id="e"><profile_COMMON><newparam sid="s"><surface type="2D"><init_from>i</init_from></surface></newparam>
<newparam sid="t"><sampler2D><source>s</source></sampler2D></newparam><technique sid="common"><phong><diffuse>
<texture texture="t" texcoord="UV"/></diffuse></phong></technique></profile_COMMON></effect></library_effects>
<library_materials><material id="m"><instance_effect url="#e"/></material></library_materials>
<library_geometries><geometry id="g"><mesh><source id="p"><float_array id="a" count="9">0 0 0 1 0 0 0 1 0</float_array>
<technique_common><accessor source="#a" count="3" stride="3"/></technique_common></source>
<vertices id="v"><input semantic="POSITION" source="#p"/></vertices><triangles count="1" material="w">
<input semantic="VERTEX" source="#v" offset="0"/><p>0 1 2</p></triangles></mesh></geometry></library_geometries>
<library_visual_scenes><visual_scene id="view"><node><instance_geometry url="#g"><bind_material><technique_common>
<instance_material symbol="w" target="#m"/></technique_common></bind_material></instance_geometry></node>
</visual_scene></library_visual_scenes><scene><instance_visual_scene url="#view"/></scene></COLLADA>"##
        ),
        "usda" => format!(
            r#"#usda 1.0
(
    defaultPrim = "Chair"
)
def Xform "Chair"
{{
    def Mesh "Seat" (prepend apiSchemas = ["MaterialBindingAPI"])
    {{
        int[] faceVertexCounts = [3]
        int[] faceVertexIndices = [0, 1, 2]
        point3f[] points = [(0, 0, 0), (1, 0, 0), (0, 1, 0)]
        rel material:binding = </Chair/Wood>
    }}
    def Material "Wood"
    {{
        token outputs:surface.connect = </Chair/Wood/Surface.outputs:surface>
        def Shader "Surface"
        {{
            uniform token info:id = "UsdPreviewSurface"
            color3f inputs:diffuseColor.connect = </Chair/Wood/Picture.outputs:rgb>
            token outputs:surface
        }}
        def Shader "Picture"
        {{
            uniform token info:id = "UsdUVTexture"
            asset inputs:file = @{picture}@
            float3 outputs:rgb
        }}
    }}
}}
"#
        ),
        "fbx" => format!(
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
	}}
	Model: 20, "Model::Sheet", "Mesh" {{
	}}
	Material: 30, "Material::Shell", "" {{
		ShadingModel: "phong"
	}}
	Texture: 40, "Texture::Mask", "" {{
		FileName: "{picture}"
		RelativeFilename: "{picture}"
	}}
}}
Connections:  {{
	C: "OO",20,0
	C: "OO",10,20
	C: "OO",30,20
	C: "OP",40,30, "DiffuseColor"
}}
"#
        ),
        _ => gltf(picture),
    }
}

pub(super) fn named_inside(folder: &Path, at: &dyn Fn(&str) -> String) {
    let stop = std::sync::atomic::AtomicBool::new(false);
    let folder = folder.join("named");
    let mut picture = Vec::new();
    image::RgbaImage::new(2, 2)
        .write_to(
            &mut std::io::Cursor::new(&mut picture),
            image::ImageFormat::Png,
        )
        .unwrap();
    let mut wrong = Vec::new();
    for ext in ["gltf", "obj", "dae", "usda", "fbx"] {
        let dir = folder.join(ext);
        std::fs::create_dir_all(&dir).unwrap();
        let name = format!("guarded-{ext}.png");
        std::fs::write(dir.join("model.mtl"), model("mtl", &at(&name))).unwrap();
        let file = dir.join(format!("model.{ext}"));
        std::fs::write(&file, model(ext, &at(&name))).unwrap();
        let limits = lumit_ingress::Limits::MODEL;
        let mut read = |there: bool| {
            let scene = lumit_scene::read(&file, true, limits, &folder, &stop).unwrap();
            if scene.textures.iter().any(|t| t.image.is_some()) != there {
                wrong.push(format!("{ext}: {:?}", scene.missing));
            }
        };
        read(false);
        std::fs::write(dir.join(&name), &picture).unwrap();
        read(true);
        let beside = lumit_scene::dependants(&file);
        if !beside.contains(&dir.join(&name)) {
            wrong.push(format!("{ext}: {beside:?}"));
        }
    }
    for (ext, text) in [
        ("obj", format!("mtllib {}\nv 0 0 0\n", at("guarded.mtl"))),
        (
            "usda",
            format!(
                "#usda 1.0\n(\n    subLayers = [@{0}@]\n)\ndef \"A\" (references = @{0}@)\n{{\n}}\n",
                at("guarded.usda")
            ),
        ),
        (
            "gltf",
            gltf("a.png").replace("a.png", &at("guarded.bin").replace('\\', r"\\")),
        ),
    ] {
        let file = folder.join(format!("other.{ext}"));
        std::fs::write(&file, text).unwrap();
        let limits = lumit_ingress::Limits::MODEL;
        let _ = lumit_scene::read(&file, true, limits, &folder, &stop);
        let _ = lumit_scene::dependants(&file);
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

pub(super) fn others(
    project: &ProjectReference,
    scene: &CompositionReference,
    folder: &Path,
    at: &dyn Fn(&str) -> String,
    near: bool,
) {
    let clip = at("guarded-clip.mp4");
    let brought = [
        "guarded-clip.mp4",
        "guarded-art.psd",
        "guarded-run.0001.png",
    ]
    .map(at);
    for path in brought.into_iter().chain([at("guarded-art.ai")]) {
        let done = project.import_files(vec![path], vec![], None, None, None);
        assert_eq!(done.is_ok(), near);
        let _ = project.import_layers(clip.clone());
    }
    let drag = BridgeSourceDrag {
        streams: BridgeSourceStreams::All,
        trim: BridgeFootageTrim {
            trim_in: None,
            trim_out: None,
        },
    };
    let dropped = prepare_timeline_media(vec![clip.clone()], vec![drag]);
    assert_eq!(dropped.is_ok(), near);
    for package in [true, false] {
        let shown = project.preview_library_asset(clip.clone(), package);
        assert_eq!(shown.is_ok(), near && !package);
    }
    assert_eq!(library_media_info(clip.clone()).is_some(), near);
    assert_eq!(library_thumbnail(clip.clone(), 32, 0).is_some(), near);
    let _ = source_waveform(clip.clone(), 0.0, 1.0, 16, false, false);
    let layers: Vec<_> = scene.get_layers().unwrap();
    let layers: Vec<_> = layers.iter().map(|layer| layer.layer_id).collect();
    for linked in [true, false] {
        let path = folder.join(format!("kept-{linked}.lumt"));
        let _ = LibrarySave::new().save(
            scene,
            path.to_string_lossy().into_owned(),
            "Kept".into(),
            vec![],
            layers.clone(),
            linked,
            !linked,
            None,
        );
    }

    let cut = folder.join("cut.otio");
    let clips: Vec<_> = [
        clip.clone(),
        clip.replace("guarded-clip", "guarded%2Dclip"),
        "file://host.invalid/guarded/guarded-clip.mp4".into(),
    ]
    .iter()
    .map(|target| {
        json!({"OTIO_SCHEMA": "Clip.2", "name": "clip", "effects": [], "markers": [],
            "active_media_reference_key": "DEFAULT_MEDIA",
            "media_references": {"DEFAULT_MEDIA": {
                "OTIO_SCHEMA": "ExternalReference.1", "target_url": target}},
            "source_range": {"OTIO_SCHEMA": "TimeRange.1",
                "start_time": {"OTIO_SCHEMA": "RationalTime.1", "rate": 25.0, "value": 0.0},
                "duration": {"OTIO_SCHEMA": "RationalTime.1", "rate": 25.0, "value": 5}}})
    })
    .collect();
    let timeline = json!({"OTIO_SCHEMA": "Timeline.1", "name": "Cut", "tracks": {
        "OTIO_SCHEMA": "Stack.1", "children": [{"OTIO_SCHEMA": "Track.1", "name": "V",
            "kind": "Video", "children": clips, "effects": [], "markers": []}]}});
    std::fs::write(&cut, timeline.to_string()).unwrap();
    let transfer = OtioTransfer::new();
    let cut = cut.to_string_lossy().into_owned();
    let read = transfer.read_timeline(project, cut, None).unwrap().unwrap();
    for comp in [scene, &read.composition] {
        transfer.prepare_timeline(comp, None).unwrap().unwrap();
    }

    for codec in ["h264", "png", "wav_stems"] {
        let out = at("guarded-out.mp4");
        let spec = BridgeExportSpec {
            codec: codec.into(),
            width: 64,
            height: 36,
            range_start_frame: 0,
            range_end_frame: 1,
            ..BridgeExportSpec::default()
        };
        let _ = scene.export_faults(spec.clone(), out.clone(), None);
        let _ = scene.export_untaken(spec.clone(), out.clone());
        let burn = BridgeCaptionsOut::Burn;
        let _ = export::export_path_taken(out.clone(), codec.into(), burn, vec![], None);
        let _ = export::export_free_path(out.clone(), codec.into(), burn, vec![]);
        if near {
            continue;
        }
        let started = scene.start_export(spec, out);
        let begun = Instant::now();
        while matches!(export_poll(), BridgeExportState::Running { .. }) {
            assert!(begun.elapsed() < Duration::from_secs(120));
            std::thread::sleep(Duration::from_millis(20));
        }
        let said = format!("{started:?} {:?}", export_poll());
        assert!(said.contains("host.invalid"), "{said}");
    }
}

pub(super) fn kept_exports(folder: &Path, seen: &mut Seen) -> Vec<String> {
    let scene = folder.join("one/scene.lum");
    let comps = crate::api::project::comps_in_file(scene.to_string_lossy().into()).unwrap();
    let comp = comps.iter().find(|c| c.name == "Scene").unwrap().id;
    let kept = delivery_dir().unwrap();
    std::fs::create_dir_all(&kept).unwrap();
    let document = format!("{}.queued.lum", Uuid::now_v7());
    std::fs::copy(&scene, kept.join(&document)).unwrap();
    let close = folder.join("near").to_string_lossy().into_owned();
    let mut jobs = Vec::new();
    for dir in [close.as_str(), SHARED] {
        for state in [
            json!("Running"),
            json!({"Failed": "no room"}),
            json!({"Done": {"seconds": 1, "bytes": 1}}),
        ] {
            let done = state.get("Done").is_some();
            let left = if done {
                vec![]
            } else {
                vec![format!("{dir}/{LEFT}")]
            };
            jobs.push(json!({
                "document": if done { "" } else { &document }, "comp": comp, "comp_name": "Scene",
                "spec": BridgeExportSpec::default(), "path": format!("{dir}/guarded-out.mp4"),
                "state": state, "tries": {"folders": left, "over": true}
            }));
        }
    }
    let queue = kept.join("queue-v1.json");
    std::fs::write(&queue, json!({ "groups": [], "jobs": jobs }).to_string()).unwrap();

    seen.next();
    export::export_queue_restore();
    std::thread::sleep(Duration::from_millis(500));
    let rows = export::export_queue_list();
    assert_eq!(rows.len(), jobs.len());
    crate::export::driving::facts::pass_for_test();
    for row in &rows {
        let _ = export_queue_files(row.id);
        let _ = export_queue_picture(row.id, 64);
    }
    let touched = seen.next();
    for name in [LEFT, "guarded-out.mp4"] {
        let file = format!("{close}/{name}");
        assert!(touched.contains(&file), "{file}");
    }
    assert!(export::export_queue_flush());
    let saved = std::fs::read_to_string(&queue).unwrap();
    assert!(saved.contains(&json!(format!("{SHARED}/{LEFT}")).to_string()));

    for row in rows.iter().filter(|row| row.path.starts_with(SHARED)) {
        assert!(!export_queue_carry_on(row.id, None));
        let again = match row.state {
            BridgeExportQueueState::Done { .. } => continue,
            _ => export::export_queue_again(row.id),
        };
        export::export_queue_start();
        let begun = Instant::now();
        let failed = |id: Option<u32>| {
            let rows = export::export_queue_list();
            let row = rows.into_iter().find(|row| Some(row.id) == id);
            row.is_none_or(|row| matches!(row.state, BridgeExportQueueState::Failed { .. }))
        };
        while !failed(again) {
            assert!(begun.elapsed() < Duration::from_secs(120));
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    seen.next()
}
