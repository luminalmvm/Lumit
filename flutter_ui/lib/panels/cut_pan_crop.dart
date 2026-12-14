// The Cut timeline's Pan/Crop window, as Vegas has it: the clip's own
// picture with a box over it that marks the part of the picture the clip
// shows. Drag inside the box to pan, a handle to zoom, the knob above it to
// turn. Each gesture is written once, on release, as one undo step.
//
// The box is the clip's own Transform effect. With W by H the clip's picture
// in source pixels, a box centred on c, W/sx wide, H/sy high and turned by a
// writes anchor c, position (W/2, H/2), scale sx and sy in per cent and
// rotation -a, which fills the frame with what the box holds. The box drawn
// is always the true outline of what fills the frame, so with unequal scales
// and a turn it leans.
//
// A keyed value is written at the playhead, as Effect controls writes it. A
// value an expression drives is shown and not edited.

import 'dart:async';
import 'dart:math' as math;
import 'dart:ui' as ui;

import 'package:flutter/gestures.dart' show DragStartBehavior;
import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer/clip_transform.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/project_item.dart';
import 'package:provider/provider.dart';

import '../l10n/strings.dart';
import '../state/comp_time.dart';
import '../state/ui_state.dart';
import '../theme/theme.dart';
import '../widgets/controls.dart';
import 'clip_picture.dart';
import 'keyframe_controls_frb.dart' show scalarWithValueAt;
import 'transform_rows_frb.dart' show read, writeScalar;
import 'timeline_extras_frb.dart' show showMenuAt;
import 'viewer_tool_cursor.dart' show paintTwoPassStroke;

Future<void> showCutPanCrop(
  BuildContext context, {
  required CompositionReference comp,
  required LayerReference layer,
  required BridgeClip clip,
  required VoidCallback onChanged,
}) async {
  final frame =
      Provider.of<LumitUiState>(context, listen: false).playheadFrame.value;
  final source = clipPictureSource(comp, clip);
  final placement = clip.placementTransform ??
      context.read<LumitUiState>().model.placement(clip.id.toString())?.clip.placementTransform ??
      layer.getClips().where((item) => item.id == clip.id).firstOrNull?.placementTransform;
  if (placement == null) return;
  final canvas = comp.getSize();
  final still = await _still(layer, comp, clip, source, frame);
  if (!context.mounted) {
    still?.dispose();
    return;
  }
  await showLumitModal<void>(
    context: context,
    builder: (close) => _PanCrop(
      comp: comp,
      layer: layer,
      clip: clip,
      frame: frame,
      placement: placement,
      output: Size(canvas.width.toDouble(), canvas.height.toDouble()),
      still: still,
      onChanged: onChanged,
      onClose: () => close(null),
    ),
  );
}

/// The clip's picture at the playhead, or at its first frame when the
/// playhead is elsewhere.
Future<ui.Image?> _still(LayerReference layer, CompositionReference comp,
    BridgeClip clip, ItemReference? source, int frame) async {
  final start = clip.startFrame.toInt();
  double? along;
  if (frame > start && frame < clip.endFrame.toInt()) {
    final at = timeOfFrame(comp, frame);
    final from = timeOfFrame(comp, start);
    along =
        at.num.toInt() / at.den.toInt() - from.num.toInt() / from.den.toInt();
  }
  try {
    final still = switch (source) {
      ItemReference_Composition(:final field0) when clip.angle == null =>
        await field0.thumbnail(
          frame: comp.cutNestedFrame(
            layer: layer.internallayerId,
            clip: clip.id,
            frame: along == null ? start : frame,
          ),
          maxEdge: 960,
        ),
      _ => await layer.clipThumbnail(clip: clip.id, maxEdge: 960, along: along),
    };
    if (still == null || still.width == 0) return null;
    final done = Completer<ui.Image>();
    ui.decodeImageFromPixels(still.rgba, still.width, still.height,
        ui.PixelFormat.rgba8888, done.complete);
    return await done.future;
  } catch (_) {
    return null;
  }
}

/// The box: its centre in source pixels, and the Transform's scale as
/// fractions and its rotation in degrees.
typedef _Fit = ({double cx, double cy, double sx, double sy, double rot});

