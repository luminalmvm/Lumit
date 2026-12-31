import 'dart:math' as math;

import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/composition/layer_edit.dart';
import 'package:lumit_flutter/src/rust/api/cut.dart';
import 'package:lumit_flutter/src/rust/api/cut/selection.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/layer/reactions/retimed.dart';
import 'package:lumit_flutter/src/rust/api/retime.dart';
import 'package:provider/provider.dart';

import '../l10n/strings.dart';
import '../shell/stretch_dialog_frb.dart';
import '../state/comp_time.dart' show sampledScalar;
import '../state/effect_target.dart';
import '../state/layer_edits.dart';
import '../widgets/controls.dart';
import 'clip_curve_clock.dart';
import 'graph_maths.dart';
import 'layer_fold_frb.dart';
import 'param_row_menu.dart' show reactionsSubmenu;
import 'reaction_marks.dart' show retimeSpeed;
import 'retime_popovers.dart';
import 'timeline_extras_frb.dart' show showMenuAt;
import 'package:lumit_flutter/state/group_clock.dart';

bool writeRetimeCurve(LayerReference layer, BridgeScalar value,
    {CurvePlacement? placement, required ClipCurveWriter writeClips}) {
  if (placement != null) return writeClips([localCurve(placement, value)]);
  layer.setRetimeProperty(value: value);
  return true;
}

void previewRetimeCurve(CompositionReference comp, LayerReference layer,
    BridgeScalar value, {required int frame, required double scale,
    CurvePlacement? placement}) {
  if (placement == null) {
    comp.renderFrameWithRetime(frame: frame, scale: scale, layer: layer, retime: value);
  } else {
    comp.renderFrameWithClipRetime(frame: frame, scale: scale, layer: layer,
        clip: placement.clip.id, retime: clipCurveClock(
            value, placement.entry, placement.clip, local: true));
  }
}

/// Whether a Retime means anything on [entry]: footage and precomps have frames
/// to choose between. A row of clips does not, since each clip has its own. One
/// that was given a Retime some other way can still have it taken off.
bool canRetime(BridgeLayerEntry entry) =>
    entry.info.clips.isEmpty &&
    (entry.info.retime != null ||
        entry.info.kind == BridgeLayerKind.footage ||
        entry.info.kind == BridgeLayerKind.precomp);

List<BridgeLayerEntry> retimeTargets(LumitUiState ui) => [
      for (final entry in ui.model.heldLayers)
        if (ui.selectedLayerIds.contains(entry.layer.internallayerId) &&
            canRetime(entry) && !entry.info.switches.locked) entry,
    ];

/// The keys of [entry]'s Retime, or empty when it has none or an expression.
List<BridgeKeyframe> retimeKeysOf(BridgeLayerEntry entry) =>
    switch (entry.info.retime) {
      final BridgeScalar_Keyframed scalar => scalar.field0,
      _ => const [],
    };

/// The speed [entry] plays at across its whole length, in per cent: 100 with
/// no Retime, negative when it runs backwards.
double averageSpeed(BridgeLayerEntry entry, double fps) {
  final keys = retimeKeysOf(entry);
  final length = entry.info.outFrame - entry.info.inFrame;
  if (keys.isEmpty || length <= 0 || fps <= 0) return 100;
  final from = entry.info.inFrame / fps;
  final to = entry.info.outFrame / fps;
  return (evaluateKeys(keys, to) - evaluateKeys(keys, from)) /
      (to - from) *
      100;
}

LumitUiState _uiOf(BuildContext context) =>
    Provider.of<LumitUiState>(context, listen: false);

void _layerTiming(BuildContext context, List<BridgeLayerEntry> targets,
    BridgeLayerEdit action) {
  final ui = _uiOf(context);
  final comp = ui.selectedComp;
  if (targets.isEmpty || comp == null) return;
  final app = Provider.of<LumitState>(context, listen: false);
  final result = editLayers(app, comp, targets.map((t) => t.layer), action, ui.model.heldRevision);
  if (result != null) app.notifyDocumentChanged();
  ui.model.refresh();
}

