use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

use ufbx::{
    AllocatorOpts, BakeOpts, CoordinateAxes, ErrorType, GeometryTransformHandling, LoadOpts,
    MaterialMap, ProgressCb, ProgressResult,
};

use crate::by_name::{dress, metal_rough, name_from, placed, stood_in, Pictures, Set};
use crate::files::{find, obj_libraries, Reader, VERTEX_BYTES};
use crate::{
    AlphaMode, Camera, Channel, Clip, Image, Interpolation, Light, LightKind, Material, Mesh,
    ModelScene, MorphTarget, Node, Path as Target, Primitive, Projection, SceneError, Skin,
    Texture, TextureRef, UvTransform, Wrap,
};

pub(crate) fn read(r: &mut Reader) -> Result<ModelScene, SceneError> {
    let root = load(r, false)?;
    let mut scene = ModelScene::default();

    r.budget
        .take_items(root.nodes.len() as u64)
        .map_err(|_| r.too_large())?;
    // ufbx numbers each kind of element from nought in its own list, so a
    // typed id is the element's place in ours.
    let id = |e: &ufbx::Element| e.typed_id as usize;
    for node in &root.nodes {
        let t = &node.local_transform;
        scene.nodes.push(Node {
            name: node.element.name.to_string(),
            parent: node.parent.as_ref().map(|p| id(&p.element)),
            children: node.children.iter().map(|c| id(&c.element)).collect(),
            translation: v3(t.translation),
            rotation: quat(t.rotation),
            scale: v3(t.scale),
            mesh: node.mesh.as_ref().map(|m| id(&m.element)),
            camera: node.camera.as_ref().map(|c| id(&c.element)),
            light: node.light.as_ref().map(|l| id(&l.element)),
            skin: node
                .mesh
                .as_ref()
                .and_then(|m| m.skin_deformers.iter().next())
                .map(|s| id(&s.element)),
            weights: node
                .mesh
                .as_ref()
                .map(|m| shapes(m).map(|c| c.weight as f32).collect())
                .unwrap_or_default(),
            ..Node::default()
        });
    }

    scene.skins = root.skin_deformers.iter().map(|s| skin(s, &id)).collect();

    let mut parts = Vec::new();
    for mesh in &root.meshes {
        let mut drawn = Vec::new();
        let mut corners = vec![0u32; mesh.max_face_triangles * 3];
        let mut primitives = Vec::new();
        let skin = mesh.skin_deformers.iter().next();
        let offsets: Vec<_> = shapes(mesh).map(|c| shape_offsets(mesh, c)).collect();
        for part in &mesh.material_parts {
            if part.num_triangles == 0 {
                continue;
            }
            r.take(part.num_triangles * 3 * VERTEX_BYTES)?;
            r.take(part.num_triangles * 3 * offsets.len() * 24)?;
            let second_uv = mesh.uv_sets.get(1).map(|s| &s.vertex_uv);
            let mut p = Primitive {
                morph_targets: vec![MorphTarget::default(); offsets.len()],
                ..Primitive::default()
            };
            for &face in &part.face_indices {
                let Some(&face) = mesh.faces.get(face as usize) else {
                    continue;
                };
                let made = ufbx::triangulate_face(&mut corners, mesh, face) as usize;
                for &i in corners.iter().take(made * 3) {
                    let i = i as usize;
                    p.positions.push(v3(mesh.vertex_position[i]));
                    if mesh.vertex_normal.exists {
                        p.normals.push(v3(mesh.vertex_normal[i]));
                    }
                    // FBX and OBJ put the first row of a picture at v = 1.
                    if mesh.vertex_uv.exists {
                        let uv = mesh.vertex_uv[i];
                        p.uv0.push([uv.x as f32, 1.0 - uv.y as f32]);
                    }
                    if let Some(uv) = second_uv.filter(|s| s.exists).map(|s| s[i]) {
                        p.uv1.push([uv.x as f32, 1.0 - uv.y as f32]);
                    }
                    if mesh.vertex_color.exists {
                        let c = mesh.vertex_color[i];
                        p.colours
                            .push([c.x as f32, c.y as f32, c.z as f32, c.w as f32]);
                    }
                    let vertex = mesh.vertex_indices.get(i).map_or(0, |&v| v as usize);
                    if let Some(skin) = &skin {
                        let (joints, weights) = influences(skin, vertex);
                        p.joints.push(joints);
                        p.weights.push(weights);
                    }
                    for (target, (moved, turned)) in p.morph_targets.iter_mut().zip(&offsets) {
                        target
                            .positions
                            .push(moved.get(vertex).copied().unwrap_or_default());
                        if !turned.is_empty() {
                            target
                                .normals
                                .push(turned.get(vertex).copied().unwrap_or_default());
                        }
                    }
                }
            }
            p.indices = (0..p.positions.len() as u32).collect();
            weld(&mut p);
            p.material = mesh
                .materials
                .get(part.index as usize)
                .map(|m| id(&m.element));
            primitives.push(p);
            drawn.push(part.index as usize);
        }
        parts.push(drawn);
        scene.meshes.push(Mesh {
            name: mesh.element.name.to_string(),
            primitives,
            ..Mesh::default()
        });
    }

    let mut dressed = std::collections::HashMap::new();
    for (node, out) in root.nodes.iter().zip(&mut scene.nodes) {
        let Some(at) = out.mesh.filter(|_| !node.materials.is_empty()) else {
            continue;
        };
        let (Some(mesh), Some(parts)) = (scene.meshes.get(at), parts.get(at)) else {
            continue;
        };
        let own: Vec<_> = parts
            .iter()
            .map(|&p| node.materials.get(p).map(|m| id(&m.element)))
            .collect();
        if mesh
            .primitives
            .iter()
            .map(|p| p.material)
            .eq(own.iter().copied())
        {
            continue;
        }
        if let Some(&copy) = dressed.get(&(at, own.clone())) {
            out.mesh = Some(copy);
            continue;
        }
        let corners: usize = mesh.primitives.iter().map(|p| p.positions.len()).sum();
        r.take(corners * VERTEX_BYTES)?;
        let mut copy = mesh.clone();
        for (p, material) in copy.primitives.iter_mut().zip(&own) {
            p.material = *material;
        }
        out.mesh = Some(scene.meshes.len());
        dressed.insert((at, own), scene.meshes.len());
        scene.meshes.push(copy);
    }

    scene.materials = root
        .materials
        .iter()
        .map(|m| material(&root, m, &id))
        .collect();
    if is_obj(r) {
        let parts = || scene.meshes.iter().flat_map(|m| &m.primitives);
        if parts().any(|p| p.material.is_none()) {
            let plain = scene.materials.len();
            scene.materials.push(Material::default());
            let parts = scene.meshes.iter_mut().flat_map(|m| &mut m.primitives);
            for p in parts {
                p.material.get_or_insert(plain);
            }
        }
        for m in &mut scene.materials {
            m.double_sided = true;
        }
    }

    let near = Pictures::of(&r.pictures);
    let sets = near.sets(&wanting(&root, &r.dir, &near));
    for t in &root.textures {
        r.check()?;
        let bytes = if t.content.is_empty() {
            match file_of(t, &r.dir, &near) {
                Some(f) => Some(r.read_file(&f)?),
                None => {
                    let named = [&t.relative_filename, &t.filename]
                        .into_iter()
                        .find(|n| !n.is_empty());
                    r.missing.extend(named.map(|n| n.to_string()));
                    None
                }
            }
        } else {
            Some(t.content.to_vec())
        };
        let name = [&t.relative_filename, &t.filename, &t.element.name]
            .into_iter()
            .find(|n| !n.is_empty())
            .map(|n| n.to_string())
            .unwrap_or_default();
        let image = match bytes {
            Some(bytes) => r.decode(&bytes, &name)?,
            None => None,
        };
        let wrap = |w: ufbx::WrapMode| match w {
            ufbx::WrapMode::Repeat => Wrap::Repeat,
            ufbx::WrapMode::Clamp => Wrap::Clamp,
        };
        scene.textures.push(Texture {
            name: t.element.name.to_string(),
            image,
            wrap_u: wrap(t.wrap_u),
            wrap_v: wrap(t.wrap_v),
            nearest: false,
        });
    }
    if !is_obj(r) {
        for (m, out) in root.materials.iter().zip(&mut scene.materials) {
            let picture = out.base_colour_texture.map(|t| t.texture);
            let picture = picture.and_then(|t| scene.textures.get(t));
            if picture.is_some_and(|t| t.image.is_some()) {
                let whole = &m.pbr.base_factor;
                let factor = if whole.has_value {
                    whole.value_vec4.x as f32
                } else {
                    1.0
                };
                out.base_colour[..3].fill(factor);
            }
        }
    }
    pack_metal_rough(r, &root, &mut scene, &id)?;
    pack_opacity(r, &root, &mut scene, &id)?;
    r.missing.retain(|name| !stood_in(&sets, name));
    dress(r, &mut scene, sets)?;
    slope_bumps(r, &mut scene)?;

    scene.cameras = root
        .cameras
        .iter()
        .map(|c| Camera {
            name: c.element.name.to_string(),
            projection: match c.projection_mode {
                ufbx::ProjectionMode::Perspective => Projection::Perspective {
                    yfov: (c.field_of_view_deg.y as f32).to_radians(),
                },
                ufbx::ProjectionMode::Orthographic => Projection::Orthographic {
                    ymag: c.orthographic_size.y as f32 / 2.0,
                },
            },
        })
        .collect();

    scene.lights = root
        .lights
        .iter()
        .map(|l| Light {
            name: l.element.name.to_string(),
            kind: match l.type_ {
                ufbx::LightType::Directional => LightKind::Directional,
                ufbx::LightType::Spot => LightKind::Spot,
                // Area and volume lights have no glTF kind; a point is closest.
                _ => LightKind::Point,
            },
            colour: [l.color.x as f32, l.color.y as f32, l.color.z as f32],
            // In lux for a directional light. Otherwise it holds watts, spread
            // round the whole sphere to make candela.
            intensity: match l.type_ {
                ufbx::LightType::Directional => l.intensity as f32,
                _ => l.intensity as f32 / (4.0 * std::f32::consts::PI),
            },
            // ufbx gives whole cone angles in degrees.
            inner_cone: (l.inner_angle as f32 / 2.0).to_radians(),
            outer_cone: (l.outer_angle as f32 / 2.0).to_radians(),
        })
        .collect();

    for stack in &root.anim_stacks {
        r.check()?;
        let opts = BakeOpts {
            temp_allocator: allocator(r),
            result_allocator: allocator(r),
            trim_start_time: true,
            ..BakeOpts::default()
        };
        let baked = ufbx::bake_anim(&root, &stack.anim, opts).map_err(|e| r.fail(e.description))?;
        let mut clip = Clip {
            name: stack.element.name.to_string(),
            duration: baked.playback_duration as f32,
            channels: Vec::new(),
        };
        for n in &baked.nodes {
            let node = n.typed_id as usize;
            let Some(rest) = root.nodes.get(node).map(|n| &n.local_transform) else {
                continue;
            };
            let mut push = |path, times: Vec<f32>, values: Vec<f32>| {
                clip.channels.push(Channel {
                    node,
                    path,
                    interpolation: Interpolation::Linear,
                    times,
                    values,
                });
            };
            let (t, v) = vec3_keys(&n.translation_keys);
            if !n.constant_translation || moved(&v, &v3(rest.translation)) {
                push(Target::Translation, t, v);
            }
            let values: Vec<f32> = n.rotation_keys.iter().flat_map(|k| quat(k.value)).collect();
            if !n.constant_rotation || moved(&values, &quat(rest.rotation)) {
                let times = n.rotation_keys.iter().map(|k| k.time as f32).collect();
                push(Target::Rotation, times, values);
            }
            let (t, v) = vec3_keys(&n.scale_keys);
            if !n.constant_scale || moved(&v, &v3(rest.scale)) {
                push(Target::Scale, t, v);
            }
        }
        for (node, n) in root.nodes.iter().enumerate() {
            let Some(mesh) = &n.mesh else {
                continue;
            };
            for (target, channel) in shapes(mesh).enumerate() {
                let keys = baked
                    .elements
                    .iter()
                    .filter(|e| e.element_id == channel.element.element_id)
                    .flat_map(|e| e.props.iter())
                    .find(|p| p.name.as_ref() == "DeformPercent");
                let (Some(keys), Ok(target)) = (keys, u16::try_from(target)) else {
                    continue;
                };
                // Blend weights arrive as percentages.
                clip.channels.push(Channel {
                    node,
                    path: Target::Weight(target),
                    interpolation: Interpolation::Linear,
                    times: keys.keys.iter().map(|k| k.time as f32).collect(),
                    values: keys.keys.iter().map(|k| k.value.x as f32 / 100.0).collect(),
                });
            }
        }
        for (node, n) in root.nodes.iter().enumerate() {
            if let Some(channel) = n
                .camera
                .as_ref()
                .and_then(|c| lens_channel(c, &baked, node))
            {
                clip.channels.push(channel);
            }
        }
        r.take(clip.channels.iter().map(|c| c.values.len() * 8).sum())?;
        scene.clips.push(clip);
    }
    Ok(scene)
}

