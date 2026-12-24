import 'dart:math' as math;

import 'dart:typed_data';

import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/main.dart';
import 'package:provider/provider.dart';
import 'package:uuid/uuid.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/project_item.dart';
import 'package:lumit_flutter/src/rust/lib.dart';

import '../l10n/strings.dart';
import '../panels/layer_fold_frb.dart' show asOneUndoStep;
import '../state/timecode.dart';
import '../theme/theme.dart';
import '../widgets/colour_picker.dart';
import '../widgets/controls.dart';
import 'comp_settings_frb.dart';
import 'dialog_frame.dart';

const double _width = 560;
const double _labelColumn = 150;
const double _beforeColumn = 130;

class CompChanges {
  final int? width;
  final int? height;
  final (int, int)? rate;

  final String? duration;
  final List<double>? background;
  final double? shutterAngle;
  final (int, int)? samples;

  const CompChanges({
    this.width,
    this.height,
    this.rate,
    this.duration,
    this.background,
    this.shutterAngle,
    this.samples,
  });

  BridgeCompSettings over(BridgeCompSettings s) {
    final (num, den) = rate ?? (s.fpsNum, s.fpsDen);
    var lasts = s.duration;
    if (duration case final typed?) {
      final frames = framesOfTimecode(typed, num, den);
      lasts = frames != null
          ? secondsOfFrames(frames, num, den)
          : parseDurationHms(typed) ?? s.duration;
    }
    return BridgeCompSettings(
      name: s.name,
      width: width ?? s.width,
      height: height ?? s.height,
      fpsNum: num,
      fpsDen: den,
      duration: lasts,
      background: background == null
          ? s.background
          : F32Array4(Float32List.fromList(background!)),
      shutterAngle: shutterAngle ?? s.shutterAngle,
      motionBlurSamples: samples?.$1 ?? s.motionBlurSamples,
      motionBlurLimit: samples?.$2 ?? s.motionBlurLimit,
    );
  }
}

List<CompositionReference> withNestedComps(List<CompositionReference> comps) {
  final seen = <UuidValue>{};
  final all = <CompositionReference>[];
  final waiting = [...comps];
  while (waiting.isNotEmpty) {
    final comp = waiting.removeAt(0);
    if (!seen.add(comp.internalid)) continue;
    all.add(comp);
    for (final layer in comp.getLayers()) {
      if (layer.getSourceItem()
          case ItemReference_Composition(:final field0)) {
        waiting.add(field0);
      }
    }
  }
  return all;
}

Future<bool> showSetCompsFrb({
  required BuildContext context,
  required List<CompositionReference> comps,
}) async {
  if (comps.isEmpty) return false;
  final project = Provider.of<LumitState>(context, listen: false).project;
  final ui = Provider.of<LumitUiState>(context, listen: false);
  final applied = await showLumitModal<bool>(
    context: context,
    id: 'set-comps',
    builder: (close) => _SetCompsBody(
      comps: comps,
      nested: withNestedComps(comps),
      onCancel: () => close(false),
      onApply: (targets, changes) {
        final open = ui.selectedComp;
        final at = targets.any((c) => c.internalid == open?.internalid)
            ? open?.timeOfFrame(frame: ui.playheadFrame.value)
            : null;
        asOneUndoStep(project, () {
          for (final comp in targets) {
            comp.setSettings(settings: changes.over(comp.getSettings()));
          }
        }, name: l10n.setComps);
        if (at != null && open != null) {
          ui.playheadFrame.value = open
              .nearestFrameAtTime(time: at)
              .clamp(0, math.max(0, open.durationFrames() - 1));
        }
        close(true);
      },
    ),
  );
  return applied ?? false;
}

enum _Setting { width, height, rate, duration, background, shutter, samples }

class _SetCompsBody extends StatefulWidget {
  final List<CompositionReference> comps;
  final List<CompositionReference> nested;
  final void Function(List<CompositionReference>, CompChanges) onApply;
  final VoidCallback onCancel;

