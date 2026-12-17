import 'dart:math' show max;

import 'package:flutter/widgets.dart';

import '../l10n/strings.dart';
import '../shell/dialog_frame.dart';
import '../src/rust/api/composition.dart';
import '../src/rust/api/cut/silence.dart';
import '../src/rust/api/cut/transcript.dart';
import '../src/rust/api/layer.dart';
import '../state/settings.dart' show SilenceOptions;
import '../widgets/controls.dart';
import '../widgets/escape_ladder.dart';

typedef SilencePreview = ({Set<String> clips, List<BridgeFrameSpan> spans});

typedef SilenceCut = ({SilenceScan scan, SilenceOptions options});

Future<SilenceCut?> showSilenceDialog(
    BuildContext context,
    CompositionReference comp,
    List<BridgeClip> audio,
    double fps,
    SilenceOptions options,
    ValueChanged<SilencePreview> preview,
    ValueChanged<VoidCallback> onOpen) {
  final ids = {for (final c in audio) c.id.toString()};
  return showLumitModal<SilenceCut>(
    context: context,
    modeless: true,
    builder: (close) {
      onOpen(() => close(null));
      return _SilenceDialog(
        open: () => comp.scanSilence(clips: [for (final c in audio) c.id]),
        fps: fps,
        options: options,
        preview: (spans) => preview((clips: ids, spans: spans)),
        close: close,
      );
    },
  );
}

class _SilenceDialog extends StatefulWidget {
  final Future<SilenceScan> Function() open;
  final double fps;
  final ValueChanged<List<BridgeFrameSpan>> preview;
  final SilenceOptions options;
  final ValueChanged<SilenceCut?> close;

  const _SilenceDialog(
      {required this.open,
      required this.fps,
      required this.options,
      required this.preview,
      required this.close});

  @override
  State<_SilenceDialog> createState() => _SilenceDialogState();
}

class _SilenceDialogState extends State<_SilenceDialog> {
  late final VoidCallback _releaseEscape;
  SilenceScan? _scan;
  double _progress = 0;
  bool _failed = false;
  bool _busy = false;
  int _revision = 0;
  int _count = 0;
  int _removed = 0;
  late double _threshold = widget.options.threshold;
  late double _minimum = widget.options.minimum;
  late double _before = widget.options.before;
  late double _after = widget.options.after;

  @override
  void initState() {
    super.initState();
    _releaseEscape = EscapeLadder.register(EscapeRung.dialog, () {
      widget.close(null);
      return true;
    });
    _analyse();
  }

  @override
  void dispose() {
    _releaseEscape();
    super.dispose();
  }

  Future<void> _analyse() async {
    try {
      final scan = await widget.open();
      while (mounted && _progress < 1) {
        final progress = await scan.advance();
        if (!mounted) return;
        setState(() => _progress = progress);
      }
      if (!mounted) return;
      _scan = scan;
      await _refresh();
    } catch (_) {
      if (mounted) setState(() => _failed = true);
    }
  }

  Future<void> _refresh() async {
    final scan = _scan;
    if (scan == null || _busy) return;
    setState(() => _busy = true);
    try {
      while (mounted) {
        final revision = _revision;
        final spans = await scan.preview(
          thresholdDb: _threshold,
          minimum: max(1, (_minimum * widget.fps).ceil()),
          before: (_before * widget.fps).round(),
          after: (_after * widget.fps).round(),
        );
        if (!mounted) return;
        if (revision != _revision) continue;
        widget.preview(spans);
        setState(() {
          _count = spans.length;
          _removed =
              spans.fold<int>(0, (n, s) => n + s.endFrame - s.startFrame);
          _busy = false;
        });
        return;
      }
    } catch (_) {
      if (mounted) {
        widget.preview(const []);
        setState(() => _failed = true);
      }
    }
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    void cancel() => widget.close(null);
    Widget field(String label, double value, double low, double high,
        ValueChanged<double> change,
        {bool db = false}) {
      final step = db ? 0.1 : 0.01;
      void set(num input) {
        final next = ((input / step).round() * step).clamp(low, high);
        if (next == value) return;
        setState(() {
          change(next);
          _revision++;
        });
        _refresh();
      }

      return dialogRow(
          t,
          label,
          Row(children: [
            Expanded(
                child: LayoutBuilder(
                    builder: (_, width) => HouseSlider(
                          value: value,
                          min: low,
                          max: high,
                          step: step,
                          showValue: false,
                          width: width.maxWidth,
                          onChanged: set,
                        ))),
            const SizedBox(width: 12),
            SizedBox(
                width: 78,
                child: DragValueField(
                  value: value,
                  min: low,
                  max: high,
                  speed: step,
                  decimals: db ? 1 : 2,
                  suffix: db ? l10n.unitSymbolDb : l10n.unitSymbolSeconds,
                  stageLive: false,
                  onChangeLive: set,
                  onChanged: set,
                )),
          ]),
          labelColumn: 140,
          minHeight: 34);
    }

    final status = _failed
        ? l10n.cutSilenceReadError
        : _progress < 1
            ? '${l10n.stabiliseProgressAnalysing} ${(_progress * 100).floor()}${l10n.unitSymbolPercent}'
            : _count == 0
                ? (_busy ? '' : l10n.cutSilenceNone)
                : l10n.cutSilenceSummary(
                    _count, (_removed / widget.fps).toStringAsFixed(2));
    return DialogFrame(width: 440, children: [
      dialogTitleBar(t,
          title: l10n.cutRippleSilence, onClose: cancel, keyPrefix: 'silence'),
      Padding(
          padding: const EdgeInsets.all(dialogPadding),
          child: Column(mainAxisSize: MainAxisSize.min, children: [
            field(l10n.fxThreshold, _threshold, -80, -1, (v) => _threshold = v,
                db: true),
            field(l10n.cutSilenceDuration, _minimum, 0.01, 5,
                (v) => _minimum = v),
            field(l10n.cutSilenceBefore, _before, 0, 1, (v) => _before = v),
            field(l10n.cutSilenceAfter, _after, 0, 1, (v) => _after = v),
          ])),
      dialogFooter(t, keyPrefix: 'silence', summary: status, actions: [
        dialogPlainAction(t,
            key: const ValueKey('silence-cancel'),
            label: l10n.cancel,
            onPressed: cancel),
        dialogFilledAction(t,
            key: const ValueKey('silence-confirm'),
            label: l10n.cutSilenceApply,
            onPressed: _count == 0 || _busy || _failed
                ? null
                : () => widget.close((
                      scan: _scan!,
                      options: (threshold: _threshold, minimum: _minimum,
                          before: _before, after: _after),
                    ))),
      ]),
    ]);
  }
}
