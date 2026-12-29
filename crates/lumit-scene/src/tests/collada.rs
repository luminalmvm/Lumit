use super::*;

pub(super) const ARM: &str = r##"<?xml version="1.0"?>
<COLLADA xmlns="http://www.collada.org/2005/11/COLLADASchema" version="1.4.1">
<asset><unit meter="0.01"/><up_axis>Z_UP</up_axis></asset>
<library_images><image id="wood"><init_from>file:///home/someone/pictures/wood%20grain.bmp</init_from></image></library_images>
<library_effects><effect id="e"><profile_COMMON>
<newparam sid="s"><surface type="2D"><init_from>wood</init_from></surface></newparam>
<newparam sid="t"><sampler2D><source>s</source><wrap_s>CLAMP</wrap_s></sampler2D></newparam>
<technique sid="common"><phong><diffuse><texture texture="t" texcoord="UV"/></diffuse>
<transparent opaque="A_ONE"><color>1 1 1 0.5</color></transparent></phong></technique>
</profile_COMMON></effect></library_effects>
<library_materials><material id="m" name="Wood"><instance_effect url="#e"/></material></library_materials>
<library_geometries><geometry id="g" name="Arm"><mesh>
<source id="p"><float_array id="pa" count="12">0 0 0 100 0 0 100 0 100 0 0 100</float_array>
<technique_common><accessor source="#pa" count="4" stride="3"/></technique_common></source>
<source id="u"><float_array id="ua" count="2">0.25 0.25</float_array>
<technique_common><accessor source="#ua" count="1" stride="2"/></technique_common></source>
<vertices id="v"><input semantic="POSITION" source="#p"/></vertices>
<polylist count="1" material="wood"><input semantic="VERTEX" source="#v" offset="0"/>
<input semantic="TEXCOORD" source="#u" offset="1" set="0"/><vcount>4</vcount><p>0 0 1 0 2 0 3 0</p></polylist>
</mesh></geometry></library_geometries>
<library_controllers><controller id="c"><skin source="#g">
<bind_shape_matrix>1 0 0 0 0 1 0 0 0 0 1 0 0 0 0 1</bind_shape_matrix>
<source id="j"><Name_array id="ja" count="2">low high</Name_array></source>
<source id="b"><float_array id="ba" count="32">1 0 0 0 0 1 0 0 0 0 1 0 0 0 0 1 1 0 0 0 0 1 0 0 0 0 1 -50 0 0 0 1</float_array>
<technique_common><accessor source="#ba" count="2" stride="16"/></technique_common></source>
<source id="w"><float_array id="wa" count="1">1</float_array>
<technique_common><accessor source="#wa" count="1" stride="1"/></technique_common></source>
<joints><input semantic="JOINT" source="#j"/><input semantic="INV_BIND_MATRIX" source="#b"/></joints>
<vertex_weights count="4"><input semantic="JOINT" source="#j" offset="0"/>
<input semantic="WEIGHT" source="#w" offset="1"/><vcount>1 1 1 1</vcount><v>0 0 0 0 1 0 1 0</v></vertex_weights>
</skin></controller></library_controllers>
<library_animations><animation><animation>
<source id="i"><float_array id="ia" count="2">0 1</float_array>
<technique_common><accessor source="#ia" count="2" stride="1"/></technique_common></source>
<source id="o"><float_array id="oa" count="2">0 360</float_array>
<technique_common><accessor source="#oa" count="2" stride="1"/></technique_common></source>
<source id="k"><Name_array id="ka" count="2">LINEAR LINEAR</Name_array></source>
<sampler id="sa"><input semantic="INPUT" source="#i"/><input semantic="OUTPUT" source="#o"/>
<input semantic="INTERPOLATION" source="#k"/></sampler>
<channel source="#sa" target="high-node/turn.ANGLE"/></animation></animation></library_animations>
<library_visual_scenes><visual_scene id="view">
<node id="low-node" name="Low" sid="low" type="JOINT">
<node id="high-node" name="High" sid="high" type="JOINT"><translate>0 0 50</translate><rotate sid="turn">0 0 1 0</rotate></node></node>
<node name="Body"><instance_controller url="#c"><skeleton>#low-node</skeleton>
<bind_material><technique_common><instance_material symbol="wood" target="#m"/></technique_common></bind_material>
</instance_controller></node>
</visual_scene></library_visual_scenes>
<scene><instance_visual_scene url="#view"/></scene></COLLADA>"##;

