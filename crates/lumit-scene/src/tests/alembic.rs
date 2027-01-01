use super::*;

#[derive(Default)]
struct Ogawa(Vec<u8>);

enum Holds {
    Samples(u32, Vec<Vec<u8>>),
    Group(u64),
}

const BYTES: u32 = 1;
const WHOLE: u32 = 6;
const FLOAT: u32 = 10;
const LONG: u32 = 11;
const ARRAY: u32 = 2;

impl Ogawa {
    fn data(&mut self, bytes: &[u8]) -> u64 {
        let at = self.0.len() as u64;
        self.0.extend((bytes.len() as u64).to_le_bytes());
        self.0.extend(bytes);
        at | 1 << 63
    }

    fn group(&mut self, inside: &[u64]) -> u64 {
        let at = self.0.len() as u64;
        self.0.extend((inside.len() as u64).to_le_bytes());
        self.0.extend(inside.iter().flat_map(|c| c.to_le_bytes()));
        at
    }

    fn properties(&mut self, list: Vec<(&str, &str, Holds)>) -> u64 {
        let (mut inside, mut heads) = (Vec::new(), Vec::new());
        for (name, meta, holds) in list {
            let mut put = |n: usize| heads.extend((n as u32).to_le_bytes());
            match holds {
                Holds::Group(at) => {
                    put(2 << 2 | 0xff << 20);
                    inside.push(at);
                }
                Holds::Samples(kind, samples) => {
                    put((kind | 2 << 2 | 1 << 8 | 0xff << 20) as usize);
                    put(samples.len());
                    put(1);
                    let array = kind & 3 == ARRAY;
                    let mut kept = Vec::new();
                    for sample in &samples {
                        let mut keyed = vec![0; 16];
                        keyed.extend(sample);
                        kept.push(self.data(&keyed));
                        if array {
                            kept.push(self.data(&[]));
                        }
                    }
                    inside.push(self.group(&kept));
                }
            }
            put(name.len());
            heads.extend(name.as_bytes());
            heads.extend((meta.len() as u32).to_le_bytes());
            heads.extend(meta.as_bytes());
        }
        inside.push(self.data(&heads));
        self.group(&inside)
    }

    fn object(&mut self, own: u64, children: &[(&str, &str, u64)]) -> u64 {
        let mut heads = Vec::new();
        for (name, meta, _) in children {
            heads.extend((name.len() as u32).to_le_bytes());
            heads.extend(name.as_bytes());
            heads.push(0xff);
            heads.extend((meta.len() as u32).to_le_bytes());
            heads.extend(meta.as_bytes());
        }
        heads.extend([0; 32]);
        let mut inside = vec![own];
        inside.extend(children.iter().map(|c| c.2));
        inside.push(self.data(&heads));
        self.group(&inside)
    }

    fn finish(mut self, top: u64) -> Vec<u8> {
        let none = self.data(&[]);
        let mut clocks = Vec::new();
        for start in [0.0f64, 1001.0 / 24.0] {
            clocks.extend(3u32.to_le_bytes());
            clocks.extend((1.0f64 / 24.0).to_le_bytes());
            clocks.extend(1u32.to_le_bytes());
            clocks.extend(start.to_le_bytes());
        }
        let clocks = self.data(&clocks);
        let root = self.group(&[none, none, top, none, clocks, none]);
        self.0[8..16].copy_from_slice(&root.to_le_bytes());
        self.0
    }
}

fn new() -> Ogawa {
    let mut file = b"Ogawa\xff\0\x01".to_vec();
    file.extend([0; 8]);
    Ogawa(file)
}

fn array(kind: u32) -> u32 {
    ARRAY | kind << 4
}

