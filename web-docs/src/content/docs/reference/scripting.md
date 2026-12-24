---
title: Scripting reference
description: Every command a script or MCP can run, and its arguments.
sidebar:
  order: 4
---

<!-- Written by `cargo test -p lumit-script regenerate_scripting_reference -- --ignored`
from the command table in crates/lumit-script. Edit the table, not this page. -->

Every command a [script](/use/scripts/) or
[MCP](/use/command-line/#let-another-program-edit-a-project) can run, with its arguments. A
script also runs one as `lumit.command("layer.add", { ... })`.

A time is a frame on the comp's rate, or exact seconds as `{ "num": 1001, "den": 24000 }`.

## project.pack

Write a packed copy of the project with its footage, proxies, effect files and colour configuration. The open project stays where it is.

Script: `lumit.project.pack({ ... })`. MCP tool: `project_pack`.

| Argument | Type | Required | Meaning |
| --- | --- | --- | --- |
| `path` | string | yes | A new .lum file, or a new folder with collect |
| `collect` | boolean |  | Write project.lum with its media and fonts beside it |

## project.info

Where the project is saved, whether it has unsaved changes, how much it holds, whether undo and redo have anything to do, and its settings.

Script: `lumit.project.info()`. MCP tool: `project_info`.

No arguments.

## project.save

Save the project, where it was last saved or to a new path, and answer the path written.

Script: `lumit.project.save({ ... })`. MCP tool: `project_save`.

| Argument | Type | Required | Meaning |
| --- | --- | --- | --- |
| `path` | string |  |  |

## project.set

Change the project's settings: colour mixing, colour depth, anti-aliasing, the colour configuration and working space, and notes. Answers them all, as project.info does.

Script: `lumit.project.set({ ... })`. MCP tool: `project_set`.

| Argument | Type | Required | Meaning |
| --- | --- | --- | --- |
| `colour_mixing` | `"oklab"`, `"oklch"`, `"rgb"` |  | What keyed colours and gradients set to Project mix in |
| `colour_depth` | `8`, `16`, `32` |  | Bits a channel |
| `anti_aliasing` | `"off"`, `"x2"`, `"x4"`, `"x8"` |  |  |
| `colour_config` | string or null |  | An OCIO config file, or null for none |
| `working_space` | `"rec709_linear"`, `"config_scene_linear"` |  | Lumit's linear Rec. 709, or the config's scene_linear role |
| `notes` | string |  |  |

## undo

Undo the last step.

MCP tool: `undo`. A script cannot run it.

No arguments.

## redo

Redo the last undone step.

MCP tool: `redo`. A script cannot run it.

No arguments.

## comp.list

Every comp in the project, with its settings.

Script: `lumit.comp.list()`. MCP tool: `comp_list`.

No arguments.

## comp.get

One comp's settings and its layers.

Script: `lumit.comp.get({ ... })`. MCP tool: `comp_get`.

| Argument | Type | Required | Meaning |
| --- | --- | --- | --- |
| `comp` | string | yes | The comp's id or name |

## comp.new

Make a comp, 1920x1080 at 60 fps for 30 seconds unless told otherwise.

Script: `lumit.comp.new({ ... })`. MCP tool: `comp_new`.

| Argument | Type | Required | Meaning |
| --- | --- | --- | --- |
| `name` | string |  |  |
| `width` | integer (16 to 16384) |  |  |
| `height` | integer (16 to 16384) |  |  |
| `frame_rate` | integer (1 to 999) or `{num, den}` |  | 1 to 999 frames a second |
| `duration` | integer or `{num, den}` |  | At most 3 hours |
| `background` | list of 4 numbers |  | Scene-linear RGBA |
| `node_graph` | boolean |  | Make a node graph with an Output node |
| `folder` | string or null |  | The folder to file it in, by id or name, or null for the top of the panel. Left out, it goes in the Compositions folder |

## comp.set

Change a comp's name, size, frame rate, duration or background.

Script: `lumit.comp.set({ ... })`. MCP tool: `comp_set`.

| Argument | Type | Required | Meaning |
| --- | --- | --- | --- |
| `comp` | string | yes | The comp's id or name |
| `name` | string |  |  |
| `width` | integer (16 to 16384) |  |  |
| `height` | integer (16 to 16384) |  |  |
| `frame_rate` | integer (1 to 999) or `{num, den}` |  | 1 to 999 frames a second |
| `duration` | integer or `{num, den}` |  | At most 3 hours |
| `background` | list of 4 numbers |  | Scene-linear RGBA |

## comp.precompose

Move layers into a new comp, and put that comp in their place as one layer.

Script: `lumit.comp.precompose({ ... })`. MCP tool: `comp_precompose`.

| Argument | Type | Required | Meaning |
| --- | --- | --- | --- |
| `comp` | string | yes | The comp's id or name |
| `layers` | list of strings | yes | The layers' ids, or their names in the comp |
| `name` | string |  | The new comp's name. Pre-comp and a number if left out |
| `leave_attributes` | boolean |  | For one layer: leave its transform, effects and masks on the new layer, and move only its source |

## comp.open

Show a comp in the Viewer. Answers shown false where there is no Viewer, as with --project.

Script: `lumit.comp.open({ ... })`. MCP tool: `comp_open`.

| Argument | Type | Required | Meaning |
| --- | --- | --- | --- |
| `comp` | string | yes | The comp's id or name |

## comp.active

The comp open in the Viewer, if there is one.

Script: `lumit.comp.active()`. MCP tool: `comp_active`.

No arguments.

## comp.frame

Export a frame to PNG or OpenEXR and answer its path, width and height.

Script: `lumit.comp.frame({ ... })`. MCP tool: `comp_frame`.

| Argument | Type | Required | Meaning |
| --- | --- | --- | --- |
| `comp` | string | yes | The comp's id or name |
| `time` | integer or `{num, den}` |  | The frame, 0 when left out |
| `scale` | number (over 0, at most 1) |  | Of the comp's size, 1 when left out |
| `format` | `"png"`, `"png16"`, `"exr"` |  | 8-bit PNG by default, 16-bit PNG or half-float OpenEXR |
| `colour_space` | string |  | srgb or an OCIO output name for PNG. OpenEXR is linear |
| `overwrite` | boolean |  | Replace the named file, on the command line only |
| `out` | string |  | The .png or .exr file to write. Without it, a numbered file beside the project |

## item.list

Every item in the project panel: comps, footage, folders and solids, with the folder each is in, and the size, rate and length of footage and solids.

Script: `lumit.item.list()`. MCP tool: `item_list`.

No arguments.

## item.set

Rename an item, file it in a folder, set its comment, or set how a footage item is read: its rate, interpretation and colour space.

Script: `lumit.item.set({ ... })`. MCP tool: `item_set`.

| Argument | Type | Required | Meaning |
| --- | --- | --- | --- |
| `item` | string | yes | The item's id or name |
| `name` | string |  |  |
| `folder` | string or null |  | The folder's id or name, or null for none |
| `frame_rate` | integer (1 to 999) or `{num, den}` or null |  | 1 to 999 frames a second, or a video's own rate |
| `comment` | string |  | Empty for none |
| `interpretation` | object |  | For footage, laid over how it is read as JSON Merge Patch does, in the form a .lum file keeps it: alpha (straight, ignore, or {premultiplied: {matte: [r, g, b]}} in 0 to 255), invert_alpha, loops, linear_light (auto, on, off), preserve_rgb, pixel_aspect [num, den], render_pass and the rest |
| `colour_space` | string or null |  | For footage, the colour space it is read in, or null for the file's own |

## folder.new

Make a folder in the project panel.

Script: `lumit.folder.new({ ... })`. MCP tool: `folder_new`.

| Argument | Type | Required | Meaning |
| --- | --- | --- | --- |
| `name` | string |  |  |
| `parent` | string |  | The folder to make it in, by id or name |

## layer.add

Add a null, camera, solid, footage, precomp, text, shape, adjustment, light or Sequence layer to a comp.

Script: `lumit.layer.add({ ... })`. MCP tool: `layer_add`.

| Argument | Type | Required | Meaning |
| --- | --- | --- | --- |
| `comp` | string | yes | The comp's id or name |
| `kind` | `"null"`, `"camera"`, `"solid"`, `"footage"`, `"precomp"`, `"text"`, `"shape"`, `"adjustment"`, `"light"`, `"sequence"` | yes |  |
| `audio_only` | boolean |  | For a Sequence layer, sound alone |
| `item` | string |  | For footage: the footage item's id or name. For a precomp: the comp's |
| `name` | string |  |  |
| `index` | integer (at least 0) |  | Where in the stack, 0 is the top |
| `colour` | list of 3 numbers (0 to 1) |  | For a solid: its colour as a colour picker shows it, 0 to 1. White if left out |
| `width` | integer (1 to 16384) |  | For a solid, the comp's if left out |
| `height` | integer (1 to 16384) |  |  |
| `text` | string |  | For text: its words, centred in the comp |
| `size` | number (over 0) |  | For text: the size in pixels, 72 if left out |
| `fields` | object |  | Any of the layer's fields as a .lum file keeps them, laid over the new layer as layer.write lays them. A text layer turns about the middle of its words unless these set its anchor |

## layer.add_many

Add 1 to 512 layers in one edit. Each entry takes layer.add's arguments. The ids and warnings come back in the same order.

Script: `lumit.layer.add_many({ ... })`. MCP tool: `layer_add_many`.

| Argument | Type | Required | Meaning |
| --- | --- | --- | --- |
| `layers` | list | yes |  |
| `layers[].comp` | string | yes | The comp's id or name |
| `layers[].kind` | `"null"`, `"camera"`, `"solid"`, `"footage"`, `"precomp"`, `"text"`, `"shape"`, `"adjustment"`, `"light"`, `"sequence"` | yes |  |
| `layers[].audio_only` | boolean |  | For a Sequence layer, sound alone |
| `layers[].item` | string |  | For footage: the footage item's id or name. For a precomp: the comp's |
| `layers[].name` | string |  |  |
| `layers[].index` | integer (at least 0) |  | Where in the stack, 0 is the top |
| `layers[].colour` | list of 3 numbers (0 to 1) |  | For a solid: its colour as a colour picker shows it, 0 to 1. White if left out |
| `layers[].width` | integer (1 to 16384) |  | For a solid, the comp's if left out |
| `layers[].height` | integer (1 to 16384) |  |  |
| `layers[].text` | string |  | For text: its words, centred in the comp |
| `layers[].size` | number (over 0) |  | For text: the size in pixels, 72 if left out |
| `layers[].fields` | object |  | Any of the layer's fields as a .lum file keeps them, laid over the new layer as layer.write lays them. A text layer turns about the middle of its words unless these set its anchor |

## shape.add

Add a shape layer drawn from paths, each item in the form a .lum file keeps it: path, fill, stroke, stroke_width, opacity, gradient, stroke_gradient and the rest.

Script: `lumit.shape.add({ ... })`. MCP tool: `shape_add`.

| Argument | Type | Required | Meaning |
| --- | --- | --- | --- |
| `comp` | string | yes | The comp's id or name |
| `name` | string |  |  |
| `index` | integer (at least 0) |  | Where in the stack, 0 is the top |
| `items` | list of object | yes | The shape items as a .lum file keeps them. Each path is {vertices:[{pos:[x,y],tan_in:[x,y],tan_out:[x,y]}],closed}, in comp pixels with tangents relative to their vertex. Colours are linear-light RGBA. An id and a name are made for any item without one |
| `anchor` | `"corner"`, `"centre"` or list of 2 numbers |  | Where the layer turns from, in the paths' pixels: the corner of the art's box (the default), its centre, or [x, y]. The position goes to the same point, so the art draws where its paths say. The answer adds origin, the point in the paths' pixels where the layer's own pixels start, and the anchor and position it set |
| `masks` | list of object |  | Masks as a .lum file keeps them, with paths in the same pixels as the items. They are kept in the layer's own pixels, which start at origin |

## layer.read

One layer whole, in the form a .lum file keeps it, to change and give back to layer.write.

Script: `lumit.layer.read({ ... })`. MCP tool: `layer_read`.

| Argument | Type | Required | Meaning |
| --- | --- | --- | --- |
| `comp` | string | yes | The comp's id or name |
| `layer` | string | yes | The layer's id, or its name in the comp |

## layer.write

Change any part of a layer, in the form a .lum file keeps it: its kind and contents, text, transform, masks, effects, styles, paint, switches and the rest.

Script: `lumit.layer.write({ ... })`. MCP tool: `layer_write`.

| Argument | Type | Required | Meaning |
| --- | --- | --- | --- |
| `comp` | string | yes | The comp's id or name |
| `layer` | string | yes | The layer's id, or its name in the comp |
| `fields` | object | yes | Laid over the layer as JSON Merge Patch does: objects merge key by key, null takes a field away, anything else replaces it, and a choice such as {"Keyframed": [...]} replaces another such as {"Static": 1}. Times are exact seconds as [num, den], colours linear-light RGBA. The layer keeps its id and its place. A text layer keeps its words where they were when its text, style or animators change, as the app does, unless these set its anchor. Fields Lumit does not know are kept but do nothing, and the answer's warnings name them |
| `recentre` | boolean |  | For text: turn about the middle of the new words, so they stay centred on the layer's position |

## comp.write

Change a comp's motion blur, lighting, blending, node graph, work area, master level and its keys, loudness target or start timecode, in the form a .lum file keeps them.

Script: `lumit.comp.write({ ... })`. MCP tool: `comp_write`.

| Argument | Type | Required | Meaning |
| --- | --- | --- | --- |
| `comp` | string | yes | The comp's id or name |
| `fields` | object | yes | Each laid over the comp's own as JSON Merge Patch does |
| `fields.motion_blur` | object |  |  |
| `fields.lighting` | object |  |  |
| `fields.blending` | `"linear"`, `"display"` |  | What the layers mix in: linear light, or display values as a browser does |
| `fields.graph` | object |  |  |
| `fields.work_area` | list of 2 list of integers or null |  | [start, end] in seconds as [num, den] each, or null for the whole comp |
| `fields.master_volume_db` | number |  | The master fader in dB, 0 for unity |
| `fields.master_keys` | object or null |  | The master fader's keys in comp time, as {"Keyframed": [...]}, or null for none |
| `fields.loudness_target` | object or null |  | {lufs, true_peak_db}, or null for none |
| `fields.start_timecode` | list of 2 integers |  | The time the first frame reads, in seconds as [num, den] |

## group.new

Make a layer group from layers and groups that sit together in the stack, or an empty one at the top, and answer it.

Script: `lumit.group.new({ ... })`. MCP tool: `group_new`.

| Argument | Type | Required | Meaning |
| --- | --- | --- | --- |
| `comp` | string | yes | The comp's id or name |
| `layers` | list of strings |  | The layers it holds, by id or name |
| `groups` | list of strings |  | The groups it holds, by id or name, so groups nest |
| `name` | string |  | Group if left out |
| `label` | integer (0 to 255) |  | Its label colour |

## group.set

Rename a layer group, set its label colour, its pass-through or its Retime.

Script: `lumit.group.set({ ... })`. MCP tool: `group_set`.

| Argument | Type | Required | Meaning |
| --- | --- | --- | --- |
| `comp` | string | yes | The comp's id or name |
| `group` | string | yes | The group's id or name |
| `name` | string |  |  |
| `label` | integer (0 to 255) |  |  |
| `pass_through` | boolean |  | Its effects act on each layer in it rather than on the group as one picture, where they can |
| `retime` | object or null |  | Comp seconds to source seconds, as a .lum file keeps a property, or null for none |

## group.delete

Ungroup a layer group. Its layers and groups stay where they are.

Script: `lumit.group.delete({ ... })`. MCP tool: `group_delete`.

| Argument | Type | Required | Meaning |
| --- | --- | --- | --- |
| `comp` | string | yes | The comp's id or name |
| `group` | string | yes | The group's id or name |

## layer.composite

Set how a layer meets the layers below: its blend mode, and a track matte from another layer of its comp.

Script: `lumit.layer.composite({ ... })`. MCP tool: `layer_composite`.

| Argument | Type | Required | Meaning |
| --- | --- | --- | --- |
| `comp` | string | yes | The comp's id or name |
| `layer` | string | yes | The layer's id, or its name in the comp |
| `blend` | string |  | A blend mode as a .lum file names it: Normal, Add, Screen, Multiply, Overlay, SoftLight and the rest |
| `matte` | string or null |  | The matte layer's id or name, or null for none |
| `luma` | boolean |  | Matte by brightness rather than alpha |
| `inverted` | boolean |  |  |

## layer.get

One layer: its span, parent, switches and transform.

Script: `lumit.layer.get({ ... })`. MCP tool: `layer_get`.

| Argument | Type | Required | Meaning |
| --- | --- | --- | --- |
| `comp` | string | yes | The comp's id or name |
| `layer` | string | yes | The layer's id, or its name in the comp |

## layer.sample

Sample a property or effect control at each time, following keys and expressions. Retime gives source seconds, or layer time when off.

Script: `lumit.layer.sample({ ... })`. MCP tool: `layer_sample`.

| Argument | Type | Required | Meaning |
| --- | --- | --- | --- |
| `comp` | string | yes | The comp's id or name |
| `layer` | string | yes | The layer's id, or its name in the comp |
| `times` | list of 1 to 100000 integer or `{num, den}` | yes |  |
| `property` | `"anchor"`, `"position"`, `"scale"`, `"rotation"`, `"rotation_x"`, `"rotation_y"`, `"orientation"`, `"opacity"`, `"point_of_interest"`, `"zoom"`, `"focus_distance"`, `"aperture"`, `"retime"` |  |  |
| `effect` | string or integer (at least 0) |  | The effect's id or name, or its place in the stack, 0 the top |
| `param` | string |  | With effect, a control's id or name |

## layer.place

Where points of a layer land at each of some times, through its parents: in the comp's space, and on the picture through the camera.

Script: `lumit.layer.place({ ... })`. MCP tool: `layer_place`.

| Argument | Type | Required | Meaning |
| --- | --- | --- | --- |
| `comp` | string | yes | The comp's id or name |
| `layer` | string | yes | The layer's id, or its name in the comp |
| `times` | list of 1 to 100000 integer or `{num, den}` | yes |  |
| `points` | list of list of 2 to 3 numbers |  | In the layer's own pixels. Its anchor point when left out |

## camera.pose

The active camera at each of some times: which layer it is, where the eye is, how it is turned, its zoom and depth of field.

Script: `lumit.camera.pose({ ... })`. MCP tool: `camera_pose`.

| Argument | Type | Required | Meaning |
| --- | --- | --- | --- |
| `comp` | string | yes | The comp's id or name |
| `times` | list of 1 to 100000 integer or `{num, den}` | yes |  |

## layer.set

Change a layer's name, parent, span, switches, 3D switch, rotation order, motion path or place in the stack.

Script: `lumit.layer.set({ ... })`. MCP tool: `layer_set`.

| Argument | Type | Required | Meaning |
| --- | --- | --- | --- |
| `comp` | string | yes | The comp's id or name |
| `layer` | string | yes | The layer's id, or its name in the comp |
| `name` | string |  |  |
| `parent` | string or null |  | The parent's id or name, or null for none. The layer stays where it is at the comp's start |
| `jump` | boolean |  | With parent: leave the transform as it is, so the layer moves with its new parent |
| `in` | integer or `{num, den}` |  | A frame on the comp's rate, or exact seconds |
| `out` | integer or `{num, den}` |  | A frame on the comp's rate, or exact seconds |
| `start_offset` | integer or `{num, den}` |  | A frame on the comp's rate, or exact seconds |
| `three_d` | boolean |  |  |
| `index` | integer (at least 0) |  | Where in the stack, 0 is the top |
| `two_node` | boolean |  | For a camera, whether it aims at its point of interest |
| `after_effects_order` | boolean |  | Turn X, Y and Z Rotation in After Effects' order rather than Lumit's. The rotations are rewritten so the layer keeps its pose |
| `curved_path` | boolean |  | Run Position along a smooth path through its keys, as After Effects' auto bezier does, rather than straight from key to key. Motion blur follows it |
| `switches` | object |  |  |
| `switches.visible` | boolean |  |  |
| `switches.audible` | boolean |  |  |
| `switches.solo` | boolean |  |  |
| `switches.locked` | boolean |  |  |
| `switches.shy` | boolean |  |  |
| `switches.guide` | boolean |  |  |
| `switches.motion_blur` | boolean |  |  |
| `switches.fx` | boolean |  |  |
| `switches.accepts_lights` | boolean |  |  |
| `switches.collapse` | boolean |  | A precomp's collapse switch: its layers are drawn straight into this comp, its shapes and text as large as they are shown |
| `switches.effect_room` | boolean |  | A shape or text layer's effects work past its art, anywhere in the comp frame |

## layer.delete

Delete a layer.

Script: `lumit.layer.delete({ ... })`. MCP tool: `layer_delete`.

| Argument | Type | Required | Meaning |
| --- | --- | --- | --- |
| `comp` | string | yes | The comp's id or name |
| `layer` | string | yes | The layer's id, or its name in the comp |

## clip.list

List the clips on a Sequence layer with their ids, sources, times, fades, gain and transitions.

Script: `lumit.clip.list({ ... })`. MCP tool: `clip_list`.

| Argument | Type | Required | Meaning |
| --- | --- | --- | --- |
| `comp` | string | yes | The comp's id or name |
| `layer` | string | yes | The layer's id, or its name in the comp |

## clip.add

Place footage, a solid or a comp on a Sequence layer. Two clips can overlap.

Script: `lumit.clip.add({ ... })`. MCP tool: `clip_add`.

| Argument | Type | Required | Meaning |
| --- | --- | --- | --- |
| `comp` | string | yes | The comp's id or name |
| `layer` | string | yes | The layer's id, or its name in the comp |
| `item` | string | yes | The source item's id or name |
| `source_in` | integer or `{num, den}` |  | A frame on the comp's rate, or exact seconds |
| `duration` | integer or `{num, den}` | yes | A frame on the comp's rate, or exact seconds |
| `at` | integer or `{num, den}` | yes | Where the clip starts in comp time |
| `gain_db` | number |  | A fixed gain in dB, replacing any gain keys |
| `gain_keys` | list |  | Gain in dB keyed in comp time, in place of gain_db. Keys move with the clip |
| `gain_keys[].time` | integer or `{num, den}` | yes | A frame on the comp's rate, or exact seconds |
| `gain_keys[].value` | number | yes |  |
| `gain_keys[].interp` | `"linear"`, `"hold"` |  |  |
| `gain_keys[].in` | `"linear"`, `"hold"`, `"auto"`, `"clamped"` or `{speed, influence}` or `{type, direction, amplitude, period}` or list of `{speed, influence}` |  | Linear, hold, auto or clamped, an ease, a list with an ease for each value, or a back, bounce or elastic out of this key |
| `gain_keys[].in.speed` | number |  | Units a second |
| `gain_keys[].in.influence` | number (0.1 to 1000) |  | Per cent of the span |
| `gain_keys[].in.type` | `"back"`, `"bounce"`, `"elastic"` | yes |  |
| `gain_keys[].in.direction` | `"in"`, `"out"`, `"in_out"` | yes |  |
| `gain_keys[].in.amplitude` | number |  | A multiple of the usual strength, 1 when left out |
| `gain_keys[].in.period` | number |  | Elastic's period as a fraction of the span, or a tenth of the number of bounces for a bounce, 0.3 when left out |
| `gain_keys[].out` | `"linear"`, `"hold"`, `"auto"`, `"clamped"` or `{speed, influence}` or `{type, direction, amplitude, period}` or list of `{speed, influence}` |  | Linear, hold, auto or clamped, an ease, a list with an ease for each value, or a back, bounce or elastic out of this key |
| `gain_keys[].out.speed` | number |  | Units a second |
| `gain_keys[].out.influence` | number (0.1 to 1000) |  | Per cent of the span |
| `gain_keys[].out.type` | `"back"`, `"bounce"`, `"elastic"` | yes |  |
| `gain_keys[].out.direction` | `"in"`, `"out"`, `"in_out"` | yes |  |
| `gain_keys[].out.amplitude` | number |  | A multiple of the usual strength, 1 when left out |
| `gain_keys[].out.period` | number |  | Elastic's period as a fraction of the span, or a tenth of the number of bounces for a bounce, 0.3 when left out |
| `fade_in` | object |  |  |
| `fade_in.duration` | integer or `{num, den}` | yes | A frame on the comp's rate, or exact seconds |
| `fade_in.shape` | `"fast"`, `"slow"`, `"smooth"`, `"sharp"`, `"linear"` or object |  | Fast by default, or a custom curve as {custom: {x1, y1, x2, y2}} |
| `fade_out` | object |  |  |
| `fade_out.duration` | integer or `{num, den}` | yes | A frame on the comp's rate, or exact seconds |
| `fade_out.shape` | `"fast"`, `"slow"`, `"smooth"`, `"sharp"`, `"linear"` or object |  | Fast by default, or a custom curve as {custom: {x1, y1, x2, y2}} |
| `transition` | string or null |  | The transition id on the overlap at the start of a picture clip, such as linear_wipe, or null for a dissolve |

## clip.set

Trim or extend a clip to trim_start and trim_end in comp time, then move its start to at. The end is exclusive.

Script: `lumit.clip.set({ ... })`. MCP tool: `clip_set`.

| Argument | Type | Required | Meaning |
| --- | --- | --- | --- |
| `comp` | string | yes | The comp's id or name |
| `layer` | string | yes | The layer's id, or its name in the comp |
| `clip` | string | yes | The clip's id |
| `trim_start` | integer or `{num, den}` |  | A frame on the comp's rate, or exact seconds |
| `trim_end` | integer or `{num, den}` |  | A frame on the comp's rate, or exact seconds |
| `at` | integer or `{num, den}` |  | Where the clip starts in comp time |
| `gain_db` | number |  | A fixed gain in dB, replacing any gain keys |
| `gain_keys` | list |  | Gain in dB keyed in comp time, in place of gain_db. Keys move with the clip |
| `gain_keys[].time` | integer or `{num, den}` | yes | A frame on the comp's rate, or exact seconds |
| `gain_keys[].value` | number | yes |  |
| `gain_keys[].interp` | `"linear"`, `"hold"` |  |  |
| `gain_keys[].in` | `"linear"`, `"hold"`, `"auto"`, `"clamped"` or `{speed, influence}` or `{type, direction, amplitude, period}` or list of `{speed, influence}` |  | Linear, hold, auto or clamped, an ease, a list with an ease for each value, or a back, bounce or elastic out of this key |
| `gain_keys[].in.speed` | number |  | Units a second |
| `gain_keys[].in.influence` | number (0.1 to 1000) |  | Per cent of the span |
| `gain_keys[].in.type` | `"back"`, `"bounce"`, `"elastic"` | yes |  |
| `gain_keys[].in.direction` | `"in"`, `"out"`, `"in_out"` | yes |  |
| `gain_keys[].in.amplitude` | number |  | A multiple of the usual strength, 1 when left out |
| `gain_keys[].in.period` | number |  | Elastic's period as a fraction of the span, or a tenth of the number of bounces for a bounce, 0.3 when left out |
| `gain_keys[].out` | `"linear"`, `"hold"`, `"auto"`, `"clamped"` or `{speed, influence}` or `{type, direction, amplitude, period}` or list of `{speed, influence}` |  | Linear, hold, auto or clamped, an ease, a list with an ease for each value, or a back, bounce or elastic out of this key |
| `gain_keys[].out.speed` | number |  | Units a second |
| `gain_keys[].out.influence` | number (0.1 to 1000) |  | Per cent of the span |
| `gain_keys[].out.type` | `"back"`, `"bounce"`, `"elastic"` | yes |  |
| `gain_keys[].out.direction` | `"in"`, `"out"`, `"in_out"` | yes |  |
| `gain_keys[].out.amplitude` | number |  | A multiple of the usual strength, 1 when left out |
| `gain_keys[].out.period` | number |  | Elastic's period as a fraction of the span, or a tenth of the number of bounces for a bounce, 0.3 when left out |
| `fade_in` | object |  |  |
| `fade_in.duration` | integer or `{num, den}` | yes | A frame on the comp's rate, or exact seconds |
| `fade_in.shape` | `"fast"`, `"slow"`, `"smooth"`, `"sharp"`, `"linear"` or object |  | Fast by default, or a custom curve as {custom: {x1, y1, x2, y2}} |
| `fade_out` | object |  |  |
| `fade_out.duration` | integer or `{num, den}` | yes | A frame on the comp's rate, or exact seconds |
| `fade_out.shape` | `"fast"`, `"slow"`, `"smooth"`, `"sharp"`, `"linear"` or object |  | Fast by default, or a custom curve as {custom: {x1, y1, x2, y2}} |
| `transition` | string or null |  | The transition id on the overlap at the start of a picture clip, such as linear_wipe, or null for a dissolve |

## clip.delete

Remove a clip without moving the others.

Script: `lumit.clip.delete({ ... })`. MCP tool: `clip_delete`.

| Argument | Type | Required | Meaning |
| --- | --- | --- | --- |
| `comp` | string | yes | The comp's id or name |
| `layer` | string | yes | The layer's id, or its name in the comp |
| `clip` | string | yes | The clip's id |

## layer.keys

Set a transform, camera property or Retime with a value, keys or a JavaScript expression.

Rotation turns about Z. Retime values are source seconds.

Script: `lumit.layer.keys({ ... })`. MCP tool: `layer_keys`.

| Argument | Type | Required | Meaning |
| --- | --- | --- | --- |
| `comp` | string | yes | The comp's id or name |
| `layer` | string | yes | The layer's id, or its name in the comp |
| `property` | `"rotation"`, `"rotation_x"`, `"rotation_y"`, `"opacity"`, `"zoom"`, `"focus_distance"`, `"aperture"`, `"retime"`, `"anchor"`, `"scale"`, `"position"`, `"point_of_interest"`, `"orientation"` | yes |  |
| `value` | number or list of 2 numbers or list of 2 to 3 numbers or list of 3 numbers |  | Z is left as it is when there are two; X, Y and Z, in After Effects' order |
| `keys` | list |  |  |
| `keys[].time` | integer or `{num, den}` | yes | A frame on the comp's rate, or exact seconds |
| `keys[].value` | number or list of 2 numbers or list of 2 to 3 numbers or list of 3 numbers | yes | Z is left as it is when there are two; X, Y and Z, in After Effects' order |
| `keys[].interp` | `"linear"`, `"hold"` |  |  |
| `keys[].in` | `"linear"`, `"hold"`, `"auto"`, `"clamped"` or `{speed, influence}` or `{type, direction, amplitude, period}` or list of `{speed, influence}` |  | Linear, hold, auto or clamped, an ease, a list with an ease for each value, or a back, bounce or elastic out of this key |
| `keys[].in.speed` | number |  | Units a second |
| `keys[].in.influence` | number (0.1 to 1000) |  | Per cent of the span |
| `keys[].in.type` | `"back"`, `"bounce"`, `"elastic"` | yes |  |
| `keys[].in.direction` | `"in"`, `"out"`, `"in_out"` | yes |  |
| `keys[].in.amplitude` | number |  | A multiple of the usual strength, 1 when left out |
| `keys[].in.period` | number |  | Elastic's period as a fraction of the span, or a tenth of the number of bounces for a bounce, 0.3 when left out |
| `keys[].out` | `"linear"`, `"hold"`, `"auto"`, `"clamped"` or `{speed, influence}` or `{type, direction, amplitude, period}` or list of `{speed, influence}` |  | Linear, hold, auto or clamped, an ease, a list with an ease for each value, or a back, bounce or elastic out of this key |
| `keys[].out.speed` | number |  | Units a second |
| `keys[].out.influence` | number (0.1 to 1000) |  | Per cent of the span |
| `keys[].out.type` | `"back"`, `"bounce"`, `"elastic"` | yes |  |
| `keys[].out.direction` | `"in"`, `"out"`, `"in_out"` | yes |  |
| `keys[].out.amplitude` | number |  | A multiple of the usual strength, 1 when left out |
| `keys[].out.period` | number |  | Elastic's period as a fraction of the span, or a tenth of the number of bounces for a bounce, 0.3 when left out |
| `expression` | string |  | A JavaScript expression, as After Effects writes them |

Needs one of `value`, `keys` or `expression`.

## markers.set

Replace a comp's markers, or a layer's when a layer is named.

Script: `lumit.markers.set({ ... })`. MCP tool: `markers_set`.

| Argument | Type | Required | Meaning |
| --- | --- | --- | --- |
| `comp` | string | yes | The comp's id or name |
| `layer` | string |  | The layer's id, or its name in the comp |
| `markers` | list | yes |  |
| `markers[].id` | string |  | An existing marker's id, to keep what it was |
| `markers[].time` | integer or `{num, den}` | yes | A frame on the comp's rate, or exact seconds |
| `markers[].label` | string |  |  |
| `markers[].colour` | integer (0 to 255) |  |  |
| `markers[].duration` | integer |  | Frames it spans |
| `markers[].chapter` | boolean |  | Whether it starts a chapter |
| `markers[].beat` | number (0 to 1) |  | Makes it a beat marker with this confidence, as Detect beats does. Beat trigger fires on beat markers |

## effect.press

Press a built-in action on a layer effect and wait for the bake, analysis or edit to finish.

Script: `lumit.effect.press({ ... })`. MCP tool: `effect_press`.

| Argument | Type | Required | Meaning |
| --- | --- | --- | --- |
| `comp` | string | yes | The comp's id or name |
| `layer` | string | yes | The layer's id, or its name in the comp |
| `effect` | string or integer (at least 0) | yes | The effect's id or name, or its position from 0 |
| `param` | string | yes | The action id, such as analyse, bake or learn |
| `time` | integer or `{num, den}` |  | A frame on the comp's rate, or exact seconds |

## effect.catalogue

List built-in effects, their controls, defaults and presets.

Script: `lumit.effect.catalogue({ ... })`. MCP tool: `effect_catalogue`.

| Argument | Type | Required | Meaning |
| --- | --- | --- | --- |
| `query` | string |  | Part of an effect's name or id |

## effect.list

The effects on a layer or a layer group, top first, with their controls.

Script: `lumit.effect.list({ ... })`. MCP tool: `effect_list`.

| Argument | Type | Required | Meaning |
| --- | --- | --- | --- |
| `comp` | string | yes | The comp's id or name |
| `layer` | string |  | The layer's id, or its name in the comp |
| `group` | string |  | A layer group's id or name, in place of a layer |

Needs one of `layer` or `group`.

## effect.get

One effect on a layer or a layer group, with every control it has. A menu lists its options, numbered from 0.

Script: `lumit.effect.get({ ... })`. MCP tool: `effect_get`.

| Argument | Type | Required | Meaning |
| --- | --- | --- | --- |
| `comp` | string | yes | The comp's id or name |
| `layer` | string |  | The layer's id, or its name in the comp |
| `group` | string |  | A layer group's id or name, in place of a layer |
| `effect` | string or integer (at least 0) | yes | The effect's id or name, or its place in the stack, 0 the top |

Needs one of `layer` or `group`.

## effect.add

Add an effect to the bottom of a layer's or a layer group's stack, by Lumit's name for it or the name an imported project gives it.

Script: `lumit.effect.add({ ... })`. MCP tool: `effect_add`.

| Argument | Type | Required | Meaning |
| --- | --- | --- | --- |
| `comp` | string | yes | The comp's id or name |
| `layer` | string |  | The layer's id, or its name in the comp |
| `group` | string |  | A layer group's id or name, in place of a layer |
| `effect` | string | yes | Lumit's id or name for the effect, or the match name or name an imported project gives it, such as ADBE Gaussian Blur 2 |
| `imported` | boolean |  | Prefer imported defaults when the same name also names a Lumit effect |
| `name` | string |  | The name it shows |

Needs one of `layer` or `group`.

## effect.set

Move, switch or rename an effect, apply a built-in preset or set a control.

Script: `lumit.effect.set({ ... })`. MCP tool: `effect_set`.

| Argument | Type | Required | Meaning |
| --- | --- | --- | --- |
| `comp` | string | yes | The comp's id or name |
| `layer` | string |  | The layer's id, or its name in the comp |
| `group` | string |  | A layer group's id or name, in place of a layer |
| `effect` | string or integer (at least 0) | yes | The effect's id or name, or its place in the stack, 0 the top |
| `index` | integer (at least 0) |  | Move the effect to this position, 0 at the top |
| `preset` | string |  | A preset name from effect.catalogue |
| `time` | integer or `{num, den}` |  | Where the preset starts in comp time, frame 0 by default |
| `enabled` | boolean |  |  |
| `name` | string or null |  | The name it shows, or null for the effect's own |
| `param` | string |  | A control's id or name. After Effects' match name for one, such as ADBE Gaussian Blur 2-0001, takes After Effects' values and converts them as importing does |
| `value` | any |  | A number, a list for a point or a colour, true or false for a switch, or a menu option's label or number from 0. A text row takes a string, a file its path, a mask or layer its name or id. Null clears a file, mask or layer. A gradient takes a list of stops with position in per cent, colour and optional opacity |
| `keys` | list |  |  |
| `keys[].time` | integer or `{num, den}` | yes | A frame on the comp's rate, or exact seconds |
| `keys[].value` | number or list of 1 to 4 numbers | yes |  |
| `keys[].interp` | `"linear"`, `"hold"` |  |  |
| `keys[].in` | `"linear"`, `"hold"`, `"auto"`, `"clamped"` or `{speed, influence}` or `{type, direction, amplitude, period}` or list of `{speed, influence}` |  | Linear, hold, auto or clamped, an ease, a list with an ease for each value, or a back, bounce or elastic out of this key |
| `keys[].in.speed` | number |  | Units a second |
| `keys[].in.influence` | number (0.1 to 1000) |  | Per cent of the span |
| `keys[].in.type` | `"back"`, `"bounce"`, `"elastic"` | yes |  |
| `keys[].in.direction` | `"in"`, `"out"`, `"in_out"` | yes |  |
| `keys[].in.amplitude` | number |  | A multiple of the usual strength, 1 when left out |
| `keys[].in.period` | number |  | Elastic's period as a fraction of the span, or a tenth of the number of bounces for a bounce, 0.3 when left out |
| `keys[].out` | `"linear"`, `"hold"`, `"auto"`, `"clamped"` or `{speed, influence}` or `{type, direction, amplitude, period}` or list of `{speed, influence}` |  | Linear, hold, auto or clamped, an ease, a list with an ease for each value, or a back, bounce or elastic out of this key |
| `keys[].out.speed` | number |  | Units a second |
| `keys[].out.influence` | number (0.1 to 1000) |  | Per cent of the span |
| `keys[].out.type` | `"back"`, `"bounce"`, `"elastic"` | yes |  |
| `keys[].out.direction` | `"in"`, `"out"`, `"in_out"` | yes |  |
| `keys[].out.amplitude` | number |  | A multiple of the usual strength, 1 when left out |
| `keys[].out.period` | number |  | Elastic's period as a fraction of the span, or a tenth of the number of bounces for a bounce, 0.3 when left out |
| `expression` | string |  | A JavaScript expression, as After Effects writes them |
| `mixing` | `"Project"`, `"OKLab"`, `"OKLCh"`, `"RGB"`, `"Display"` |  | How a colour control's keys mix between them |

Needs one of `layer` or `group`.

## effect.remove

Remove an effect from a layer or a layer group, and answer the effects left.

Script: `lumit.effect.remove({ ... })`. MCP tool: `effect_remove`.

| Argument | Type | Required | Meaning |
| --- | --- | --- | --- |
| `comp` | string | yes | The comp's id or name |
| `layer` | string |  | The layer's id, or its name in the comp |
| `group` | string |  | A layer group's id or name, in place of a layer |
| `effect` | string or integer (at least 0) | yes | The effect's id or name, or its place in the stack, 0 the top |

Needs one of `layer` or `group`.

## model.info

What a 3D model's file holds: its materials, its parts with their paths, its takes, and how many cameras and lights.

Script: `lumit.model.info({ ... })`. MCP tool: `model_info`.

| Argument | Type | Required | Meaning |
| --- | --- | --- | --- |
| `item` | string | yes | The model's footage item, by id or name |

## model.set

Set one row of a Model layer's material or part, named as model.info names it: a value, a list of keys, or an expression.

Script: `lumit.model.set({ ... })`. MCP tool: `model_set`.

| Argument | Type | Required | Meaning |
| --- | --- | --- | --- |
| `comp` | string | yes | The comp's id or name |
| `layer` | string | yes | The layer's id, or its name in the comp |
| `material` | string or integer (at least 0) |  | The material's name, or its number from 0 |
| `part` | string or integer (at least 0) |  | The part's path or name, or its number from 0 |
| `param` | string | yes | A row's id or name: base_colour, roughness, metallic and the rest on a material; visible, position_x, rotation_y, scale and the rest on a part |
| `value` | any |  | A number, a list for a colour, or true or false |
| `keys` | list |  |  |
| `keys[].time` | integer or `{num, den}` | yes | A frame on the comp's rate, or exact seconds |
| `keys[].value` | number or list of 1 to 4 numbers | yes |  |
| `keys[].interp` | `"linear"`, `"hold"` |  |  |
| `keys[].in` | `"linear"`, `"hold"`, `"auto"`, `"clamped"` or `{speed, influence}` or `{type, direction, amplitude, period}` or list of `{speed, influence}` |  | Linear, hold, auto or clamped, an ease, a list with an ease for each value, or a back, bounce or elastic out of this key |
| `keys[].in.speed` | number |  | Units a second |
| `keys[].in.influence` | number (0.1 to 1000) |  | Per cent of the span |
| `keys[].in.type` | `"back"`, `"bounce"`, `"elastic"` | yes |  |
| `keys[].in.direction` | `"in"`, `"out"`, `"in_out"` | yes |  |
| `keys[].in.amplitude` | number |  | A multiple of the usual strength, 1 when left out |
| `keys[].in.period` | number |  | Elastic's period as a fraction of the span, or a tenth of the number of bounces for a bounce, 0.3 when left out |
| `keys[].out` | `"linear"`, `"hold"`, `"auto"`, `"clamped"` or `{speed, influence}` or `{type, direction, amplitude, period}` or list of `{speed, influence}` |  | Linear, hold, auto or clamped, an ease, a list with an ease for each value, or a back, bounce or elastic out of this key |
| `keys[].out.speed` | number |  | Units a second |
| `keys[].out.influence` | number (0.1 to 1000) |  | Per cent of the span |
| `keys[].out.type` | `"back"`, `"bounce"`, `"elastic"` | yes |  |
| `keys[].out.direction` | `"in"`, `"out"`, `"in_out"` | yes |  |
| `keys[].out.amplitude` | number |  | A multiple of the usual strength, 1 when left out |
| `keys[].out.period` | number |  | Elastic's period as a fraction of the span, or a tenth of the number of bounces for a bounce, 0.3 when left out |
| `expression` | string |  | A JavaScript expression, as After Effects writes them |

Needs one of `material` or `part`.

## layer.drive

Drive an effect's control from a driver on the layer's node graph, as Drive with does: Audio level and Beat trigger through Remap (and Smooth), Wiggle about the control's number, or any other driver straight in.

Script: `lumit.layer.drive({ ... })`. MCP tool: `layer_drive`.

| Argument | Type | Required | Meaning |
| --- | --- | --- | --- |
| `comp` | string | yes | The comp's id or name |
| `layer` | string | yes | The layer's id, or its name in the comp |
| `effect` | string or integer (at least 0) | yes | The driven effect's id or name, or its place in the stack, 0 the top |
| `param` | string | yes | The control's id or name |
| `driver` | string | yes | The driver's id: audio_level, beat_trigger, wiggle, colour_cycle, expression, oscillator, value_noise, ring_wave and the rest |
| `listen` | string |  | For Audio level and Beat trigger, the layer whose sound they hear, by id or name. The whole comp when left out |
| `output` | string |  | The driver's output to wire, its first (Amplitude, Envelope) when left out |
| `low` | number |  | For a sound: the control's value in silence, its own number when left out |
| `high` | number |  | For a sound: the control's value at the loud end, the top of its range when left out |
| `in_high` | number |  | For a sound: the level that reaches high, 0.3 for Audio level and 1 for Beat trigger when left out |
| `settings` | object |  | The driver's own controls, by id or name, to their values: band, decay, window, frequency, amount and so on |
| `expression` | string |  | For the Expression driver, its source |

## grade.get

A shot's grade versions, which one is showing, and the grade group it is in.

Script: `lumit.grade.get({ ... })`. MCP tool: `grade_get`.

| Argument | Type | Required | Meaning |
| --- | --- | --- | --- |
| `comp` | string | yes | The comp's id or name |
| `layer` | string | yes | The layer's id, or its name in the comp |
| `clip` | string |  | For one clip on a sequence layer, its id |

## grade.set

Show another version of a shot's grade, or put the shot in a grade group, move it to another, or take it out.

Script: `lumit.grade.set({ ... })`. MCP tool: `grade_set`.

| Argument | Type | Required | Meaning |
| --- | --- | --- | --- |
| `comp` | string | yes | The comp's id or name |
| `layer` | string | yes | The layer's id, or its name in the comp |
| `clip` | string |  | For one clip on a sequence layer, its id |
| `version` | string |  | The version's id or name |
| `group` | string or null |  | The grade group's id or name, or null for none |

## grade.groups

Every grade group, with how many shots are in it.

Script: `lumit.grade.groups()`. MCP tool: `grade_groups`.

No arguments.

## blender.import

Make a comp from a Blender scene's cameras, lights and empties, keeping camera bezier keys where they give the same motion.

Script: `lumit.blender.import({ ... })`. MCP tool: `blender_import`.

| Argument | Type | Required | Meaning |
| --- | --- | --- | --- |
| `path` | string | yes | A .blend file or a .jsx camera export |

## footage.import

Import files as footage items.

Script: `lumit.footage.import({ ... })`. MCP tool: `footage_import`.

| Argument | Type | Required | Meaning |
| --- | --- | --- | --- |
| `paths` | list of strings | yes |  |
| `as_new` | boolean |  | Make a new item even for a file the project has one for, as for a second pass of the same OpenEXR run |

## lottie.import

Import a Lottie (.json or .lottie) as comps, and say what didn't come across.

Script: `lumit.lottie.import({ ... })`. MCP tool: `lottie_import`.

| Argument | Type | Required | Meaning |
| --- | --- | --- | --- |
| `path` | string | yes | The .json or .lottie file |

## svg.import

Import an SVG or EPS as a comp of Shape layers, one for each part of the drawing, and say what didn't come across.

Script: `lumit.svg.import({ ... })`. MCP tool: `svg_import`.

| Argument | Type | Required | Meaning |
| --- | --- | --- | --- |
| `path` | string | yes | The .svg or .eps file |
| `layers` | `"parts"`, `"paths"` |  | A layer for each top-level part (the default) or for each path |

## export.start

Start exporting a comp.

Script: `lumit.export.start({ ... })`. MCP tool: `export_start`.

| Argument | Type | Required | Meaning |
| --- | --- | --- | --- |
| `comp` | string | yes | The comp's id or name |
| `out` | string |  | The file to write |
| `preset` | string |  | A saved or built-in export preset |
| `spec` | object |  | Export settings in a preset's file form, in place of preset |
| `range` | list of 2 integers (at least 0) |  | First and last frame, both included |

## export.save_preset

Save export settings under a new preset name.

Script: `lumit.export.save_preset({ ... })`. MCP tool: `export_save_preset`.

| Argument | Type | Required | Meaning |
| --- | --- | --- | --- |
| `name` | string | yes |  |
| `spec` | object | yes | Export settings as export.start takes them |

## export.vector

Export a comp as a Lottie, a dotLottie or an animated SVG, and say what won't come across.

Script: `lumit.export.vector({ ... })`. MCP tool: `export_vector`.

| Argument | Type | Required | Meaning |
| --- | --- | --- | --- |
| `comp` | string | yes | The comp's id or name |
| `out` | string | yes | The file to write: .json, .lottie or .svg |
| `format` | `"lottie"`, `"dotlottie"`, `"svg"` |  | Without it, from the file's extension |
| `text` | `"shapes"`, `"text"` |  | Text as outlines (the default) or as text naming its font |
| `minify` | boolean |  |  |

## export.status

How an export is going.

Script: `lumit.export.status({ ... })`. MCP tool: `export_status`.

| Argument | Type | Required | Meaning |
| --- | --- | --- | --- |
| `job` | integer (at least 0) | yes |  |

## export.cancel

Stop an export.

Script: `lumit.export.cancel({ ... })`. MCP tool: `export_cancel`.

| Argument | Type | Required | Meaning |
| --- | --- | --- | --- |
| `job` | integer (at least 0) | yes |  |

## comp.controls

A comp's controls and their values, after setting the template's own values when told to.

Script: `lumit.comp.controls({ ... })`. MCP tool: `comp_controls`.

| Argument | Type | Required | Meaning |
| --- | --- | --- | --- |
| `comp` | string | yes | The comp's id or name |
| `set` | object |  | Control, by id or label, to its value: a number, a point as [x, y], a colour as #RRGGBB or [r, g, b, a] scene-linear, true or false, a menu option's name or number from 0, text, a font as {family, face}, or a footage item's or comp's id or name |

## layer.values

The values a copy of a graphics template has: its own, set or fed by a data row, or the template's.

Script: `lumit.layer.values({ ... })`. MCP tool: `layer_values`.

| Argument | Type | Required | Meaning |
| --- | --- | --- | --- |
| `comp` | string | yes | The comp's id or name |
| `layer` | string | yes | The layer's id, or its name in the comp |
| `clip` | string |  | For a copy that is a clip on a Sequence layer: the clip's id |
| `set` | object |  | Control, by id or label, to its value: a number, a point as [x, y], a colour as #RRGGBB or [r, g, b, a] scene-linear, true or false, a menu option's name or number from 0, text, a font as {family, face}, or a footage item's or comp's id or name |
| `reset` | boolean or list of strings |  | Controls that follow the template again, by id or label, or true for all |
| `row` | integer (at least 1) or null |  | The data row to follow, counting from 1, or null to stop |

## data.rows

The data linked to a graphics template, after linking a CSV, TSV or JSON file or saying what its columns feed.

Script: `lumit.data.rows({ ... })`. MCP tool: `data_rows`.

| Argument | Type | Required | Meaning |
| --- | --- | --- | --- |
| `comp` | string | yes | The comp's id or name |
| `file` | string |  | A CSV, TSV or JSON file to link. Its columns feed the controls of their names |
| `feeds` | object |  | Column name to what it feeds: a control's id or label, length, file name, or null for nothing |

## data.export

Export a graphics template once for each row of its data.

Script: `lumit.data.export({ ... })`. MCP tool: `data_export`.

| Argument | Type | Required | Meaning |
| --- | --- | --- | --- |
| `comp` | string | yes | The comp's id or name |
| `rows` | list of 2 integers (at least 1) |  | The first and last row, counting from 1. All of them if left out |
| `out` | string |  | The files' name, which may hold {Column}, {row}, {comp} and {date} and a folder |
| `layer` | string |  | A copy's layer, by id or name: the comp it sits in is exported with the copy following each row. The template on its own if left out |
| `clip` | string |  | With layer, for a copy that is a clip: the clip's id |

## template.list

The graphics templates in the library.

Script: `lumit.template.list()`. MCP tool: `template_list`.

No arguments.

## template.place

Bring a graphics template into the project, and place it in a comp when told to.

Script: `lumit.template.place({ ... })`. MCP tool: `template_place`.

| Argument | Type | Required | Meaning |
| --- | --- | --- | --- |
| `template` | string | yes | Its name in the library, or a .lumt file |
| `comp` | string |  | The comp to place it in, by id or name, as a Precomp layer |
| `at` | integer or `{num, den}` |  | Where the layer starts. The start if left out |

## template.save

Save a comp to the library as a graphics template.

Script: `lumit.template.save({ ... })`. MCP tool: `template_save`.

| Argument | Type | Required | Meaning |
| --- | --- | --- | --- |
| `comp` | string | yes | The comp's id or name |
| `name` | string |  | The comp's name if left out |
| `group` | string |  | The folder in the library, parted by /. The top if left out |
| `pack_fonts` | boolean |  | Put the font files its text names in the file |