const _rows = [
  BridgeTransformProp.anchorX,
  BridgeTransformProp.anchorY,
  BridgeTransformProp.positionX,
  BridgeTransformProp.positionY,
  BridgeTransformProp.scaleX,
  BridgeTransformProp.scaleY,
  BridgeTransformProp.rotation,
];

enum _Grab { pan, scale, turn }

/// Where the source sits in the view: its top-left and pixels per source
/// pixel. A quarter of the picture's size is left round it, so a box zoomed
/// out past the edge can still be seen and caught.
({Offset at, double k}) _place(Size view, Size size) {
  final k = math.min(
      view.width / (size.width * 1.5), view.height / (size.height * 1.5));
  return (
    at: Offset(
        (view.width - size.width * k) / 2, (view.height - size.height * k) / 2),
    k: k,
  );
}

/// The source point the frame's offset [h] from its centre shows.
Offset _back(_Fit f, Offset h) {
  final r = f.rot * math.pi / 180;
  final (s, c) = (math.sin(r), math.cos(r));
  return Offset(f.cx + (c * h.dx + s * h.dy) / f.sx,
      f.cy + (-s * h.dx + c * h.dy) / f.sy);
}

class _PanCrop extends StatefulWidget {
  final CompositionReference comp;
  final LayerReference layer;
  final BridgeClip clip;
  final BridgePlacementTransform placement;
  final Size output;
  final int frame;
  Size get size => Size(placement.width, placement.height);
  final ui.Image? still;
  final VoidCallback onChanged;
  final VoidCallback onClose;

  const _PanCrop({
    required this.comp,
    required this.layer,
    required this.clip,
    required this.frame,
    required this.placement,
    required this.output,
    required this.still,
    required this.onChanged,
    required this.onClose,
  });

  @override
  State<_PanCrop> createState() => _PanCropState();
}

class _PanCropState extends State<_PanCrop> {
  static const _view = Size(640, 380);

  late _Fit _fit;

  /// Off when there is no Transform to write, or an expression drives it.
  bool _live = false;
  bool _lock = true;

  _Grab? _grab;
  (int, int) _handle = (0, 0);
  _Fit? _from;
  Offset _down = Offset.zero;
  MouseCursor _cursor = MouseCursor.defer;

  double get _w => widget.size.width;
  double get _h => widget.size.height;

  late BridgeTransform _transform;
  double get _outW => widget.output.width;
  double get _outH => widget.output.height;
  Offset get _centre => Offset(widget.placement.centre.$1, widget.placement.centre.$2);

  @override
  void initState() {
    super.initState();
    _transform = widget.placement.transform;
    _live = _rows.every((p) => read(_transform, p) is! BridgeScalar_Expression);
    final tf = _transform;
    final initial = (
      cx: _at(tf.anchorX), cy: _at(tf.anchorY),
      sx: _nonZero(_at(tf.scaleX) / 100), sy: _nonZero(_at(tf.scaleY) / 100),
      rot: _at(tf.rotation),
    );
    final c = _back(initial, _centre - Offset(_at(tf.positionX), _at(tf.positionY)));
    _fit = (cx: c.dx, cy: c.dy, sx: initial.sx, sy: initial.sy, rot: initial.rot);
  }

  @override
  void dispose() {
    widget.still?.dispose();
    super.dispose();
  }

  static double _nonZero(double v) =>
      v.abs() < 1e-4 ? (v.isNegative ? -1e-4 : 1e-4) : v;

  double _at(BridgeScalar s) => s is BridgeScalar_Static
      ? s.field0
      : sampledScalar(s, timeOfFrame(widget.comp, widget.frame));

  /// Write the box to the Transform as one op, touching only the rows that
  /// move.
  void _write() {
    if (!_live) return;
    final f = _fit;
    final want = [f.cx, f.cy, _centre.dx, _centre.dy, f.sx * 100, f.sy * 100, f.rot];
    final props = <BridgeTransformProp>[];
    final values = <BridgeScalar>[];
    var next = _transform;
    for (final (i, prop) in _rows.indexed) {
      final was = read(next, prop);
      if ((_at(was) - want[i]).abs() < 1e-4) continue;
      final value = scalarWithValueAt(was, want[i], widget.comp, widget.frame);
      next = writeScalar(next, prop, value);
      props.add(prop);
      values.add(value);
    }
    if (props.isEmpty) return;
    try {
      widget.layer.setTransforms(clip: widget.clip.id, props: props, values: values);
      _transform = next;
    } catch (_) {
      return;
    }
    widget.onChanged();
  }