void _mapLayers(BuildContext context, List<BridgeLayerEntry> targets,
    BridgeScalar? Function(BridgeLayerEntry) curve) {
  final maps = [
    for (final entry in targets)
      if (curve(entry) case final map?) (entry, map),
  ];
  if (maps.isEmpty) {
    if (targets.isNotEmpty) {
      Provider.of<LumitState>(context, listen: false).postNotice(l10n.layerEditRefused);
    }
    return;
  }
  _layerTiming(context, [for (final (entry, _) in maps) entry],
      BridgeLayerEdit.retimeMaps(maps: [
    for (final (entry, map) in maps) (entry.layer.internallayerId, map),
  ]));
}

void _editLayerKeys(BuildContext context, List<BridgeLayerEntry> targets,
    List<BridgeKeyframe> Function(BridgeLayerEntry, List<BridgeKeyframe>) change) {
  _mapLayers(context, targets, (entry) {
    final clip = entry.cutInfo?.clips.firstOrNull;
    final map = entry.info.retime ?? (clip == null ? null :
        clipCurveClock(clip.displayedRetime, entry, clip));
    if (map is! BridgeScalar_Keyframed || map.field0.length < 2) return null;
    return BridgeScalar.keyframed(change(entry, map.field0));
  });
}

void setRetime(BuildContext context, List<BridgeLayerEntry> targets, bool on) =>
    _layerTiming(context, targets, BridgeLayerEdit.retime(enabled: on));

void setLayersSpeed(
    BuildContext context, List<BridgeLayerEntry> targets, double percent) {
  final ui = _uiOf(context);
  _mapLayers(context, targets, (entry) {
    final span = entry.info.span;
    final from = rationalSeconds(span.inPoint);
    final length = rationalSeconds(span.outPoint) - from;
    if (length <= 0) return null;
    final start = switch (entry.info.retime) {
      final BridgeScalar_Expression curve => sampleScalarWithContext(
          scalar: curve, time: span.inPoint, layer: entry.layer),
      final curve? => sampledScalar(curve, span.inPoint),
      null => from - rationalSeconds(span.startOffset),
    };
    final speed = averageSpeed(entry, ui.model.fps) < 0 ? -percent.abs() : percent.abs();
    BridgeKeyframe key(BridgeRational time, double value) => BridgeKeyframe(
        time: time, value: value, interpIn: const BridgeSideInterp.linear(),
        interpOut: const BridgeSideInterp.linear());
    return BridgeScalar.keyframed([
      key(span.inPoint, start),
      key(span.outPoint, start + length * speed / 100),
    ]);
  });
}

Future<void> askForSpeed(BuildContext context, List<BridgeLayerEntry> targets,
    List<RetimeClip> clips) async {
  if (targets.isEmpty && clips.isEmpty) return;
  final fps = _uiOf(context).model.fps;
  final percent = await showStretchDialogFrb(
    context: context,
    durationFrames: null,
    title: clips.isEmpty ? l10n.graphSpeed : l10n.clipSpeedTitle,
    speed: clips.isEmpty
        ? averageSpeed(targets.first, fps)
        : clipAverageSpeed(clips.first.clip, fps),
  );
  if (percent == null || !context.mounted) return;
  if (clips.isEmpty) {
    setLayersSpeed(context, targets, percent);
  } else {
    setClipsSpeed(context, clips, percent);
  }
}

Future<void> askToStretch(
    BuildContext context, List<BridgeLayerEntry> targets) async {
  if (targets.isEmpty) return;
  final first = targets.first.info;
  final percent = await showStretchDialogFrb(
    context: context,
    durationFrames: first.outFrame - first.inFrame,
  );
  if (percent == null || !context.mounted) return;
  _layerTiming(context, targets, BridgeLayerEdit.stretch(speedPercent: percent));
}

/// A length in seconds as whole frames of this composition, at least one.
int _framesOf(LumitUiState ui, double seconds) {
  final frames = (seconds * ui.model.fps).round();
  return frames < 1 ? 1 : frames;
}

/// Hold the frame at the playhead on every target for the length last asked for.
void freezeAtPlayhead(BuildContext context, List<BridgeLayerEntry> targets) {
  final ui = _uiOf(context);
  final frame = ui.playheadFrame.value;
  final hold = _framesOf(ui, ui.workspace.interface.retimeHoldSeconds);
  _layerTiming(context, targets, BridgeLayerEdit.freeze(frame: frame, holdFrames: hold));
}

