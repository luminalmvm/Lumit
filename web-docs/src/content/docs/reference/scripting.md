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

## project.info

Where the project is saved, whether it has unsaved changes, how much it holds, and whether undo and redo have anything to do.

Script: `lumit.project.info()`. MCP tool: `project_info`.

No arguments.

## project.save

Save the project, where it was last saved or to a new path, and answer the path written.

Script: `lumit.project.save({ ... })`. MCP tool: `project_save`.

| Argument | Type | Required | Meaning |
| --- | --- | --- | --- |
| `path` | string |  |  |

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

Render a frame of a comp to a PNG, and answer its path, width and height.

Script: `lumit.comp.frame({ ... })`. MCP tool: `comp_frame`.

| Argument | Type | Required | Meaning |
| --- | --- | --- | --- |
| `comp` | string | yes | The comp's id or name |
| `time` | integer or `{num, den}` |  | The frame, 0 when left out |
| `scale` | number (over 0, at most 1) |  | Of the comp's size, 1 when left out |
| `out` | string |  | The .png file to write. Without it, a numbered file beside the project |

## item.list

Every item in the project panel: comps, footage, folders and solids, with the folder each is in, and the size, rate and length of footage and solids.

Script: `lumit.item.list()`. MCP tool: `item_list`.

No arguments.

## item.set

Rename an item, file it in a folder, set the rate a footage item plays at, or set its comment.

Script: `lumit.item.set({ ... })`. MCP tool: `item_set`.

| Argument | Type | Required | Meaning |
| --- | --- | --- | --- |
| `item` | string | yes | The item's id or name |
| `name` | string |  |  |
| `folder` | string or null |  | The folder's id or name, or null for none |
| `frame_rate` | integer (1 to 999) or `{num, den}` or null |  | 1 to 999 frames a second, or a video's own rate |
| `comment` | string |  | Empty for none |

## folder.new

Make a folder in the project panel.

Script: `lumit.folder.new({ ... })`. MCP tool: `folder_new`.

| Argument | Type | Required | Meaning |
| --- | --- | --- | --- |
| `name` | string |  |  |
| `parent` | string |  | The folder to make it in, by id or name |

## layer.add

Add a null, camera, solid, footage, precomp, text, shape, adjustment or light layer to a comp.

Script: `lumit.layer.add({ ... })`. MCP tool: `layer_add`.

| Argument | Type | Required | Meaning |
| --- | --- | --- | --- |
| `comp` | string | yes | The comp's id or name |
| `kind` | `"null"`, `"camera"`, `"solid"`, `"footage"`, `"precomp"`, `"text"`, `"shape"`, `"adjustment"`, `"light"` | yes |  |
| `item` | string |  | For footage: the footage item's id or name. For a precomp: the comp's |
| `name` | string |  |  |
| `index` | integer (at least 0) |  | Where in the stack, 0 is the top |
| `colour` | list of 3 numbers (0 to 1) |  | For a solid: its colour as a colour picker shows it, 0 to 1. White if left out |
| `width` | integer (1 to 16384) |  | For a solid, the comp's if left out |
| `height` | integer (1 to 16384) |  |  |
| `text` | string |  | For text: its words, centred in the comp |
| `size` | number (over 0) |  | For text: the size in pixels, 72 if left out |
| `fields` | object |  | Any of the layer's fields as a .lum file keeps them, laid over the new layer as layer.write lays them. A text layer turns about the middle of its words unless these set its anchor |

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

Change a comp's motion blur, lighting, blending or node graph, in the form a .lum file keeps them.

Script: `lumit.comp.write({ ... })`. MCP tool: `comp_write`.

| Argument | Type | Required | Meaning |
| --- | --- | --- | --- |
| `comp` | string | yes | The comp's id or name |
| `fields` | object | yes | Each laid over the comp's own as JSON Merge Patch does |
| `fields.motion_blur` | object |  |  |
| `fields.lighting` | object |  |  |
| `fields.blending` | `"linear"`, `"display"` |  | What the layers mix in: linear light, or display values as a browser does |
| `fields.graph` | object |  |  |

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

## layer.keys

Set one transform or camera property's whole animation: a value, a list of keys, or an expression.

Rotation turns about Z.

Script: `lumit.layer.keys({ ... })`. MCP tool: `layer_keys`.

