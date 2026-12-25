// The Composition settings dialog, and its twin the New composition dialog.
//
// One body serves both, because they ask the same questions and differ only in
// what happens when you press the button at the bottom. Reached from the menu
// bar's Composition ▸ Composition settings…, from the Project panel's context
// menu on a comp, and from the Project panel's New composition button
// (including when footage is dropped on it, which prefills the fields from the
// media — docs/07 §3.1).
//
// **The shape is the approved drawing's**, and it is the *same* popup the
// export dialog is built from: a kicker title strip, label-left rows in a
// 110px column with 12 after it, kicker-titled sections separated by a rule,
// and a footer carrying Cancel and the single filled action.
// `dialog_frame.dart` holds the pieces; this file holds the questions.
//
// **The frame rate is one number, and the duration is a length of time.** Both
// are deliberate:
//
// * The rate reads as `600` or `23.976`, not as a numerator over a denominator.
//   The exact pair still crosses the bridge — 23.976 is 24000/1001 and a float
//   round trip would not give that back (docs/14 §2) — but the pair is worked out
//   here from the number typed, and the awkward rates are one click away in the
//   Presets list, so nobody has to know that 1001 exists.
// * The duration reads and edits as `HH:MM:SS:FF` timecode — the same clock
//   face the Viewer shows — but what is *written* is still a length in seconds,
//   converted at the rate typed above it. Seconds in the document is what fixes
//   the old "changing the rate retimes the comp" bug: a frame count means
//   nothing without the rate it was counted at, so storing yesterday's count
//   back at a new rate changed how long the comp really was while every layer
//   kept its own seconds — which looked exactly like the layers speeding up or
//   slowing down.

import 'dart:math' as math;
import 'dart:async';
import 'dart:typed_data';

import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/main.dart';
import 'package:provider/provider.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/cut.dart' show BridgeCutResult;
import 'package:lumit_flutter/src/rust/api/cut/selection.dart' show BridgeSelectionEdit;
import 'package:lumit_flutter/src/rust/api/streams.dart'
    show BridgeStreamsArrival;
import 'package:lumit_flutter/src/rust/lib.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/footage.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/place.dart';
import 'package:lumit_flutter/src/rust/api/project.dart';
import 'package:lumit_flutter/src/rust/api/project_item.dart';

import '../icons/icons.dart';
import '../l10n/strings.dart';
import '../panels/layer_fold_frb.dart' show asOneUndoStep;
import '../state/staged_edit.dart';
import '../state/timecode.dart';
import '../theme/theme.dart';
import '../widgets/colour_picker.dart';
import '../widgets/controls.dart';
import 'dialog_frame.dart';
import 'model_settings_dialog.dart';

/// The frame the drawing gives this dialog, and its row — a 110px label column
/// with 12 after it, in rows of 30. Not the Export dialog's: each drawing
/// measures its own.
const double compDialogWidth = 520;
const double compLabelColumn = 110;
const double compRowGap = 12;
const double compRowHeight = 30;

const double compSizeWell = 80;
const double compDurationWell = 120;
const double compSamplesWell = 60;
const double compRateList = 90;

const Size compSwatch = Size(20, 16);
const double compShutterGap = 24;

/// The frame rates worth one click. The `1001` denominators are the NTSC family,
/// which is the whole reason the rate crosses the bridge as a pair.
const List<(String, int, int)> compRatePresets = [
  ('23.976', 24000, 1001),
  ('24', 24, 1),
  ('25', 25, 1),
  ('29.97', 30000, 1001),
  ('30', 30, 1),
  ('50', 50, 1),
  ('59.94', 60000, 1001),
  ('60', 60, 1),
  ('120', 120, 1),
];

/// The whole frames the drawing's Preset list offers: a name, a size and a
/// rate. The names are proper nouns of the trade and are not translated; the
/// row reads "HD 1080p · 25" through one arb pattern.
const List<(String, int, int, int, int)> compPresets = [
  ('HD 1080p', 1920, 1080, 25, 1),
  ('HD 1080p', 1920, 1080, 30, 1),
  ('HD 1080p', 1920, 1080, 60, 1),
  ('HD 720p', 1280, 720, 25, 1),
  ('UHD 4K', 3840, 2160, 25, 1),
  ('Cinema 2K', 2048, 1080, 24, 1),
  ('Vertical 1080', 1080, 1920, 30, 1),
];

/// Duplicate [comp], the Project panel's and the Composition menu's one road.
/// A comp with others nested in it asks once whether the copy shares them or
/// gets its own. Returns the copy, or null when cancelled or refused.
Future<CompositionReference?> duplicateCompositionFrb(
    BuildContext context, CompositionReference comp) async {
  var separate = false;
  try {
    if (comp.hasNestedComps()) {
      final pick = await askLumitChoice<bool>(
        context: context,
        title: l10n.duplicateNestedTitle,
        answers: [
          (l10n.duplicateNestedSeparate, true),
          (l10n.duplicateNestedShare, false),
        ],
        stacked: true,
      );
      if (pick == null) return null;
      separate = pick;
    }
    return comp.duplicate(separate: separate);
  } catch (_) {
    return null;
  }
}

