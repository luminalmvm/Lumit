# Run inside the user's Blender: write the scene's cameras, lights and empties
# as the After Effects script io_export_after_effects.py writes, with each
# camera's depth of field and each area light's size added.
# Called as `blender -b in.blend ... --python-expr <this> -- <out.jsx>`.
#
# Adapted from io_export_after_effects.py by Bartek Skorupa.
#
# This program is free software; you can redistribute it and/or modify it
# under the terms of the GNU General Public License as published by the Free
# Software Foundation; either version 2 of the License, or (at your option)
# any later version.
#
# This program is distributed in the hope that it will be useful, but WITHOUT
# ANY WARRANTY; without even the implied warranty of MERCHANTABILITY or
# FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License for
# more details.

import datetime
import json
import os
import sys
from math import degrees, floor

import bpy
from mathutils import Matrix


def get_comp_data(context):
    scene = context.scene
    aspect_x = scene.render.pixel_aspect_x
    aspect_y = scene.render.pixel_aspect_y
    aspect = aspect_x / aspect_y
    start = scene.frame_start
    end = scene.frame_end
    active_cam_frames = get_active_cam_for_each_frame(scene, start, end)
    fps = floor(scene.render.fps / (scene.render.fps_base) * 1000.0) / 1000.0

    return {
        'scn': scene,
        'width': scene.render.resolution_x,
        'height': scene.render.resolution_y,
        'aspect': aspect,
        'fps': fps,
        'start': start,
        'end': end,
        'duration': (end - start + 1.0) / fps,
        'active_cam_frames': active_cam_frames,
        'curframe': scene.frame_current,
        }


def get_active_cam_for_each_frame(scene, start, end):
    active_cam_frames = []
    sorted_markers = []
    markers = scene.timeline_markers
    if markers:
        for marker in markers:
            if marker.camera:
                sorted_markers.append([marker.frame, marker])
        sorted_markers = sorted(sorted_markers, key=lambda m: m[0])

        if sorted_markers:
            for frame in range(start, end + 1):
                for m, marker in enumerate(sorted_markers):
                    if marker[0] > frame:
                        if m != 0:
                            active_cam_frames.append(
                                sorted_markers[m - 1][1].camera)
                        else:
                            active_cam_frames.append(marker[1].camera)
                        break
                    elif m == len(sorted_markers) - 1:
                        active_cam_frames.append(marker[1].camera)
    if not active_cam_frames:
        if scene.camera:
            active_cam_frames.append(scene.camera)

    return(active_cam_frames)


def convert_name(name):
    name = "_" + name
    name = bpy.path.clean_name(name)
    name = name.replace("-", "_")

    return name


def convert_transform_matrix(matrix, width, height, aspect,
                             x_rot_correction=False, ae_size=100.0):
    scale_mat = Matrix.Scale(width, 4)

    b_loc = matrix.to_translation()
    b_rot = matrix.to_euler('ZYX')
    b_scale = matrix.to_scale()

    x = (b_loc.x * 100.0 / aspect + width / 2.0) * ae_size / 100.0
    y = (-b_loc.z * 100.0 + height / 2.0) * ae_size / 100.0
    z = (b_loc.y * 100.0) * ae_size / 100.0

    rx =  degrees(b_rot.x)
    ry = -degrees(b_rot.y)
    rz = -degrees(b_rot.z)
    if x_rot_correction:
        rx -= 90.0
    sx = b_scale.x * ae_size
    sy = b_scale.y * ae_size
    sz = b_scale.z * ae_size

    return x, y, z, rx, ry, rz, sx, sy, sz


def convert_lens(camera, width, height, aspect):
    if camera.data.sensor_fit == 'VERTICAL':
        sensor = camera.data.sensor_height
    else:
        sensor = camera.data.sensor_width

    if (camera.data.sensor_fit == 'VERTICAL'
            or camera.data.sensor_fit == 'AUTO'
            and (width / height) * aspect < 1.0):
        dimension = height
    else:
        dimension = width

    zoom = camera.data.lens * dimension / sensor * aspect

    return zoom


out = sys.argv[sys.argv.index("--") + 1]
data = get_comp_data(bpy.context)
scn = data['scn']
width, height, aspect = data['width'], data['height'], data['aspect']
ae_size = 100.0
cams = data['active_cam_frames']
active_cam_name = ''
if cams:
    if len(cams) == 1:
        active_cam_name = convert_name(cams[0].name)
    else:
        active_cam_name = 'Active_Camera'
others = [o for o in scn.objects
          if o.type == 'CAMERA' and convert_name(o.name) != active_cam_name]
lights = [o for o in scn.objects if o.type == 'LIGHT']
nulls = [o for o in scn.objects if o.type == 'EMPTY']
rows = {'bundles': {}, 'nulls': {}, 'lights': {}, 'cameras': {}}