void setSpeedAtPlayhead(
    BuildContext context, List<BridgeLayerEntry> targets, double percent) {
  final ui = _uiOf(context);
  final (fpsNum, fpsDen) = ui.model.fpsExact;
  final fps = ui.model.fps;
  _editLayerKeys(context, targets.where(ui.covers).toList(),
      (entry, keys) => envelopeWithSpeedAt(
          keys,
          rationalSeconds(ui.timeOn(entry.layer, compOfLayer(entry.layer))),
          percent,
          (seconds) => timeOfSubframe(seconds * fps, fpsNum, fpsDen)));
}

void rampLayers(BuildContext context, List<BridgeLayerEntry> targets,
    double percent, int frames, SpeedCurve curve) {
  final ui = _uiOf(context);
  final (fpsNum, fpsDen) = ui.model.fpsExact;
  final fps = ui.model.fps;
  final frame = ui.playheadFrame.value;
  _editLayerKeys(context, targets.where(ui.covers).toList(), (entry, keys) {
    double at(int frame) => rationalSeconds(
        ui.timeOn(entry.layer, compOfLayer(entry.layer), frame));
    final from = at(frame);
    final to = at(frame + frames);
    return rampEnvelope(
        keys, from, to > from ? to : from + frames / fps, percent, curve,
        (seconds) => timeOfSubframe(seconds * fps, fpsNum, fpsDen));
  });
}

typedef RetimeClip = ({LayerReference layer, BridgeClip clip});

bool canRetimeClip(BridgeClip clip) =>
    clip.solid == null && !clip.sourceIsAdjustment;

List<RetimeClip> soleClips(Iterable<BridgeLayerEntry> rows) => [
      for (final entry in rows)
        if (entry.info.clips case [final clip] when canRetimeClip(clip))
          (layer: entry.layer, clip: clip),
    ];

List<BridgeLayerEntry> soleRows(LumitUiState ui, List<RetimeClip> clips) => [
      for (final item in clips)
        if (ui.model.byId(item.layer.internallayerId) case final row?
            when row.info.clips.length == 1)
          row,
    ];

/// The clips picked in the Cut timeline that a Retime command reaches, the
/// pressed one first, or else the clips of the picked rows that hold one.
List<RetimeClip> retimeClips(LumitUiState ui, {Set<String>? selection}) {
  final picked = selection ?? ui.timelineClipIds.value;
  if (selection == null && picked.isEmpty && retimeTargets(ui).isEmpty) {
    return soleClips(ui.model.heldLayers.where((e) =>
        !e.info.switches.locked &&
        ui.selectedLayerIds.contains(e.layer.internallayerId)));
  }
  final focus = ui.cutClip.value?.clip.toString();
  final primary = picked.contains(focus) ? focus : null;
  final ids = {if (primary != null) primary, ...picked};
  final lead = primary == null ? null : ui.model.placement(primary)?.clip;
  final manual = ui.linkedForEdit && lead?.componentLink == null ? lead?.link : null;
  return [
    for (final id in ids)
      if (ui.model.placement(id) case final pick? when canRetimeClip(pick.clip))
        if (manual == null || id == primary || pick.clip.link != manual)
          (layer: pick.entry.layer, clip: pick.clip),
  ];
}

VoidCallback? speedGraphRow(BuildContext context, LumitUiState ui,
    {BridgeLayerEntry? on}) {
  bool isRow(BridgeLayerEntry entry, LayerReference? layer) =>
      entry.layer.internallayerId == layer?.internallayerId;
  final rows = on != null
      ? [on]
      : ([
          for (final entry in ui.model.heldLayers)
            if (ui.selectedLayerIds.contains(entry.layer.internallayerId)) entry,
        ]..sort((a, b) =>
          (isRow(a, ui.selectedLayer.value) ? 0 : 1) -
          (isRow(b, ui.selectedLayer.value) ? 0 : 1)));
  final picked = retimeClips(ui);
  if (on == null && picked.isNotEmpty) return _speedOfClip(context, ui, picked.first);
  for (final entry in rows) {
    final clips = [
      if (!entry.info.clips
          .any((c) => ui.timelineClipIds.value.contains('${c.id}')))
        for (final clip in entry.info.clips)
          if (canRetimeClip(clip)) (layer: entry.layer, clip: clip),
    ];
    final clip = picked.where((c) => isRow(entry, c.layer)).firstOrNull ??
        clips.where((c) => frameUnder(ui, c) != null).firstOrNull ??
        (clips.length == 1 ? clips.first : null);
    final show = clip != null
        ? _speedOfClip(context, ui, clip)
        : canRetime(entry) && !entry.info.switches.locked
            ? () => showLayerSpeed(context, entry)
            : null;
    if (show != null) return show;
  }
  return null;
}

