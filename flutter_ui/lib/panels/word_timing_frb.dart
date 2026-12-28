import 'dart:math' as math;

import 'package:flutter/widgets.dart';
import 'package:provider/provider.dart';

import '../l10n/strings.dart';
import '../shell/dialog_frame.dart';
import '../src/rust/api/audio.dart' show audioStop;
import '../src/rust/api/effect.dart';
import '../src/rust/api/footage.dart';
import '../src/rust/api/layer.dart';
import '../src/rust/api/captions.dart';
import '../state/ui_state.dart';
import '../theme/theme.dart';
import '../widgets/controls.dart' show ThemeScope, dragDevices, showLumitModal;
import 'timeline_source_wave.dart';
import 'waveform_frb.dart';

typedef WordEdges = (BridgeRational, BridgeRational);

Future<ValueChanged<int>?> captionWordTiming(
    BuildContext context, LayerReference layer, BridgeCue cue, int index,
    {BridgeRational? before, BridgeRational? after}) async {
  final word = cue.words[index];
  final edges = await wordTiming(
    context,
    word.text,
    word.start ?? cue.start!,
    word.end ?? cue.end!,
    before: index > 0 ? cue.words[index - 1].end : before,
    after: index + 1 < cue.words.length ? cue.words[index + 1].start : after,
  );
  if (edges == null) return null;
  return (at) => layer.timeCueWord(index: at, word: index,
      start: edges.$1, end: edges.$2);
}

Future<WordEdges?> wordTiming(
  BuildContext context,
  String word,
  BridgeRational start,
  BridgeRational end, {
  FootageReference? source,
  int stream = 0,
  BridgeRational? before,
  BridgeRational? after,
}) => showLumitModal<WordEdges>(
  context: context,
  id: 'word-timing',
  builder: (close) =>
      _WordTiming(word, start, end, before, after, source, stream, close),
);

class _WordTiming extends StatefulWidget {
  final String word;
  final BridgeRational start, end;
  final BridgeRational? before, after;
  final FootageReference? source;
  final int stream;
  final ValueChanged<WordEdges?> close;
  const _WordTiming(
    this.word,
    this.start,
    this.end,
    this.before,
    this.after,
    this.source,
    this.stream,
    this.close,
  );
  @override
  State<_WordTiming> createState() => _WordTimingState();
}