  const _SetCompsBody({
    required this.comps,
    required this.nested,
    required this.onApply,
    required this.onCancel,
  });

  @override
  State<_SetCompsBody> createState() => _SetCompsBodyState();
}

class _SetCompsBodyState extends State<_SetCompsBody> {
  late final BridgeCompSettings _first = widget.comps.first.getSettings();
  late final TextEditingController _fps =
      TextEditingController(text: formatRate(_first.fpsNum, _first.fpsDen))
        ..addListener(_typedRate);
  late final TextEditingController _duration = TextEditingController(
      text: timecodeOfDuration(_first.duration, _first.fpsNum, _first.fpsDen))
    ..addListener(_typedDuration);
  late String _fpsWas = _fps.text;
  late String _durationWas = _duration.text;
  late int _w = _first.width;
  late int _h = _first.height;
  late List<double> _background = List<double>.from(_first.background);
  late double _shutter = _first.shutterAngle;
  late int _samples = _first.motionBlurSamples;
  late int _limit = _first.motionBlurLimit;
  late final List<BridgeCompSettings> _was = [
    for (final comp in widget.comps) comp.getSettings()
  ];
  late final List<BridgeCompSettings> _wasNested = [
    for (final comp in widget.nested) comp.getSettings()
  ];
  final Set<_Setting> _on = {};
  bool _nested = false;

  List<CompositionReference> get _targets =>
      _nested ? widget.nested : widget.comps;

  void _typedRate() {
    if (_fps.text == _fpsWas) return;
    _fpsWas = _fps.text;
    setState(() => _on.add(_Setting.rate));
  }

  void _typedDuration() {
    if (_duration.text == _durationWas) return;
    _durationWas = _duration.text;
    setState(() => _on.add(_Setting.duration));
  }

  void _set(_Setting setting, VoidCallback change) => setState(() {
        change();
        _on.add(setting);
      });

  bool get _readable =>
      (!_on.contains(_Setting.rate) || parseRate(_fps.text) != null) &&
      (!_on.contains(_Setting.duration) ||
          framesOfTimecode(_duration.text, _first.fpsNum, _first.fpsDen) !=
              null ||
          parseDurationHms(_duration.text) != null);

  bool get _ready => _on.isNotEmpty && _readable;

  void _apply() {
    if (!_ready) return;
    T? when<T extends Object>(_Setting setting, T? value) =>
        _on.contains(setting) ? value : null;
    widget.onApply(
      _targets,
      CompChanges(
        width: when(_Setting.width, _w),
        height: when(_Setting.height, _h),
        rate: when(_Setting.rate, parseRate(_fps.text)),
        duration: when(_Setting.duration, _duration.text),
        background: when(_Setting.background, _background),
        shutterAngle: when(_Setting.shutter, _shutter),
        samples: when(_Setting.samples, (_samples, _limit)),
      ),
    );
  }