VoidCallback? _speedOfClip(
    BuildContext context, LumitUiState ui, RetimeClip item) {
  final row = ui.model.byId(item.layer.internallayerId);
  return !item.clip.retimed && (row?.info.switches.locked ?? false)
      ? null
      : () => showClipSpeed(context, item);
}

void showClipSpeed(BuildContext context, RetimeClip item) {
  if (!item.clip.retimed) enableClipRetime(context, [item]);
  _uiOf(context)
    ..selectTimelineClip(item.layer, item.clip.id)
    ..requestRevealInGraph(retimePath(clipFoldPrefix(item.clip.id)),
        speed: true);
}

void showLayerSpeed(BuildContext context, BridgeLayerEntry entry) {
  final ui = _uiOf(context);
  final id = entry.layer.internallayerId;
  if (!ui.selectedLayerIds.contains(id)) ui.setSelection([entry.layer]);
  if (entry.info.retime == null) setRetime(context, [entry], true);
  ui.requestRevealInGraph(retimePath('$id'), speed: true);
}

VoidCallback? retimedRow(BuildContext context, BridgeLayerEntry entry) {
  if (entry.info.retime != null) return () => showLayerSpeed(context, entry);
  final clips = [
    for (final clip in entry.info.clips)
      if (clip.retimed) (layer: entry.layer, clip: clip),
  ];
  if (clips.isEmpty) return null;
  return () {
    final ui = _uiOf(context);
    showClipSpeed(
        context,
        clips.where((c) => frameUnder(ui, c) != null).firstOrNull ??
            clips.first);
  };
}

void toggleClipRetime(BuildContext context, List<RetimeClip> clips, bool on) {
  if (on) {
    enableClipRetime(context, clips);
  } else {
    resetClips(context, clips.where((item) => item.clip.retimed).toList());
  }
}

double? frameUnder(LumitUiState ui, RetimeClip c, [int? at]) {
  final own = ownFrameOf(c.layer, at ?? ui.playheadFrame.value);
  final frame = own.floorNear;
  return frame >= c.clip.startFrame && frame < c.clip.endFrame ? own : null;
}

/// The speed [clip] plays at across its whole length, in per cent.
double clipAverageSpeed(BridgeClip clip, double fps) {
  if (!clip.retimed) return 100;
  final keys = keysOf(clip.displayedRetime);
  final length = (clip.endFrame - clip.startFrame).toDouble();
  if (keys.isEmpty || length <= 0 || fps <= 0) return 100;
  return (evaluateKeys(keys, length / fps) - evaluateKeys(keys, 0)) /
      (length / fps) *
      100;
}

void _editCurves(BuildContext context, List<RetimeClip> clips,
    BridgeScalar? Function(RetimeClip) update) {
  final curves = [
    for (final item in clips)
      if (update(item) case final curve?)
        BridgeClipCurve(clip: item.clip.id, value: curve),
  ];
  if (curves.isNotEmpty) {
    applyClipCurves(context, curves);
  }
}

void applyClipCurves(BuildContext context, List<BridgeClipCurve> curves) =>
    _uiOf(context).writeClipCurves(curves);

void setClipsSpeed(BuildContext context, List<RetimeClip> clips, double percent,
    {bool reset = false}) {
  final ui = _uiOf(context);
  final ids = [for (final item in clips) item.clip.id];
  if (ids.isEmpty) return;
  ui.commitClipEdit(BridgeSelectionEdit.speed(
      clips: ids,
      linked: ui.carryTiming(ids),
      percent: percent.abs(),
      keepDirection: !reset));
}

