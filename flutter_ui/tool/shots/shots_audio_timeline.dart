// Manual screenshots, sweep: the Audio timeline panel on a staged comp.
//
//   cargo build -p lumit_bridge
//   cd flutter_ui
//   $env:LUMIT_SHOTS=1
//   flutter run -d windows -t tool/shots/shots_audio_timeline.dart

import 'dart:io';

import 'package:flutter/gestures.dart';
import 'package:flutter/material.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/panels/cut_timeline_lane.dart';
import 'package:lumit_flutter/panels/cut_timeline_panel_frb.dart';
import 'package:lumit_flutter/panels/cut_timeline_tracks.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/state/dock.dart';
import 'package:lumit_flutter/widgets/controls.dart';

import 'shots_common.dart';

void say(Object? what) {
  // ignore: avoid_print
  print('AUDIO TIMELINE SWEEP: $what');
}

Future<void> rightTapAt(Offset at, {double settle = 1}) async {
  const id = 9001;
  GestureBinding.instance.handlePointerEvent(
      PointerDownEvent(pointer: id, position: at, buttons: kSecondaryButton));
  await pause(0.06);
  GestureBinding.instance
      .handlePointerEvent(PointerUpEvent(pointer: id, position: at));
  await pause(settle);
}

Rect? panelCrop(Type type) {
  final box = boxOfType(type);
  return box == null
      ? null
      : Rect.fromLTRB(box.left - paneCardInset, box.top - dockTabInset,
          box.right + paneCardInset, box.bottom + paneCardInset);
}

Future<void> main() async {
  final (state, ui) = await bootLumit();
  ui.workspace.applyWorkspacePreset(WorkspacePreset.audio);
  runApp(shotRoot(LumitAppNew(state, ui, welcome: false)));
  await pause(2);
  await sizeWindow(2400, 1340);
  await pause(2);

  final project = state.project!;
  final defaults = BridgeCompSettings.defaults();
  final comp = project.newComposition(
    name: 'Cut',
    settings: BridgeCompSettings(
      name: 'Cut',
      width: defaults.width,
      height: defaults.height,
      fpsNum: defaults.fpsNum,
      fpsDen: defaults.fpsDen,
      duration: const BridgeRational(num: 40, den: 1),
      background: defaults.background,
      shutterAngle: defaults.shutterAngle,
      motionBlurSamples: defaults.motionBlurSamples,
      motionBlurLimit: defaults.motionBlurLimit,
    ),
  );
  final music = project.importFootage(path: '$fixtures/Music.wav');
  final talk = project.importFootage(path: '$fixtures/Talk.mp4');
  comp.addFootageLayer(footage: music, asSequence: false);
  comp.addFootageLayer(footage: music, asSequence: false);
  comp.addFootageLayer(footage: talk, asSequence: false);
  ui.setSelectedComp(comp);
  ui.model.refresh();
  await pause(3);

  final layers = comp.getLayers()
      .where((layer) => layer.getKind() == BridgeLayerKind.audio)
      .toList();
  say('${layers.length} layers');
  final track = layers.last;
  track.convertToSequenced();
  var clips = track.getClips();
  final first = clips.single;
  final fps = ui.model.fps;
  track.trimClip(
      clip: first.id,
      startFrame: first.startFrame,
      endFrame: first.startFrame + (fps * 8).round());
  clips = track.getClips();
  track.setClipFade(
    clip: clips.single.id,
    fadeIn:
        const BridgeClipFade(seconds: 1.5, shape: BridgeClipFadeShape.smooth()),
    fadeOut:
        const BridgeClipFade(seconds: 1.0, shape: BridgeClipFadeShape.fast()),
  );
  track.addClip(
      footage: music,
      atFrame: clips.single.endFrame - (fps * 2).round(),
      overlap: true);
  clips = track.getClips();
  final second = clips.last;
  track.trimClip(
      clip: second.id,
      startFrame: second.startFrame,
      endFrame: second.startFrame + (fps * 8).round());
  clips = track.getClips();
  track.setClipFade(
    clip: clips.last.id,
    fadeOut:
        const BridgeClipFade(seconds: 2.0, shape: BridgeClipFadeShape.slow()),
  );
  final plain = layers[layers.length - 2];
  plain.setVolumeDb(value: const BridgeScalar.static_(-6));
  ui.setSelection([plain]);
  ui.model.refresh();
  comp.audioPrepare();
  ui.scrubTo((fps * 5).round());
  await pause(6);
  ui.workspace.applyWorkspacePreset(WorkspacePreset.audio);
  await pause(4);

  await captureUi('audio-timeline-workspace.png');
  await captureUi('audio-timeline.png', crop: panelCrop(CutTimelinePanelFrb));

  final plainId = plain.internallayerId.toString();
  await tapKey('tl-twirl-$plainId', settle: 1.5);
  await captureUi('audio-timeline-twirl.png',
      crop: panelCrop(CutTimelinePanelFrb));
  await tapKey('tl-twirl-$plainId', settle: 1);

  clips = track.getClips();
  final clipA = clips.first;
  final trackId = track.internallayerId;
  Rect clipBox(BridgeClip clip) {
    final key = 'ctl-lane-$trackId';
    final lane = boxOf(key)!;
    final paint = elementByKey(key)!.widget as CustomPaint;
    final painter = paint.painter! as CutTrackPainter;
    final (x, width) = cutClipBox(painter.axis, clip.startFrame, clip.endFrame);
    return Rect.fromLTWH(lane.left + x, lane.top + cutClipInset, width,
        lane.height - cutClipInset * 2);
  }

  Future<void> captureFade(String name, Offset point) async {
    await rightTapAt(point, settle: 1.5);
    await captureUi('audio-timeline-$name-menu.png',
        crop: panelCrop(CutTimelinePanelFrb));
    await tapKey('ctl-fade-custom', settle: 2);
    await captureUi('audio-timeline-$name-editor.png');
    closeLumitPopups();
    await pause(1);
  }

  final a = clipBox(clipA);
  final b = clipBox(clips.last);
  await captureFade('fade', Offset(a.left + 8, a.bottom - 6));
  await captureFade('crossfade', Offset((b.left + a.right) / 2, a.bottom - 6));

  final sound = listEffects().where((effect) => effect.category == 'audio');
  if (sound.isNotEmpty) {
    track.addClipEffect(clip: clipA.id, name: sound.first.name);
    ui.model.refresh();
    await pause(2);
  }
  await tapAt(cutClipChevron(clipBox(clipA))!.center, settle: 2);
  await captureUi('audio-timeline-clip-open.png',
      crop: panelCrop(CutTimelinePanelFrb));
  await captureUi('audio-timeline-clip-open-workspace.png');
  await tapAt(cutClipChevron(clipBox(clipA))!.center, settle: 1);

  await rightTapKey('ctl-name-$trackId');
  await tapKey('ctl-head-spectrogram', settle: 6);
  await captureUi('audio-timeline-spectral.png',
      crop: panelCrop(CutTimelinePanelFrb));

  say('done');
  exit(0);
}