  @override
  void dispose() {
    _fps.dispose();
    _duration.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    return DialogFrame(
      width: _width,
      children: [
        dialogTitleBar(t,
            title: l10n.setComps,
            onClose: widget.onCancel,
            keyPrefix: 'set-comps'),
        Padding(
          padding: const EdgeInsets.fromLTRB(
              dialogPadding, dialogPadding, dialogPadding, 10),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              dialogRow(t, l10n.exportPreset, _presets(t),
                  labelColumn: _labelColumn, minHeight: compRowHeight),
              Align(
                alignment: AlignmentDirectional.centerEnd,
                child: SizedBox(
                  width: _beforeColumn,
                  child: Padding(
                    padding: const EdgeInsets.symmetric(vertical: 4),
                    child:
                        Text(t.kickerCase(l10n.setCompsBefore), style: t.kicker),
                  ),
                ),
              ),
              _row(_Setting.width, l10n.setCompsWidth, [
                _number('width', _w, 16, 16384,
                    (v) => _set(_Setting.width, () => _w = v.toInt())),
                Text(l10n.unitSymbolPx, style: dialogMono(t)),
              ]),
              _row(_Setting.height, l10n.setCompsHeight, [
                _number('height', _h, 16, 16384,
                    (v) => _set(_Setting.height, () => _h = v.toInt())),
                Text(l10n.unitSymbolPx, style: dialogMono(t)),
              ]),
              _row(_Setting.rate, l10n.frameRate, [
                _text(t, 'fps', _fps, compSizeWell, TextAlign.right),
                Text(l10n.unitFps, style: dialogMono(t)),
              ]),
              _row(_Setting.duration, l10n.duration, [
                _text(t, 'duration', _duration, compDurationWell,
                    TextAlign.start),
              ]),
              _row(_Setting.background, l10n.compBackground, [_swatch(t)]),
              _row(_Setting.shutter, l10n.compShutterAngle, [
                _number(
                    'shutter',
                    _shutter,
                    0,
                    720,
                    (v) =>
                        _set(_Setting.shutter, () => _shutter = v.toDouble()),
                    decimals: 1),
                Text(l10n.unitSymbolDegrees, style: dialogMono(t)),
              ]),
              _row(_Setting.samples, l10n.compSamples, [
                _number('samples', _samples, 1, 256,
                    (v) => _set(_Setting.samples, () => _samples = v.toInt())),
                Text(l10n.compSamplesTo, style: t.body),
                _number('limit', _limit, 1, 256,
                    (v) => _set(_Setting.samples, () => _limit = v.toInt())),
              ]),
            ],
          ),
        ),
        if (widget.nested.length > widget.comps.length)
          Padding(
            padding: const EdgeInsets.fromLTRB(
                dialogPadding, 0, dialogPadding, dialogPadding),
            child: Align(
              alignment: AlignmentDirectional.centerStart,
              child: HouseCheckbox(
                key: const ValueKey('set-comps-nested'),
                value: _nested,
                label: l10n.setCompsNested,
                onChanged: (v) => setState(() => _nested = v),
              ),
            ),
          ),
        dialogFooter(
          t,
          keyPrefix: 'set-comps',
          summary: l10n.setCompsCount(_targets.length),
          actions: [
            HouseButton(
              key: const ValueKey('set-comps-cancel'),
              padding: const EdgeInsets.symmetric(horizontal: 12),
              onPressed: widget.onCancel,
              child: Text(l10n.cancel),
            ),
            HouseButton(
              key: const ValueKey('set-comps-apply'),
              primary: true,
              padding: const EdgeInsets.symmetric(horizontal: 16),
              onPressed: _ready ? _apply : null,
              child: Text(l10n.apply),
            ),
          ],
        ),
      ],
    );
  }

  Widget _row(_Setting setting, String label, List<Widget> control) {
    final on = _on.contains(setting);
    return ConstrainedBox(
      constraints: const BoxConstraints(minHeight: compRowHeight),
      child: Row(children: [
        SizedBox(
          width: _labelColumn,
          child: Align(
            alignment: AlignmentDirectional.centerStart,
            child: HouseCheckbox(
              key: ValueKey('set-comps-on-${setting.name}'),
              value: on,
              label: label,
              onChanged: (v) =>
                  setState(() => v ? _on.add(setting) : _on.remove(setting)),
            ),
          ),
        ),
        const SizedBox(width: 10),
        Expanded(
          child: Opacity(
            opacity: on ? 1 : 0.5,
            child: Row(children: [
              for (final (i, part) in control.indexed) ...[
                if (i > 0) const SizedBox(width: 6),
                part,
              ],
            ]),
          ),
        ),
        const SizedBox(width: 10),
        SizedBox(
          key: ValueKey('set-comps-before-${setting.name}'),
          width: _beforeColumn,
          child: _before(setting),
        ),
      ]),
    );
  }

  Widget _before(_Setting setting) {
    final t = ThemeScope.of(context).theme;
    final was = _nested ? _wasNested : _was;
    if (setting == _Setting.background) {
      final colours = {for (final s in was) _colourOf(s.background)};
      return ClipRect(
        child: Row(children: [
          for (final colour in colours.take(5)) ...[
            _chip(t, colour, t.hairline),
            const SizedBox(width: 4),
          ],
        ]),
      );
    }
    final values = {
      for (final s in was)
        switch (setting) {
          _Setting.width => '${s.width}',
          _Setting.height => '${s.height}',
          _Setting.rate => formatRate(s.fpsNum, s.fpsDen),
          _Setting.duration =>
            timecodeOfDuration(s.duration, s.fpsNum, s.fpsDen),
          _Setting.shutter =>
            '${s.shutterAngle.toStringAsFixed(1)}${l10n.unitSymbolDegrees}',
          _ =>
            '${s.motionBlurSamples} ${l10n.compSamplesTo} ${s.motionBlurLimit}',
        }
    };
    return FittedText(values.join(', '), dialogMono(t));
  }

  Color _colourOf(List<double> linear) {
    int byte(int i) => (linear[i].clamp(0.0, 1.0) * 255).round();
    return Color.fromARGB(255, byte(0), byte(1), byte(2));
  }

  Widget _chip(LumitTheme t, Color colour, Color edge) => Container(
        width: compSwatch.width,
        height: compSwatch.height,
        decoration: BoxDecoration(
          color: colour,
          border: Border.all(color: edge),
          borderRadius: BorderRadius.circular(t.tokens.rMd),
        ),
      );

  Widget _number(String id, num value, num min, num max,
          ValueChanged<num> onChanged,
          {int decimals = 0}) =>
      SizedBox(
        width: compSizeWell,
        height: dialogControlHeight,
        child: DragValueField(
          key: ValueKey('set-comps-$id'),
          stageLive: false,
          value: value,
          min: min,
          max: max,
          decimals: decimals,
          fill: ThemeScope.of(context).theme.surface0,
          onChanged: onChanged,
        ),
      );

  Widget _text(LumitTheme t, String id, TextEditingController controller,
          double width, TextAlign align) =>
      SizedBox(
        width: width,
        height: dialogControlHeight,
        child: HouseTextField(
          key: ValueKey('set-comps-$id'),
          controller: controller,
          width: double.infinity,
          padding: const EdgeInsets.symmetric(horizontal: 8),
          fill: t.surface0,
          textAlign: align,
          onSubmitted: (_) => _apply(),
        ),
      );

  Widget _presets(LumitTheme t) {
    final rate = parseRate(_fps.text);
    final now = compPresets
        .where((p) => p.$2 == _w && p.$3 == _h && (p.$4, p.$5) == rate)
        .firstOrNull;
    return dialogDropdown<(String, int, int, int, int)?>(
      t,
      id: 'set-comps-preset',
      value: now,
      options: [null, ...compPresets],
      label: (p) => p == null
          ? l10n.custom
          : l10n.compPresetLabel(p.$1, formatRate(p.$4, p.$5)),
      onChanged: (p) {
        if (p == null) return;
        setState(() {
          _w = p.$2;
          _h = p.$3;
          _fps.text = formatRate(p.$4, p.$5);
          _on.addAll([_Setting.width, _Setting.height, _Setting.rate]);
        });
      },
    );
  }

  Widget _swatch(LumitTheme t) {
    final colour = _colourOf(_background);
    return HoverMark(
      swells: true,
      builder: (context, lit) => GestureDetector(
        key: const ValueKey('set-comps-background'),
        behavior: HitTestBehavior.opaque,
        onTapDown: (d) => showColourPicker(
          context: context,
          position: d.globalPosition,
          initial: PickedColour.of(colour),
          presets: t.backgroundPresets,
          linear: true,
          onCommit: (c) => _set(
              _Setting.background,
              () => _background = [
                    c.r.toDouble(),
                    c.g.toDouble(),
                    c.b.toDouble(),
                    1.0,
                  ]),
        ),
        child: _chip(
            t, colour, Color.lerp(t.hairline, t.textPrimary, 0.7 * lit)!),
      ),
    );
  }
}