void setClipsSpeedAtPlayhead(
    BuildContext context, List<RetimeClip> clips, double percent) {
  final ui = _uiOf(context);
  final fps = ui.model.fps;
  if (fps <= 0) return;
  final (fpsNum, fpsDen) = ui.model.fpsExact;
  _editCurves(context, clips, (item) {
    final clip = item.clip;
    final at = frameUnder(ui, item);
    if (at == null) return null;
    final keys = keysOf(clip.displayedRetime);
    if (keys.isEmpty) return null;
    return BridgeScalar.keyframed(envelopeWithSpeedAt(
        keys, (at - clip.startFrame) / fps, percent,
        (seconds) => timeOfSubframe(seconds * fps, fpsNum, fpsDen)));
  });
}

void stretchClipsToLength(BuildContext context, List<RetimeClip> clips, int frames) {
  final ui = _uiOf(context);
  if (clips.isEmpty || frames < 1) return;
  final ids = [for (final item in clips) item.clip.id];
  ui.commitClipEdit(BridgeSelectionEdit.stretch(
    clips: ids,
    frames: frames,
    fromStart: false,
    ripple: ui.workspace.interface.cutAutoRipple,
    linked: ui.carryTiming(ids),
  ));
}

Future<void> askToStretchClips(
    BuildContext context, List<RetimeClip> clips) async {
  if (clips.isEmpty) return;
  final clip = clips.first.clip;
  final length = (clip.endFrame - clip.startFrame).toInt();
  final percent =
      await showStretchDialogFrb(context: context, durationFrames: length);
  if (percent == null || !context.mounted) return;
  stretchClipsToLength(
      context, clips, math.max(1, (length * 100 / percent).round()));
}

void reverseClips(BuildContext context, List<RetimeClip> clips) {
  final model = _uiOf(context).model;
  final (fpsNum, fpsDen) = model.fpsExact;
  final fps = model.fps;
  _editCurves(context, clips, (item) {
    final clip = item.clip;
    final keys = keysOf(clip.displayedRetime);
    if (keys.isEmpty) return null;
    final heard = model.byId(item.layer.internallayerId)?.info.kind ==
        BridgeLayerKind.audio;
    return BridgeScalar.keyframed(reversedKeys(
        keys, (seconds) => timeOfSubframe(seconds * fps, fpsNum, fpsDen),
        endsSum: (clip.endFrame - clip.startFrame - (heard ? 0 : 1)) / fps));
  });
}

void resetClips(BuildContext context, List<RetimeClip> clips) =>
    setClipsSpeed(context, clips, 100, reset: true);

void enableClipRetime(BuildContext context, List<RetimeClip> clips) =>
    _editCurves(context, clips, (item) =>
        canRetimeClip(item.clip) && !item.clip.retimed
            ? item.clip.displayedRetime
            : null);

void rampClips(BuildContext context, List<RetimeClip> clips, double percent,
    int frames, SpeedCurve curve) {
  final ui = _uiOf(context);
  final (fpsNum, fpsDen) = ui.model.fpsExact;
  final fps = ui.model.fps;
  _editCurves(context, clips, (item) {
    final clip = item.clip;
    final at = frameUnder(ui, item);
    if (at == null) return null;
    double into(num frame) => (frame - clip.startFrame.toInt()) / fps;
    final from = into(at);
    final to = into(ownFrameOf(item.layer, ui.playheadFrame.value + frames));
    return BridgeScalar.keyframed(rampEnvelope(
        keysOf(clip.displayedRetime),
        from, to > from ? to : from + frames / fps, percent, curve,
        (seconds) => timeOfSubframe(seconds * fps, fpsNum, fpsDen)));
  });
}