Future<bool> showCompSettingsFrb({
  required BuildContext context,
  required CompositionReference comp,
}) async {
  final project = Provider.of<LumitState>(context, listen: false).project;
  final graph = comp.isNodeGraph();
  final was = graph ? null : comp.lightingLikeAfterEffects();
  final wasDisplay = graph ? null : comp.blendsInDisplay();
  BridgeRational? start;
  void write(
      BridgeCompSettings settings, bool? likeAfterEffects, bool? display, bool scaleContents) {
    if (likeAfterEffects != was) {
      comp.setLightingLikeAfterEffects(on_: likeAfterEffects ?? false);
    }
    if (display != wasDisplay) {
      comp.setBlendsInDisplay(on_: display ?? false);
    }
    comp.setSettings(settings: settings, scaleContents: scaleContents);
  }

  final automaticDuration = comp.durationInfo().$1;
  final applied = await showLumitModal<bool>(
    context: context,
    id: 'comp-settings',
    builder: (close) => _CompSettingsBody(
      title: l10n.compositionSettings,
      confirm: l10n.save,
      initial: comp.getSettings(),
      lightsLikeAfterEffects: was,
      blendsInDisplay: wasDisplay,
      initialStart: comp.getStartTimecode(),
      onStart: (s) => start = s,
      project: project,
      automatic: automaticDuration,
      onLive: write,
      onConfirm: (settings, likeAfterEffects, display, _, automatic, scaleContents) {
        // **The playhead keeps its moment, not its number.** A frame count
        // means nothing without the rate it was counted at, so the time under
        // the playhead is read *before* the rate is written and the nearest
        // frame of the new grid asked for after — the engine does both
        // conversions, exactly, because 29.97's boundaries do not survive a
        // float. Markers and the work area need none of this: both are stored
        // as rational time already, so they keep their moments untouched.
        //
        // Only when this comp is the one being looked at: there is one
        // playhead, and changing a background comp's rate must not move it.
        final ui = Provider.of<LumitUiState>(context, listen: false);
        final mine = ui.selectedComp?.internalid == comp.internalid;
        final at =
            mine ? comp.timeOfFrame(frame: ui.playheadFrame.value) : null;
        asOneUndoStep(project, () {
          if (automaticDuration != automatic) {
            comp.setAutomaticDuration(automatic: automatic);
          }
          write(settings, likeAfterEffects, display, scaleContents);
          if (start case final s?) comp.setStartTimecode(start: s);
        });
        if (at != null) {
          ui.playheadFrame.value = comp
              .nearestFrameAtTime(time: at)
              .clamp(0, math.max(0, comp.durationFrames() - 1));
        }
        close(true);
      },
      onCancel: () => close(false),
    ),
  );
  return applied ?? false;
}

Map<String, dynamic> compSettingsJson(BridgeCompSettings s) => {
      'width': s.width,
      'height': s.height,
      'fps': [s.fpsNum, s.fpsDen],
      'duration': [s.duration.num, s.duration.den],
      'background': [...s.background],
      'shutter_angle': s.shutterAngle,
      'samples': [s.motionBlurSamples, s.motionBlurLimit],
    };

BridgeCompSettings? compSettingsFromJson(Object? j) {
  try {
    if (j is! Map) return null;
    final fps = (j['fps'] as List).cast<num>();
    final duration = (j['duration'] as List).cast<num>();
    final background = (j['background'] as List).cast<num>();
    final samples = (j['samples'] as List).cast<num>();
    final s = BridgeCompSettings(
      name: '',
      width: (j['width'] as num).toInt().clamp(16, 16384),
      height: (j['height'] as num).toInt().clamp(16, 16384),
      fpsNum: fps[0].toInt(),
      fpsDen: fps[1].toInt(),
      duration: BridgeRational(
          num: duration[0].toInt(), den: duration[1].toInt()),
      background: F32Array4(Float32List.fromList(
          [for (final c in background) c.toDouble()])),
      shutterAngle: (j['shutter_angle'] as num).toDouble().clamp(0.0, 720.0),
      motionBlurSamples: samples[0].toInt().clamp(1, 256),
      motionBlurLimit: samples[1].toInt().clamp(1, 256),
    );
    final valid = s.fpsNum > 0 &&
        s.fpsDen > 0 &&
        s.duration.num > 0 &&
        s.duration.den > 0 &&
        background.length == 4;
    return valid ? s : null;
  } catch (_) {
    return null;
  }
}