pub(crate) fn find_pictures(r: &mut Reader) -> Vec<(PathBuf, String)> {
    let Ok(root) = load(r, true) else {
        return Vec::new();
    };
    let near = Pictures::near(&r.dir);
    let sets = near.sets(&wanting(&root, &r.dir, &near));
    let lost = root.textures.iter().filter(|t| t.content.is_empty());
    let lost = lost.filter(|t| {
        let names = [&t.absolute_filename, &t.relative_filename, &t.filename];
        let mut names = names.into_iter().filter(|n| !n.is_empty()).peekable();
        names.peek().is_some() && !names.any(|n| find(&r.dir, n).is_some())
    });
    let lost = lost.filter_map(|t| file_of(t, &r.dir, &near));
    let mut found: Vec<_> = lost.collect();
    found.extend(sets.into_iter().flat_map(Set::files));
    found.sort();
    found.dedup();
    let named = found.into_iter().filter_map(|file| {
        let name = name_from(&r.dir, &file)?;
        placed(&r.dir, &name).map(|_| (file, name))
    });
    named.collect()
}

pub(crate) fn dependants(r: &mut Reader) -> Vec<PathBuf> {
    let mut found = Vec::new();
    if is_obj(r) {
        if let Ok(obj) = r.read_file(r.path) {
            found.extend(obj_libraries(&obj).iter().filter_map(|n| find(&r.dir, n)));
        }
    }
    if let Ok(root) = load(r, true) {
        let near = Pictures::of(&[]);
        let files = root.textures.iter();
        found.extend(files.filter_map(|t| file_of(t, &r.dir, &near)));
    }
    found
}