/// Hold the frame the first clip the playhead is inside shows, for the length
/// last asked for. Its linked clips are cut with it unless Settings keeps them
/// playing. One undo step, whatever else moves.
void freezeClips(BuildContext context, List<RetimeClip> clips) {
  final ui = _uiOf(context);
  final comp = ui.selectedComp;
  final at = ui.playheadFrame.value;
  if (comp == null) return;
  for (final target in clips) {
    if (frameUnder(ui, target) == null) continue;
    final clip = target.clip;
    final settings = ui.workspace.interface;
    var result = BridgeCutResult.nothing;
    try {
      asOneUndoStep(
          Provider.of<LumitState>(context, listen: false).project,
          () => result = comp.cutFreeze(
                clip: clip.id,
                atFrame: at,
                holdFrames: _framesOf(ui, settings.cutFreezeSeconds),
                linked: ui.linkedForEdit && !settings.cutFreezeKeepsSound,
              ),
          name: 'Freeze frame');
    } catch (_) {
      return;
    }
    Provider.of<LumitState>(context, listen: false).notifyDocumentChanged();
    ui.model.refresh();
    ui.reportCut(result);
    return;
  }
}

/// Freeze frame…: ask how long, then hold it, and remember the answer, a
/// layer's and a clip's each its own.
Future<void> askToFreeze(BuildContext context, List<BridgeLayerEntry> targets,
    List<RetimeClip> clips, Offset position) {
  final workspace = _uiOf(context).workspace;
  final settings = workspace.interface;
  return showHoldPopover(
    context: context,
    position: position,
    seconds:
        clips.isEmpty ? settings.retimeHoldSeconds : settings.cutFreezeSeconds,
    onHold: (seconds) {
      if (clips.isEmpty) {
        settings.retimeHoldSeconds = seconds;
      } else {
        settings.cutFreezeSeconds = seconds;
      }
      workspace.settingsChanged();
      if (!context.mounted) return;
      if (clips.isEmpty) {
        freezeAtPlayhead(context, targets);
      } else {
        freezeClips(context, clips);
      }
    },
  );
}

Future<void> askToRamp(BuildContext context, List<BridgeLayerEntry> targets,
    List<RetimeClip> clips, Offset position) {
  final ui = _uiOf(context);
  return showRampPopover(
    context: context,
    position: position,
    fps: ui.model.fps,
    settings: ui.workspace.interface,
    onRamp: (percent, frames, curve) {
      ui.workspace.settingsChanged();
      if (!context.mounted) return;
      if (clips.isNotEmpty) {
        rampClips(context, clips, percent, frames, curve);
      } else {
        rampLayers(context, targets, percent, frames, curve);
      }
    },
  );
}

/// Hold here: the picked clips where there are any, else the selected layers.
void holdHere(BuildContext context, LumitUiState ui) {
  final clips = retimeClips(ui);
  if (clips.isNotEmpty) {
    freezeClips(context, clips);
    return;
  }
  final targets = [
    for (final entry in retimeTargets(ui))
      if (canFreezeAt(entry, ui.frameOn(entry.layer))) entry,
  ];
  if (targets.isNotEmpty) freezeAtPlayhead(context, targets);
}

/// Play every target backwards where it stands, giving it a Retime first where
/// it has none. Doing it twice puts it back.
void reverseLayers(BuildContext context, List<BridgeLayerEntry> targets) {
  final model = _uiOf(context).model;
  final (fpsNum, fpsDen) = model.fpsExact;
  final fps = model.fps;
  _editLayerKeys(context, targets, (entry, keys) => reversedKeys(keys,
      (seconds) => timeOfSubframe(seconds * fps, fpsNum, fpsDen),
      endsSum: (entry.info.inFrame +
              entry.info.outFrame -
              (entry.info.kind == BridgeLayerKind.audio ? 0 : 1)) /
          fps));
}

/// Reverse as a menu row on the selection, greyed when nothing picked can be
/// retimed. The layer menu and the Layer menu both use it.
VoidCallback? reverseRow(BuildContext context, LumitUiState ui) {
  final targets = retimeTargets(ui);
  if (targets.isNotEmpty) return () => reverseLayers(context, targets);
  final clips = retimeClips(ui);
  return clips.isEmpty ? null : () => reverseClips(context, clips);
}

VoidCallback? speedRow(BuildContext context, LumitUiState ui) {
  final targets = retimeTargets(ui);
  final clips = targets.isEmpty ? retimeClips(ui) : const <RetimeClip>[];
  return targets.isEmpty && clips.isEmpty
      ? null
      : () => askForSpeed(context, targets, clips);
}