/// Make a comp, asking first. Returns the new comp, or null when cancelled.
///
/// `footage` is what was dropped on the New composition button: the fields open
/// on the media's own size, rate and length, and every item lands in the finished
/// comp as a layer. An empty list is the plain New composition command.
Future<CompositionReference?> showNewCompositionFrb({
  required BuildContext context,
  required ProjectReference project,
  List<FootageReference> footage = const [],

  ValueChanged<bool>? onStartInCut,
  BridgeStreamsArrival? arrival,

  bool endToEnd = false,

  /// Make a **node graph** rather than a layer stack
  /// (docs/impl/node-graph-comp.md §4.4). The same dialogue, the same fields:
  /// a node graph is sized and timed like any comp, and only the door it goes
  /// through differs, because a comp is born one or the other.
  bool nodeGraph = false,
  bool startInCut = false,
  BridgeCompSettings? remembered,
}) async {
  // Probed before the dialog opens rather than inside it: `mediaInfo` reads the
  // container with FFmpeg, and a dialog that popped up and then rearranged itself
  // is worse than one that appears already right.
  var initial = remembered ?? BridgeCompSettings.defaults();
  var timed = false;
  for (final item in footage) {
    final info = await item.mediaInfo();
    if (info == null) continue;
    final lasts = _lasts(info);
    initial = BridgeCompSettings(
      name: initial.name,
      // Audio-only media has no picture to size a comp by, so it keeps whatever
      // the previous item (or the default) said.
      width: info.width > 0 ? info.width : initial.width,
      height: info.height > 0 ? info.height : initial.height,
      fpsNum: info.fpsNum > 0 ? info.fpsNum : initial.fpsNum,
      fpsDen: info.fpsNum > 0 ? info.fpsDen : initial.fpsDen,
      // The longest item wins: a comp shorter than something dropped into it
      // would clip the very thing that was asked for. The default only stands
      // when no item has a length of its own.
      duration: !lasts
          ? initial.duration
          : timed
              ? _longer(initial.duration, info.duration)
              : info.duration,
      background: initial.background,
      shutterAngle: initial.shutterAngle,
      motionBlurSamples: initial.motionBlurSamples,
      motionBlurLimit: initial.motionBlurLimit,
    );
    timed = timed || lasts;
  }
  if (!context.mounted) return null;

  final name = nodeGraph ? project.nextNodeGraphName() : project.nextCompName();
  var placed = const <LayerReference>[];
  BridgeRational? start;
  final made = await showLumitModal<CompositionReference>(
    context: context,
    id: 'new-comp',
    builder: (close) => _CompSettingsBody(
      title: nodeGraph ? l10n.newNodeGraph : l10n.newComposition,
      startInCut: nodeGraph ? null : startInCut,
      confirm: l10n.create,
      initial: BridgeCompSettings(
        name: name,
        width: initial.width,
        height: initial.height,
        fpsNum: initial.fpsNum,
        fpsDen: initial.fpsDen,
        duration: initial.duration,
        background: initial.background,
        shutterAngle: initial.shutterAngle,
        motionBlurSamples: initial.motionBlurSamples,
        motionBlurLimit: initial.motionBlurLimit,
      ),
      initialStart: const BridgeRational(num: 0, den: 1),
      onStart: (s) => start = s,
      lightsLikeAfterEffects: nodeGraph ? null : false,
      blendsInDisplay: nodeGraph ? null : false,
      onConfirm: (settings, likeAfterEffects, display, withTracks, automatic, _) {
        late CompositionReference comp;
        asOneUndoStep(project, () {
          comp = withTracks
              ? project.newTimeline(name: settings.name, settings: settings)
              : nodeGraph
              ? project.newNodeGraph(name: settings.name, settings: settings)
              : project.newComposition(
                  name: settings.name, settings: settings);
          if (withTracks != automatic) {
            comp.setAutomaticDuration(automatic: automatic);
            if (!automatic) comp.setSettings(settings: settings);
          }
          if (likeAfterEffects ?? false) {
            comp.setLightingLikeAfterEffects(on_: true);
          }
          if (display ?? false) comp.setBlendsInDisplay(on_: true);
          if (start case final s? when s.num != 0) {
            comp.setStartTimecode(start: s);
          }
          final layers = <ItemReference>[];
          final clips = <FootageReference>[];
          for (final item in footage) {
            if (withTracks && !item.isModel()) {
              clips.add(item);
            } else {
              layers.add(ItemReference.footage(item));
            }
          }
          if (clips.isNotEmpty) {
            final edit = comp.editSelection(action: BridgeSelectionEdit.place(
              footage: clips,
              target: comp.getLayers().first,
              atFrame: 0,
              across: false,
              soundOnly: false,
              linked: true,
              arrival: arrival ?? BridgeStreamsArrival.first,
            ));
            if (edit.result != BridgeCutResult.done && context.mounted) {
              context.read<LumitUiState>().reportCut(edit.result);
            }
          }
          if (layers.isEmpty) return;
          placed = comp.placeItems(
            items: layers,
            placement: BridgeLayerPlacement(
              arrival: arrival,
              endToEnd: endToEnd,
              lightNames: modelLightNames(),
            ),
          );
        });
        onStartInCut?.call(withTracks);
        close(comp);
      },
      onCancel: () => close(null),
    ),
  );
  // A 3D model asks how it sits as it lands, as on a comp's Timeline. Not
  // waited for, so the new comp is shown behind it.
  if (made != null && context.mounted) {
    unawaited(showDroppedModelSettingsFrb(context, placed));
  }
  return made;
}

/// The longer of two exact durations, compared by cross-multiplication so no
/// float ever decides which of two lengths is bigger.
BridgeRational _longer(BridgeRational a, BridgeRational b) =>
    a.num.toInt() * b.den.toInt() >= b.num.toInt() * a.den.toInt() ? a : b;