| Argument | Type | Required | Meaning |
| --- | --- | --- | --- |
| `comp` | string | yes | The comp's id or name |
| `layer` | string | yes | The layer's id, or its name in the comp |
| `property` | `"rotation"`, `"rotation_x"`, `"rotation_y"`, `"opacity"`, `"zoom"`, `"focus_distance"`, `"aperture"`, `"anchor"`, `"scale"`, `"position"`, `"point_of_interest"`, `"orientation"` | yes |  |
| `value` | number or list of 2 numbers or list of 2 to 3 numbers or list of 3 numbers |  | Z is left as it is when there are two; X, Y and Z, in After Effects' order |
| `keys` | list |  |  |
| `keys[].time` | integer or `{num, den}` | yes | A frame on the comp's rate, or exact seconds |
| `keys[].value` | number or list of 2 numbers or list of 2 to 3 numbers or list of 3 numbers | yes | Z is left as it is when there are two; X, Y and Z, in After Effects' order |
| `keys[].interp` | `"linear"`, `"hold"` |  |  |
| `keys[].in` | `"linear"`, `"hold"`, `"auto"`, `"clamped"` or `{speed, influence}` or `{type, direction, amplitude, period}` or list of `{speed, influence}` |  | Linear, hold, auto or clamped, an ease, a list with an ease for each value, or a back, bounce or elastic out of this key |
| `keys[].in.speed` | number |  | Units a second |
| `keys[].in.influence` | number (0.1 to 100) |  | Per cent of the span |
| `keys[].in.type` | `"back"`, `"bounce"`, `"elastic"` | yes |  |
| `keys[].in.direction` | `"in"`, `"out"`, `"in_out"` | yes |  |
| `keys[].in.amplitude` | number |  | A multiple of the usual strength, 1 when left out |
| `keys[].in.period` | number |  | Elastic's period as a fraction of the span, or a tenth of the number of bounces for a bounce, 0.3 when left out |
| `keys[].out` | `"linear"`, `"hold"`, `"auto"`, `"clamped"` or `{speed, influence}` or `{type, direction, amplitude, period}` or list of `{speed, influence}` |  | Linear, hold, auto or clamped, an ease, a list with an ease for each value, or a back, bounce or elastic out of this key |
| `keys[].out.speed` | number |  | Units a second |
| `keys[].out.influence` | number (0.1 to 100) |  | Per cent of the span |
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

## effect.list

The effects on a layer, top first, with their controls.

Script: `lumit.effect.list({ ... })`. MCP tool: `effect_list`.

| Argument | Type | Required | Meaning |
| --- | --- | --- | --- |
| `comp` | string | yes | The comp's id or name |
| `layer` | string | yes | The layer's id, or its name in the comp |

## effect.get

One effect on a layer, with every control it has. A menu lists its options, numbered from 0.

Script: `lumit.effect.get({ ... })`. MCP tool: `effect_get`.

| Argument | Type | Required | Meaning |
| --- | --- | --- | --- |
| `comp` | string | yes | The comp's id or name |
| `layer` | string | yes | The layer's id, or its name in the comp |
| `effect` | string or integer (at least 0) | yes | The effect's id or name, or its place in the stack, 0 the top |

## effect.add

Add an effect to the bottom of a layer's stack, by Lumit's name for it or the name an imported project gives it.

Script: `lumit.effect.add({ ... })`. MCP tool: `effect_add`.

| Argument | Type | Required | Meaning |
| --- | --- | --- | --- |
| `comp` | string | yes | The comp's id or name |
| `layer` | string | yes | The layer's id, or its name in the comp |
| `effect` | string | yes | Lumit's id or name for the effect, or the match name or name an imported project gives it, such as ADBE Gaussian Blur 2 |
| `name` | string |  | The name it shows |

## effect.set

Switch an effect on or off, rename it, or set one of its controls: a value, a list of keys, or an expression.

Script: `lumit.effect.set({ ... })`. MCP tool: `effect_set`.