fn file_of(t: &ufbx::Texture, dir: &Path, near: &Pictures) -> Option<PathBuf> {
    let names = [&t.absolute_filename, &t.relative_filename, &t.filename];
    let names = names.into_iter().filter(|n| !n.is_empty());
    let found = names.clone().find_map(|n| find(dir, n));
    found.or_else(|| names.into_iter().find_map(|n| near.same_name(n)))
}

fn wanting(root: &ufbx::Scene, dir: &Path, near: &Pictures) -> Vec<(String, bool)> {
    let there = |t: &ufbx::Texture| {
        let files = std::iter::once(t).chain(t.file_textures.iter().map(|t| &**t));
        let mut files = files.filter(|t| t.has_file);
        files.any(|t| !t.content.is_empty() || file_of(t, dir, near).is_some())
    };
    let materials = root.materials.iter();
    let named = materials.map(|m| {
        let mut maps = m.textures.iter().peekable();
        let bare = maps.peek().is_none();
        (
            m.element.name.to_string(),
            bare || maps.any(|t| !there(&t.texture)),
        )
    });
    named.collect()
}

fn is_obj(r: &Reader) -> bool {
    r.path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("obj"))
}

fn allocator(r: &Reader) -> AllocatorOpts {
    AllocatorOpts {
        memory_limit: usize::try_from(r.budget.bytes_remaining()).unwrap_or(usize::MAX),
        ..AllocatorOpts::default()
    }
}