/// Whether the media lasts longer than a still, by the engine's own test: more
/// than a frame and a half, or more than nothing when it has no rate.
bool _lasts(BridgeMediaInfo info) {
  final d = info.duration;
  if (info.fpsNum == 0) return d.num.toInt() > 0;
  return 2 * d.num.toInt() * info.fpsNum > 3 * d.den.toInt() * info.fpsDen;
}

class _CompSettingsBody extends StatefulWidget {
  final String title;
  final String confirm;
  final BridgeCompSettings initial;
  final bool? startInCut;
  final bool? automatic;
  final void Function(BridgeCompSettings, bool?, bool?, bool, bool, bool) onConfirm;
  final VoidCallback onCancel;

  /// The comp's Start timecode, and where the one typed goes before
  /// [onConfirm]. Null hides the row, for a comp not made yet.
  final BridgeRational? initialStart;
  final void Function(BridgeRational)? onStart;

  final bool? lightsLikeAfterEffects;

  /// Whether the comp's layers mix in display colours. Null hides the row,
  /// for a node graph.
  final bool? blendsInDisplay;

  final ProjectReference? project;
  final void Function(BridgeCompSettings, bool?, bool?, bool)? onLive;

  const _CompSettingsBody({
    required this.title,
    required this.confirm,
    required this.initial,
    required this.onConfirm,
    required this.onCancel,
    this.startInCut,
    this.automatic,
    this.lightsLikeAfterEffects,
    this.blendsInDisplay,
    this.initialStart,
    this.onStart,
    this.project,
    this.onLive,
  });

  @override
  State<_CompSettingsBody> createState() => _CompSettingsBodyState();
}

class _CompSettingsBodyState extends State<_CompSettingsBody> {
  late final TextEditingController _name;
  late final TextEditingController _fps;
  late final TextEditingController _duration;
  late final TextEditingController _start;
  bool _scaleContents = true;
  late int _width;
  late int _height;
  late List<double> _background;
  late double _shutterAngle;
  late int _samples;
  late int _limit;
  late bool? _likeAfterEffects = widget.lightsLikeAfterEffects;
  late bool? _display = widget.blendsInDisplay;
  bool? _durationChoice;
  bool get _automatic => _durationChoice ?? widget.automatic ?? _startInCut ?? false;
  late bool? _startInCut = widget.startInCut;

  /// Keep the shape when one side is edited. On by default, because resizing a
  /// comp to a shape it was never meant to be is nearly always a slip.
  bool _locked = true;

  @override
  void initState() {
    super.initState();
    final s = widget.initial;
    _name = TextEditingController(text: s.name);
    _fps = TextEditingController(text: formatRate(s.fpsNum, s.fpsDen))
      // The list beside the field names whatever the field says, so it has to
      // follow every keystroke — not wait for the field to be submitted, which
      // would leave it naming the rate before last.
      ..addListener(_rateEdited);
    _shown = _timesAt((s.fpsNum, s.fpsDen));
    _duration = TextEditingController(text: _shown.duration);
    _start = TextEditingController(text: _shown.start);
    _width = s.width;
    _height = s.height;
    _background = List<double>.from(s.background);
    _shutterAngle = s.shutterAngle;
    _samples = s.motionBlurSamples;
    _limit = s.motionBlurLimit;
  }

  late ({String duration, String start}) _shown;

  ({String duration, String start}) _timesAt((int, int) rate) => (
        duration:
            timecodeOfDuration(widget.initial.duration, rate.$1, rate.$2),
        start: timecodeOfDuration(
            widget.initialStart ?? const BridgeRational(num: 0, den: 1),
            rate.$1,
            rate.$2),
      );

  (int, int) get _rate {
    final was = (widget.initial.fpsNum, widget.initial.fpsDen);
    return _fps.text == formatRate(was.$1, was.$2)
        ? was
        : parseRate(_fps.text) ?? was;
  }

  bool _keeps(String text, String shown) =>
      widget.onLive != null &&
      text == shown &&
      _rate == (widget.initial.fpsNum, widget.initial.fpsDen);

  void _rateEdited() {
    final now = _timesAt(_rate);
    if (_duration.text == _shown.duration) _duration.text = now.duration;
    if (_start.text == _shown.start) _start.text = now.start;
    _shown = now;
    setState(() {});
  }

  final StagedEdit _staged = StagedEdit();

  @override
  void setState(VoidCallback fn) {
    super.setState(fn);
    final live = widget.onLive;
    if (live == null) return;
    final settings = _settings();
    _staged.tick(
        widget.project, () => live(settings, _likeAfterEffects, _display, _scaleContents));
  }

  @override
  void dispose() {
    _staged.cancel();
    _name.dispose();
    _fps.dispose();
    _duration.dispose();
    _start.dispose();
    super.dispose();
  }

  String? get _presetLabel {
    final rate = parseRate(_fps.text);
    if (rate == null) return null;
    return compRatePresets
        .where((p) => p.$2 == rate.$1 && p.$3 == rate.$2)
        .map((p) => p.$1)
        .firstOrNull;
  }

  (String, int, int, int, int)? get _compPreset {
    final rate = parseRate(_fps.text);
    if (rate == null) return null;
    for (final preset in compPresets) {
      if (preset.$2 == _width &&
          preset.$3 == _height &&
          preset.$4 == rate.$1 &&
          preset.$5 == rate.$2) {
        return preset;
      }
    }
    return null;
  }