def put(kind, name, prop, value):
    rows[kind].setdefault(name, {}).setdefault(prop, []).append(value)


def place(kind, name, ob):
    t = convert_transform_matrix(ob.matrix_world.copy(), width, height,
                                 aspect, True, ae_size)
    put(kind, name, 'position', '[%f,%f,%f],' % (t[0], t[1], t[2]))
    put(kind, name, 'orientation', '[%f,%f,%f],' % (t[3], t[4], t[5]))
    return t


def camera(name, ob, first):
    place('cameras', name, ob)
    zoom = convert_lens(ob, width, height, aspect)
    put('cameras', name, 'zoom', '%f,' % (zoom))
    dof = ob.data.dof
    if first:
        put('cameras', name, 'Depth of Field', '%d,' % dof.use_dof)
    if dof.focus_object:
        eye = ob.matrix_world.normalized().inverted()
        s = abs((eye @ dof.focus_object.matrix_world.translation).z)
    else:
        s = dof.focus_distance
    s *= 100.0
    f = ob.data.lens / 10.0
    near = 10.0 * f * s / (s + 10.0 * f) if s + 10.0 * f > 0.0 else 0.0
    fstop = dof.aperture_fstop
    put('cameras', name, 'Focus Distance', '%f,' % s)
    put('cameras', name, 'Aperture',
        '%f,' % (zoom / (10.0 * fstop) if fstop > 0.0 else 0.0))
    put('cameras', name, 'Blur Level',
        '%f,' % (1000.0 * near / zoom if zoom > 0.0 else 0.0))


for cam in set(cams) | set(o for o in scn.objects if o.type == 'CAMERA'):
    for constraint in cam.constraints:
        if constraint.type != 'CAMERA_SOLVER':
            continue
        if constraint.use_active_clip:
            clip = scn.active_clip
        else:
            clip = constraint.clip
        if not clip:
            continue
        for track in clip.tracking.tracks:
            if track.has_bundle:
                name_ae = convert_name(str(cam.name) + '__' + str(track.name))
                matrix = Matrix.Translation(cam.matrix_basis.copy()
                                            @ track.bundle)
                t = convert_transform_matrix(matrix, width, height, aspect,
                                             False, ae_size)
                put('bundles', name_ae, 'position',
                    '[%f,%f,%f],' % (t[0], t[1], t[2]))

times = ''
for frame in range(data['start'], data['end'] + 1):
    scn.frame_set(frame)
    first = frame == data['start']
    times += '%f,' % ((frame - data['start']) / data['fps'])
    if cams:
        index = 0 if len(cams) == 1 else frame - data['start']
        camera(active_cam_name, cams[index], first)
    for ob in others:
        camera(convert_name(ob.name), ob, first)
    for ob in lights:
        name = ob.data.type + convert_name(ob.name)
        place('lights', name, ob)
        light = ob.data
        put('lights', name, 'intensity', '[%f],' % (light.energy * 100.0))
        put('lights', name, 'Color', '[%f,%f,%f],' % tuple(light.color))
        if light.type == 'SPOT':
            put('lights', name, 'Cone Angle', '[%f],' % (degrees(light.spot_size)))
            put('lights', name, 'Cone Feather', '[%f],' % (light.spot_blend * 100.0))
        if light.type == 'AREA':
            tall = light.size_y if light.shape in ('RECTANGLE', 'ELLIPSE') else light.size
            put('lights', name, 'Size', '[%f,%f],' % (light.size * 100.0, tall * 100.0))
    for ob in nulls:
        name = convert_name(ob.name)
        t = place('nulls', name, ob)
        put('nulls', name, 'scale', '[%f,%f,%f],' % (t[6], t[7], t[8]))
scn.frame_set(data['curframe'])


def write_props(f, name, props):
    for prop, values in props.items():
        if len(set(values)) > 1:
            f.write('%s.property("%s").setValuesAtTimes([%s],[%s]);\n'
                    % (name, prop, times, ''.join(values)))
        else:
            f.write('%s.property("%s").setValue(%s);\n'
                    % (name, prop, values[-1]))
    f.write('\n')


def curves(owner):
    anim = owner.animation_data
    if not anim or not anim.action or anim.drivers or anim.nla_tracks:
        return []
    action = anim.action
    if hasattr(action, 'fcurves'):
        return action.fcurves
    if len(action.layers) != 1 or len(action.layers[0].strips) != 1 or not anim.action_slot:
        return []
    strip = action.layers[0].strips[0]
    bag = strip.channelbag(anim.action_slot) if hasattr(strip, 'channelbag') else None
    return bag.fcurves if bag else []