| Argument | Type | Required | Meaning |
| --- | --- | --- | --- |
| `comp` | string | yes | The comp's id or name |
| `layer` | string | yes | The layer's id, or its name in the comp |
| `effect` | string or integer (at least 0) | yes | The effect's id or name, or its place in the stack, 0 the top |
| `enabled` | boolean |  |  |
| `name` | string or null |  | The name it shows, or null for the effect's own |
| `param` | string |  | A control's id or name. After Effects' match name for one, such as ADBE Gaussian Blur 2-0001, takes After Effects' values and converts them as importing does |
| `value` | any |  | A number, a list for a point or a colour, true or false for a switch, or a menu option's label or number from 0 |
| `keys` | list |  |  |
| `keys[].time` | integer or `{num, den}` | yes | A frame on the comp's rate, or exact seconds |
| `keys[].value` | number or list of 1 to 4 numbers | yes |  |
| `keys[].interp` | `"linear"`, `"hold"` |  |  |
| `keys[].in` | `"linear"`, `"hold"`, `"auto"`, `"clamped"` or `{speed, influence}` or `{type, direction, amplitude, period}` or list of `{speed, influence}` |  | Linear, hold, auto or clamped, an ease, a list with an ease for each value, or a back, bounce or elastic out of this key |
| `keys[].in.speed` | number |  | Units a second |
| `keys[].in.influence` | number (0.1 to 100) |  | Per cent of the span |
| `keys[].in.type` | `"back"`, `"bounce"`, `"elastic"` | yes |  |
| `keys[].in.direction` | `"in"`, `"out"`, `"in_out"` | yes |  |
| `keys[].in.amplitude` | number |  | A multiple of the usual strength, 1 when left out |
| `keys[].in.period` | number |  | Elastic's period as a fraction of the span, or a tenth of the number of bounces for a bounce, 0.3 when left out |
| `keys[].out` | `"linear"`, `"hold"`, `"auto"`, `"clamped"` or `{speed, influence}` or `{type, direction, amplitude, period}` or list of `{speed, influence}` |  | Linear, hold, auto or clamped, an ease, a list with an ease for each value, or a back, bounce or elastic out of this key |
| `keys[].out.speed` | number |  | Units a second |
| `keys[].out.influence` | number (0.1 to 100) |  | Per cent of the span |
| `keys[].out.type` | `"back"`, `"bounce"`, `"elastic"` | yes |  |
| `keys[].out.direction` | `"in"`, `"out"`, `"in_out"` | yes |  |
| `keys[].out.amplitude` | number |  | A multiple of the usual strength, 1 when left out |
| `keys[].out.period` | number |  | Elastic's period as a fraction of the span, or a tenth of the number of bounces for a bounce, 0.3 when left out |
| `expression` | string |  | A JavaScript expression, as After Effects writes them |

## effect.remove

Remove an effect from a layer, and answer the effects left.

Script: `lumit.effect.remove({ ... })`. MCP tool: `effect_remove`.

| Argument | Type | Required | Meaning |
| --- | --- | --- | --- |
| `comp` | string | yes | The comp's id or name |
| `layer` | string | yes | The layer's id, or its name in the comp |
| `effect` | string or integer (at least 0) | yes | The effect's id or name, or its place in the stack, 0 the top |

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

## footage.import

Import files as footage items.

Script: `lumit.footage.import({ ... })`. MCP tool: `footage_import`.

| Argument | Type | Required | Meaning |
| --- | --- | --- | --- |
| `paths` | list of strings | yes |  |

## lottie.import

Import a Lottie (.json or .lottie) as comps, and say what didn't come across.

Script: `lumit.lottie.import({ ... })`. MCP tool: `lottie_import`.

| Argument | Type | Required | Meaning |
| --- | --- | --- | --- |
| `path` | string | yes | The .json or .lottie file |

## svg.import

Import an SVG as a comp of Shape layers, one for each part of the drawing, and say what didn't come across.

Script: `lumit.svg.import({ ... })`. MCP tool: `svg_import`.

| Argument | Type | Required | Meaning |
| --- | --- | --- | --- |
| `path` | string | yes | The .svg file |
| `layers` | `"parts"`, `"paths"` |  | A layer for each top-level part (the default) or for each path |

## export.start

Start exporting a comp.

Script: `lumit.export.start({ ... })`. MCP tool: `export_start`.

| Argument | Type | Required | Meaning |
| --- | --- | --- | --- |
| `comp` | string | yes | The comp's id or name |
| `out` | string |  | The file to write |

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