fn floats(values: &[f32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

fn whole(values: &[i32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

const XFORM: &str = "schema=AbcGeom_Xform_v3";
const MESH: &str = "schema=AbcGeom_PolyMesh_v1";

fn mesh(file: &mut Ogawa, points: Vec<Vec<u8>>, order: Vec<Vec<u8>>, red: &[i32]) -> u64 {
    let geometry = file.properties(vec![
        ("P", "geoScope=vtx", Holds::Samples(array(FLOAT), points)),
        (".faceIndices", "", Holds::Samples(array(WHOLE), order)),
        (
            ".faceCounts",
            "",
            Holds::Samples(array(WHOLE), vec![whole(&[4, 3])]),
        ),
        (
            "uv",
            "geoScope=fvr",
            Holds::Samples(array(FLOAT), vec![floats(&[0.25; 14])]),
        ),
    ]);
    let own = file.properties(vec![(".geom", "", Holds::Group(geometry))]);
    let faces = file.properties(vec![(
        ".faces",
        "",
        Holds::Samples(array(WHOLE), vec![whole(red)]),
    )]);
    let set = file.properties(vec![(".faceset", "", Holds::Group(faces))]);
    let set = file.object(set, &[]);
    file.object(own, &[("Red", "schema=AbcGeom_FaceSet_v1", set)])
}

fn lifted(z: f32) -> Vec<u8> {
    floats(&[
        0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 1.0, z, 0.0, 1.0, 0.0, 2.0, 0.0, 0.0,
    ])
}

const ORDER: [i32; 7] = [3, 2, 1, 0, 2, 4, 1];

pub(super) fn flag() -> Vec<u8> {
    let mut file = new();
    let points = [0.0, 0.0, 1.0, 3.0].map(lifted).to_vec();
    let cloth = mesh(&mut file, points, vec![whole(&ORDER)], &[1]);
    let ops = Holds::Samples(1 | BYTES << 4 | 1 << 12, vec![vec![0x10]]);
    let places = [0.0f64, 1.0, 2.0, 3.0].map(|x| {
        let place = [x, 0.0, 0.0];
        place.iter().flat_map(|v| v.to_le_bytes()).collect()
    });
    let values = Holds::Samples(1 | LONG << 4 | 3 << 12, places.to_vec());
    let place = file.properties(vec![(".ops", "", ops), (".vals", "", values)]);
    let own = file.properties(vec![(".xform", "", Holds::Group(place))]);
    let pole = file.object(own, &[("FlagShape", MESH, cloth)]);
    let none = file.properties(vec![]);
    let top = file.object(none, &[("Flag", XFORM, pole)]);
    file.finish(top)
}

#[test]
fn an_alembic_mesh_moves_and_keeps_its_face_sets() {
    let scene = read("flag.abc", &flag());
    assert_eq!(scene.nodes.len(), 1, "one shape sits on its transform");
    assert_eq!(
        (&*scene.nodes[0].name, &*scene.meshes[0].name),
        ("Flag", "FlagShape")
    );
    assert_eq!(scene.materials[0].name, "Red");
    let painted: Vec<_> = (scene.meshes[0].primitives.iter())
        .map(|p| (p.material, p.indices.len()))
        .collect();
    assert_eq!(painted, [(None, 6), (Some(0), 3)]);
    let p = &scene.meshes[0].primitives[0];
    assert!(p.normals.iter().all(|n| n[2] > 0.99), "{:?}", p.normals);
    assert_eq!(p.uv0[0], [0.25, 0.75]);

    assert!((scene.clips[0].duration - 0.125).abs() < 1e-4);
    let lifted = p
        .positions
        .iter()
        .position(|p| p[..2] == [1.0, 1.0])
        .unwrap();
    for (frame, x, z) in [
        (0.0, 0.0, 0.0),
        (1.0, 1.0, 0.0),
        (1.5, 1.5, 0.5),
        (3.0, 3.0, 3.0),
        (9.0, 3.0, 3.0),
    ] {
        close(at(&scene, frame / 24.0, 0, lifted), [x + 1.0, 1.0, z]);
    }
}

#[test]
fn an_alembic_mesh_whose_faces_change_stays_at_its_first_sample() {
    let mut file = new();
    let other = whole(&[0, 1, 2, 3, 2, 4, 1]);
    let points = vec![lifted(0.0), lifted(1.0)];
    let cloth = mesh(&mut file, points, vec![whole(&ORDER), other], &[]);
    let none = file.properties(vec![]);
    let top = file.object(none, &[("Cloth", MESH, cloth)]);
    let scene = read("cloth.abc", &file.finish(top));
    assert!(scene.clips.is_empty());
    assert!(scene.meshes[0].primitives[0].morph_targets.is_empty());
}

#[test]
fn alembic_colours_land_on_the_corners_they_name() {
    let tenths = |n: usize| {
        let reds = (0..n).flat_map(|k| [k as f32 / 10.0, 0.0, 0.0]);
        Holds::Samples(array(FLOAT), vec![floats(&reds.collect::<Vec<_>>())])
    };
    let index = |list: &[i32]| Holds::Samples(array(WHOLE), vec![whole(list)]);
    let by_point = |_: usize, point: usize| point;
    let by_corner = |face: usize, point: usize| {
        let mine = ORDER[face * 4..].iter().position(|&p| p == point as i32);
        face * 4 + mine.unwrap()
    };
    let flipped = |face, point| 6 - by_corner(face, point);
    type Lands<'a> = &'a dyn Fn(usize, usize) -> usize;
    let cases: [(&str, usize, Option<&[i32]>, Lands); 7] = [
        ("con", 1, None, &|_, _| 0),
        ("uni", 2, None, &|face, _| face),
        ("var", 5, None, &by_point),
        ("vtx", 5, None, &by_point),
        ("fvr", 7, None, &by_corner),
        ("fvr", 5, Some(&[]), &by_point),
        ("fvr", 7, Some(&[6, 5, 4, 3, 2, 1, 0]), &flipped),
    ];
    for (scope, count, order, lands) in cases {
        let meta = format!("geoScope={scope};interpretation=rgb");
        let mut file = new();
        let colour = match order {
            None => tenths(count),
            Some(order) => Holds::Group(file.properties(vec![
                (".vals", "", tenths(count)),
                (".indices", "", index(order)),
            ])),
        };
        let more = file.properties(vec![("Cd", meta.as_str(), colour)]);
        let place = Holds::Samples(array(FLOAT), vec![lifted(0.0)]);
        let geometry = file.properties(vec![
            ("P", "geoScope=vtx", place),
            (".faceIndices", "", index(&ORDER)),
            (".faceCounts", "", index(&[4, 3])),
            (".arbGeomParams", "", Holds::Group(more)),
        ]);
        let own = file.properties(vec![(".geom", "", Holds::Group(geometry))]);
        let cloth = file.object(own, &[]);
        let none = file.properties(vec![]);
        let top = file.object(none, &[("Cloth", MESH, cloth)]);
        let scene = read("colours.abc", &file.finish(top));
        let p = &scene.meshes[0].primitives[0];
        for (k, &v) in p.indices.iter().enumerate() {
            let at = p.positions[v as usize];
            let point = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0], [2.0, 0.0]]
                .iter()
                .position(|c| c[..] == at[..2]);
            let value = lands(usize::from(k >= 6), point.unwrap());
            let red = crate::faces::linear(value as f32 / 10.0);
            assert_eq!(p.colours[v as usize][0], red, "{scope} {k}");
        }
    }
}

#[test]
fn an_alembic_file_that_holds_itself_or_lies_is_refused() {
    let mut file = new();
    let none = file.properties(vec![]);
    let names = [("Loop", XFORM, 0); 2];
    let top = file.object(none, &names);
    for k in 0..2 {
        let slot = top as usize + 16 + k * 8;
        file.0[slot..slot + 8].copy_from_slice(&top.to_le_bytes());
    }
    let told = refused("loop.abc", &file.finish(top));
    assert!(told.contains("larger than"), "{told}");

    let mut file = new();
    let none = file.properties(vec![]);
    let top = file.object(none, &[("Far", XFORM, 0)]);
    file.0[top as usize..][..8].fill(0x7f);
    refused("far.abc", &file.finish(top));

    let mut file = new();
    let wrong = whole(&[3, 2, 1, 900, 2, 4, 1]);
    let cloth = mesh(&mut file, vec![lifted(0.0)], vec![wrong], &[]);
    let none = file.properties(vec![]);
    let top = file.object(none, &[("Cloth", MESH, cloth)]);
    let told = refused("wrong.abc", &file.finish(top));
    assert!(told.contains("past its own"), "{told}");
    assert!(refused("old.abc", b"\x89HDF\r\n\x1a\n").contains("HDF5"));
}
