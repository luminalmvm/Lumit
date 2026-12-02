// The window fading from one look to the next when a style is picked, its
// fonts arrive or the window turns see-through, rather than every part
// jumping at once. The look as it was is held as a picture over the new one
// and faded out, at the motion level's `swap`. Hover previews of a scheme
// never come here: they change too often to wait on.

import 'dart:ui' as ui;

import 'package:flutter/rendering.dart';
import 'package:flutter/widgets.dart';

import '../state/window_backdrop.dart';
import '../state/workspace.dart';
import '../theme/style_sheet.dart';
import '../widgets/controls/base.dart' show ThemeScope;
import '../widgets/screen_dropper.dart' show windowPictureKey;
import '../widgets/wave.dart';

class LookFade extends StatefulWidget {
  final Workspace workspace;
  final Widget child;
  const LookFade({super.key, required this.workspace, required this.child});

  static Duration? wave(BuildContext context, {required Rect from}) =>
      context.findAncestorStateOfType<_LookFadeState>()?._startWave(from);

  @override
  State<LookFade> createState() => _LookFadeState();
}

class _LookFadeState extends State<LookFade> with TickerProviderStateMixin {
  /// The window's picture, which the colour picker's eyedropper reads too.
  final _boundary = windowPictureKey;
  late final _fade = AnimationController(vsync: this, value: 0);
  ui.Image? _was;

  late final _run = AnimationController(vsync: this);
  ui.Image? _waveWas, _waveSoft;
  ui.FragmentShader? _shader;
  WaveSpec? _spec;
  Offset? _touch;
  final _since = Stopwatch()..start();

  @override
  void initState() {
    super.initState();
    widget.workspace.beforeLookChange = _hold;
    _fade.addStatusListener((status) {
      if (status == AnimationStatus.dismissed) _drop();
    });
    _run.addStatusListener((status) {
      if (status == AnimationStatus.completed) _dropWave();
    });
  }

  ui.Image? _picture() {
    final box = _boundary.currentContext?.findRenderObject();
    if (box is! RenderRepaintBoundary || box.debugNeedsPaint) return null;
    return box.toImageSync(pixelRatio: MediaQuery.devicePixelRatioOf(context));
  }

  void _hold() {
    final spec = ThemeScope.of(context).motion.swap;
    if (spec.isStill) return;
    final was = _picture();
    if (was == null) return;
    _was?.dispose();
    setState(() => _was = was);
    _fade
      ..value = 1
      ..animateTo(0, duration: spec.duration, curve: spec.curve);
  }

  void _drop() {
    final was = _was;
    if (was == null) return;
    setState(() => _was = null);
    // Painted once more by the frame that drops it.
    WidgetsBinding.instance.addPostFrameCallback((_) => was.dispose());
  }

  Duration? _startWave(Rect source) {
    final scope = ThemeScope.of(context);
    final ground = context.findRenderObject();
    if (!scope.motion.carries ||
        !Wave.ready ||
        WindowBackdrop.showing ||
        ground is! RenderBox) {
      return null;
    }
    final shader = Wave.shader();
    final was = _picture();
    if (shader == null || was == null) {
      shader?.dispose();
      return null;
    }
    _dropWave();
    final t = scope.theme;
    final solid = StyleSheet.solid;
    final accent = HSLColor.fromColor(t.accent);
    Color turned(double by, [double lighter = 0]) => solid
        ? t.accent
        : accent
            .withHue((accent.hue + by) % 360)
            .withLightness((accent.lightness + lighter).clamp(0.0, 1.0))
            .toColor();
    final touch = _since.elapsedMilliseconds < 5000 ? _touch : null;
    final spec = WaveSpec(
      from: Rect.fromPoints(ground.globalToLocal(source.topLeft),
          ground.globalToLocal(source.bottomRight)),
      touch: touch == null || !source.inflate(8).contains(touch)
          ? null
          : ground.globalToLocal(touch),
      solid: solid,
      inks: [t.accent, turned(42, 0.1), turned(-34, 0.06)],
      ahead: turned(-52),
      behind: turned(62),
      dot: t.m.knob,
    );
    setState(() {
      _waveWas = was;
      _waveSoft = Wave.soften(was, MediaQuery.devicePixelRatioOf(context));
      _shader = shader;
      _spec = spec;
    });
    _run
      ..duration = WaveSpec.duration
      ..forward(from: 0);
    return WaveSpec.duration * WaveSpec.covered;
  }

  void _dropWave() {
    final (was, soft, shader) = (_waveWas, _waveSoft, _shader);
    if (was == null) return;
    setState(() {
      _waveWas = _waveSoft = _shader = _spec = null;
    });
    WidgetsBinding.instance.addPostFrameCallback((_) {
      was.dispose();
      soft?.dispose();
      shader?.dispose();
    });
  }

  @override
  void dispose() {
    if (widget.workspace.beforeLookChange == _hold) {
      widget.workspace.beforeLookChange = null;
    }
    _fade.dispose();
    _run.dispose();
    _was?.dispose();
    _waveWas?.dispose();
    _waveSoft?.dispose();
    _shader?.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final spec = _spec;
    return Stack(
      fit: StackFit.expand,
      children: [
        Listener(
          behavior: HitTestBehavior.translucent,
          onPointerDown: (event) {
            _touch = event.position;
            _since.reset();
          },
          child: RepaintBoundary(key: _boundary, child: widget.child),
        ),
        // Softened a little as it goes, so two different layouts read as
        // one changing rather than two laid over each other.
        if (_was case final was?)
          IgnorePointer(
            child: AnimatedBuilder(
              animation: _fade,
              builder: (context, picture) => ImageFiltered(
                imageFilter: ui.ImageFilter.blur(
                    sigmaX: (1 - _fade.value) * 3,
                    sigmaY: (1 - _fade.value) * 3),
                child: Opacity(opacity: _fade.value, child: picture),
              ),
              child: RawImage(image: was, fit: BoxFit.fill),
            ),
          ),
        if (spec != null)
          AnimatedBuilder(
            animation: _run,
            builder: (context, wave) => AbsorbPointer(
                absorbing: _run.value < WaveSpec.covered, child: wave),
            child: RepaintBoundary(
              child: CustomPaint(
                painter: WavePainter(
                  shader: _shader!,
                  was: _waveWas!,
                  soft: _waveSoft!,
                  spec: spec,
                  run: _run,
                ),
              ),
            ),
          ),
      ],
    );
  }
}