  void _set(_Fit f, {bool write = false}) {
    setState(() => _fit = f);
    if (write) _write();
  }

  Offset _toView(Offset p) {
    final at = _place(_view, widget.size);
    return at.at + p * at.k;
  }

  Offset _toSource(Offset v) {
    final at = _place(_view, widget.size);
    return (v - at.at) / at.k;
  }

  List<(int, int)> get _handles => [
        for (final hx in const [-1, 0, 1])
          for (final hy in const [-1, 0, 1])
            if (hx != 0 || hy != 0) (hx, hy),
      ];

  Offset _handleAt(_Fit f, (int, int) h) =>
      _back(f, Offset(h.$1 * _outW / 2, h.$2 * _outH / 2));

  /// The turning knob, in view pixels: a little way out past the top edge.
  Offset _knob(_Fit f) {
    final top = _toView(_back(f, Offset(0, -_outH / 2)));
    final out = top - _toView(Offset(f.cx, f.cy));
    final d = out.distance;
    return top + (d < 1e-3 ? const Offset(0, -1) : out / d) * 18;
  }

  Path _outline(_Fit f) => Path()
    ..addPolygon([
      for (final h in const [(-1, -1), (1, -1), (1, 1), (-1, 1)])
        _toView(_handleAt(f, h)),
    ], true);

  ({_Grab grab, (int, int) handle})? _hit(Offset v) {
    if ((_knob(_fit) - v).distance <= 7) {
      return (grab: _Grab.turn, handle: (0, 0));
    }
    for (final h in _handles) {
      if ((_toView(_handleAt(_fit, h)) - v).distance <= 7) {
        return (grab: _Grab.scale, handle: h);
      }
    }
    if (_outline(_fit).contains(v)) return (grab: _Grab.pan, handle: (0, 0));
    return null;
  }

  void _start(Offset v) {
    final hit = _hit(v);
    _grab = hit?.grab;
    _handle = hit?.handle ?? (0, 0);
    _from = _fit;
    _down = _toSource(v);
  }

  void _move(Offset v) {
    final from = _from;
    final grab = _grab;
    if (from == null || grab == null) return;
    final p = _toSource(v);
    final centre = Offset(from.cx, from.cy);
    final d0 = _down - centre;
    final d = p - centre;
    switch (grab) {
      case _Grab.pan:
        final by = p - _down;
        _set((
          cx: from.cx + by.dx,
          cy: from.cy + by.dy,
          sx: from.sx,
          sy: from.sy,
          rot: from.rot,
        ));
      case _Grab.scale:
        // About the centre, as Vegas scales. Unlocked, each axis follows the
        // pointer along the source's own axes, which is the axis the
        // Transform scales along.
        double by(double now, double was, bool held) =>
            held && was.abs() > 1e-3 ? (now / was).abs() : 1;
        final k = d.distance / math.max(d0.distance, 1e-3);
        final (kx, ky) = _lock
            ? (k, k)
            : (
                by(d.dx, d0.dx, _handle.$1 != 0),
                by(d.dy, d0.dy, _handle.$2 != 0),
              );
        _set((
          cx: from.cx,
          cy: from.cy,
          sx: from.sx / math.max(kx, 1e-3),
          sy: from.sy / math.max(ky, 1e-3),
          rot: from.rot,
        ));
      case _Grab.turn:
        final turned =
            (math.atan2(d.dy, d.dx) - math.atan2(d0.dy, d0.dx)) * 180 / math.pi;
        _set((
          cx: from.cx,
          cy: from.cy,
          sx: from.sx,
          sy: from.sy,
          rot: from.rot - turned,
        ));
    }
  }

  void _end() {
    final moved = _grab != null && _from != _fit;
    _grab = null;
    _from = null;
    if (moved) _write();
  }

  void _hover(Offset v) {
    final next = switch (_hit(v)?.grab) {
      _Grab.pan => SystemMouseCursors.move,
      _Grab.scale => SystemMouseCursors.precise,
      _Grab.turn => SystemMouseCursors.grab,
      null => MouseCursor.defer,
    };
    if (next != _cursor) setState(() => _cursor = next);
  }