/// The file loaded by ufbx into glTF's space, Y up and in metres, held to the
/// budget and stopped by the cancel flag. `light` skips geometry and
/// animation, for when only the names of other files are wanted.
fn load(r: &mut Reader, light: bool) -> Result<ufbx::SceneRoot, SceneError> {
    // OBJ names its MTL by a path that may be from another machine, so it's
    // found here and handed over, rather than ufbx opening files itself.
    let mut mtl = Vec::new();
    if is_obj(r) {
        let obj = r.read_file(r.path)?;
        for name in obj_libraries(&obj) {
            match find(&r.dir, &name) {
                Some(file) => {
                    for line in r.read_file(&file)?.split(|&b| b == b'\n') {
                        let line = line.trim_ascii();
                        mtl.extend(line);
                        if line == b"newmtl" {
                            mtl.extend(b" unnamed");
                        }
                        mtl.push(b'\n');
                    }
                }
                None => r.missing.push(name),
            }
            mtl.push(b'\n');
        }
    }
    let path = r
        .path
        .to_str()
        .ok_or_else(|| r.fail("its path isn't valid text"))?;
    let cancel = r.cancel;
    let mut progress = |_: &ufbx::Progress| {
        if cancel.load(Ordering::Relaxed) {
            ProgressResult::Cancel
        } else {
            ProgressResult::Continue
        }
    };
    let opts = LoadOpts {
        temp_allocator: allocator(r),
        result_allocator: allocator(r),
        ignore_geometry: light,
        ignore_animation: light,
        target_axes: CoordinateAxes::right_handed_y_up(),
        target_camera_axes: CoordinateAxes::right_handed_y_up(),
        target_light_axes: CoordinateAxes::right_handed_y_up(),
        target_unit_meters: 1.0,
        generate_missing_normals: true,
        geometry_transform_handling: GeometryTransformHandling::HelperNodes,
        obj_mtl_data: if mtl.is_empty() {
            ufbx::BlobOpt::default()
        } else {
            mtl.as_slice().into()
        },
        progress_cb: ProgressCb::Mut(&mut progress),
        ..LoadOpts::default()
    };
    ufbx::load_file(path, opts).map_err(|e| match e.type_ {
        ErrorType::Cancelled => SceneError::Cancelled,
        ErrorType::MemoryLimit | ErrorType::AllocationLimit | ErrorType::OutOfMemory => {
            r.too_large()
        }
        ErrorType::UnrecognizedFileFormat => SceneError::Unsupported {
            path: r.path.to_path_buf(),
        },
        _ => r.fail(e.description),
    })
}