  BridgeRational? _readDuration((int, int) rate) {
    // Timecode first, at the rate typed above; the old `HH:MM:SS.mmm` and
    // bare-seconds forms still parse as a courtesy.
    final frames = framesOfTimecode(_duration.text, rate.$1, rate.$2);
    return frames != null
        ? secondsOfFrames(frames, rate.$1, rate.$2)
        : parseDurationHms(_duration.text);
  }

  BridgeCompSettings _settings(){
    final rate=_rate;
    final frames=framesOfTimecode(_duration.text,rate.$1,rate.$2);
    return BridgeCompSettings(
      name: _name.text.trim().isEmpty ? widget.initial.name : _name.text.trim(),
      width: _width,
      height: _height,
      fpsNum: rate.$1,
      fpsDen: rate.$2,
      duration: _keeps(_duration.text, _shown.duration)
          ? widget.initial.duration
          : frames != null
              ? secondsOfFrames(frames, rate.$1, rate.$2)
              : parseDurationHms(_duration.text) ?? widget.initial.duration,
      background: F32Array4(Float32List.fromList(_background)),
      shutterAngle: _shutterAngle,
      motionBlurSamples: _samples,
      motionBlurLimit: _limit,
    );
  }

  void _confirm() {
    _staged.cancel();
    final settings = _settings();
    final rate = (settings.fpsNum, settings.fpsDen);
    if (widget.onStart case final onStart?
        when !_keeps(_start.text, _shown.start)) {
      final at = framesOfTimecode(_start.text, rate.$1, rate.$2);
      onStart(at != null
          ? secondsOfFrames(at, rate.$1, rate.$2)
          : parseDurationHms(_start.text) ??
              widget.initialStart ??
              const BridgeRational(num: 0, den: 1));
    }
    widget.onConfirm(settings, _likeAfterEffects, _display, _startInCut ?? false, _automatic, _scaleContents);
  }