class _WordTimingState extends State<_WordTiming>
    with TickerProviderStateMixin {
  static const _rate = 16000;
  int _tick(BridgeRational t) => (t.num * _rate / t.den).round();
  late final int _low = math.max(
    _tick(widget.before ?? const BridgeRational(num: 0, den: 1)),
    _tick(widget.start) - 8000,
  );
  late final int _high = math.max(
    _low + 1,
    math.min(
      widget.after == null ? _tick(widget.end) + 8000 : _tick(widget.after!),
      _tick(widget.end) + 8000,
    ),
  );
  late int _a = _tick(widget.start).clamp(_low, _high - 1);
  late int _b = _tick(widget.end).clamp(_a + 1, _high);
  BridgeRational _edge(int tick, BridgeRational original, BridgeRational? limit) {
    if (tick == _tick(original)) return original;
    if (limit != null && tick == _tick(limit)) return limit;
    return BridgeRational(num: tick, den: _rate);
  }

  WordEdges get _edges => (
    _edge(_a, widget.start, widget.before),
    _edge(_b, widget.end, widget.after),
  );
  TimelineSourceWaves? _wave;
  bool _heard = false;
  bool _left = true;
  double _width = 0;
  bool _pending = false;

  @override
  void initState() {
    super.initState();
    if (widget.source != null) {
      _wave = TimelineSourceWaves(context.read<LumitUiState>(), this, _refresh);
    }
  }

  void _refresh() {
    if (_pending || !mounted || _wave == null) return;
    _pending = true;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      _pending = false;
      if (!mounted || _width <= 0) return;
      final span = (_high - _low) / _rate;
      _wave?.footage(
        'word',
        'word',
        widget.source!,
        [widget.stream],
        (s) => _low / _rate + s,
        0,
        span,
        span / _width,
        revision: 0,
        multiwave: false,
        bounds: (_low / _rate, _high / _rate),
      );
      _wave?.views.keep({'word'});
      setState(() {});
    });
    WidgetsBinding.instance.ensureVisualUpdate();
  }

  @override
  void dispose() {
    if (_heard) audioStop();
    _wave?.dispose();
    super.dispose();
  }

  void _set(double x) {
    final tick = _low + (x / _width * (_high - _low)).round();
    setState(() {
      if (_left) {
        _a = tick.clamp(_low, _b - 1);
      } else {
        _b = tick.clamp(_a + 1, _high);
      }
    });
  }

  Widget _band(LumitTheme t, BoxConstraints bounds) {
    if (_width != bounds.maxWidth) {
      _width = bounds.maxWidth;
      _refresh();
    }
    final left = (_a - _low) * _width / (_high - _low);
    final right = (_b - _low) * _width / (_high - _low);
    return MouseRegion(
      cursor: SystemMouseCursors.resizeColumn,
      child: GestureDetector(
        supportedDevices: dragDevices,
        behavior: HitTestBehavior.opaque,
        onHorizontalDragDown: (d) =>
            _left = d.localPosition.dx < (left + right) / 2,
        onHorizontalDragUpdate: (d) => _set(d.localPosition.dx),
        onTapUp: (d) {
          _left = d.localPosition.dx < (left + right) / 2;
          _set(d.localPosition.dx);
        },
        child: ClipRRect(
          borderRadius: BorderRadius.circular(t.m.rSm),
          child: Stack(
            fit: StackFit.expand,
            children: [
              ColoredBox(color: t.surface0),
              Positioned(
                left: left,
                width: right - left,
                top: 0,
                bottom: 0,
                child: ColoredBox(color: t.accent.withValues(alpha: 0.16)),
              ),
              if (_wave case final wave?)
                CustomPaint(
                  painter: SourceWavePainter(
                    views: wave.views,
                    id: 'word',
                    row: 'word',
                    scroll: null,
                    contentLeft: 0,
                    start: 0,
                    end: _width,
                    step: (_high - _low) / _rate / _width,
                    colour: t.waveform.rest,
                    colours: t.waveform,
                    style: WaveformStyle.fromSettings(
                      context.read<LumitUiState>().workspace.interface,
                    ),
                    gainDb: 0,
                  ),
                ),
              for (final x in [left, right])
                Positioned(
                  left: (x - 1).clamp(0, math.max(0.0, _width - 2)).toDouble(),
                  top: 0,
                  bottom: 0,
                  width: 2,
                  child: ColoredBox(color: t.accent),
                ),
            ],
          ),
        ),
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    void apply() => widget.close(_edges);
    return dialogEnter(
      onEnter: apply,
      child: DialogFrame(
        width: 516,
        children: [
          dialogTitleBar(
            t,
            title: l10n.speechWordTiming,
            subject: widget.word,
            onClose: () => widget.close(null),
            keyPrefix: 'word-timing',
          ),
          Padding(
            padding: dialogBodyPadding,
            child: Column(
              mainAxisSize: MainAxisSize.min,
              children: [
                SizedBox(
                  height: _wave == null ? 32 : 88,
                  child: LayoutBuilder(
                    builder: (_, bounds) => _band(t, bounds),
                  ),
                ),
                const SizedBox(height: 6),
                Row(
                  mainAxisAlignment: MainAxisAlignment.spaceBetween,
                  children: [
                    for (final edge in [_a, _b])
                      Text(
                        (edge / _rate).toStringAsFixed(3),
                        style: dialogMono(t),
                      ),
                  ],
                ),
              ],
            ),
          ),
          dialogFooter(
            t,
            keyPrefix: 'word-timing',
            actions: [
              if (widget.source case final item?)
                dialogPlainAction(
                  t,
                  key: const ValueKey('word-hear'),
                  label: l10n.speechHear,
                  onPressed: () async {
                    _heard = true;
                    final edges = _edges;
                    try {
                      await item.auditionWords(
                        stream: widget.stream,
                        start: edges.$1,
                        end: edges.$2,
                      );
                    } finally {
                      if (!mounted) audioStop();
                    }
                  },
                ),
              dialogPlainAction(
                t,
                key: const ValueKey('word-cancel'),
                label: l10n.cancel,
                onPressed: () => widget.close(null),
              ),
              dialogFilledAction(
                t,
                key: const ValueKey('word-apply'),
                label: l10n.apply,
                onPressed: apply,
              ),
            ],
          ),
        ],
      ),
    );
  }
}