  void _width(num w, bool write) {
    final sx = _outW / math.max(1, w.toDouble());
    final sy = _lock ? _fit.sy * sx / _fit.sx : _fit.sy;
    _set((cx: _fit.cx, cy: _fit.cy, sx: sx, sy: sy, rot: _fit.rot),
        write: write);
  }

  void _height(num h, bool write) {
    final sy = _outH / math.max(1, h.toDouble());
    final sx = _lock ? _fit.sx * sy / _fit.sy : _fit.sx;
    _set((cx: _fit.cx, cy: _fit.cy, sx: sx, sy: sy, rot: _fit.rot),
        write: write);
  }

  Widget _field(LumitTheme t, String label, num value, String suffix,
          void Function(num v, bool write) set,
          {num min = -100000, int decimals = 1}) =>
      Expanded(
        child: Padding(
          padding: const EdgeInsetsDirectional.only(end: 6),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Text(label, style: t.small.copyWith(color: t.textMuted)),
              const SizedBox(height: 2),
              DragValueField(
                value: value,
                min: min,
                max: 100000,
                decimals: decimals,
                suffix: suffix,
                onChangeLive: (v) => set(v, false),
                onChangeEnd: (v) => set(v, true),
                onChanged: (v) => set(v, true),
              ),
            ],
          ),
        ),
      );

  void _menu(Offset at) {
    final f = _fit;
    final centred = f.cx == _w / 2 && f.cy == _h / 2;
    MenuRow row(void Function(void) close, String key, String label,
            VoidCallback run, {bool enabled = true, bool? ticked}) =>
        MenuRow(
          key: ValueKey<String>(key),
          enabled: enabled,
          onPressed: () {
            close(null);
            run();
          },
          child: MenuLabel(label, enabled: enabled, ticked: ticked),
        );
    showMenuAt<void>(
      context: context,
      position: at,
      width: 180,
      rows: (close) => [
        row(close, 'ctl-crop-fill', l10n.cutPanCropFill, _fill, ticked: false),
        row(
            close,
            'ctl-crop-centre',
            l10n.cutPanCropCentre,
            () => _set((
                  cx: _w / 2,
                  cy: _h / 2,
                  sx: f.sx,
                  sy: f.sy,
                  rot: f.rot,
                ), write: true),
            enabled: !centred,
            ticked: false),
        row(
            close,
            'ctl-crop-unturn',
            l10n.cutPanCropResetRotation,
            () => _set(
                (cx: f.cx, cy: f.cy, sx: f.sx, sy: f.sy, rot: 0), write: true),
            enabled: f.rot != 0,
            ticked: false),
        const MenuDivider(),
        row(close, 'ctl-crop-lock', l10n.cutPanCropLockAspect,
            () => setState(() => _lock = !_lock),
            ticked: _lock),
      ],
    );
  }

  void _fill() {
    final scale = math.max(_outW / _w, _outH / _h);
    _set((cx: _w / 2, cy: _h / 2, sx: scale, sy: scale, rot: 0), write: true);
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final f = _fit;
    final px = l10n.unitSymbolPx;
    final canvas = MouseRegion(
      cursor: _cursor,
      onHover: (e) => _hover(e.localPosition),
      child: GestureDetector(
        behavior: HitTestBehavior.opaque,
        onSecondaryTapDown: _live ? (d) => _menu(d.globalPosition) : null,
        dragStartBehavior: DragStartBehavior.down,
        onPanStart: (d) => _start(d.localPosition),
        onPanUpdate: (d) => _move(d.localPosition),
        onPanEnd: (_) => _end(),
        onPanCancel: () {
          final from = _from;
          _grab = null;
          _from = null;
          if (from != null) _set(from);
        },
        child: ClipRect(
          child: CustomPaint(
            size: _view,
            painter: _BoxPainter(
              theme: t,
              still: widget.still,
              source: Rect.fromPoints(
                  _toView(Offset.zero), _toView(Offset(_w, _h))),
              outline: _outline(f),
              handles: [for (final h in _handles) _toView(_handleAt(f, h))],
              top: _toView(_back(f, Offset(0, -_outH / 2))),
              knob: _knob(f),
            ),
          ),
        ),
      ),
    );
    final fields = Row(children: [
      _field(
          t,
          l10n.cutPanCropX,
          f.cx,
          px,
          (v, w) => _set(
              (cx: v.toDouble(), cy: f.cy, sx: f.sx, sy: f.sy, rot: f.rot),
              write: w)),
      _field(
          t,
          l10n.cutPanCropY,
          f.cy,
          px,
          (v, w) => _set(
              (cx: f.cx, cy: v.toDouble(), sx: f.sx, sy: f.sy, rot: f.rot),
              write: w)),
      _field(t, l10n.cutPanCropWidth, _outW / f.sx.abs(), px, _width, min: 1),
      _field(t, l10n.cutPanCropHeight, _outH / f.sy.abs(), px, _height, min: 1),
      _field(
          t,
          l10n.cutPanCropRotation,
          // Never a minus nought.
          f.rot == 0 ? 0 : -f.rot,
          l10n.unitSymbolDegrees,
          (v, w) => _set(
              (cx: f.cx, cy: f.cy, sx: f.sx, sy: f.sy, rot: -v.toDouble()),
              write: w)),
    ]);
    // Wide enough that the title, the picture, the fields and the foot all
    // stand on one left edge.
    return FloatSurface(
      width: _view.width + 2 * t.m.pad + 12,
      child: Padding(
        padding: const EdgeInsets.all(6),
        child: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Padding(
            padding: const EdgeInsets.only(bottom: 10),
            child: Row(
              children: [
                Expanded(child: Text(l10n.cutPanCropTitle, style: t.bodyPrimary)),
                Text(l10n.cutPanCropSourceSize('${_w.toInt()}', '${_h.toInt()}'),
                    style: t.small.copyWith(color: t.textMuted)),
              ],
            ),
          ),
          IgnorePointer(
            ignoring: !_live,
            child: Opacity(
              opacity: _live ? 1 : 0.5,
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  Center(child: canvas),
                  const SizedBox(height: 10),
                  fields,
                ],
              ),
            ),
          ),
          const SizedBox(height: 14),
          Row(
            children: [
              HouseCheckbox(
                value: _lock,
                label: l10n.cutPanCropLockAspect,
                onChanged: _live ? (v) => setState(() => _lock = v) : null,
              ),
              const Spacer(),
              HouseButton(
                onPressed: _live ? _fill : null,
                child: Text(l10n.cutPanCropFill),
              ),
              const SizedBox(width: 8),
              HouseButton(
                primary: true,
                autofocus: true,
                onPressed: widget.onClose,
                child: Text(l10n.close),
              ),
            ],
          ),
        ],
        ),
      ),
    );
  }
}