const UNNAMED_GREY: f64 = 0.8;

fn material(
    root: &ufbx::Scene,
    m: &ufbx::Material,
    id: &dyn Fn(&ufbx::Element) -> usize,
) -> Material {
    let p = &m.pbr;
    let real = |map: &MaterialMap, default: f32| {
        if map.has_value {
            map.value_vec4.x as f32
        } else {
            default
        }
    };
    let tex = |map: &MaterialMap| texture_of(root, map, id);
    // A picture named with no colour (an OBJ's map_Kd with no Kd) shows as it
    // is, rather than multiplied down to black.
    let even = |v: f64| ufbx::Vec4 {
        x: v,
        y: v,
        z: v,
        w: 1.0,
    };
    let base = match (p.base_color.has_value, p.base_color.texture.is_some()) {
        (true, _) => p.base_color.value_vec4,
        (false, true) => even(1.0),
        (false, false) => even(UNNAMED_GREY),
    };
    let factor = real(&p.base_factor, 1.0);
    let opacity = real(&p.opacity, 1.0);
    let emit = p.emission_color.value_vec4;
    let clear = real(&p.transmission_factor, 0.0);
    let through = &p.transmission_color;
    let plain = matches!(
        m.shader_type,
        ufbx::ShaderType::Unknown | ufbx::ShaderType::FbxLambert | ufbx::ShaderType::FbxPhong
    );
    let colour_says_how_clear =
        plain && clear >= 1.0 && through.has_value && through.texture.is_none();
    let clear = match colour_says_how_clear {
        true => {
            let c = through.value_vec4;
            let solid = m.element.props.find_prop("Opacity");
            let solid = solid.map_or(1.0, |p| p.value_vec4.x);
            c.x.max(c.y).max(c.z).max(1.0 - solid).clamp(0.0, 1.0) as f32
        }
        false => clear,
    };
    let defaults = Material::default();
    Material {
        name: m.element.name.to_string(),
        base_colour: [
            base.x as f32 * factor,
            base.y as f32 * factor,
            base.z as f32 * factor,
            opacity,
        ],
        base_colour_texture: tex(&p.base_color),
        metallic: real(&p.metalness, 0.0),
        roughness: real(&p.roughness, 0.5),
        metallic_roughness_texture: None,
        normal_texture: tex(&p.normal_map),
        normal_scale: 1.0,
        occlusion_texture: tex(&p.ambient_occlusion),
        occlusion_strength: 1.0,
        emissive: [emit.x as f32, emit.y as f32, emit.z as f32],
        emissive_strength: real(&p.emission_factor, 1.0),
        emissive_texture: tex(&p.emission_color),
        alpha_mode: if opacity < 1.0 || tex(&p.opacity).is_some() {
            AlphaMode::Blend
        } else {
            AlphaMode::Opaque
        },
        alpha_cutoff: defaults.alpha_cutoff,
        double_sided: m.features.double_sided.enabled,
        pixelated: false,
        soft_turns: false,
        unlit: m.features.unlit.enabled,
        transmission: clear,
        ior: real(&p.specular_ior, defaults.ior),
        clearcoat: real(&p.coat_factor, 0.0),
        clearcoat_roughness: real(&p.coat_roughness, 0.0),
    }
}

fn texture_of(
    root: &ufbx::Scene,
    map: &MaterialMap,
    id: &dyn Fn(&ufbx::Element) -> usize,
) -> Option<TextureRef> {
    let t = map.texture.as_ref().filter(|_| map.texture_enabled)?;
    // A layered texture points at its file textures; the first stands in.
    let t = if t.has_file {
        t
    } else {
        t.file_textures.iter().next()?
    };
    let second = root.meshes.iter().any(|mesh| {
        let set = |n: usize| mesh.uv_sets.get(n).map(|s| &*s.name);
        set(0) != Some(&*t.uv_set) && set(1) == Some(&*t.uv_set)
    });
    Some(TextureRef {
        texture: id(&t.element),
        uv_set: second.into(),
        transform: tiling(t),
    })
}

