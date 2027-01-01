use std::time::{Duration, Instant};

use super::*;

const ROOM: &str = r##"#usda 1.0
(
    defaultPrim = "Room"
    metersPerUnit = 0.01
    upAxis = "Z"
    startTimeCode = 24
    endTimeCode = 72
    timeCodesPerSecond = 24
    subLayers = [@./parts/colours.usda@ (offset = 24)]
)

def Xform "Room" (
    customData = { dictionary Made = { bool by = 1 } }
)
{
    def Xform "Chair" (
        prepend references = @parts/chair.usda@
        variants = { string size = "tall" }
    )
    {
        double3 xformOp:translate = (0, 0, 100)
        uniform token[] xformOpOrder = ["xformOp:translate"]
    }

    def Xform "Again" (
        references = @parts/chair.usda@</Chair>
    )
    {
        over "Seat" { token visibility = "invisible" }
    }

    // Kept in the file, { and turned off.
    /* def Cube "Old" { */
    def "Gone" (active = false) { def Cube "Box" { } } // the end
}
"##;

const CHAIR: &str = r##"#usda 1.0
( defaultPrim = "Chair" )
def Xform "Chair" ( variantSets = "size" )
{
    variantSet "size" = {
        "tall" { over "Seat" { float3 xformOp:scale = (1, 1, 3) } }
        "low" { over "Seat" { float3 xformOp:scale = (1, 1, 0.5) } }
    }
    def Mesh "Seat"
    {
        point3f[] points = [(0, 0, 0), (100, 0, 0), (100, 0, 100), (0, 0, 100)]
        int[] faceVertexCounts = [4]
        int[] faceVertexIndices = [0, 1, 2, 3]
        texCoord2f[] primvars:map = [(0.25, 0)] ( interpolation = "constant" )
        double xformOp:rotateZ.timeSamples = { 0: 0, 24: 360, }
        uniform token[] xformOpOrder = ["xformOp:rotateZ", "xformOp:scale"]
        rel material:binding = </Chair/Wood>
    }
    def Material "Wood"
    {
        token outputs:surface.connect = <Surface.outputs:surface>
        def Shader "Surface"
        {
            uniform token info:id = "UsdPreviewSurface"
            color3f inputs:diffuseColor.connect = </Chair/Wood/Picture.outputs:rgb>
            float inputs:roughness = 0.25
            token outputs:surface
        }
        def Shader "Picture"
        {
            uniform token info:id = "UsdUVTexture"
            asset inputs:file = @wood.bmp@
            float2 inputs:st.connect = </Chair/Wood/Set.outputs:result>
            float3 outputs:rgb
        }
        def Shader "Set"
        {
            uniform token info:id = "UsdPrimvarReader_float2"
            string inputs:varname = "map"
        }
    }
}
"##;

const COLOURS: &str = r##"#usda 1.0
over "Room"
{
    over "Chair" { over "Seat" { double xformOp:rotateZ.timeSamples = { 0: 0, 48: 180 } } }
}
"##;

fn made(files: &[(&str, &[u8])], limits: Limits) -> Result<ModelScene, SceneError> {
    let dir = tempfile::tempdir().unwrap();
    for (name, bytes) in files {
        let path = dir.path().join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }
    let path = dir.path().join(files[0].0);
    let scene = crate::read_native(&path, limits, &AtomicBool::new(false));
    let used = crate::dependants(&path);
    if let Ok(scene) = &scene {
        let missing = &scene.missing;
        assert!(used.len() + missing.len() + 1 >= files.len(), "{used:?}");
        assert!(!missing.iter().any(|m| used.iter().any(|u| u.ends_with(m))));
    }
    scene
}

fn named(scene: &ModelScene, path: &str) -> usize {
    let found = scene.nodes.iter().position(|n| n.path == path);
    found.unwrap_or_else(|| panic!("{path} isn't there"))
}