class _BoxPainter extends CustomPainter {
  final LumitTheme theme;
  final ui.Image? still;
  final Rect source;
  final Path outline;
  final List<Offset> handles;
  final Offset top;
  final Offset knob;

  _BoxPainter({
    required this.theme,
    required this.still,
    required this.source,
    required this.outline,
    required this.handles,
    required this.top,
    required this.knob,
  });

  @override
  void paint(Canvas canvas, Size size) {
    final t = theme;
    canvas.drawRect(Offset.zero & size, Paint()..color = t.m.surround);
    final image = still;
    if (image == null) {
      canvas.drawRect(source, Paint()..color = t.m.raised);
    } else {
      canvas.drawImageRect(
        image,
        Rect.fromLTWH(0, 0, image.width.toDouble(), image.height.toDouble()),
        source,
        Paint()..filterQuality = FilterQuality.medium,
      );
    }
    canvas.drawRect(
        source,
        Paint()
          ..style = PaintingStyle.stroke
          ..color = t.m.lineStrong);
    paintTwoPassStroke(t.m.sunk, t.m.ink, (paint) {
      canvas.drawPath(outline, paint);
      canvas.drawLine(top, knob, paint);
      canvas.drawCircle(knob, 4, paint);
      for (final h in handles) {
        canvas.drawRect(Rect.fromCenter(center: h, width: 7, height: 7), paint);
      }
    });
  }

  @override
  bool shouldRepaint(_BoxPainter old) =>
      old.outline != outline || old.still != still || old.theme != theme;
}