fn tiling(t: &ufbx::Texture) -> Option<UvTransform> {
    let option = |name| t.element.props.find_prop(name).map(|p| p.value_vec4);
    let (repeat, slide) = (option("s"), option("o"));
    let [a, b, c, d, x, y] = if t.has_uv_transform {
        let m = &t.uv_to_texture;
        [m.m00, m.m01, m.m10, m.m11, m.m03, m.m13]
    } else if repeat.is_some() || slide.is_some() {
        let (u, v) = repeat.map_or((1.0, 1.0), |s| (s.x, if s.y == 0.0 { 1.0 } else { s.y }));
        let (x, y) = slide.map_or((0.0, 0.0), |o| (o.x, o.y));
        [u, 0.0, 0.0, v, x, y]
    } else {
        return None;
    };
    Some(UvTransform {
        offset: [(x + b) as f32, (1.0 - y - d) as f32],
        rotation: c.atan2(a) as f32,
        scale: [
            a.hypot(c) as f32,
            ((a * d - b * c) / a.hypot(c).max(1e-9)) as f32,
        ],
    })
}

fn slope_bumps(r: &mut Reader, scene: &mut ModelScene) -> Result<(), SceneError> {
    let mut made = std::collections::HashMap::new();
    for m in &mut scene.materials {
        let Some(bump) = m.normal_texture.as_mut() else {
            continue;
        };
        if let Some(&slopes) = made.get(&bump.texture) {
            bump.texture = slopes;
            continue;
        }
        let Some(texture) = scene.textures.get(bump.texture) else {
            continue;
        };
        let grey = |p: &[u8]| p[0].abs_diff(p[1]).max(p[1].abs_diff(p[2])) < 8;
        let Some(image) = texture
            .image
            .as_ref()
            .filter(|i| i.rgba8.chunks_exact(4).all(grey))
        else {
            continue;
        };
        let (w, h) = (image.width as usize, image.height as usize);
        r.take(w * h * 4)?;
        let at = |x: usize, y: usize| f32::from(image.rgba8[(y % h * w + x % w) * 4]) / 255.0;
        let mut rgba8 = Vec::with_capacity(w * h * 4);
        for y in 0..h {
            for x in 0..w {
                let across = at(x + w - 1, y) - at(x + 1, y);
                let up = at(x, y + 1) - at(x, y + h - 1);
                let n = glam::Vec3::new(across, up, 0.5).normalize() * 0.5 + 0.5;
                rgba8.extend((n * 255.0).round().to_array().map(|v| v as u8));
                rgba8.push(255);
            }
        }
        let slopes = Texture {
            image: Some(Image {
                width: image.width,
                height: image.height,
                rgba8,
            }),
            ..texture.clone()
        };
        made.insert(bump.texture, scene.textures.len());
        bump.texture = scene.textures.len();
        scene.textures.push(slopes);
    }
    Ok(())
}

fn pack_opacity(
    r: &mut Reader,
    root: &ufbx::Scene,
    scene: &mut ModelScene,
    id: &dyn Fn(&ufbx::Element) -> usize,
) -> Result<(), SceneError> {
    for (m, out) in root.materials.iter().zip(scene.materials.iter_mut()) {
        let Some(cut) = texture_of(root, &m.pbr.opacity, id) else {
            continue;
        };
        let base = out.base_colour_texture;
        if base.is_some_and(|b| b.texture == cut.texture) {
            continue;
        }
        let picture = |t: Option<TextureRef>| scene.textures.get(t?.texture)?.image.as_ref();
        let Some(mask) = picture(Some(cut)) else {
            continue;
        };
        let colour = picture(base);
        let size = |i: &Image| i.width as usize * i.height as usize;
        let largest = colour.filter(|c| size(c) >= size(mask)).unwrap_or(mask);
        let (w, h) = (largest.width as usize, largest.height as usize);
        r.take(w * h * 4)?;
        let channel = if mask.rgba8.chunks_exact(4).any(|p| p[3] < 255) {
            3
        } else {
            0
        };
        let at = |i: &Image, x: usize, y: usize| {
            let (iw, ih) = (i.width as usize, i.height as usize);
            let k = (y * ih / h * iw + x * iw / w) * 4;
            [i.rgba8[k], i.rgba8[k + 1], i.rgba8[k + 2], i.rgba8[k + 3]]
        };
        let mut rgba8 = Vec::with_capacity(w * h * 4);
        for y in 0..h {
            for x in 0..w {
                let [red, green, blue, _] = colour.map_or([255; 4], |c| at(c, x, y));
                rgba8.extend([red, green, blue, at(mask, x, y)[channel]]);
            }
        }
        let holder = base.unwrap_or(cut);
        let Some(mut texture) = scene.textures.get(holder.texture).cloned() else {
            continue;
        };
        texture.image = Some(Image {
            width: w as u32,
            height: h as u32,
            rgba8,
        });
        out.base_colour_texture = Some(TextureRef {
            texture: scene.textures.len(),
            ..holder
        });
        scene.textures.push(texture);
    }
    Ok(())
}