#[test]
fn a_dae_file_opens_with_its_picture_and_its_bones_turning() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("arm.dae");
    let beside = dir.path().join("wood grain.bmp");
    std::fs::write(&path, ARM).unwrap();
    std::fs::write(&beside, picture()).unwrap();
    let scene = crate::read_native(&path, Limits::MODEL, &AtomicBool::new(false)).unwrap();

    assert!(scene.missing.is_empty(), "{:?}", scene.missing);
    assert_eq!(crate::dependants(&path), [beside]);
    std::fs::write(dir.path().join("notes.txt"), "wood").unwrap();
    std::fs::write(&path, ARM.replace("wood%20grain.bmp", "notes.txt")).unwrap();
    assert!(crate::dependants(&path).is_empty());
    let material = &scene.materials[scene.meshes[0].primitives[0].material.unwrap()];
    assert_eq!(
        (&*material.name, material.base_colour),
        ("Wood", [1.0, 1.0, 1.0, 0.5])
    );
    let image = scene.textures[0].image.as_ref().unwrap();
    assert_eq!(image.rgba8, [30, 20, 10, 255]);
    let names: Vec<_> = scene.nodes.iter().map(|n| n.path.as_str()).collect();
    assert_eq!(names, ["Low", "Low/High", "Body"]);
    assert_eq!(scene.skins[0].joints, [0, 1]);

    let corner = |t, v| at(&scene, t, 2, v);
    close(corner(0.0, 1), [1.0, 0.0, 0.0]);
    close(corner(0.0, 2), [1.0, 1.0, 0.0]);
    close(corner(0.25, 2), [0.0, 1.0, -1.0]);
    close(corner(0.5, 2), [-1.0, 1.0, 0.0]);
    close(corner(0.5, 1), [1.0, 0.0, 0.0]);
}

#[cfg(unix)]
#[test]
fn a_picture_that_cannot_be_read_is_left_out() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("arm.dae");
    let beside = dir.path().join("wood grain.bmp");
    std::fs::write(&path, ARM).unwrap();
    std::fs::write(&beside, picture()).unwrap();
    std::fs::set_permissions(&beside, std::fs::Permissions::from_mode(0o000)).unwrap();
    let scene = crate::read_native(&path, Limits::MODEL, &AtomicBool::new(false)).unwrap();
    assert_eq!(scene.missing.len(), 1, "{:?}", scene.missing);
}

