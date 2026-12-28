use crate::Command;

macro_rules! clip_row {
    () => {
        concat!(
            r#"{"type":"object","properties":{"comp":"#,
            comp!(),
            r#","layer":"#,
            layer!()
        )
    };
}
macro_rules! fade {
    () => {
        concat!(
            r#"{"type":"object","properties":{"duration":"#,
            time!(),
            r#","shape":{"description":"Fast by default, or a custom curve as {custom: {x1, y1, x2, y2}}","oneOf":[{"enum":["fast","slow","smooth","sharp","linear"]},{"type":"object"}]}},"required":["duration"],"additionalProperties":false}"#
        )
    };
}
macro_rules! clip_settings {
    () => {
        concat!(
            r#","at":{"description":"Where the clip starts in comp time","allOf":["#,
            time!(),
            r#"]},"gain_db":{"type":"number","description":"A fixed gain in dB, replacing any gain keys"},"gain_keys":{"type":"array","minItems":1,"description":"Gain in dB keyed in comp time, in place of gain_db. Keys move with the clip","items":"#,
            key!(r#"{"type":"number"}"#),
            r#"},"fade_in":"#,
            fade!(),
            r#","fade_out":"#,
            fade!(),
            r#","transition":{"type":["string","null"],"description":"The transition id on the overlap at the start of a picture clip, such as linear_wipe, or null for a dissolve"}"#
        )
    };
}

macro_rules! layer_add {
    () => {
        concat!(
            r#"{"type":"object","properties":{"comp":"#,
            comp!(),
            r#","kind":{"enum":["null","camera","solid","footage","precomp","text","shape","adjustment","light","sequence"]},"audio_only":{"type":"boolean","description":"For a Sequence layer, sound alone"},"item":{"type":"string","description":"For footage: the footage item's id or name. For a precomp: the comp's"},"name":{"type":"string"},"index":{"type":"integer","minimum":0,"description":"Where in the stack, 0 is the top"},"colour":{"type":"array","items":{"type":"number","minimum":0,"maximum":1},"minItems":3,"maxItems":3,"description":"For a solid: its colour as a colour picker shows it, 0 to 1. White if left out"},"width":{"type":"integer","minimum":1,"maximum":16384,"description":"For a solid, the comp's if left out"},"height":{"type":"integer","minimum":1,"maximum":16384},"text":{"type":"string","description":"For text: its words, centred in the comp"},"size":{"type":"number","exclusiveMinimum":0,"description":"For text: the size in pixels, 72 if left out"},"fields":{"type":"object","description":"Any of the layer's fields as a .lum file keeps them, laid over the new layer as layer.write lays them. A text layer turns about the middle of its words unless these set its anchor"}},"required":["comp","kind"],"additionalProperties":false}"#
        )
    };
}

pub(super) const ALL: &[Command] = &[
    Command {
        name: "project.pack",
        summary: "Write a packed copy of the project with its footage, proxies, effect files and colour configuration. The open project stays where it is",
        schema: r#"{"type":"object","properties":{"path":{"type":"string","description":"A new .lum file, or a new folder with collect"},"collect":{"type":"boolean","description":"Write project.lum with its media and fonts beside it"}},"required":["path"],"additionalProperties":false}"#,
    },
    Command {
        name: "project.info",
        summary: "Where the project is saved, whether it has unsaved changes, how much it holds, whether undo and redo have anything to do, and its settings",
        schema: none!(),
    },
    Command {
        name: "project.save",
        summary: "Save the project, where it was last saved or to a new path, and answer the path written",
        schema: r#"{"type":"object","properties":{"path":{"type":"string"}},"additionalProperties":false}"#,
    },
    Command {
        name: "project.set",
        summary: "Change the project's settings: colour mixing, colour depth, anti-aliasing, the colour configuration and working space, and notes. Answers them all, as project.info does",
        schema: r#"{"type":"object","properties":{"colour_mixing":{"enum":["oklab","oklch","rgb"],"description":"What keyed colours and gradients set to Project mix in"},"colour_depth":{"enum":[8,16,32],"description":"Bits a channel"},"anti_aliasing":{"enum":["off","x2","x4","x8"]},"colour_config":{"type":["string","null"],"description":"An OCIO config file, or null for none"},"working_space":{"enum":["rec709_linear","config_scene_linear"],"description":"Lumit's linear Rec. 709, or the config's scene_linear role"},"notes":{"type":"string"}},"additionalProperties":false}"#,
    },
    Command {
        name: "undo",
        summary: "Undo the last step",
        schema: none!(),
    },
    Command {
        name: "redo",
        summary: "Redo the last undone step",
        schema: none!(),
    },
    Command {
        name: "comp.list",
        summary: "Every comp in the project, with its settings",
        schema: none!(),
    },
    Command {
        name: "comp.get",
        summary: "One comp's settings and its layers",
        schema: concat!(
            r#"{"type":"object","properties":{"comp":"#,
            comp!(),
            r#"},"required":["comp"],"additionalProperties":false}"#
        ),
    },
    Command {
        name: "comp.new",
        summary: "Make a comp, 1920x1080 at 60 fps for 30 seconds unless told otherwise",
        schema: concat!(
            r#"{"type":"object","properties":{"#,
            comp_settings!(),
            r#","node_graph":{"type":"boolean","description":"Make a node graph with an Output node"},"folder":{"type":["string","null"],"description":"The folder to file it in, by id or name, or null for the top of the panel. Left out, it goes in the Compositions folder"}},"additionalProperties":false}"#
        ),
    },
    Command {
        name: "comp.set",
        summary: "Change a comp's name, size, frame rate, duration or background",
        schema: concat!(
            r#"{"type":"object","properties":{"comp":"#,
            comp!(),
            ",",
            comp_settings!(),
            r#"},"required":["comp"],"additionalProperties":false}"#
        ),
    },
    Command {
        name: "comp.precompose",
        summary: "Move layers into a new comp, and put that comp in their place as one layer",
        schema: concat!(
            r#"{"type":"object","properties":{"comp":"#,
            comp!(),
            r#","layers":{"type":"array","items":{"type":"string"},"minItems":1,"description":"The layers' ids, or their names in the comp"},"name":{"type":"string","description":"The new comp's name. Pre-comp and a number if left out"},"leave_attributes":{"type":"boolean","description":"For one layer: leave its transform, effects and masks on the new layer, and move only its source"}},"required":["comp","layers"],"additionalProperties":false}"#
        ),
    },
    Command {
        name: "comp.open",
        summary: "Show a comp in the Viewer. Answers shown false where there is no Viewer, as with --project",
        schema: concat!(
            r#"{"type":"object","properties":{"comp":"#,
            comp!(),
            r#"},"required":["comp"],"additionalProperties":false}"#
        ),
    },
    Command {
        name: "comp.active",
        summary: "The comp open in the Viewer, if there is one",
        schema: none!(),
    },
    Command {
        name: "comp.frame",
        summary: "Export a frame to PNG or OpenEXR and answer its path, width and height",
        schema: concat!(
            r#"{"type":"object","properties":{"comp":"#,
            comp!(),
            r#","time":{"description":"The frame, 0 when left out","allOf":["#,
            time!(),
            r#"]},"scale":{"type":"number","exclusiveMinimum":0,"maximum":1,"description":"Of the comp's size, 1 when left out"},"format":{"enum":["png","png16","exr"],"description":"8-bit PNG by default, 16-bit PNG or half-float OpenEXR"},"colour_space":{"type":"string","description":"srgb or an OCIO output name for PNG. OpenEXR is linear"},"overwrite":{"type":"boolean","description":"Replace the named file, on the command line only"},"out":{"type":"string","description":"The .png or .exr file to write. Without it, a numbered file beside the project"}},"required":["comp"],"additionalProperties":false}"#
        ),
    },
    Command {
        name: "item.list",
        summary: "Every item in the Project panel: comps, footage, folders and solids, with the folder each is in, and the size, rate and length of footage and solids",
        schema: none!(),
    },
    Command {
        name: "item.set",
        summary: "Rename an item, file it in a folder, set its comment, or set how a footage item is read: its rate, interpretation and colour space",
        schema: concat!(
            r#"{"type":"object","properties":{"item":{"type":"string","description":"The item's id or name"},"name":{"type":"string"},"folder":{"type":["string","null"],"description":"The folder's id or name, or null for none"},"frame_rate":{"anyOf":["#,
            rate!(),
            r#",{"type":"null","description":"A video's own rate"}]},"comment":{"type":"string","description":"Empty for none"},"interpretation":{"type":"object","description":"For footage, laid over how it is read as JSON Merge Patch does, in the form a .lum file keeps it: alpha (straight, ignore, or {premultiplied: {matte: [r, g, b]}} in 0 to 255), invert_alpha, loops, linear_light (auto, on, off), preserve_rgb, pixel_aspect [num, den], render_pass and the rest"},"colour_space":{"type":["string","null"],"description":"For footage, the colour space it is read in, or null for the file's own"}},"required":["item"],"additionalProperties":false}"#
        ),
    },
    Command {
        name: "folder.new",
        summary: "Make a folder in the Project panel",
        schema: r#"{"type":"object","properties":{"name":{"type":"string"},"parent":{"type":"string","description":"The folder to make it in, by id or name"}},"additionalProperties":false}"#,
    },
    Command {
        name: "layer.add",
        summary: "Add a null, camera, solid, footage, precomp, text, shape, adjustment, light or Sequence layer to a comp",
        schema: layer_add!(),
    },
    Command {
        name: "layer.add_many",
        summary: "Add 1 to 512 layers in one edit. Each entry takes layer.add's arguments. The ids and warnings come back in the same order",
        schema: concat!(
            r#"{"type":"object","properties":{"layers":{"type":"array","minItems":1,"maxItems":512,"items":"#,
            layer_add!(),
            r#"}},"required":["layers"],"additionalProperties":false}"#
        ),
    },
    Command {
        name: "shape.add",
        summary: "Add a shape layer drawn from paths, each item in the form a .lum file keeps it: path, fill, stroke, stroke_width, opacity, gradient, stroke_gradient and the rest",
        schema: concat!(
            r#"{"type":"object","properties":{"comp":"#,
            comp!(),
            r#","name":{"type":"string"},"index":{"type":"integer","minimum":0,"description":"Where in the stack, 0 is the top"},"items":{"type":"array","minItems":1,"description":"The shape items as a .lum file keeps them. Each path is {vertices:[{pos:[x,y],tan_in:[x,y],tan_out:[x,y]}],closed}, in comp pixels with tangents relative to their vertex. Colours are linear-light RGBA. An id and a name are made for any item without one","items":{"type":"object"}},"anchor":{"oneOf":[{"enum":["corner","centre"]},{"type":"array","items":{"type":"number"},"minItems":2,"maxItems":2}],"description":"Where the layer turns from, in the paths' pixels: the corner of the art's box (the default), its centre, or [x, y]. The position goes to the same point, so the art draws where its paths say. The answer adds origin, the point in the paths' pixels where the layer's own pixels start, and the anchor and position it set"},"masks":{"type":"array","description":"Masks as a .lum file keeps them, with paths in the same pixels as the items. They are kept in the layer's own pixels, which start at origin","items":{"type":"object"}}},"required":["comp","items"],"additionalProperties":false}"#
        ),
    },
    Command {
        name: "layer.read",
        summary: "One layer whole, in the form a .lum file keeps it, to change and give back to layer.write",
        schema: concat!(
            r#"{"type":"object","properties":{"comp":"#,
            comp!(),
            r#","layer":"#,
            layer!(),
            r#"},"required":["comp","layer"],"additionalProperties":false}"#
        ),
    },
    Command {
        name: "layer.write",
        summary: "Change any part of a layer, in the form a .lum file keeps it: its kind and contents, text, transform, masks, effects, styles, paint, switches and the rest",
        schema: concat!(
            r#"{"type":"object","properties":{"comp":"#,
            comp!(),
            r#","layer":"#,
            layer!(),
            r#","fields":{"type":"object","description":"Laid over the layer as JSON Merge Patch does: objects merge key by key, null takes a field away, anything else replaces it, and a choice such as {\"Keyframed\": [...]} replaces another such as {\"Static\": 1}. Times are exact seconds as [num, den], colours linear-light RGBA. The layer keeps its id and its place. A text layer keeps its words where they were when its text, style or animators change, as the app does, unless these set its anchor. Fields Lumit does not know are kept but do nothing, and the answer's warnings name them"},"recentre":{"type":"boolean","description":"For text: turn about the middle of the new words, so they stay centred on the layer's position"}},"required":["comp","layer","fields"],"additionalProperties":false}"#
        ),
    },
    Command {
        name: "comp.write",
        summary: "Change a comp's motion blur, lighting, blending, node graph, work area, master level and its keys, loudness target or start timecode, in the form a .lum file keeps them",
        schema: concat!(
            r#"{"type":"object","properties":{"comp":"#,
            comp!(),
            r#","fields":{"type":"object","properties":{"motion_blur":{"type":"object"},"lighting":{"type":"object"},"blending":{"enum":["linear","display"],"description":"What the layers mix in: linear light, or display values as a browser does"},"graph":{"type":"object"},"work_area":{"type":["array","null"],"items":{"type":"array","items":{"type":"integer"}},"minItems":2,"maxItems":2,"description":"[start, end] in seconds as [num, den] each, or null for the whole comp"},"master_volume_db":{"type":"number","description":"The master fader in dB, 0 for unity"},"master_keys":{"type":["object","null"],"description":"The master fader's keys in comp time, as {\"Keyframed\": [...]}, or null for none"},"loudness_target":{"type":["object","null"],"description":"{lufs, true_peak_db}, or null for none"},"start_timecode":{"type":"array","items":{"type":"integer"},"minItems":2,"maxItems":2,"description":"The time the first frame reads, in seconds as [num, den]"}},"additionalProperties":false,"description":"Each laid over the comp's own as JSON Merge Patch does"}},"required":["comp","fields"],"additionalProperties":false}"#
        ),
    },
    Command {
        name: "group.new",
        summary: "Make a layer group from layers and groups that sit together in the stack, or an empty one at the top, and answer it",
        schema: concat!(
            r#"{"type":"object","properties":{"comp":"#,
            comp!(),
            r#","layers":{"type":"array","items":{"type":"string"},"description":"The layers it holds, by id or name"},"groups":{"type":"array","items":{"type":"string"},"description":"The groups it holds, by id or name, so groups nest"},"name":{"type":"string","description":"Group if left out"},"label":{"type":"integer","minimum":0,"maximum":255,"description":"Its label colour"}},"required":["comp"],"additionalProperties":false}"#
        ),
    },
    Command {
        name: "group.set",
        summary: "Rename a layer group, set its label colour, its pass-through or its Retime",
        schema: concat!(
            r#"{"type":"object","properties":{"comp":"#,
            comp!(),
            r#","group":{"type":"string","description":"The group's id or name"},"name":{"type":"string"},"label":{"type":"integer","minimum":0,"maximum":255},"pass_through":{"type":"boolean","description":"Its effects act on each layer in it rather than on the group as one picture, where they can"},"retime":{"type":["object","null"],"description":"Comp seconds to source seconds, as a .lum file keeps a property, or null for none"}},"required":["comp","group"],"additionalProperties":false}"#
        ),
    },
    Command {
        name: "group.delete",
        summary: "Ungroup a layer group. Its layers and groups stay where they are",
        schema: concat!(
            r#"{"type":"object","properties":{"comp":"#,
            comp!(),
            r#","group":{"type":"string","description":"The group's id or name"}},"required":["comp","group"],"additionalProperties":false}"#
        ),
    },
    Command {
        name: "layer.composite",
        summary: "Set how a layer meets the layers below: its blend mode, and a matte from another layer of its comp",
        schema: concat!(
            r#"{"type":"object","properties":{"comp":"#,
            comp!(),
            r#","layer":"#,
            layer!(),
            r#","blend":{"type":"string","description":"A blend mode as a .lum file names it: Normal, Add, Screen, Multiply, Overlay, SoftLight and the rest"},"matte":{"type":["string","null"],"description":"The matte layer's id or name, or null for none"},"luma":{"type":"boolean","description":"Matte by brightness rather than alpha"},"inverted":{"type":"boolean"}},"required":["comp","layer"],"additionalProperties":false}"#
        ),
    },
    Command {
        name: "layer.get",
        summary: "One layer: its span, parent, switches and transform",
        schema: concat!(
            r#"{"type":"object","properties":{"comp":"#,
            comp!(),
            r#","layer":"#,
            layer!(),
            r#"},"required":["comp","layer"],"additionalProperties":false}"#
        ),
    },
    Command {
        name: "layer.sample",
        summary: "Sample a property or effect control at each time, following keys and expressions. Retime gives source seconds, or layer time when off",
        schema: concat!(
            r#"{"type":"object","properties":{"comp":"#,
            comp!(),
            r#","layer":"#,
            layer!(),
            ",",
            times!(),
            r#","property":{"enum":["anchor","position","scale","rotation","rotation_x","rotation_y","orientation","opacity","point_of_interest","zoom","focus_distance","aperture","retime"]},"effect":{"description":"The effect's id or name, or its place in the stack, 0 the top","oneOf":[{"type":"string"},{"type":"integer","minimum":0}]},"param":{"type":"string","description":"With effect, a control's id or name"}},"required":["comp","layer","times"],"additionalProperties":false}"#
        ),
    },
    Command {
        name: "layer.place",
        summary: "Where points of a layer land at each of some times, through its parents: in the comp's space, and on the picture through the camera",
        schema: concat!(
            r#"{"type":"object","properties":{"comp":"#,
            comp!(),
            r#","layer":"#,
            layer!(),
            ",",
            times!(),
            r#","points":{"type":"array","items":{"type":"array","items":{"type":"number"},"minItems":2,"maxItems":3},"description":"In the layer's own pixels. Its anchor point when left out"}},"required":["comp","layer","times"],"additionalProperties":false}"#
        ),
    },
    Command {
        name: "camera.pose",
        summary: "The active camera at each of some times: which layer it is, where the eye is, how it is turned, its zoom and depth of field",
        schema: concat!(
            r#"{"type":"object","properties":{"comp":"#,
            comp!(),
            ",",
            times!(),
            r#"},"required":["comp","times"],"additionalProperties":false}"#
        ),
    },
    Command {
        name: "layer.set",
        summary: "Change a layer's name, parent, span, switches, 3D switch, rotation order, motion path or place in the stack",
        schema: concat!(
            r#"{"type":"object","properties":{"comp":"#,
            comp!(),
            r#","layer":"#,
            layer!(),
            r#","name":{"type":"string"},"parent":{"type":["string","null"],"description":"The parent's id or name, or null for none. The layer stays where it is at the comp's start"},"jump":{"type":"boolean","description":"With parent: leave the transform as it is, so the layer moves with its new parent"},"in":"#,
            time!(),
            r#","out":"#,
            time!(),
            r#","start_offset":"#,
            time!(),
            r#","three_d":{"type":"boolean"},"index":{"type":"integer","minimum":0,"description":"Where in the stack, 0 is the top"},"two_node":{"type":"boolean","description":"For a camera, whether it aims at its point of interest"},"after_effects_order":{"type":"boolean","description":"Turn X, Y and Z Rotation in After Effects' order rather than Lumit's. The rotations are rewritten so the layer keeps its pose"},"curved_path":{"type":"boolean","description":"Run Position along a smooth path through its keys, as After Effects' auto bezier does, rather than straight from key to key. Motion blur follows it"},"switches":{"type":"object","properties":{"visible":{"type":"boolean"},"audible":{"type":"boolean"},"solo":{"type":"boolean"},"locked":{"type":"boolean"},"shy":{"type":"boolean"},"guide":{"type":"boolean"},"motion_blur":{"type":"boolean"},"fx":{"type":"boolean"},"accepts_lights":{"type":"boolean"},"collapse":{"type":"boolean","description":"A precomp's collapse switch: its layers are drawn straight into this comp, its shapes and text as large as they are shown"},"effect_room":{"type":"boolean","description":"A shape or text layer's effects work past its art, anywhere in the comp frame"}},"additionalProperties":false}},"required":["comp","layer"],"additionalProperties":false}"#
        ),
    },
    Command {
        name: "layer.delete",
        summary: "Delete a layer",
        schema: concat!(
            r#"{"type":"object","properties":{"comp":"#,
            comp!(),
            r#","layer":"#,
            layer!(),
            r#"},"required":["comp","layer"],"additionalProperties":false}"#
        ),
    },
    Command {
        name: "clip.list",
        summary: "List the clips on a Sequence layer with their ids, sources, times, fades, gain and transitions",
        schema: concat!(
            clip_row!(),
            r#"},"required":["comp","layer"],"additionalProperties":false}"#
        ),
    },
    Command {
        name: "clip.add",
        summary: "Place footage, a solid or a comp on a Sequence layer. Two clips can overlap",
        schema: concat!(
            clip_row!(),
            r#","item":{"type":"string","description":"The source item's id or name"},"source_in":"#,
            time!(),
            r#","duration":"#,
            time!(),
            clip_settings!(),
            r#"},"required":["comp","layer","item","at","duration"],"additionalProperties":false}"#
        ),
    },
    Command {
        name: "clip.set",
        summary: "Trim or extend a clip to trim_start and trim_end in comp time, then move its start to at. The end is exclusive",
        schema: concat!(
            clip_row!(),
            r#","clip":{"type":"string","description":"The clip's id"},"trim_start":"#,
            time!(),
            r#","trim_end":"#,
            time!(),
            clip_settings!(),
            r#"},"required":["comp","layer","clip"],"additionalProperties":false}"#
        ),
    },
    Command {
        name: "clip.delete",
        summary: "Remove a clip without moving the others",
        schema: concat!(
            clip_row!(),
            r#","clip":{"type":"string","description":"The clip's id"}},"required":["comp","layer","clip"],"additionalProperties":false}"#
        ),
    },
    Command {
        name: "layer.keys",
        summary: "Set a transform, camera property or Retime with a value, keys or a JavaScript expression",
        schema: concat!(
            r#"{"type":"object","required":["comp","layer","property"],"oneOf":["#,
            keys_form!(
                r#"["rotation","rotation_x","rotation_y","opacity","zoom","focus_distance","aperture","retime"]"#,
                r#"{"type":"number"}"#
            ),
            ",",
            keys_form!(
                r#"["anchor","scale"]"#,
                r#"{"type":"array","items":{"type":"number"},"minItems":2,"maxItems":2}"#
            ),
            ",",
            keys_form!(
                r#"["position","point_of_interest"]"#,
                r#"{"type":"array","items":{"type":"number"},"minItems":2,"maxItems":3,"description":"Z is left as it is when there are two"}"#
            ),
            ",",
            keys_form!(
                r#"["orientation"]"#,
                r#"{"type":"array","items":{"type":"number"},"minItems":3,"maxItems":3,"description":"X, Y and Z, in After Effects' order"}"#
            ),
            r#"],"description":"rotation turns about Z. Retime values are source seconds"}"#
        ),
    },
    Command {
        name: "markers.set",
        summary: "Replace a comp's markers, or a layer's when a layer is named",
        schema: concat!(
            r#"{"type":"object","properties":{"comp":"#,
            comp!(),
            r#","layer":"#,
            layer!(),
            r#","markers":{"type":"array","items":{"type":"object","properties":{"id":{"type":"string","description":"An existing marker's id, to keep what it was"},"time":"#,
            time!(),
            r#","label":{"type":"string"},"colour":{"type":"integer","minimum":0,"maximum":255,"description":"Its place in the label palette, from 0"},"duration":{"type":"integer","description":"Frames it spans"},"chapter":{"type":"boolean","description":"Whether it starts a chapter"},"beat":{"type":"number","minimum":0,"maximum":1,"description":"Makes it a beat marker with this confidence, as Detect beats does. Beat trigger fires on beat markers"}},"required":["time"],"additionalProperties":false}}},"required":["comp","markers"],"additionalProperties":false}"#
        ),
    },
    Command {
        name: "effect.press",
        summary: "Press a built-in action on a layer effect and wait for the bake, analysis or edit to finish",
        schema: concat!(
            r#"{"type":"object","properties":{"comp":"#,
            comp!(),
            r#","layer":"#,
            layer!(),
            r#","effect":{"description":"The effect's id or name, or its position from 0","oneOf":[{"type":"string"},{"type":"integer","minimum":0}]},"param":{"type":"string","description":"The action id, such as analyse, bake or learn"},"time":"#,
            time!(),
            r#"},"required":["comp","layer","effect","param"],"additionalProperties":false}"#
        ),
    },
    Command {
        name: "effect.catalogue",
        summary: "List built-in effects, their controls, defaults and presets",
        schema: r#"{"type":"object","properties":{"query":{"type":"string","description":"Part of an effect's name or id"}},"additionalProperties":false}"#,
    },
    Command {
        name: "effect.list",
        summary: "The effects on a layer or a layer group, top first, with their controls",
        schema: concat!(
            r#"{"type":"object","properties":{"#,
            owner!(),
            r#"},"required":["comp"],"oneOf":[{"required":["layer"]},{"required":["group"]}],"additionalProperties":false}"#
        ),
    },
    Command {
        name: "effect.get",
        summary: "One effect on a layer or a layer group, with every control it has. A menu lists its options, numbered from 0",
        schema: concat!(
            r#"{"type":"object","properties":{"#,
            owner!(),
            r#","effect":{"description":"The effect's id or name, or its place in the stack, 0 the top","oneOf":[{"type":"string"},{"type":"integer","minimum":0}]}},"required":["comp","effect"],"oneOf":[{"required":["layer"]},{"required":["group"]}],"additionalProperties":false}"#
        ),
    },
    Command {
        name: "effect.add",
        summary: "Add an effect to the bottom of a layer's or a layer group's stack, by Lumit's name for it or the name an imported project gives it",
        schema: concat!(
            r#"{"type":"object","properties":{"#,
            owner!(),
            r#","effect":{"type":"string","description":"Lumit's id or name for the effect, or the match name or name an imported project gives it, such as ADBE Gaussian Blur 2"},"imported":{"type":"boolean","description":"Prefer imported defaults when the same name also names a Lumit effect"},"name":{"type":"string","description":"The name it shows"}},"required":["comp","effect"],"oneOf":[{"required":["layer"]},{"required":["group"]}],"additionalProperties":false}"#
        ),
    },
    Command {
        name: "effect.set",
        summary: "Move, switch or rename an effect, apply a built-in preset or set a control",
        schema: concat!(
            r#"{"type":"object","properties":{"#,
            owner!(),
            r#","effect":{"description":"The effect's id or name, or its place in the stack, 0 the top","oneOf":[{"type":"string"},{"type":"integer","minimum":0}]},"index":{"type":"integer","minimum":0,"description":"Move the effect to this position, 0 at the top"},"preset":{"type":"string","description":"A preset name from effect.catalogue"},"time":{"description":"Where the preset starts in comp time, frame 0 by default","allOf":["#,
            time!(),
            r#"]},"enabled":{"type":"boolean"},"name":{"type":["string","null"],"description":"The name it shows, or null for the effect's own"},"param":{"type":"string","description":"A control's id or name. After Effects' match name for one, such as ADBE Gaussian Blur 2-0001, takes After Effects' values and converts them as importing does"},"value":{"description":"A number, a list for a point or a colour, true or false for a switch, or a menu option's label or number from 0. A text row takes a string, a file its path, a mask or layer its name or id. Null clears a file, mask or layer. A gradient takes a list of stops with position in per cent, colour, optional opacity and an optional midpoint, how far to the next colour the two mix evenly in per cent, 100 to hold the first. An object of start, end, midpoints and those stops moves its two ends as well. A curve takes a list of [x, y] points from 0 to 1, an outline one from -1 to 1 across its box"},"keys":{"type":"array","minItems":1,"items":"#,
            key!(r#"{"oneOf":[{"type":"number"},{"type":"array","items":{"type":"number"},"minItems":1,"maxItems":4}]}"#),
            r#"},"expression":"#,
            expression!(),
            r#","mixing":{"enum":["Project","OKLab","OKLCh","RGB","Display"],"description":"How a colour control's keys mix between them"}},"required":["comp","effect"],"oneOf":[{"required":["layer"]},{"required":["group"]}],"additionalProperties":false}"#
        ),
    },
    Command {
        name: "effect.remove",
        summary: "Remove an effect from a layer or a layer group, and answer the effects left",
        schema: concat!(
            r#"{"type":"object","properties":{"#,
            owner!(),
            r#","effect":{"description":"The effect's id or name, or its place in the stack, 0 the top","oneOf":[{"type":"string"},{"type":"integer","minimum":0}]}},"required":["comp","effect"],"oneOf":[{"required":["layer"]},{"required":["group"]}],"additionalProperties":false}"#
        ),
    },
    Command {
        name: "model.info",
        summary: "What a 3D model's file holds: its materials, its parts with their paths, its takes, and how many cameras and lights",
        schema: r#"{"type":"object","properties":{"item":{"type":"string","description":"The model's footage item, by id or name"}},"required":["item"],"additionalProperties":false}"#,
    },
    Command {
        name: "model.set",
        summary: "Set one row of a Model layer's material or part, named as model.info names it: a value, a list of keys, or an expression",
        schema: concat!(
            r#"{"type":"object","properties":{"comp":"#,
            comp!(),
            r#","layer":"#,
            layer!(),
            r#","material":{"description":"The material's name, or its number from 0","oneOf":[{"type":"string"},{"type":"integer","minimum":0}]},"part":{"description":"The part's path or name, or its number from 0","oneOf":[{"type":"string"},{"type":"integer","minimum":0}]},"param":{"type":"string","description":"A row's id or name: base_colour, roughness, metallic and the rest on a material; visible, position_x, rotation_y, scale and the rest on a part"},"value":{"description":"A number, a list for a colour, or true or false"},"keys":{"type":"array","minItems":1,"items":"#,
            key!(r#"{"oneOf":[{"type":"number"},{"type":"array","items":{"type":"number"},"minItems":1,"maxItems":4}]}"#),
            r#"},"expression":"#,
            expression!(),
            r#"},"required":["comp","layer","param"],"oneOf":[{"required":["material"]},{"required":["part"]}],"additionalProperties":false}"#
        ),
    },
    Command {
        name: "layer.drive",
        summary: "Drive an effect's control from a driver on the layer's node graph, as Drive with does: Audio level and Beat trigger through Remap (and Smooth), Wiggle about the control's number, or any other driver straight in",
        schema: concat!(
            r#"{"type":"object","properties":{"comp":"#,
            comp!(),
            r#","layer":"#,
            layer!(),
            r#","effect":{"description":"The driven effect's id or name, or its place in the stack, 0 the top","oneOf":[{"type":"string"},{"type":"integer","minimum":0}]},"param":{"type":"string","description":"The control's id or name"},"driver":{"type":"string","description":"The driver's id: audio_level, beat_trigger, wiggle, colour_cycle, expression, oscillator, value_noise, ring_wave and the rest"},"listen":{"type":"string","description":"For Audio level and Beat trigger, the layer whose sound they hear, by id or name. The whole comp when left out"},"output":{"type":"string","description":"The driver's output to wire, its first (Amplitude, Envelope) when left out"},"low":{"type":"number","description":"For a sound: the control's value in silence, its own number when left out"},"high":{"type":"number","description":"For a sound: the control's value at the loud end, the top of its range when left out"},"in_high":{"type":"number","description":"For a sound: the level that reaches high, 0.3 for Audio level and 1 for Beat trigger when left out"},"settings":{"type":"object","description":"The driver's own controls, by id or name, to their values: band, decay, window, frequency, amount and so on"},"expression":{"type":"string","description":"For the Expression driver, its source"}},"required":["comp","layer","effect","param","driver"],"additionalProperties":false}"#
        ),
    },
    Command {
        name: "layer.react",
        summary: "Make a control react to the sound, as Drive with ▸ Audio reaction does: a Frequency band and the boxes the reaction needs, wired as one undo step. Without an effect it moves the layer itself, through a Transform effect",
        schema: concat!(
            r#"{"type":"object","properties":{"comp":"#,
            comp!(),
            r#","layer":"#,
            layer!(),
            r#","effect":{"description":"The effect's id or name, or its place in the stack, 0 the top. The layer's own Transform when left out","oneOf":[{"type":"string"},{"type":"integer","minimum":0}]},"param":{"description":"The control's id or name, or a list of them moved together. On the Transform: position_x, position_y, scale_x, scale_y, rotation or opacity","oneOf":[{"type":"string"},{"type":"array","items":{"type":"string"},"minItems":1}]},"reaction":{"type":"string","enum":["pulse","pulse_running","oscillate","oscillate_running","wiggle","strobe","gate","step","step_back","rise","bounce","shape"]},"listen":{"type":"string","description":"The layer whose sound it hears, by id or name. The whole comp when left out"},"band":{"type":"string","description":"The id of a Frequency band already on the layer, to share it"},"amount":{"type":"number","description":"How far the control moves"},"settings":{"type":"object","description":"The new Frequency band's own controls, by id or name, to their values: from, to, floor, ceiling, threshold, decay and offset"}},"required":["comp","layer","param","reaction"],"additionalProperties":false}"#
        ),
    },
    Command {
        name: "grade.get",
        summary: "A shot's grade versions, which one is showing, and the grade group it is in",
        schema: concat!(
            r#"{"type":"object","properties":{"comp":"#,
            comp!(),
            r#","layer":"#,
            layer!(),
            r#","clip":{"type":"string","description":"For one clip on a Sequence layer, its id"}},"required":["comp","layer"],"additionalProperties":false}"#
        ),
    },
    Command {
        name: "grade.set",
        summary: "Show another version of a shot's grade, or put the shot in a grade group, move it to another, or take it out",
        schema: concat!(
            r#"{"type":"object","properties":{"comp":"#,
            comp!(),
            r#","layer":"#,
            layer!(),
            r#","clip":{"type":"string","description":"For one clip on a Sequence layer, its id"},"version":{"type":"string","description":"The version's id or name"},"group":{"type":["string","null"],"description":"The grade group's id or name, or null for none"}},"required":["comp","layer"],"additionalProperties":false}"#
        ),
    },
    Command {
        name: "grade.groups",
        summary: "Every grade group, with how many shots are in it",
        schema: none!(),
    },
    Command {
        name: "blender.import",
        summary: "Make a comp from a Blender scene's cameras, lights and empties, keeping camera bezier keys where they give the same motion",
        schema: r#"{"type":"object","properties":{"path":{"type":"string","description":"A .blend file or a .jsx camera export"}},"required":["path"],"additionalProperties":false}"#,
    },
    Command {
        name: "footage.import",
        summary: "Import files as footage items",
        schema: r#"{"type":"object","properties":{"paths":{"type":"array","items":{"type":"string"},"minItems":1},"as_new":{"type":"boolean","description":"Make a new item even for a file the project has one for, as for a second pass of the same OpenEXR run"}},"required":["paths"],"additionalProperties":false}"#,
    },
    Command {
        name: "lottie.import",
        summary: "Import a Lottie (.json or .lottie) as comps, and say what didn't come across",
        schema: r#"{"type":"object","properties":{"path":{"type":"string","description":"The .json or .lottie file"}},"required":["path"],"additionalProperties":false}"#,
    },
    Command {
        name: "svg.import",
        summary: "Import an SVG or EPS as a comp of Shape layers, one for each part of the drawing, and say what didn't come across",
        schema: r#"{"type":"object","properties":{"path":{"type":"string","description":"The .svg or .eps file"},"layers":{"enum":["parts","paths"],"description":"A layer for each top-level part (the default) or for each path"}},"required":["path"],"additionalProperties":false}"#,
    },
    Command {
        name: "export.start",
        summary: "Start exporting a comp",
        schema: concat!(
            r#"{"type":"object","properties":{"comp":"#,
            comp!(),
            r#","out":{"type":"string","description":"The file to write"},"preset":{"type":"string","description":"A saved or built-in export preset"},"spec":{"type":"object","description":"Export settings in a preset's file form, in place of preset"},"range":{"type":"array","minItems":2,"maxItems":2,"items":{"type":"integer","minimum":0},"description":"First and last frame, both included"}},"required":["comp"],"not":{"required":["preset","spec"]},"additionalProperties":false}"#
        ),
    },
    Command {
        name: "export.save_preset",
        summary: "Save export settings under a new preset name",
        schema: r#"{"type":"object","properties":{"name":{"type":"string"},"spec":{"type":"object","description":"Export settings as export.start takes them"}},"required":["name","spec"],"additionalProperties":false}"#,
    },
    Command {
        name: "export.vector",
        summary: "Export a comp as a Lottie, a dotLottie or an animated SVG, and say what won't come across",
        schema: concat!(
            r#"{"type":"object","properties":{"comp":"#,
            comp!(),
            r#","out":{"type":"string","description":"The file to write: .json, .lottie or .svg"},"format":{"enum":["lottie","dotlottie","svg"],"description":"Without it, from the file's extension"},"text":{"enum":["shapes","text"],"description":"Text as outlines (the default) or as text naming its font"},"minify":{"type":"boolean"}},"required":["comp","out"],"additionalProperties":false}"#
        ),
    },
    Command {
        name: "export.status",
        summary: "How an export is going",
        schema: r#"{"type":"object","properties":{"job":{"type":"integer","minimum":0}},"required":["job"],"additionalProperties":false}"#,
    },
    Command {
        name: "export.cancel",
        summary: "Stop an export",
        schema: r#"{"type":"object","properties":{"job":{"type":"integer","minimum":0}},"required":["job"],"additionalProperties":false}"#,
    },
    Command {
        name: "comp.controls",
        summary: "A comp's controls and their values, after setting the template's own values when told to",
        schema: concat!(
            r#"{"type":"object","properties":{"comp":"#,
            comp!(),
            r#","set":"#,
            control_values!(),
            r#"},"required":["comp"],"additionalProperties":false}"#
        ),
    },
    Command {
        name: "layer.values",
        summary: "The values a copy of a graphics template has: its own, set or fed by a data row, or the template's",
        schema: concat!(
            r#"{"type":"object","properties":{"comp":"#,
            comp!(),
            r#","layer":"#,
            layer!(),
            r#","clip":{"type":"string","description":"For a copy that is a clip on a Sequence layer: the clip's id"},"set":"#,
            control_values!(),
            r#","reset":{"description":"Controls that follow the template again, by id or label, or true for all","oneOf":[{"type":"boolean"},{"type":"array","items":{"type":"string"}}]},"row":{"type":["integer","null"],"minimum":1,"description":"The data row to follow, counting from 1, or null to stop"}},"required":["comp","layer"],"additionalProperties":false}"#
        ),
    },
    Command {
        name: "data.rows",
        summary: "The data linked to a graphics template, after linking a CSV, TSV or JSON file or saying what its columns feed",
        schema: concat!(
            r#"{"type":"object","properties":{"comp":"#,
            comp!(),
            r#","file":{"type":"string","description":"A CSV, TSV or JSON file to link. Its columns feed the controls of their names"},"feeds":{"type":"object","additionalProperties":{"type":["string","null"]},"description":"Column name to what it feeds: a control's id or label, length, file name, or null for nothing"}},"required":["comp"],"additionalProperties":false}"#
        ),
    },
    Command {
        name: "data.export",
        summary: "Export a graphics template once for each row of its data",
        schema: concat!(
            r#"{"type":"object","properties":{"comp":"#,
            comp!(),
            r#","rows":{"type":"array","items":{"type":"integer","minimum":1},"minItems":2,"maxItems":2,"description":"The first and last row, counting from 1. All of them if left out"},"out":{"type":"string","description":"The files' name, which may hold {Column}, {row}, {comp} and {date} and a folder"},"layer":{"type":"string","description":"A copy's layer, by id or name: the comp it sits in is exported with the copy following each row. The template on its own if left out"},"clip":{"type":"string","description":"With layer, for a copy that is a clip: the clip's id"}},"required":["comp"],"additionalProperties":false}"#
        ),
    },
    Command {
        name: "template.list",
        summary: "The graphics templates in the library",
        schema: none!(),
    },
    Command {
        name: "template.place",
        summary: "Bring a graphics template into the project, and place it in a comp when told to",
        schema: concat!(
            r#"{"type":"object","properties":{"template":{"type":"string","description":"Its name in the library, or a .lumt file"},"comp":{"type":"string","description":"The comp to place it in, by id or name, as a Precomp layer"},"at":{"description":"Where the layer starts. The start if left out","allOf":["#,
            time!(),
            r#"]}},"required":["template"],"additionalProperties":false}"#
        ),
    },
    Command {
        name: "template.save",
        summary: "Save a comp to the library as a graphics template",
        schema: concat!(
            r#"{"type":"object","properties":{"comp":"#,
            comp!(),
            r#","name":{"type":"string","description":"The comp's name if left out"},"group":{"type":"string","description":"The folder in the library, parted by /. The top if left out"},"pack_fonts":{"type":"boolean","description":"Put the font files its text names in the file"}},"required":["comp"],"additionalProperties":false}"#
        ),
    },
];