  void _setSize({int? width, int? height}) {
    setState(() {
      if (width != null) {
        final ratio = _height / _width;
        _width = width;
        if (_locked) _height = (width * ratio).round().clamp(16, 16384);
      }
      if (height != null) {
        final ratio = _width / _height;
        _height = height;
        if (_locked) _width = (height * ratio).round().clamp(16, 16384);
      }
    });
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    return DialogFrame(
      width: compDialogWidth,
      children: [
        dialogTitleBar(
          t,
          title: widget.title,
          onClose: widget.onCancel,
          keyPrefix: 'comp',
        ),
        Padding(
          padding: const EdgeInsets.fromLTRB(
              dialogPadding, dialogPadding, dialogPadding, 10),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              _row(
                t,
                l10n.name,
                SizedBox(
                  height: dialogControlHeight,
                  child: HouseTextField(
                    key: const ValueKey('comp-name'),
                    controller: _name,
                    width: double.infinity,
                    padding: const EdgeInsets.symmetric(horizontal: 8),
                    fill: t.surface0,
                    onSubmitted: (_) => _confirm(),
                  ),
                ),
              ),
              _row(t, l10n.exportPreset, _presetRow(t)),
              if (_startInCut case final on?)
                _row(t, '', Align(
                  alignment: AlignmentDirectional.centerStart,
                  child: HouseCheckbox(
                    key: const ValueKey('comp-start-in-cut'),
                    value: on,
                    label: l10n.compStartInCut,
                    onChanged: (v) => setState(() => _startInCut = v),
                  ),
                )),
            ],
          ),
        ),
        dialogSection(t, l10n.compGroupFrame, [
          _row(t, l10n.size, _sizeRow(t)),
          if (widget.onLive != null &&
              (_width != widget.initial.width || _height != widget.initial.height))
            _row(t, '', Align(
              alignment: AlignmentDirectional.centerStart,
              child: HouseCheckbox(
                value: _scaleContents,
                label: l10n.compScaleContents,
                onChanged: (v) => setState(() => _scaleContents = v),
              ),
            )),
          _row(t, l10n.frameRate, _rateRow(t)),
          if (widget.initialStart != null)
            _row(t, l10n.compStartTimecode, _startRow(t)),
          _row(t, l10n.duration, _durationRow(t)),
          _row(t, l10n.compBackground, _backgroundRow(t)),
        ]),
        dialogSection(t, l10n.compGroupMotionBlur, [
          _row(t, l10n.compShutterAngle, _shutterRow(t)),
        ]),
        if (_likeAfterEffects case final on?)
          dialogSection(t, l10n.compGroupLights, [
            _row(
                t,
                '',
                Align(
                  alignment: AlignmentDirectional.centerStart,
                  child: HouseCheckbox(
                    key: const ValueKey('comp-lights-ae'),
                    value: on,
                    label: l10n.compLightsLikeAfterEffects,
                    onChanged: (v) => setState(() => _likeAfterEffects = v),
                  ),
                )),
          ]),
        if (_display case final on?)
          dialogSection(t, l10n.compGroupBlending, [
            _row(
                t,
                '',
                Align(
                  alignment: AlignmentDirectional.centerStart,
                  child: HouseCheckbox(
                    key: const ValueKey('comp-blend-display'),
                    value: on,
                    label: l10n.compBlendInDisplay,
                    onChanged: (v) => setState(() => _display = v),
                  ),
                )),
          ]),
        dialogFooter(
          t,
          keyPrefix: 'comp',
          actions: [
            HouseButton(
              key: const ValueKey('comp-cancel'),
              padding: const EdgeInsets.symmetric(horizontal: 12),
              onPressed: widget.onCancel,
              child: Text(l10n.cancel),
            ),
            HouseButton(
              key: const ValueKey('comp-apply'),
              // The window's default action: focused on open so Enter applies;
              // a field being typed in keeps Enter for its own submit, which
              // calls the same confirm.
              primary: true,
              autofocus: true,
              padding: const EdgeInsets.symmetric(horizontal: 16),
              onPressed: _confirm,
              child: Text(widget.confirm),
            ),
          ],
        ),
      ],
    );
  }

  Widget _presetRow(LumitTheme t) {
    final current = _compPreset;
    return dialogDropdown<(String, int, int, int, int)?>(
      t,
      id: 'comp-preset',
      value: current,
      options: [null, ...compPresets],
      label: (preset) => preset == null
          ? l10n.custom
          : l10n.compPresetLabel(preset.$1, formatRate(preset.$4, preset.$5)),
      onChanged: (preset) {
        if (preset == null) return;
        setState(() {
          _width = preset.$2;
          _height = preset.$3;
          _fps.text = formatRate(preset.$4, preset.$5);
        });
      },
    );
  }

  Widget _sizeRow(LumitTheme t) => Row(
        children: [
          SizedBox(
            width: compSizeWell,
            height: dialogControlHeight,
            child: DragValueField(
              key: const ValueKey('comp-width'),
              stageLive: false,
              value: _width,
              min: 16,
              max: 16384,
              fill: t.surface0,
              onChanged: (v) => _setSize(width: v.toInt()),
              onChangeLive: (v) => _setSize(width: v.toInt()),
            ),
          ),
          // The drawing's chain link between the two sides: the shape is kept
          // while it is joined, and each side is its own while it is not.
          //
          // **A link, not a padlock.** The drawing puts a chain here, and a
          // chain is what the gesture means — these two numbers move together
          // — where a padlock says the numbers cannot be changed at all, which
          // is the opposite of true.
          LumitTooltip(
            message: _locked ? l10n.tipAspectLocked : l10n.tipAspectUnlocked,
            child: HoverMark(
              swells: true,
              builder: (context, lit) => GestureDetector(
                key: const ValueKey('comp-size-lock'),
                behavior: HitTestBehavior.opaque,
                onTap: () => setState(() => _locked = !_locked),
                child: SizedBox(
                  width: 24,
                  height: dialogControlHeight,
                  child: Center(
                    child: lumitToggle(
                      _locked ? LumitIcon.link : LumitIcon.unlink,
                      size: iconSize,
                      color: _locked
                          ? t.textPrimary
                          : Color.lerp(t.textMuted, t.textPrimary, lit)!,
                    ),
                  ),
                ),
              ),
            ),
          ),
          SizedBox(
            width: compSizeWell,
            height: dialogControlHeight,
            child: DragValueField(
              key: const ValueKey('comp-height'),
              stageLive: false,
              value: _height,
              min: 16,
              max: 16384,
              fill: t.surface0,
              onChanged: (v) => _setSize(height: v.toInt()),
              onChangeLive: (v) => _setSize(height: v.toInt()),
            ),
          ),
          const SizedBox(width: 6),
          Text(l10n.unitSymbolPx, style: dialogMono(t)),
          const Spacer(),
          Text(
            aspectRatioLabel(_width, _height),
            key: const ValueKey('comp-aspect'),
            textDirection: TextDirection.ltr,
            style: dialogMono(t),
          ),
        ],
      );

  Widget _rateRow(LumitTheme t) => Row(
        children: [
          SizedBox(
            width: compSizeWell,
            height: dialogControlHeight,
            child: HouseTextField(
              key: const ValueKey('comp-fps'),
              controller: _fps,
              width: double.infinity,
              padding: const EdgeInsets.symmetric(horizontal: 8),
              fill: t.surface0,
              // The drawing right-aligns every numeric well it draws, and the
              // rate is one: the digits line up with the size wells above it
              // and the shutter angle below.
              textAlign: TextAlign.right,
              onSubmitted: (_) => _confirm(),
            ),
          ),
          const SizedBox(width: 6),
          Text(l10n.unitFps, style: dialogMono(t)),
          const Spacer(),
          dialogDropdown<String>(
            t,
            id: 'comp-fps-presets',
            // A rate of one's own reads as "Custom" rather than as an empty
            // invitation: the list is where you *change* the rate, and what it
            // shows is what the field beside it currently says.
            value: _presetLabel ?? l10n.custom,
            options: [...compRatePresets.map((p) => p.$1)],
            label: (s) => s,
            onChanged: (picked) => setState(() => _fps.text = picked),
            width: compRateList,
          ),
        ],
      );

  Widget _startRow(LumitTheme t) => Row(
        children: [
          SizedBox(
            width: compDurationWell,
            height: dialogControlHeight,
            child: HouseTextField(
              key: const ValueKey('comp-start-timecode'),
              controller: _start,
              width: double.infinity,
              padding: const EdgeInsets.symmetric(horizontal: 8),
              fill: t.surface0,
              onSubmitted: (_) => _confirm(),
            ),
          ),
        ],
      );

  Widget _durationRow(LumitTheme t) {
    if (widget.automatic == null && _startInCut == null) return _fixedDurationRow(t);
    return Row(children: [
      HouseCheckbox(
        key: const ValueKey('comp-automatic-duration'),
        value: _automatic,
        label: l10n.compAutomaticDuration,
        onChanged: (v) => setState(() => _durationChoice = v),
      ),
      if (!_automatic) ...[
        const SizedBox(width: 8),
        Expanded(child: _fixedDurationRow(t)),
      ],
    ]);
  }

  Widget _fixedDurationRow(LumitTheme t) {
    return Row(
      children: [
        SizedBox(
          width: compDurationWell,
          height: dialogControlHeight,
          child: HouseTextField(
            key: const ValueKey('comp-duration'),
            controller: _duration,
            width: double.infinity,
            padding: const EdgeInsets.symmetric(horizontal: 8),
            fill: t.surface0,
            onSubmitted: (_) => _confirm(),
          ),
        ),
        const SizedBox(width: 6),
        Flexible(
          child: ListenableBuilder(
            listenable: Listenable.merge([_duration, _fps]),
            builder: (context, _) {
              final rate = _rate;
              final duration = _readDuration(rate);
              if (duration == null) return const SizedBox.shrink();
              final seconds = duration.num / duration.den;
              final frames = (seconds * rate.$1 / rate.$2).round();
              return Text(
                l10n.compDurationReading('$frames', seconds.toStringAsFixed(1)),
                key: const ValueKey('comp-duration-reading'),
                style: dialogMono(t),
                overflow: TextOverflow.ellipsis,
              );
            },
          ),
        ),
      ],
    );
  }

  Widget _backgroundRow(LumitTheme t) => Row(
        children: [
          HoverMark(
            swells: true,
            builder: (context, lit) => GestureDetector(
              key: const ValueKey('comp-background'),
              behavior: HitTestBehavior.opaque,
              onTapDown: (details) => _pickBackground(details.globalPosition),
              onSecondaryTapUp: (details) => showColourWellMenu(
                context,
                details.globalPosition,
                current: PickedColour(
                    _background[0], _background[1], _background[2]),
                linear: true,
                onPicked: (picked) => setState(() =>
                    _background = [picked.r, picked.g, picked.b, 1.0]),
              ),
              child: Container(
                width: compSwatch.width,
                height: compSwatch.height,
                decoration: BoxDecoration(
                  color: _backgroundColour,
                  border: Border.all(
                      color: Color.lerp(t.hairline, t.textPrimary, 0.7 * lit)!),
                  borderRadius: BorderRadius.circular(t.tokens.rMd),
                ),
              ),
            ),
          ),
          const SizedBox(width: 8),
          Text(_backgroundHex, style: dialogMono(t)),
        ],
      );

  Widget _shutterRow(LumitTheme t) => Row(
        children: [
          SizedBox(
            width: compSizeWell,
            height: dialogControlHeight,
            child: DragValueField(
              key: const ValueKey('comp-shutter-angle'),
              stageLive: false,
              value: _shutterAngle,
              min: 0,
              max: 720,
              decimals: 1,
              fill: t.surface0,
              onChanged: (v) => setState(() => _shutterAngle = v.toDouble()),
            ),
          ),
          const SizedBox(width: 6),
          Text(l10n.unitSymbolDegrees, style: dialogMono(t)),
          const SizedBox(width: compShutterGap),
          Text(l10n.compSamples, style: t.body),
          const SizedBox(width: 6),
          SizedBox(
            width: compSamplesWell,
            height: dialogControlHeight,
            child: DragValueField(
              key: const ValueKey('comp-samples'),
              stageLive: false,
              value: _samples,
              min: 1,
              max: 256,
              fill: t.surface0,
              onChanged: (v) => setState(() => _samples = v.toInt()),
            ),
          ),
          const SizedBox(width: 6),
          Text(l10n.compSamplesTo, style: t.body),
          const SizedBox(width: 6),
          SizedBox(
            width: compSamplesWell,
            height: dialogControlHeight,
            child: DragValueField(
              key: const ValueKey('comp-sample-limit'),
              stageLive: false,
              value: _limit,
              min: 1,
              max: 256,
              fill: t.surface0,
              onChanged: (v) => setState(() => _limit = v.toInt()),
            ),
          ),
        ],
      );

  Widget _row(LumitTheme t, String label, Widget control) => dialogRow(
        t,
        label,
        control,
        labelColumn: compLabelColumn,
        gap: compRowGap,
        minHeight: compRowHeight,
      );

  PickedColour get _backgroundPicked =>
      PickedColour(_background[0], _background[1], _background[2]);

  Color get _backgroundColour => _backgroundPicked.onScreen.clipped;

  String get _backgroundHex =>
      '#${formatHex(_backgroundColour).toLowerCase()}';

  /// The colour is chosen here and written when the dialog is, like every other
  /// field: nothing this dialog asks about lands before its button is pressed.
  void _pickBackground(Offset position) {
    final t = ThemeScope.of(context).theme;
    showColourPicker(
      context: context,
      position: position,
      initial: _backgroundPicked,
      presets: t.backgroundPresets,
      linear: true,
      onCommit: (picked) => setState(() {
        _background = [
          picked.r.toDouble(),
          picked.g.toDouble(),
          picked.b.toDouble(),
          1.0,
        ];
      }),
    );
  }
}