#[test]
fn a_dae_curve_bends_as_its_tangents_say() {
    let tangents = r##"<source id="in"><float_array id="ina" count="4">0 0 0.5 360</float_array>
<technique_common><accessor source="#ina" count="2" stride="2"/></technique_common></source>
<source id="out"><float_array id="outa" count="4">0.5 0 1 360</float_array>
<technique_common><accessor source="#outa" count="2" stride="2"/></technique_common></source>
<sampler id="sa"><input semantic="IN_TANGENT" source="#in"/><input semantic="OUT_TANGENT" source="#out"/>"##;
    let eased = ARM
        .replace("LINEAR LINEAR", "BEZIER BEZIER")
        .replace(r##"<sampler id="sa">"##, tangents);
    let scene = read("arm.dae", eased.as_bytes());
    close(at(&scene, 0.5, 2, 2), [-1.0, 1.0, 0.0]);
    let early = at(&scene, 0.1, 2, 2);
    assert!(early.z > -0.15 && early.z < -0.05, "{early}");
}

fn view(nodes: &str) -> String {
    format!(
        "<COLLADA><library_nodes>{nodes}</library_nodes><library_visual_scenes><visual_scene>\
        <instance_node url='#n0'/></visual_scene></library_visual_scenes></COLLADA>"
    )
}

fn turned(kinds: usize) -> String {
    let numbers = |id: &str, list: &str| {
        format!("<source id='{id}'><float_array>{list}</float_array></source>")
    };
    let words = "LINEAR ".repeat(kinds);
    format!(
        "<rotate sid='t'>0 0 1 0</rotate></node></library_nodes><library_animations><animation>{}{}\
        <source id='k'><Name_array>{words}</Name_array></source>\
        <sampler id='s'><input semantic='INPUT' source='#i'/><input semantic='OUTPUT' source='#o'/>\
        <input semantic='INTERPOLATION' source='#k'/></sampler><channel source='#s' \
        target='n1/t.ANGLE'/></animation></library_animations><library_nodes><node>",
        numbers("i", "0 1"),
        numbers("o", "0 9"),
    )
}

fn wide(corners: usize) -> String {
    let points = "0 0 1 ".repeat(corners);
    let order: String = (0..corners).map(|k| format!("{k} ")).collect();
    format!(
        "<instance_geometry url='#g'/></node></library_nodes><library_geometries><geometry id='g'>\
        <mesh><source id='p'><float_array>{points}</float_array><technique_common>\
        <accessor stride='3'/></technique_common></source><vertices><input semantic='POSITION' \
        source='#p'/></vertices><triangles><input semantic='VERTEX' offset='0'/><p>{order}</p>\
        </triangles></mesh></geometry></library_geometries><library_nodes><node>"
    )
}

#[test]
fn a_dae_skin_bound_beside_its_parent_stays_with_its_bones() {
    let held = ARM
        .replace(
            r#"<node name="Body">"#,
            r#"<node><translate>0 0 7</translate><node name="Body">"#,
        )
        .replace(
            "</instance_controller></node>",
            "</instance_controller></node></node>",
        );
    for (tool, up) in [
        ("Blender 2.79.0", 0.0),
        ("Blender 4.5.18 LTS", 0.07),
        ("Blender", 0.0),
    ] {
        let by =
            format!("<asset><contributor><authoring_tool>{tool}</authoring_tool></contributor>");
        let scene = read("held.dae", held.replace("<asset>", &by).as_bytes());
        close(at(&scene, 0.0, 3, 1), [1.0, up, 0.0]);
    }
}

#[test]
fn a_dae_file_that_holds_itself_or_swells_is_refused() {
    let itself = view("<node id='n0'><instance_node url='#n0'/></node>");
    let doubling: String = (0..40)
        .map(|k| {
            format!(
                "<node id='n{k}'>{}</node>",
                format!("<instance_node url='#n{}'/>", k + 1).repeat(2)
            )
        })
        .collect();
    let deep = |open: &str| {
        let (open, close) = (open.repeat(200_000), "</a>".repeat(200_000));
        format!("<COLLADA>{open}{close}</COLLADA>")
    };
    let spaces: String = (0..9000).map(|k| format!(" xmlns:n{k}='u{k}'")).collect();
    let given: String = (0..9000).map(|k| format!(" n{k}=''")).collect();
    for file in [
        itself,
        view(&doubling),
        format!("<COLLADA{spaces}/>"),
        format!("<COLLADA{given}/>"),
        deep("<a>"),
        deep("<a b='/>'><!--</a>--><![CDATA[</a>]]><?c </a>?>"),
        deep("<a>").replace("<COLLADA>", "<COLLADA><!--><![CDATA[-->"),
    ] {
        let told = refused("swells.dae", file.as_bytes());
        assert!(told.contains("larger than"), "{told}");
    }
    for (many, inside) in [
        (
            1000,
            format!("<instance_geometry url='#{}'/>", "x".repeat(60_000)),
        ),
        (1000, turned(60_000)),
        (1000, wide(60_000)),
    ] {
        let one = "<instance_node url='#n1'/>".repeat(many);
        let file = view(&format!(
            "<node id='n0'>{one}</node><node id='n1'>{inside}</node>"
        ));
        let told = refused("again.dae", file.as_bytes());
        assert!(told.contains("larger than"), "{told}");
    }
    let entity = "<!DOCTYPE a [<!ENTITY b SYSTEM 'file:///etc/hosts'>]><COLLADA>&b;</COLLADA>";
    refused("entity.dae", entity.as_bytes());
    refused("page.dae", b"<html/>");
    for (from, to) in [
        ("<p>0 0 1 0 2 0 3 0</p>", "<p>0 0 1 0 2 0 9 0</p>"),
        ("<vcount>4</vcount>", "<vcount>4000000000</vcount>"),
        ("<vcount>4</vcount>", "<vcount>3</vcount>"),
    ] {
        refused("lies.dae", ARM.replace(from, to).as_bytes());
    }
    for (from, to) in [
        (r#"stride="3""#, r#"stride="18446744073709551615""#),
        (
            r#"offset="1" set="0""#,
            r#"offset="18446744073709551615" set="0""#,
        ),
        (r#"count="2">0 1<"#, r#"count="2">1 0<"#),
        ("low high", "low nobody"),
    ] {
        let scene = read_within("odd.dae", ARM.replace(from, to).as_bytes(), SMALL);
        assert!(!matches!(scene, Err(SceneError::Cancelled)));
    }
}