#[test]
fn a_usd_scene_opens_from_every_file_it_is_made_of() {
    let picture = picture();
    let files: [(&str, &[u8]); 4] = [
        ("room.usda", ROOM.as_bytes()),
        ("parts/chair.usda", CHAIR.as_bytes()),
        ("parts/colours.usda", COLOURS.as_bytes()),
        ("parts/wood.bmp", &picture),
    ];
    let scene = made(&files, Limits::MODEL).unwrap();
    assert!(scene.missing.is_empty(), "{:?}", scene.missing);
    let names: Vec<_> = scene.nodes.iter().map(|n| n.path.as_str()).collect();
    assert_eq!(
        names,
        ["Room", "Room/Chair", "Room/Chair/Seat", "Room/Again"]
    );

    let seat = named(&scene, "Room/Chair/Seat");
    close(at(&scene, 0.0, seat, 2), [1.0, 4.0, 0.0]);
    close(at(&scene, 1.0, seat, 2), [0.0, 4.0, -1.0]);
    close(at(&scene, 2.0, seat, 1), [-1.0, 1.0, 0.0]);

    let p = &scene.meshes[0].primitives[0];
    assert_eq!(p.uv0[0], [0.25, 1.0]);
    let material = &scene.materials[p.material.unwrap()];
    assert_eq!((&*material.name, material.roughness), ("Wood", 0.25));
    let image = scene.textures[0].image.as_ref().unwrap();
    assert_eq!(image.rgba8, [30, 20, 10, 255]);
}

const BENT: &str = r##"#usda 1.0
( metersPerUnit = 1 timeCodesPerSecond = 10 )
def SkelRoot "Man"
{
    def Skeleton "Bones"
    {
        uniform token[] joints = ["low", "low/high"]
        uniform matrix4d[] bindTransforms = [
            ((1, 0, 0, 0), (0, 1, 0, 0), (0, 0, 1, 0), (0, 0, 0, 1)),
            ((1, 0, 0, 0), (0, 1, 0, 0), (0, 0, 1, 0), (0, 5, 0, 1))]
        rel skel:animationSource = <Moves>
        def SkelAnimation "Moves"
        {
            uniform token[] joints = ["low/high", "low"]
            float3[] translations = [(0, 5, 0), (1, 0, 0)]
            quatf[] rotations.timeSamples = {
                10: [(1, 0, 0, 0), (1, 0, 0, 0)],
                20: [(0, 0, 0, 1), (1, 0, 0, 0)],
            }
            half3[] scales = [(1, 1, 1), (1, 1, 1)]
            uniform token[] blendShapes = ["wide"]
            float[] blendShapeWeights.timeSamples = { 10: [0], 20: [1] }
        }
    }
    def Mesh "Body"
    {
        rel skel:skeleton = </Man/Bones>
        point3f[] points = [(0, 0, 0), (1, 0, 0), (0, 6, 0)]
        int[] faceVertexCounts = [3]
        int[] faceVertexIndices = [0, 1, 2]
        int[] primvars:skel:jointIndices = [0, 0, 1] ( elementSize = 1 interpolation = "vertex" )
        float[] primvars:skel:jointWeights = [1, 1, 1] ( elementSize = 1 interpolation = "vertex" )
        uniform token[] skel:blendShapes = ["wide"]
        rel skel:blendShapeTargets = </Man/Body/Wide>
        def BlendShape "Wide"
        {
            uniform vector3f[] offsets = [(2, 0, 0)]
            uniform int[] pointIndices = [1]
        }
    }
}
"##;

#[test]
fn a_usd_skeleton_and_its_blend_shapes_move_the_mesh() {
    let guide = "\"Bones\"\n    {\n uniform token purpose = \"guide\"";
    let guide = BENT.replace("\"Bones\"\n    {", guide);
    assert!(guide.contains("guide"));
    for file in [BENT, guide.as_str()] {
        let scene = read("man.usda", file.as_bytes());
        let body = named(&scene, "Man/Body");
        assert_eq!(scene.clips[0].duration, 1.0);
        close(at(&scene, 0.0, body, 2), [1.0, 6.0, 0.0]);
        close(at(&scene, 1.0, body, 2), [1.0, 4.0, 0.0]);
        close(at(&scene, 0.5, body, 1), [3.0, 0.0, 0.0]);
    }
}

