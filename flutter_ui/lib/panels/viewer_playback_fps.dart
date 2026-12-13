import 'dart:async';

import 'package:flutter/foundation.dart'
    show TargetPlatform, defaultTargetPlatform, kIsWeb;
import 'package:flutter/widgets.dart';

import '../l10n/strings.dart';
import '../src/rust/api/viewer_pacing.dart' show viewerFramePacing;
import '../state/ui_state.dart';
import '../widgets/controls.dart';

class ViewerPlaybackFps extends StatelessWidget {
  final LumitUiState ui;
  final int viewId;
  final double top;

  const ViewerPlaybackFps({
    super.key,
    required this.ui,
    required this.viewId,
    required this.top,
  });

  @override
  Widget build(BuildContext context) {
    if (kIsWeb) return const SizedBox.shrink();
    return ListenableBuilder(
      listenable: Listenable.merge([ui.playing, ui.views]),
      builder: (context, _) {
        if (!ui.playing.value ||
            (ui.views.previewing?.engineId ?? ui.activeViewId) != viewId) {
          return const SizedBox.shrink();
        }
        return PositionedDirectional(
          top: top,
          end: 16,
          child: _Reading(
            key: ValueKey((ui, viewId)),
            readFrames: () => ui.presentedFramesFor(viewId),
            readTexture: () => ui.textureOf(viewId).value,
          ),
        );
      },
    );
  }
}

class _Reading extends StatefulWidget {
  final int Function() readFrames;
  final int? Function() readTexture;

  const _Reading({
    super.key,
    required this.readFrames,
    required this.readTexture,
  });

  @override
  State<_Reading> createState() => _ReadingState();
}

class _ReadingState extends State<_Reading> {
  final _watch = Stopwatch();
  late final Timer _timer;
  late int _lastFrames;
  int _lastMicros = 0;
  (int, int?)? _reading;
  int? _texture;
  int? _baseline;
  bool _pending = false;

  @override
  void initState() {
    super.initState();
    final vulkan = defaultTargetPlatform == TargetPlatform.windows ||
        defaultTargetPlatform == TargetPlatform.linux;
    if (vulkan) {
      scheduleMicrotask(_pollPacing);
      _timer = Timer.periodic(
          const Duration(milliseconds: 16), (_) => _pollPacing());
    } else {
      _lastFrames = widget.readFrames();
      _watch.start();
      _timer = Timer.periodic(const Duration(seconds: 1), (_) => _pollDraws());
    }
  }

  Future<void> _pollPacing() async {
    if (!mounted || _pending) return;
    final texture = widget.readTexture();
    if (texture == null || texture <= 0) return;
    if (_texture != texture) {
      _texture = texture;
      _baseline = null;
    }
    _pending = true;
    try {
      final sample = await viewerFramePacing(token: texture, after: _baseline);
      if (!mounted || widget.readTexture() != texture || sample == null) return;
      if (_baseline == null) {
        _baseline = sample.latest;
        return;
      }
      final interval = sample.intervalMicros;
      if (interval != null) _show(1, interval, sample.peakMicros);
    } finally {
      _pending = false;
    }
  }

  void _pollDraws() {
    final frames = widget.readFrames();
    final now = _watch.elapsedMicroseconds;
    _show(frames >= _lastFrames ? frames - _lastFrames : 0, now - _lastMicros,
        null);
    _lastFrames = frames;
    _lastMicros = now;
  }

  void _show(int intervals, int elapsed, int? peak) {
    final rate = elapsed > 0
        ? (intervals * 10 * Duration.microsecondsPerSecond / elapsed).round()
        : 0;
    final reading = (rate, peak == null ? null : (peak / 100).round());
    if (_reading != reading) setState(() => _reading = reading);
  }

  @override
  void dispose() {
    _timer.cancel();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final reading = _reading;
    if (reading == null) return const SizedBox.shrink();
    final (tenths, peak) = reading;
    final t = ThemeScope.of(context).theme;
    return IgnorePointer(
      child: DecoratedBox(
        decoration: BoxDecoration(
          color: t.surface0.withValues(alpha: 0.85),
          borderRadius: BorderRadius.circular(t.tokens.controlRadius),
        ),
        child: Padding(
          padding: const EdgeInsets.symmetric(horizontal: 6, vertical: 2),
          child: Text(
            peak == null
                ? l10n.viewerPlaybackFps(tenths / 10)
                : l10n.viewerPlaybackFpsAndGap(tenths / 10, peak / 10),
            style: t.mono.copyWith(color: t.textPrimary),
          ),
        ),
      ),
    );
  }
}