/// FBX keeps metalness and roughness as two pictures. Each material with
/// either gets one picture of both, roughness in green and metalness in blue
/// as glTF packs them, at the size of the first, and its factor for that
/// picture set to one.
fn pack_metal_rough(
    r: &mut Reader,
    root: &ufbx::Scene,
    scene: &mut ModelScene,
    id: &dyn Fn(&ufbx::Element) -> usize,
) -> Result<(), SceneError> {
    let mut packed = Vec::new();
    for (m, out) in root.materials.iter().zip(scene.materials.iter_mut()) {
        let named = [&m.pbr.metalness, &m.pbr.roughness].map(|map| texture_of(root, map, id));
        let [metal, rough] = named.map(|t| scene.textures.get(t?.texture)?.image.as_ref());
        let Some(both) = metal_rough(r, metal, rough)? else {
            continue;
        };
        packed.push(Texture {
            name: format!("{} metal-rough", out.name),
            image: Some(both),
            ..Texture::default()
        });
        out.metallic_roughness_texture = Some(TextureRef {
            texture: scene.textures.len() + packed.len() - 1,
            uv_set: named.iter().flatten().next().map_or(0, |t| t.uv_set),
            transform: named.iter().flatten().find_map(|t| t.transform),
        });
        if metal.is_some() {
            out.metallic = 1.0;
        }
        if rough.is_some() {
            out.roughness = 1.0;
        }
    }
    scene.textures.extend(packed);
    Ok(())
}

/// A camera's field of view through a take, when the take moves its lens. FBX
/// keys a focal length or a horizontal angle, and either scales the tangent of
/// the angle the camera has at rest.
fn lens_channel(c: &ufbx::Camera, baked: &ufbx::BakedAnim, node: usize) -> Option<Channel> {
    let props = baked
        .elements
        .iter()
        .filter(|e| e.element_id == c.element.element_id)
        .flat_map(|e| e.props.iter());
    let rest = (c.field_of_view_deg.y.to_radians() / 2.0).tan();
    let mut read = None;
    for p in props.filter(|p| !p.constant_value) {
        match p.name.as_ref() {
            "FocalLength" if c.focal_length_mm > 0.0 => read = Some((p, true)),
            "FieldOfView" if read.is_none() => read = Some((p, false)),
            _ => {}
        }
    }
    let (prop, focal) = read?;
    let yfov = |v: f64| {
        let share = match focal {
            true => c.focal_length_mm / v.max(1e-6),
            false => {
                (v.to_radians() / 2.0).tan() / (c.field_of_view_deg.x.to_radians() / 2.0).tan()
            }
        };
        (2.0 * (rest * share).atan()) as f32
    };
    Some(Channel {
        node,
        path: Target::YFov,
        interpolation: Interpolation::Linear,
        times: prop.keys.iter().map(|k| k.time as f32).collect(),
        values: prop.keys.iter().map(|k| yfov(k.value.x)).collect(),
    })
}

/// A mesh's blend channels that have a shape to draw, through all its blend
/// deformers: its morph targets, in the order the weights are listed.
fn shapes(mesh: &ufbx::Mesh) -> impl Iterator<Item = &ufbx::BlendChannel> {
    mesh.blend_deformers
        .iter()
        .flat_map(|d| d.channels.iter())
        .map(|c| &**c)
        .filter(|c| c.target_shape.is_some())
}

/// How far `channel`'s shape moves each of `mesh`'s vertices, then turns its
/// normal, by vertex. Empty for normals the shape doesn't carry.
fn shape_offsets(
    mesh: &ufbx::Mesh,
    channel: &ufbx::BlendChannel,
) -> (Vec<[f32; 3]>, Vec<[f32; 3]>) {
    let Some(shape) = &channel.target_shape else {
        return Default::default();
    };
    let count = mesh.num_vertices;
    let mut moved = vec![[0.0; 3]; count];
    let turns = !shape.normal_offsets.is_empty();
    let mut turned = vec![[0.0; 3]; if turns { count } else { 0 }];
    for (k, &v) in shape.offset_vertices.iter().enumerate() {
        let v = v as usize;
        if let (Some(slot), Some(&o)) = (moved.get_mut(v), shape.position_offsets.get(k)) {
            *slot = v3(o);
        }
        if let (Some(slot), Some(&o)) = (turned.get_mut(v), shape.normal_offsets.get(k)) {
            *slot = v3(o);
        }
    }
    (moved, turned)
}