#[test]
fn a_usd_part_turns_evenly_and_the_short_way_between_far_keys() {
    let hand = r##"#usda 1.0
( metersPerUnit = 1 timeCodesPerSecond = 1 )
def Mesh "Hand"
{
    point3f[] points = [(0, 0, 0), (1, 0, 0), (0, 1, 0)]
    int[] faceVertexCounts = [3]
    int[] faceVertexIndices = [0, 1, 2]
    quatf xformOp:orient.timeSamples = { 0: (1, 0, 0, 0), 3: (-0.5, 0, 0, -0.8660254) }
    uniform token[] xformOpOrder = ["xformOp:orient"]
}
"##;
    let scene = read("hand.usda", hand.as_bytes());
    let turn = 40f32.to_radians();
    let hand = named(&scene, "Hand");
    close(at(&scene, 1.0, hand, 1), [turn.cos(), turn.sin(), 0.0]);
}

const FLAG: &str = r##"#usda 1.0
( metersPerUnit = 1 upAxis = "Y" startTimeCode = 0 timeCodesPerSecond = 1 )
def Mesh "Flag"
{
    point3f[] points = [(0, 0, 0), (1, 0, 0), (0, 1, 0)]
    point3f[] points.timeSamples = {
        0: [(0, 0, 0), (1, 0, 0), (0, 1, 0)], 2: [(0, 0, 2), (1, 0, 2), (0, 1, 2)] }
    int[] faceVertexCounts = [3]
    int[] faceVertexIndices = [0, 1, 2]
    uniform token orientation = "leftHanded"
}
"##;

#[derive(Default)]
struct Crate {
    old: bool,
    file: Vec<u8>,
    tokens: Vec<&'static str>,
    fields: Vec<(i32, u64)>,
    sets: Vec<i32>,
    specs: Vec<[i32; 3]>,
    paths: [Vec<i32>; 3],
}

fn squeezed(bytes: &[u8]) -> Vec<u8> {
    let small = lz4_flex::block::compress(bytes);
    let mut out = (small.len() as u64 + 1).to_le_bytes().to_vec();
    out.push(0);
    out.extend(small);
    out
}

fn whole(values: &[i32]) -> Vec<u8> {
    let mut out = 1i32.to_le_bytes().to_vec();
    let mut codes = vec![0u8; values.len().div_ceil(4)];
    let mut rest: Vec<u8> = Vec::new();
    let mut last = 0i32;
    for (k, &value) in values.iter().enumerate() {
        let by = value.wrapping_sub(last);
        last = value;
        let code = match by {
            1 => 0,
            -128..=127 => 1,
            _ => 3,
        };
        codes[k / 4] |= code << (k % 4 * 2);
        rest.extend(&by.to_le_bytes()[..[0, 1, 2, 4][usize::from(code)]]);
    }
    out.extend(codes);
    out.extend(rest);
    squeezed(&out)
}

impl Crate {
    fn token(&mut self, name: &'static str) -> i32 {
        let known = self.tokens.iter().position(|t| *t == name);
        known.unwrap_or_else(|| {
            self.tokens.push(name);
            self.tokens.len() - 1
        }) as i32
    }

    fn put(&mut self, bytes: impl IntoIterator<Item = u8>) -> u64 {
        let at = self.file.len() as u64;
        self.file.extend(bytes);
        at
    }

    fn array(&mut self, kind: u64, count: u64, bytes: Vec<u8>) -> u64 {
        let mut size = count.to_le_bytes().to_vec();
        size.truncate(if self.old { 4 } else { 8 });
        1 << 63 | kind << 48 | self.put(size.into_iter().chain(bytes))
    }

    fn points(&mut self, z: f32) -> u64 {
        let all = [[0.0, 0.0, z], [1.0, 0.0, z], [0.0, 1.0, z]];
        let bytes = all.iter().flatten().flat_map(|f: &f32| f.to_le_bytes());
        self.array(24, 3, bytes.collect())
    }