def write_curves(f, name, ob):
    if ob.parent or ob.constraints:
        return
    channels = {}
    for curve in curves(ob):
        if curve.data_path == 'location':
            channels[curve] = [('x', 100 / aspect, width / 2), ('z', 100, 0),
                               ('y', -100, height / 2)][curve.array_index]
        if curve.data_path == 'rotation_euler' and ob.rotation_mode == 'ZYX':
            channels[curve] = [('rx', degrees(1), -90), ('ry', -degrees(1), 0),
                               ('rz', -degrees(1), 0)][curve.array_index]
    for curve in curves(ob.data):
        if curve.data_path == 'lens' and ob.data.lens:
            channels[curve] = ('zoom', convert_lens(ob, width, height, aspect) / ob.data.lens, 0)
    for curve, (axis, scale, offset) in channels.items():
        keys = curve.keyframe_points
        if curve.mute or curve.modifiers or len(keys) < 2:
            continue
        if any(k.interpolation != 'BEZIER' for k in list(keys)[:-1]):
            continue
        if any(k.co.x != round(k.co.x) for k in keys):
            continue
        points = [[int(k.co.x) - data['start'], k.co.y * scale + offset,
                   k.co.x - k.handle_left.x, (k.co.y - k.handle_left.y) * scale,
                   k.handle_right.x - k.co.x, (k.handle_right.y - k.co.y) * scale]
                  for k in keys]
        f.write('var lumitCurve = %s;\n' % json.dumps([name, axis, points]))


with open(out, 'w', encoding='utf-8') as f:
    f.write('#target AfterEffects\n\n')
    f.write('/**************************************\n')
    f.write('Scene : %s\n' % scn.name)
    f.write('Resolution : %i x %i\n' % (width, height))
    f.write('Duration : %f\n' % (data['duration']))
    f.write('FPS : %f\n' % (data['fps']))
    f.write('Date : %s\n' % datetime.datetime.now())
    f.write('Exported with io_export_after_effects.py\n')
    f.write('**************************************/\n\n\n\n')
    f.write("function compFromBlender(){\n")
    if bpy.data.filepath:
        comp_name = convert_name(
            os.path.splitext(os.path.basename(bpy.data.filepath))[0])
    else:
        comp_name = "BlendComp"
    f.write('\nvar compName = prompt("Blender Comp\'s Name \\nEnter Name of newly created Composition","%s","Composition\'s Name");\n' % comp_name)
    f.write('if (compName){')
    f.write('\nvar newComp = app.project.items.addComp(compName, %i, %i, %f, %f, %f);'
            % (width, height, aspect, data['duration'], data['fps']))
    f.write('\nnewComp.displayStartTime = %f;\n\n\n'
            % ((data['start'] + 1.0) / data['fps']))
    f.write('// **************  CAMERA 3D MARKERS  **************\n\n')
    for name, props in rows['bundles'].items():
        f.write('var %s = newComp.layers.addNull();\n' % (name))
        f.write('%s.threeDLayer = true;\n' % name)
        f.write('%s.source.name = "%s";\n' % (name, name))
        f.write('%s.property("position").setValue(%s);\n\n'
                % (name, props['position'][0]))
    f.write('\n')
    f.write('// **************  OBJECTS  **************\n\n')
    for name, props in rows['nulls'].items():
        f.write('var %s = newComp.layers.addNull();\n' % (name))
        f.write('%s.threeDLayer = true;\n' % name)
        f.write('%s.source.name = "%s";\n' % (name, name))
        write_props(f, name, props)
    f.write('\n')
    f.write('// **************  SOLIDS  **************\n\n\n')
    f.write('// **************  IMAGES  **************\n\n\n')
    f.write('// **************  LIGHTS  **************\n\n')
    for name, props in rows['lights'].items():
        f.write('var %s = newComp.layers.addLight("%s", [0.0, 0.0]);\n'
                % (name, name))
        f.write('%s.autoOrient = AutoOrientType.NO_AUTO_ORIENT;\n' % name)
        write_props(f, name, props)
    f.write('\n')
    f.write('// **************  CAMERAS  **************\n\n')
    for name, props in rows['cameras'].items():
        f.write('var %s = newComp.layers.addCamera("%s",[0,0]);\n'
                % (name, name))
        f.write('%s.autoOrient = AutoOrientType.NO_AUTO_ORIENT;\n' % name)
        write_props(f, name, props)
        if name == active_cam_name and len(cams) == 1:
            write_curves(f, name, cams[0])
        elif name != active_cam_name:
            for ob in others:
                if convert_name(ob.name) == name:
                    write_curves(f, name, ob)
                    break
    f.write('\n')
    f.write('\n}else{alert ("Exit Import Blender animation data \\nNo Comp name has been chosen","EXIT")};')
    f.write("}\n\n\n")
    f.write('app.beginUndoGroup("Import Blender animation data");\n')
    f.write('compFromBlender();\n')
    f.write('app.endUndoGroup();\n\n\n')