/// A rate as one number: `60`, `23.976`. Trailing zeros are dropped, so the
/// ordinary rates read as ordinary numbers.
///
/// Public because the Project panel's menu writes a sequence's rate in the same
/// hand, and [parseRate] reads what this writes straight back as the exact
/// pair.
String formatRate(int num, int den) {
  if (den <= 0) return '$num';
  if (num % den == 0) return '${num ~/ den}';
  final decimal = (num / den).toStringAsFixed(3);
  return decimal
      .replaceFirst(RegExp(r'0+$'), '')
      .replaceFirst(RegExp(r'\.$'), '');
}

/// A typed rate as the exact `(num, den)` pair the engine stores.
///
/// The NTSC family is matched by name rather than derived, because 23.976 is a
/// *rounding* of 24000/1001 and no amount of arithmetic on the rounded number
/// gets the exact rate back. Anything else is read on the thousandths grid and
/// reduced, so 12.5 is 25/2 rather than 12500/1000.
(int, int)? parseRate(String text) {
  final value = parseNumberField(text.trim())?.toDouble();
  if (value == null || value <= 0 || value > 1000000) return null;
  for (final (label, num, den) in compRatePresets) {
    if ((value - double.parse(label)).abs() < 0.0005) return (num, den);
  }
  const den = 1000;
  final num = (value * den).round();
  final g = _gcd(num, den);
  return (num ~/ g, den ~/ g);
}