/// One straight run at 100% again, keeping the Retime.
void resetSpeed(BuildContext context, List<BridgeLayerEntry> targets) {
  final fps = _uiOf(context).model.fps;
  _editLayerKeys(
      context, targets, (entry, keys) => resetKeys(entry, null, keys, fps));
}

List<BridgeKeyframe> resetKeys(BridgeLayerEntry entry, BridgeClip? clip,
    List<BridgeKeyframe> keys, double fps) {
  final span = entry.info.span;
  final start = clip == null ? span.inPoint : clipProgrammeStart(entry, clip);
  if (keys.length < 2 ||
      keys.first.value <= keys.last.value ||
      rationalSeconds(keys.first.time) > rationalSeconds(start) - 1e-6) {
    return resetEnvelope(keys);
  }
  final end =
      clip == null ? span.outPoint : addCurveTime(start, clip.placeDuration);
  final heard = entry.info.kind == BridgeLayerKind.audio;
  final from =
      evaluateKeys(keys, rationalSeconds(end) - (heard ? 0 : 1 / fps));
  return resetEnvelope([
    keyframeAmong(keys, start, from),
    keyframeAmong(keys, end, from + 1),
  ]);
}

void setInterpolation(BuildContext context, List<BridgeLayerEntry> targets,
    BridgeRetimeInterp interpolation) =>
    _layerTiming(context, targets, BridgeLayerEdit.interpolation(value: interpolation));

String interpLabel(BridgeRetimeInterp interp) => switch (interp) {
      BridgeRetimeInterp.nearest => l10n.interpNearest,
      BridgeRetimeInterp.blend => l10n.interpBlend,
      BridgeRetimeInterp.flow => l10n.flowSection,
    };

/// Whether a playhead at [frame] stands strictly inside [entry], which is where
/// a freeze has something to split.
bool canFreezeAt(BridgeLayerEntry entry, int frame) =>
    frame > entry.info.inFrame && frame < entry.info.outFrame;

Widget _blendRow(BuildContext context, List<BridgeLayerEntry> targets,
        VoidCallback close) =>
    SubmenuRow(
      closeParent: close,
      submenu: (dismiss) {
        final now = targets.first.layer.getInterpolation();
        return FloatSurface(
          width: 150,
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              for (final interp in BridgeRetimeInterp.values)
                commandRow(
                    interpLabel(interp),
                    () => setInterpolation(context, targets, interp),
                    dismiss,
                    ticked: interp == now),
            ],
          ),
        );
      },
      child: Text(l10n.sourceInBetweenFrames),
    );

void showRetimeMenu(BuildContext context, LumitUiState ui,
    List<BridgeLayerEntry> targets, Offset position,
    {List<Widget> Function(VoidCallback close)? more}) {
  if (targets.isEmpty) return;
  final retimed = targets.first.info.retime != null;
  Widget row(void Function(Object?) close, String label, VoidCallback? run,
          {String? action, String? keyName}) =>
      MenuRow(
        key: keyName == null ? null : ValueKey<String>(keyName),
        enabled: run != null,
        onPressed: () {
          close(null);
          run?.call();
        },
        child: MenuLabel(label, action: action, enabled: run != null),
      );
  showMenuAt<Object>(
    context: context,
    position: position,
    width: 228,
    rows: (close) => [
      row(close, l10n.menuClipSpeed,
          () => askForSpeed(context, targets, const []),
          keyName: 'retime-menu-speed'),
      row(close, l10n.menuStretch, () => askToStretch(context, targets),
          keyName: 'retime-menu-stretch'),
      row(
          close,
          l10n.cutFreezeFrame,
          targets.any((e) => canFreezeAt(e, ui.frameOn(e.layer)))
              ? () => askToFreeze(context, targets, const [], position)
              : null,
          keyName: 'retime-menu-freeze'),
      row(
          close,
          l10n.retimeRamp,
          targets.any((e) => ui.covers(e))
              ? () => askToRamp(context, targets, const [], position)
              : null,
          action: 'layer.retime.ramp',
          keyName: 'retime-menu-ramp'),
      row(close, l10n.easingReverse, () => reverseLayers(context, targets),
          keyName: 'retime-menu-reverse'),
      row(close, l10n.clipResetSpeed,
          retimed ? () => resetSpeed(context, targets) : null,
          keyName: 'retime-menu-reset'),
      if (picksFrames(targets.first.info)) ...[
        const MenuDivider(),
        _blendRow(context, targets, () => close(null)),
      ],
      const MenuDivider(),
      row(close, retimed ? l10n.menuDisableRetime : l10n.menuEnableRetime,
          () => setRetime(context, targets, !retimed),
          action: 'layer.retime.enable', keyName: 'retime-menu-toggle'),
      if (targets.length == 1 && canRetime(targets.single))
        reactionsSubmenu(
          context,
          targets.single.layer,
          l10n.reactionMenu,
          () => close(null),
          effect: retimeSubject(),
          params: const [retimeSpeed],
          changed: () {},
        ),
      if (more != null) ...[
        const MenuDivider(),
        ...more(() => close(null)),
      ],
    ],
  );
}

