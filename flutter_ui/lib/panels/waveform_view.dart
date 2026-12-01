import 'dart:math' as math;

import 'package:flutter/widgets.dart';
import 'package:provider/provider.dart';

import '../src/rust/api/layer.dart';
import '../state/ui_state.dart';
import 'waveform_frb.dart';
import 'waveform_reveal.dart';

/// A lane reveals its first decoded window. Reopening an already populated
/// lane or replacing an overview with finer data paints the result directly.
class WaveformView extends StatefulWidget {
  final Key? paintKey;
  final Size size;
  final BridgeAudioPeaks? peaks;
  final WaveformPainter Function(BridgeAudioPeaks?, Animation<double>?) painter;

  const WaveformView({
    super.key,
    this.paintKey,
    this.size = Size.zero,
    required this.peaks,
    required this.painter,
  });

  @override
  State<WaveformView> createState() => _WaveformViewState();
}

class _WaveformViewState extends State<WaveformView>
    with SingleTickerProviderStateMixin {
  AnimationController? _rise;
  ScrollPosition? _scroll;
  ValueNotifier<bool>? _playing;
  bool _enabled = false;
  late bool _shown;
  (double, double, double, double)? _geometry;

  bool get _hasData => (widget.peaks?.buckets ?? 0) > 0;

  @override
  void initState() {
    super.initState();
    _shown = _hasData;
  }

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    _enabled = waveRevealEnabled(context);
    if (!_enabled) _finish();
  }

  @override
  void didUpdateWidget(covariant WaveformView old) {
    super.didUpdateWidget(old);
    if (identical(widget.peaks, old.peaks)) return;
    _finish();
    if (_shown || !_hasData) return;
    _shown = true;
    if (!_enabled) return;
    final playing = context.read<LumitUiState?>()?.playing;
    if (playing?.value ?? false) return;
    final painter = widget.painter(widget.peaks, null);
    if (painter.secondsPerPixel <= 0) return;
    final data = widget.peaks!;
    final from = math.max(painter.left,
        (data.startSeconds - painter.originSeconds) / painter.secondsPerPixel);
    final to = math.min(painter.right,
        (data.endSeconds - painter.originSeconds) / painter.secondsPerPixel);
    final window = View.of(context);
    final pixels = (to - from).clamp(0.0, window.physicalSize.width / window.devicePixelRatio);
    final distance = pixels + waveFeatherPixels;
    _scroll = Scrollable.maybeOf(context, axis: Axis.horizontal)?.position;
    _scroll?.addListener(_finish);
    _playing = playing?..addListener(_finish);
    _rise = AnimationController(
        vsync: this, upperBound: distance,
        duration: Duration(microseconds: (1000 * distance / wavePixelsPerMs).ceil()))
      ..addStatusListener((status) {
        if (status == AnimationStatus.completed) _detach();
      })
      ..forward();
  }

  void _detach() {
    _scroll?.removeListener(_finish);
    _scroll = null;
    _playing?.removeListener(_finish);
    _playing = null;
  }

  void _finish() {
    if (_rise?.isAnimating ?? false) _rise!.value = _rise!.upperBound;
  }

  @override
  Widget build(BuildContext context) {
    final painter = widget.painter(widget.peaks, _rise);
    final geometry = (
      painter.originSeconds,
      painter.secondsPerPixel,
      painter.left,
      painter.right
    );
    if (_geometry != null && geometry != _geometry) _finish();
    _geometry = geometry;
    return CustomPaint(
        key: widget.paintKey, size: widget.size, painter: painter);
  }

  @override
  void dispose() {
    _detach();
    _rise?.dispose();
    super.dispose();
  }
}