String timecodeOfDuration(BridgeRational seconds, int fpsNum, int fpsDen) {
  final den = seconds.den.toInt();
  final fps = fpsDen == 0 ? 0.0 : fpsNum / fpsDen;
  final secs = den == 0 ? 0.0 : seconds.num.toInt() / den;
  return timecodeOfRate((secs * fps).round(), fpsNum, fpsDen);
}

/// A whole frame count back to exact seconds at `fpsNum/fpsDen` — the pair the
/// document stores: seconds, never a frame count.
BridgeRational secondsOfFrames(int frames, int fpsNum, int fpsDen) {
  if (fpsNum <= 0) return BridgeRational(num: frames, den: 1);
  final num = frames * (fpsDen <= 0 ? 1 : fpsDen);
  final g = _gcd(num, fpsNum);
  return BridgeRational(
    num: num ~/ (g == 0 ? 1 : g),
    den: fpsNum ~/ (g == 0 ? 1 : g),
  );
}

String formatDurationHms(BridgeRational seconds) {
  final den = seconds.den.toInt();
  final total = den == 0 ? 0 : (seconds.num.toInt() * 1000 / den).round();
  final ms = total % 1000;
  final s = (total ~/ 1000) % 60;
  final m = (total ~/ 60000) % 60;
  final h = total ~/ 3600000;
  String two(int v) => v.toString().padLeft(2, '0');
  return '${two(h)}:${two(m)}:${two(s)}.${ms.toString().padLeft(3, '0')}';
}

/// `HH:MM:SS.mmm` back to exact seconds, or null when it is not a time.
///
/// Forgiving about the separator before the milliseconds (a colon is what other
/// editors show, a full stop is what this dialog prints) and about missing
/// leading fields, so `11.892` and `1:30` both read as what they obviously mean.
BridgeRational? parseDurationHms(String text) {
  final match = RegExp(r'^(?:(\d+):)?(?:(\d+):)?(\d+)(?:[.:](\d{1,3}))?$')
      .firstMatch(text.trim());
  if (match == null) return null;
  int part(int group) => int.tryParse(match.group(group) ?? '') ?? 0;
  // With one leading field it is minutes, with two it is hours then minutes —
  // which is how everybody reads "1:30".
  final hours = match.group(2) == null ? 0 : part(1);
  final minutes = match.group(2) == null ? part(1) : part(2);
  final ms = int.tryParse((match.group(4) ?? '').padRight(3, '0')) ?? 0;
  final total = ((hours * 3600 + minutes * 60 + part(3)) * 1000) + ms;
  final g = _gcd(total, 1000);
  return BridgeRational(
    num: (total ~/ (g == 0 ? 1 : g)),
    den: 1000 ~/ (g == 0 ? 1 : g),
  );
}

/// `40 : 17` for 1920 × 816 — the shape, in its smallest whole numbers.
String aspectRatioLabel(int width, int height) {
  final g = _gcd(width, height);
  if (g == 0) return '';
  return '${width ~/ g} : ${height ~/ g}';
}

int _gcd(int a, int b) {
  a = a.abs();
  b = b.abs();
  while (b != 0) {
    final t = a % b;
    a = b;
    b = t;
  }
  return a;
}