/// A clip's own menu, the same commands in the same order as a layer's.
void showClipRetimeMenu(BuildContext context, LumitUiState ui,
    List<RetimeClip> clips, Offset position,
    {List<Widget> Function(VoidCallback close)? more}) {
  final inside = clips.any((c) => frameUnder(ui, c) != null);
  final rows = soleRows(ui, clips);
  final retimed = clips.any((c) => c.clip.retimed);
  Widget row(void Function(Object?) close, String key, String label,
          VoidCallback? run, {String? action}) =>
      MenuRow(
        key: ValueKey<String>(key),
        enabled: run != null,
        onPressed: () {
          close(null);
          run?.call();
        },
        child: MenuLabel(label, action: action, enabled: run != null),
      );
  showMenuAt<Object>(
    context: context,
    position: position,
    width: 228,
    rows: (close) => [
      row(close, 'retime-clip-menu-speed', l10n.menuClipSpeed,
          () => askForSpeed(context, const [], clips)),
      row(close, 'retime-clip-menu-stretch', l10n.menuStretch,
          () => askToStretchClips(context, clips)),
      row(
          close,
          'retime-clip-menu-freeze',
          l10n.cutFreezeFrame,
          inside
              ? () => askToFreeze(context, const [], clips, position)
              : null),
      row(close, 'retime-clip-menu-ramp', l10n.retimeRamp,
          inside ? () => askToRamp(context, const [], clips, position) : null,
          action: 'layer.retime.ramp'),
      row(close, 'retime-clip-menu-reverse', l10n.easingReverse,
          () => reverseClips(context, clips)),
      row(close, 'retime-clip-menu-reset', l10n.clipResetSpeed,
          retimed ? () => resetClips(context, clips) : null),
      if (clips.any((c) => !c.clip.retimed))
        row(close, 'retime-clip-menu-enable', l10n.menuEnableRetime,
            () => enableClipRetime(context, clips)),
      if (clips.length == 1 && canRetimeClip(clips.single.clip))
        reactionsSubmenu(
          context,
          clips.single.layer.forGraph(clips.single.clip.id),
          l10n.reactionMenu,
          () => close(null),
          effect: retimeSubject(),
          params: const [retimeSpeed],
          changed: () {},
        ),
      if (rows.isNotEmpty && picksFrames(rows.first.info)) ...[
        const MenuDivider(),
        _blendRow(context, rows, () => close(null)),
      ],
      if (more != null) ...[const MenuDivider(), ...more(() => close(null))],
    ],
  );
}

/// What the Retime row of [layer] works on: the selection when the layer is in
/// it, else the layer alone.
List<BridgeLayerEntry> retimeTargetsOf(LumitUiState ui, LayerReference layer) {
  final id = layer.internallayerId;
  final picked = retimeTargets(ui);
  return picked.any((e) => e.layer.internallayerId == id)
      ? picked
      : [
          for (final entry in ui.model.layers)
            if (entry.layer.internallayerId == id && canRetime(entry) &&
                !entry.info.switches.locked) entry,
        ];
}

void showRetimeMenuFor(
    BuildContext context, LayerReference layer, Offset position,
    {List<Widget> Function(VoidCallback close)? more}) {
  final ui = _uiOf(context);
  showRetimeMenu(context, ui, retimeTargetsOf(ui, layer), position, more: more);
}
