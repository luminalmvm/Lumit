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
  final double fps;
  final Widget child;

  const ViewerPlaybackFps({
    super.key,
    required this.ui,
    required this.viewId,
    required this.fps,
    required this.child,
  });

  @override
  Widget build(BuildContext context) {
    if (kIsWeb) return child;
    return ListenableBuilder(
      listenable: Listenable.merge([ui.playbackRate, ui.views]),
      builder: (context, _) {
        final rate = ui.playbackRate.value;
        if (rate.$1 == 0 ||
            (ui.views.previewing?.engineId ?? ui.activeViewId) != viewId) {
          return child;
        }
        final reading = _Reading(
          key: ValueKey((ui, viewId, rate)),
          target: rate.$1.abs() > 1 ? fps : fps / rate.$2,
          readFrames: () => ui.presentedFramesFor(viewId),
          readTexture: () => ui.textureOf(viewId).value,
        );
        return LayoutBuilder(builder: (context, bounds) {
          final width = (bounds.maxWidth * .48).clamp(0.0, 96.0);
          return Row(mainAxisSize: MainAxisSize.min, children: [
            Flexible(child: child),
            SizedBox(width: bounds.maxWidth >= 184 ? 12 : 4),
            SizedBox(
                width: width,
                child: FittedBox(fit: BoxFit.scaleDown, child: reading)),
          ]);
        });
      },
    );
  }
}

class _Reading extends StatefulWidget {
  final double target;
  final int Function() readFrames;
  final int? Function() readTexture;

  const _Reading({
    super.key,
    required this.target,
    required this.readFrames,
    required this.readTexture,
  });

  @override
  State<_Reading> createState() => _ReadingState();
}

class _ReadingState extends State<_Reading> {
  final _watch = Stopwatch();
  late final Timer _timer;
  final _draws = <(int, int)>[];
  (int, int?)? _reading;
  int? _texture;
  int? _baseline;
  bool _pending = false;

  @override
  void initState() {
    super.initState();
    final vulkan = defaultTargetPlatform == TargetPlatform.windows ||
        defaultTargetPlatform == TargetPlatform.linux;
    const period = Duration(milliseconds: 250);
    if (vulkan) {
      scheduleMicrotask(_pollPacing);
      _timer = Timer.periodic(period, (_) => _pollPacing());
    } else {
      _draws.add((0, widget.readFrames()));
      _watch.start();
      _timer = Timer.periodic(period, (_) => _pollDraws());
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
      if (interval != null) {
        _show(1, interval, sample.peakMicros);
      } else if (_reading != null) {
        _show(0, 0, null);
      }
    } finally {
      _pending = false;
    }
  }

  void _pollDraws() {
    final frames = widget.readFrames();
    final now = _watch.elapsedMicroseconds;
    if (_draws.length == 5 || frames < _draws.last.$2) {
      if (frames < _draws.last.$2) {
        _draws.clear();
      } else {
        _draws.removeAt(0);
      }
    }
    _draws.add((now, frames));
    _show(frames - _draws.first.$2, now - _draws.first.$1, null);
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
    final t = ThemeScope.of(context).theme;
    final reading = _reading;
    if (reading == null) return const SizedBox(width: 96);
    final (tenths, peak) = reading;
    final fps = tenths / 10;
    final keepingUp = fps >= widget.target * .97;
    final color = keepingUp ? t.success : t.warning;
    return LumitTooltip(
      message: peak == null
          ? l10n.viewerPlaybackFps(fps)
          : l10n.viewerPlaybackFpsAndGap(fps, peak / 10),
      child: SizedBox(
        width: 96,
        child: FittedBox(
          fit: BoxFit.scaleDown,
          alignment: AlignmentDirectional.centerEnd,
          child: Row(mainAxisSize: MainAxisSize.min, children: [
            DecoratedBox(
              decoration: BoxDecoration(color: color, shape: BoxShape.circle),
              child: const SizedBox.square(dimension: 6),
            ),
            const SizedBox(width: 6),
            Text(
              l10n.viewerPlaybackRate(fps.round(), widget.target.round()),
              key: const ValueKey('viewer-playback-fps'),
              style: t.mono.copyWith(
                fontSize: 11,
                color: keepingUp ? t.textPrimary : t.warning,
              ),
            ),
          ]),
        ),
      ),
    );
  }
}