    fn spec(&mut self, path: i32, kind: i32, fields: &[(&'static str, u64)]) {
        self.specs.push([path, self.sets.len() as i32, kind]);
        for &(name, rep) in fields {
            let name = self.token(name);
            self.sets.push(self.fields.len() as i32);
            self.fields.push((name, rep));
        }
        self.sets.push(-1);
    }

    fn finish(mut self) -> Vec<u8> {
        let tokens = self.tokens.join("\0") + "\0";
        let reps: Vec<u8> = self.fields.iter().flat_map(|f| f.1.to_le_bytes()).collect();
        let names: Vec<i32> = self.fields.iter().map(|f| f.0).collect();
        let spec = |k: usize| whole(&self.specs.iter().map(|s| s[k]).collect::<Vec<_>>());
        let count = |n: usize| (n as u64).to_le_bytes().to_vec();
        let sections = [
            (
                "TOKENS",
                [
                    count(self.tokens.len()),
                    count(tokens.len()),
                    squeezed(tokens.as_bytes()),
                ]
                .concat(),
            ),
            ("STRINGS", count(0)),
            (
                "FIELDS",
                [count(names.len()), whole(&names), squeezed(&reps)].concat(),
            ),
            (
                "FIELDSETS",
                [count(self.sets.len()), whole(&self.sets)].concat(),
            ),
            ("PATHS", {
                let paths = self.paths.each_ref().map(|p| whole(p)).concat();
                let n = self.paths[0].len();
                [count(n), count(n), paths].concat()
            }),
            (
                "SPECS",
                [count(self.specs.len()), spec(0), spec(1), spec(2)].concat(),
            ),
        ];
        let mut table = count(sections.len());
        for (name, bytes) in sections {
            let mut named = [0; 16];
            named[..name.len()].copy_from_slice(name.as_bytes());
            table.extend(named);
            let size = bytes.len();
            table.extend(self.put(bytes).to_le_bytes());
            table.extend(count(size));
        }
        let at = self.put(table);
        self.file[16..24].copy_from_slice(&at.to_le_bytes());
        self.file
    }
}

fn packed(jumps: [i32; 6], version: u8, side: Option<u64>) -> Vec<u8> {
    let mut c = Crate {
        old: version < 7,
        ..Crate::default()
    };
    c.put(*b"PXR-USDC\0");
    c.put([version, 0, 0, 0, 0, 0, 0]);
    c.put([0; 72]);
    let inline = |kind: u64, bits: u32| 1 << 62 | kind << 48 | u64::from(bits);
    let word = |c: &mut Crate, name| inline(11, c.token(name) as u32);
    let one = f32::to_bits(1.0);
    let up = word(&mut c, "Y");
    let start = [
        ("startTimeCode", inline(9, 0)),
        ("timeCodesPerSecond", inline(9, one)),
    ];
    c.spec(
        0,
        7,
        &[[("metersPerUnit", inline(9, one)), ("upAxis", up)], start].concat(),
    );
    let mesh = word(&mut c, "Mesh");
    c.spec(1, 6, &[("specifier", inline(42, 0)), ("typeName", mesh)]);

    let (first, last) = (c.points(0.0), c.points(2.0));
    let times: Vec<u8> = [0.0f64, 2.0].iter().flat_map(|t| t.to_le_bytes()).collect();
    let times = c.put(2u64.to_le_bytes().into_iter().chain(times));
    let mut samples = 8u64.to_le_bytes().to_vec();
    samples.extend((48u64 << 48 | times).to_le_bytes());
    samples.extend(8u64.to_le_bytes());
    samples.extend(2u64.to_le_bytes());
    samples.extend([first, last].iter().flat_map(|r| r.to_le_bytes()));
    let samples = 46 << 48 | c.put(samples);
    c.spec(2, 1, &[("default", first), ("timeSamples", samples)]);
    let ints = |v: &[i32]| v.iter().flat_map(|n| n.to_le_bytes()).collect::<Vec<u8>>();
    let sizes = c.array(3, 1, ints(&[3]));
    c.spec(3, 1, &[("default", sizes)]);
    let order = c.array(3, 3, ints(&[0, 1, 2]));
    c.spec(4, 1, &[("default", order)]);
    let left = word(&mut c, "leftHanded");
    c.spec(5, 1, &[("default", side.unwrap_or(left))]);

    let props = [
        "points",
        "faceVertexCounts",
        "faceVertexIndices",
        "orientation",
    ];
    let mut names = vec![0, c.token("Flag")];
    names.extend(props.map(|p| -c.token(p)));
    c.paths = [vec![0, 1, 2, 3, 4, 5], names, jumps.to_vec()];
    c.finish()
}

const JUMPS: [i32; 6] = [-1, -1, 0, 0, 0, -2];

fn zipped(files: &[(&str, &[u8])], method: u8) -> Vec<u8> {
    let (mut out, mut list) = (Vec::new(), Vec::new());
    for (name, bytes) in files {
        let at = (out.len() as u32).to_le_bytes();
        let size = (bytes.len() as u32).to_le_bytes();
        let long = [name.len() as u8, 0];
        let head = [
            &[20, 0, 0, 0, method, 0, 0, 0, 0, 0, 0, 0, 0, 0][..],
            &size,
            &size,
            &long,
            &[0, 0],
        ];
        let head = head.concat();
        out.extend([b"PK\x03\x04", &*head, name.as_bytes(), bytes].concat());
        list.extend([b"PK\x01\x02\x14\0", &*head, &[0; 10], &at, name.as_bytes()].concat());
    }
    let count = [files.len() as u8, 0];
    let (size, at) = (
        (list.len() as u32).to_le_bytes(),
        (out.len() as u32).to_le_bytes(),
    );
    out.extend(list);
    out.extend(
        [
            &b"PK\x05\x06\0\0\0\0"[..],
            &count,
            &count,
            &size,
            &at,
            &[0, 0],
        ]
        .concat(),
    );
    out
}

#[test]
fn the_packed_and_zipped_kinds_of_usd_read_the_same_as_the_written_one() {
    let written = read("flag.usda", FLAG.as_bytes());
    close(at(&written, 1.0, 0, 2), [0.0, 0.0, 1.0]);
    assert_eq!(written.meshes[0].primitives[0].normals[0], [0.0, 0.0, -1.0]);
    let packed = packed(JUMPS, 8, None);
    let outer = b"#usda 1.0\ndef \"Flag\" (references = @parts/flag.usdc@</Flag>) {}\n";
    let outer = [
        &b"#usda 1.0\n( metersPerUnit = 1 startTimeCode = 0 timeCodesPerSecond = 1 )\n"[..],
        &outer[10..],
    ]
    .concat();
    let files: [(&str, &[u8]); 2] = [("scene.usda", &outer), ("parts/flag.usdc", &packed)];
    for (name, file) in [
        ("flag.usd", packed.clone()),
        ("flag.usd", self::packed(JUMPS, 6, None)),
        ("flag.usdz", zipped(&files, 0)),
        ("flag.usdz", zipped(&[("flag.usdc", &packed)], 0)),
    ] {
        let scene = read(name, &file);
        assert_eq!(scene.meshes, written.meshes, "{name}");
        assert_eq!(scene.clips, written.clips, "{name}");
    }
    refused("flag.usdz", &zipped(&[("flag.usdc", &packed)], 8));
}

#[test]
fn a_referenced_usd_part_follows_what_it_inherits() {
    let shelf = r##"#usda 1.0
def "Shelf"
{
    def Cube "Source" { color3f[] primvars:displayColor = [(1, 0, 0)] }
    def Cube "Copy" ( inherits = </Shelf/Source> ) { }
}
def "Again" ( references = </Shelf> )
{
    over "Source" { color3f[] primvars:displayColor = [(0, 1, 0)] }
}
"##;
    let scene = read("shelf.usda", shelf.as_bytes());
    for (path, colour) in [
        ("Shelf/Copy", [1.0, 0.0, 0.0, 1.0]),
        ("Again/Copy", [0.0, 1.0, 0.0, 1.0]),
    ] {
        let mesh = scene.nodes[named(&scene, path)].mesh.unwrap();
        assert_eq!(
            scene.meshes[mesh].primitives[0].colours[0], colour,
            "{path}"
        );
    }
}

#[test]
fn a_usd_file_that_lies_never_panics_or_hangs() {
    let whole = packed(JUMPS, 8, None);
    never_panics("flag.usdc", &whole);
    never_panics("flag.usdz", &zipped(&[("flag.usdc", &whole)], 0));
    never_panics("man.usda", BENT.as_bytes());
    for jumps in [
        [1; 6],
        [2, 2, 1, 1, 1, 1],
        [-1; 6],
        [i32::MAX; 6],
        [i32::MIN; 6],
    ] {
        let _ = read_within("flag.usdc", &packed(jumps, 8, None), SMALL);
    }
    let deep = format!("#usda 1.0\n{}", "def \"a\" {".repeat(100_000));
    refused("deep.usda", deep.as_bytes());
    let deep = format!("#usda 1.0\ndef \"a\" {{ int[] b = {}", "[".repeat(100_000));
    refused("deep.usda", deep.as_bytes());
    let deep = "</b> (c = ".repeat(100_000);
    let deep = format!("#usda 1.0\ndef \"a\" (references = {deep}");
    refused("deep.usda", deep.as_bytes());
    let long = format!("#usda 1.0\ndef Cube \"{}\" {{}}", "a".repeat(1 << 20));
    refused("long.usda", long.as_bytes());
}

#[test]
fn a_usd_file_opens_with_the_odd_things_people_write_in_it() {
    let odd = r##"#usda 1.0
( relocates = { </A/B>: </A/C> } )
def """éa""" ( doc = """it's
 \"good\"""" prefixSubstitutions = { "a": "b" } ) {}
def Xform "B" { dictionary d = # one { "
 { int a = 1 } }
def Cube "Ok"
{
    double3 xformOp:scale.timeSamples = { 0: (1, 1, 1), 24: (2, 2, 2), 1e300: (3, 3, 3) }
    uniform token[] xformOpOrder = ["xformOp:scale"]
}
"##;
    let scene = read("odd.usda", odd.as_bytes());
    named(&scene, "Ok");
    assert_eq!(scene.clips[0].duration, 1.0);
    let lost = 1 << 63 | 11 << 48 | ((1 << 48) - 1);
    let scene = read("flag.usdc", &packed(JUMPS, 8, Some(lost)));
    assert_eq!(scene.missing, ["Flag"]);
    close(at(&scene, 1.0, 0, 2), [0.0, 1.0, 1.0]);
}

#[test]
fn usd_parts_that_hold_each_other_come_to_an_end() {
    let start = Instant::now();
    let mut twice = String::from("#usda 1.0\ndef Cube \"Shown\" (references = </p0>) {}\n");
    let mut wide = String::from("#usda 1.0\ndef Cube \"Shown\" (references = </p0>) {}\n");
    for k in 0..64 {
        let next = format!("</p{}>", k + 1);
        twice += &format!("def \"p{k}\" (references = [{next}, {next} (offset = 1)]) {{}}\n");
        let child = |n: &str| format!("def \"{n}\" (references = {next}) {{}}");
        wide += &format!("def \"p{k}\" {{ {} {} }}\n", child("a"), child("b"));
    }
    read("twice.usda", twice.as_bytes());
    refused("wide.usda", wide.as_bytes());
    let round =
        b"#usda 1.0\ndef Cube \"A\" (references = </B>) { def \"C\" (references = </A>) {} }\n\
        def \"B\" (references = [</A>, @round.usda@</A>]) { def \"D\" (inherits = </B>) {} }\n";
    read("round.usda", round);
    let under = b"#usda 1.0\n(subLayers = [@round.usda@, @./round.usda@])\ndef Cube \"A\" {}\n";
    read("round.usda", under);
    assert!(start.elapsed() < Duration::from_secs(20));
}

#[test]
fn long_usd_lists_come_to_an_end() {
    let start = Instant::now();
    let many = |each: &dyn Fn(usize) -> String| (0..20_000).map(each).collect::<String>();
    let under = many(&|k| format!("</b{k}>,"));
    let under = format!("#usda 1.0\ndef \"P\" (prepend references = [{under}]) {{}}");
    let gone = many(&|k| format!("</a{k}>,"));
    let sets = many(&|k| format!("variantSet \"s{k}\" = {{ \"a\" {{}} }}\n"));
    for rest in [
        format!("over \"P\" (delete references = [{gone}]) {{}}"),
        format!("def \"P\" {{ {sets} }}"),
        many(&|k| format!("def \"p{k}\" (references = @gone.usda@) {{}}\n")),
    ] {
        let head = "( subLayers = [@under.usda@] )\ndef Cube \"Shown\" {}";
        let long = format!("#usda 1.0\n{head}\n{rest}");
        let files: [(&str, &[u8]); 2] = [
            ("long.usda", long.as_bytes()),
            ("under.usda", under.as_bytes()),
        ];
        named(&made(&files, Limits::MODEL).unwrap(), "Shown");
    }
    let chain = many(&|k| format!("def \"p{k}\" (references = </p{}>) {{}}\n", k + 1));
    let chain = format!("#usda 1.0\n{chain}");
    assert!(read_within("chain.usda", chain.as_bytes(), Limits::MODEL).is_err());
    assert!(start.elapsed() < Duration::from_secs(20));
}

#[test]
fn a_usd_reference_reaches_inside_a_part_from_another_file() {
    let room = br#"#usda 1.0
( metersPerUnit = 1 startTimeCode = 0 timeCodesPerSecond = 1 )
class "_kit" { def Cube "Box" { double size = 6 } }
def "Kit" ( inherits = </_kit> ) {}
def "Chair" ( references = @chair.usda@</Chair> (offset = 1) ) {}
def "Leg" ( references = </Chair/Legs/Leg> (offset = 1) ) {}
def "Box" ( references = </Kit/Box> ) {}
"#;
    let chair = br#"#usda 1.0
( metersPerUnit = 1 timeCodesPerSecond = 1 )
def "Chair" { def "Legs" { def Cube "Leg"
{
    double size = 4
    double3 xformOp:translate.timeSamples = { 0: (0, 0, 0), 8: (8, 0, 0) }
    uniform token[] xformOpOrder = ["xformOp:translate"]
} } }
"#;
    let files: [(&str, &[u8]); 2] = [("room.usda", room), ("chair.usda", chair)];
    let scene = made(&files, Limits::MODEL).unwrap();
    for (path, time, corner) in [
        ("Chair/Legs/Leg", 5.0, 6.0),
        ("Leg", 5.0, 5.0),
        ("Kit", 0.0, 3.0),
        ("Box", 0.0, 3.0),
    ] {
        let node = named(&scene, path);
        let all = (0..24).map(|v| at(&scene, time, node, v).x);
        assert_eq!(all.fold(f32::MIN, f32::max), corner, "{path}");
    }
}

#[test]
fn usd_parts_from_one_file_keep_what_makes_them_differ() {
    let chair = r#"#usda 1.0
( metersPerUnit = 1 startTimeCode = 0 timeCodesPerSecond = 1 )
def "Chair" ( variantSets = "look" variants = { string look = "red" } )
{
    variantSet "look" = {
        "red" { over "Mat" { over "S" { color3f inputs:diffuseColor = (1, 0, 0) } } }
        "blue" { over "Mat" { over "S" { color3f inputs:diffuseColor = (0, 0, 1) } } }
    }
    def Mesh "Seat"
    {
        point3f[] points.timeSamples = {
            0: [(0, 0, 0), (1, 0, 0), (0, 1, 0)], 4: [(4, 0, 0), (5, 0, 0), (4, 1, 0)] }
        int[] faceVertexCounts = [3]
        int[] faceVertexIndices = [0, 1, 2]
        def GeomSubset "Part" { int[] indices = [0] rel material:binding = </Chair/Mat> }
    }
    def Material "Mat"
    {
        token outputs:surface.connect = </Chair/Mat/S.outputs:surface>
        def Shader "S" { uniform token info:id = "UsdPreviewSurface" }
    }
}
def "Blue" ( references = </Chair> (offset = 2) variants = { string look = "blue" } ) {}
"#;
    let scene = read("chair.usda", chair.as_bytes());
    for (path, x, colour) in [
        ("Chair/Seat", 2.0, [1.0, 0.0, 0.0, 1.0]),
        ("Blue/Seat", 0.0, [0.0, 0.0, 1.0, 1.0]),
    ] {
        let seat = named(&scene, path);
        close(at(&scene, 2.0, seat, 0), [x, 0.0, 0.0]);
        let mesh = &scene.meshes[scene.nodes[seat].mesh.unwrap()];
        let material = mesh.primitives[0].material.unwrap();
        assert_eq!(scene.materials[material].base_colour, colour, "{path}");
    }
}

#[test]
fn usd_instances_follow_the_lists_that_choose_them() {
    let files: [(&str, &[u8]); 2] = [
        (
            "over.usda",
            br#"#usda 1.0
( metersPerUnit = 1 subLayers = [@base.usda@] )
over "I" { append rel prototypes = </I/Q> int64[] invisibleIds = [7] def Cube "Q" {} }
"#,
        ),
        (
            "base.usda",
            br#"#usda 1.0
def PointInstancer "I"
{
    rel prototypes = </I/P>
    int[] protoIndices = [0, 1, 1]
    int64[] ids = [5, 7, 9]
    point3f[] positions = [(0, 0, 0), (9, 0, 0), (5, 0, 0)]
    def Sphere "P" {}
    double xformOp:translateY = 3
    uniform token[] xformOpOrder = ["xformOp:translateY"]
}
"#,
        ),
    ];
    let scene = made(&files, Limits::MODEL).unwrap();
    assert_eq!(scene.meshes.len(), 2);
    let drawn = scene.nodes.iter().filter(|n| n.mesh.is_some());
    assert_eq!(drawn.count(), 2);
    close(scene.bounds.max.into(), [6.0, 4.0, 1.0]);
}

#[test]
fn a_usd_scene_opens_without_the_parts_it_cannot_find() {
    let room = b"#usda 1.0\n( subLayers = [@gone.usda@] )\n\
        def Cube \"Box\" { double size = 4 rel material:binding = </Paint> }\n\
        def \"Far\" (references = @bad.usdc@) {}\n\
        def Mesh \"Torn\" { point3f[] points = [(0, 0, 0)] int[] faceVertexCounts = [3]\n\
        int[] faceVertexIndices = [0, 1, 2] }\n\
        def Material \"Paint\" { token outputs:surface.connect = </Paint/Odd.outputs:out>\n\
        def Shader \"Odd\" { uniform token info:id = \"ND_standard_surface_surfaceshader\" } }\n";
    let files: [(&str, &[u8]); 2] = [("room.usda", room), ("bad.usdc", b"PXR-USDC")];
    let scene = made(&files, Limits::MODEL).unwrap();
    assert_eq!(scene.missing, ["Torn", "bad.usdc", "gone.usda"]);
    assert_eq!(scene.bounds.max, [0.02; 3]);
    assert_eq!(scene.materials[0].name, "Paint");
}

#[test]
fn a_usd_scene_lists_only_files_it_could_use() {
    let dir = tempfile::tempdir().unwrap();
    let zip = [b"PK\x05\x06".as_slice(), &[0; 18]].concat();
    std::fs::write(dir.path().join("other.zip"), zip).unwrap();
    let path = dir.path().join("room.usda");
    let text = "#usda 1.0\ndef \"Room\" (references = @other.zip[a]@) {}\n";
    std::fs::write(&path, text).unwrap();
    assert!(crate::dependants(&path).is_empty());
}

const SWARM: &str = r#"#usda 1.0
( metersPerUnit = 1 upAxis = "Y" startTimeCode = 0 timeCodesPerSecond = 1 )
def PointInstancer "I"
{
    rel prototypes = </I/P>
    int[] protoIndices = [0, 0]
    int64[] ids.timeSamples = { 0: [5, 7], 2: [7, 9], 4: [7, 9] }
    point3f[] positions.timeSamples = {
        0: [(0, 0, 0), (1, 0, 0)], 2: [(3, 0, 0), (9, 0, 0)], 4: [(3, 4, 0), (9, 9, 0)] }
    quath[] orientations.timeSamples = {
        0: [(1, 0, 0, 0), (1, 0, 0, 0)], 2: [(0.5, 0, 0, 0.8660254), (1, 0, 0, 0)] }
    def Mesh "P"
    {
        point3f[] points = [(1, 0, 0), (2, 0, 0), (1, 1, 0)]
        int[] faceVertexCounts = [3]
        int[] faceVertexIndices = [0, 1, 2]
    }
}
"#;

#[test]
fn usd_instances_move_turn_and_come_and_go() {
    let scene = read("swarm.usda", SWARM.as_bytes());
    assert_eq!(scene.meshes.len(), 1);
    let [gone, stays, new] = ["I/I 1", "I/I 2", "I/I 2#2"].map(|path| named(&scene, path));
    for (time, x) in [(0.0, 1.0), (1.9, 1.0), (2.0, 0.0), (4.0, 0.0)] {
        close(at(&scene, time, gone, 0), [x, 0.0, 0.0]);
    }
    let high = 0.75f32.sqrt();
    close(at(&scene, 0.0, stays, 0), [2.0, 0.0, 0.0]);
    close(at(&scene, 0.5, stays, 0), [1.5 + high, 0.5, 0.0]);
    close(at(&scene, 1.0, stays, 0), [2.5, high, 0.0]);
    close(at(&scene, 3.0, stays, 0), [2.5, 2.0 + high, 0.0]);
    close(at(&scene, 1.9, new, 0), at(&scene, 0.0, new, 1).to_array());
    close(at(&scene, 2.0, new, 0), [10.0, 0.0, 0.0]);
    close(at(&scene, 3.0, new, 1), [11.0, 4.5, 0.0]);
}