/// Each joint is a cluster's bone, what the bone does to the mesh read
/// through the matrix from the mesh's own space into the bone's.
fn skin(s: &ufbx::SkinDeformer, id: &dyn Fn(&ufbx::Element) -> usize) -> Skin {
    let (joints, inverse_bind) = s
        .clusters
        .iter()
        .map(|c| {
            let m = &c.geometry_to_bone;
            let column = |x: f64, y: f64, z: f64, w: f32| [x as f32, y as f32, z as f32, w];
            (
                // A cluster with no bone names a node that can't be, so the
                // skin is refused when it is checked.
                c.bone_node.as_ref().map_or(usize::MAX, |b| id(&b.element)),
                [
                    column(m.m00, m.m10, m.m20, 0.0),
                    column(m.m01, m.m11, m.m21, 0.0),
                    column(m.m02, m.m12, m.m22, 0.0),
                    column(m.m03, m.m13, m.m23, 1.0),
                ],
            )
        })
        .unzip();
    Skin {
        joints,
        inverse_bind,
        ..Skin::default()
    }
}

/// The four heaviest joints on vertex `v` and their shares of it, which ufbx
/// lists heaviest first.
fn influences(skin: &ufbx::SkinDeformer, v: usize) -> ([u16; 4], [f32; 4]) {
    let (mut joints, mut weights) = ([0; 4], [0.0; 4]);
    let Some(vertex) = skin.vertices.get(v) else {
        return (joints, weights);
    };
    let first = vertex.weight_begin as usize;
    let count = (vertex.num_weights as usize).min(4);
    for (k, w) in skin.weights.iter().skip(first).take(count).enumerate() {
        // Past what a u16 holds is past the joints too, which the check refuses.
        joints[k] = u16::try_from(w.cluster_index).unwrap_or(u16::MAX);
        weights[k] = w.weight as f32;
    }
    (joints, weights)
}

fn weld(p: &mut Primitive) {
    fn bits<const N: usize>(key: &mut Vec<u32>, value: Option<&[f32; N]>) {
        key.extend(value.into_iter().flatten().map(|v| v.to_bits()));
    }
    let mut first = std::collections::HashMap::new();
    let mut keep = Vec::new();
    let mut indices = Vec::with_capacity(p.indices.len());
    for v in 0..p.positions.len() {
        let mut key = Vec::new();
        bits(&mut key, p.positions.get(v));
        bits(&mut key, p.normals.get(v));
        bits(&mut key, p.uv0.get(v));
        bits(&mut key, p.uv1.get(v));
        bits(&mut key, p.colours.get(v));
        bits(&mut key, p.weights.get(v));
        key.extend(p.joints.get(v).into_iter().flatten().map(|&j| u32::from(j)));
        for target in &p.morph_targets {
            bits(&mut key, target.positions.get(v));
            bits(&mut key, target.normals.get(v));
        }
        let Ok(next) = u32::try_from(keep.len()) else {
            return;
        };
        let at = *first.entry(key).or_insert_with(|| {
            keep.push(v);
            next
        });
        indices.push(at);
    }
    p.indices = indices;
    pick(&mut p.positions, &keep);
    pick(&mut p.normals, &keep);
    pick(&mut p.uv0, &keep);
    pick(&mut p.uv1, &keep);
    pick(&mut p.colours, &keep);
    pick(&mut p.joints, &keep);
    pick(&mut p.weights, &keep);
    for target in &mut p.morph_targets {
        pick(&mut target.positions, &keep);
        pick(&mut target.normals, &keep);
    }
}

fn pick<T: Copy>(values: &mut Vec<T>, keep: &[usize]) {
    *values = keep
        .iter()
        .filter_map(|&v| values.get(v).copied())
        .collect();
}

fn quat(q: ufbx::Quat) -> [f32; 4] {
    [q.x as f32, q.y as f32, q.z as f32, q.w as f32]
}

fn moved(keys: &[f32], rest: &[f32]) -> bool {
    keys.iter().zip(rest).any(|(k, r)| (k - r).abs() > 1e-6)
}

fn v3(v: ufbx::Vec3) -> [f32; 3] {
    [v.x as f32, v.y as f32, v.z as f32]
}

fn vec3_keys(keys: &[ufbx::BakedVec3]) -> (Vec<f32>, Vec<f32>) {
    (
        keys.iter().map(|k| k.time as f32).collect(),
        keys.iter().flat_map(|k| v3(k.value)).collect(),
    )
}
