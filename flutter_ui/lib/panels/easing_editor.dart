// The easing editor: a unit box you shape an ease in, and a button that stamps
// it onto the selected keyframes (docs/07 §5.3 and §5.4).
//
// The graph editor shapes one span at a time, in the units that span happens
// to use. This is the same shape drawn once, in the abstract: the travel runs
// left to right across the box, from nothing done to all done, and the two
// handles bend it. Because the box is unitless the shape is reusable, and
// Apply puts it on every span the selection covers, whatever those spans move
// by (`applyEasingToSelection`).
//
// **One editor, shown two ways**. By default it is the Easing panel
// (`easing_panel_frb.dart`), which stays on screen while the selection changes
// underneath it. Settings ▸ Interface ▸ Editing turns it back into a popup that
// opens from the graph's own bottom bar. [EasingEditor] is the body both show:
// the panel gives it a height to fill, so the box and its buttons stay put and
// only the library scrolls, and the popup gives it none.
//
// **Shapes of your own.** Save keeps the drawn curve under a name, and it then
// stands in the library after the ones that ship, applying by the same road.
// Those belong to the person rather than to the project, so they live beside
// the settings file (`state/custom_easings.dart`).

import '../state/os_keys.dart';
import 'dart:math' as math;

import 'package:flutter/foundation.dart';
import 'package:flutter/gestures.dart' show kPrimaryButton;
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/src/rust/api/effect/dynamic_side.dart';

import '../icons/lumit_icons.dart';
import '../l10n/strings.dart';
import '../state/custom_easings.dart';
import '../state/file_dialogs.dart'
    show pickEasingsSaveLocation, pickEasingsToOpen;
import '../theme/theme.dart';
import '../widgets/controls.dart';
import '../widgets/drag_escape.dart';
import 'dynamic_ease.dart';
import 'easing_curve.dart';
import 'easing_painters.dart';
import 'graph_maths.dart' show minTangentReach;
import 'key_ease_fields.dart' show DynamicLabels, DynamicSideWells;
import 'timeline_extras_frb.dart' show Segment, SegmentOption, showMenuAt;

/// A preset's shown name. Kept beside the editor rather than in
/// `easing_curve.dart` so the maths stays free of the locale.
String easingPresetName(String id) => switch (id) {
      'easy' => l10n.easeEasy,
      'slowStart' => l10n.easingSlowStart,
      'slowFinish' => l10n.easingSlowFinish,
      'heavy' => l10n.easingHeavy,
      'snap' => l10n.easingSnap,
      'sineIn' => l10n.easingSineIn,
      'sineOut' => l10n.easingSineOut,
      'sineInOut' => l10n.easingSineInOut,
      'quadIn' => l10n.easingQuadIn,
      'quadOut' => l10n.easingQuadOut,
      'quadInOut' => l10n.easingQuadInOut,
      'cubicIn' => l10n.easingCubicIn,
      'cubicOut' => l10n.easingCubicOut,
      'cubicInOut' => l10n.easingCubicInOut,
      'quartIn' => l10n.easingQuartIn,
      'quartOut' => l10n.easingQuartOut,
      'quartInOut' => l10n.easingQuartInOut,
      'expoIn' => l10n.easingExpoIn,
      'expoOut' => l10n.easingExpoOut,
      'expoInOut' => l10n.easingExpoInOut,
      'backIn' => l10n.easingBackIn,
      'backOut' => l10n.easingBackOut,
      _ => l10n.easingBackInOut,
    };

String dynamicShapeName(BridgeDynamicKind kind, BridgeEaseDirection direction) =>
    switch ((kind, direction)) {
      (BridgeDynamicKind.bounce, BridgeEaseDirection.in_) => l10n.easingBounceIn,
      (BridgeDynamicKind.bounce, BridgeEaseDirection.out) =>
        l10n.easingBounceOut,
      (BridgeDynamicKind.bounce, BridgeEaseDirection.inOut) =>
        l10n.easingBounceInOut,
      (BridgeDynamicKind.elastic, BridgeEaseDirection.in_) =>
        l10n.easingElasticIn,
      (BridgeDynamicKind.elastic, BridgeEaseDirection.out) =>
        l10n.easingElasticOut,
      (BridgeDynamicKind.elastic, BridgeEaseDirection.inOut) =>
        l10n.easingElasticInOut,
      (BridgeDynamicKind.back, BridgeEaseDirection.in_) => l10n.easingBackIn,
      (BridgeDynamicKind.back, BridgeEaseDirection.out) => l10n.easingBackOut,
      (BridgeDynamicKind.back, BridgeEaseDirection.inOut) =>
        l10n.easingBackInOut,
    };

const _basics = ['easy', 'slowStart', 'slowFinish', 'heavy', 'snap'];

const _families = ['sine', 'quad', 'cubic', 'quart', 'expo', 'back'];

EasingCurve _presetCurve(String id) =>
    easingPresets.firstWhere((p) => p.id == id).curve;

/// Side room: enough for a knob at x = 0 or x = 1 to be drawn whole.
const double _marginX = 14;

const double _grabRadius = 14;

/// The unit box is wider than it is tall, as a graph is. Its height is this
/// share of its width, unless the panel is too short to give it that.
const double _boxAspect = 0.55;
const double _boxMinHeight = 56;

const double _popupWidth = 236;

const double _previewHeight = 16;

/// A panel shorter than this scrolls as one, rather than squeezing the
/// library to nothing under a box that will not shrink.
const double _pinnedMinHeight = 380;

const double _sideBySideMinWidth = 520;

const double _gap = 6;

/// Where the unit box sits inside the drawing. The drawing is the box plus
/// room above and below for overshoot, sized from [easingHandleReach] so a
/// handle at the very limit still draws, and can still be taken hold of.
class _Geometry {
  final double width;
  final Rect box;
  final double height;

  const _Geometry._(this.width, this.height, this.box);

  factory _Geometry.fit(double width, double maxHeight, {bool rails = false}) {
    final across = width - 2 * _marginX;
    final tallest = maxHeight / (1 + 2 * easingHandleReach);
    final h = (across * _boxAspect)
        .clamp(_boxMinHeight, tallest < _boxMinHeight ? _boxMinHeight : tallest)
        .toDouble();
    final height = h * (1 + 2 * easingHandleReach);
    final top = rails ? 10.0 : 0.0;
    final bottom = rails ? easingRailWidth : 0.0;
    final left = rails ? easingRailWidth : _marginX;
    final inner = (height - top - bottom) / (1 + 2 * easingHandleReach);
    return _Geometry._(
      width,
      height,
      Rect.fromLTWH(left, top + inner * easingHandleReach,
          width - left - _marginX, inner),
    );
  }
}

/// Open the easing editor at [position] as a popup, and call [onApply] with
/// the shape each time Apply is pressed. It stays up across an Apply, and
/// closes on Close or a click outside it.
Future<void> showEasingPopup({
  required BuildContext context,
  required Offset position,
  required ApplyEasing onApply,
  EasingCurve? initial,
}) =>
    showLumitPopup<void>(
      context: context,
      position: position,
      builder: (close) => Builder(builder: (context) {
        final t = ThemeScope.of(context).theme;
        return Container(
          decoration: BoxDecoration(
            color: t.surface2,
            borderRadius: BorderRadius.circular(t.tokens.rLg),
            border: Border.all(color: t.hairlineStrong),
          ),
          child: SizedBox(
            width: _popupWidth + 16,
            child: EasingEditor(
              onApply: onApply,
              initial: initial,
              onClose: () => close(null),
            ),
          ),
        );
      }),
    );

/// The editor body: the box, its numbers and buttons, and the library.
///
/// [onClose] null means there is no Close button. [onApply] null means Apply
/// is there but greyed, with [whyNot] as its tip. [span] is the shape of the
/// selected keys, for the Read button; null leaves the button out.
/// [footer] stands under the buttons, where the panel puts the selected key.
class EasingEditor extends StatefulWidget {
  final ApplyEasing? onApply;
  final EasingCurve? initial;
  final VoidCallback? onClose;
  final String? whyNot;
  final ValueListenable<EasingCurve?>? span;
  final Widget? footer;

  const EasingEditor({
    super.key,
    required this.onApply,
    this.initial,
    this.onClose,
    this.whyNot,
    this.span,
    this.footer,
  });

  @override
  State<EasingEditor> createState() => _EasingEditorState();
}

class _EasingEditorState extends State<EasingEditor>
    with SingleTickerProviderStateMixin {
  late EasingCurve _curve = widget.initial ?? easingPresets.first.curve;

  final _remembered = <BridgeDynamicKind?, EasingCurve>{};
  final _escape = DragEscape();
  EasingCurve? _before;
  Offset _grabOffset = Offset.zero;

  BridgeDynamicKind? get _family => switch (_curve) {
    DynamicEasingCurve(:final side) => side.kind,
    _ => null,
  };

  bool get _dynamic => _curve is DynamicEasingCurve;

  EasingCurve get _resetCurve => switch (_curve) {
    DynamicEasingCurve(:final side) =>
      DynamicEasingCurve(defaultDynamicSide(side.kind, side.direction)),
    _ => easingPresets.first.curve,
  };

  /// Which handle the pointer has hold of, or is over: 1, 2 or null.
  int? _dragging;
  int? _hovering;

  /// Apply as you shape: a handle let go, a number typed or Reverse applies
  /// at once, as a preset does.
  bool _live = false;

  /// Which library tab is open: null until one is picked, which opens on
  /// your own shapes when there are any.
  bool? _yours;

  /// What the name field is for: null when it is not there, the empty string
  /// for saving the drawn shape, a saved shape's name for renaming that one.
  String? _naming;

  final TextEditingController _nameField = TextEditingController();

  late final AnimationController _play = AnimationController(
    vsync: this,
    duration: const Duration(milliseconds: 1200),
  );

  bool _over = false;

  double get _time => math.min(1.0, _play.value / 0.75);

  _Geometry _geom = _Geometry.fit(_popupWidth, 200);

  final ValueNotifier<String?> _hoveredTile = ValueNotifier(null);

  String? get _curveName {
    if (_curve case DynamicEasingCurve(:final side)) {
      final handle = _dragging ?? _hovering;
      if (handle != null) return side.handleLabel(handle);
      return dynamicShapeName(side.kind, side.direction);
    }
    for (final id in [
      ..._basics,
      for (final family in _families)
        for (final variant in const ['In', 'Out', 'InOut']) '$family$variant',
    ]) {
      if (_presetCurve(id) == _curve) return easingPresetName(id);
    }
    for (final saved in CustomEasings.all) {
      if (saved.curve == _curve) return saved.name;
    }
    return null;
  }

  @override
  void dispose() {
    _escape.dispose();
    _play.dispose();
    _nameField.dispose();
    _hoveredTile.dispose();
    super.dispose();
  }

  void _show(EasingCurve curve) {
    setState(() {
      _remembered[_family] = _curve;
      _curve = curve;
    });
    _play.value = 0;
    _preview();
  }

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    if (!loops(context)) _play.stop();
  }

  void _preview() {
    if (ThemeScope.of(context).motion.isStill ||
        (MediaQuery.maybeDisableAnimationsOf(context) ?? false)) {
      return;
    }
    if (_over && loops(context)) {
      _play.repeat();
    } else {
      _play.forward();
    }
  }

  void _point(bool over) {
    _over = over;
    if (over) {
      _preview();
    } else if (_play.isAnimating) {
      _play.forward();
    }
  }

  void _applyIfLive() {
    if (_live) widget.onApply?.call(_curve, EaseSides.both);
  }

  void _startNaming(String forName) => setState(() {
        _naming = forName;
        _nameField.text = forName;
      });

  void _commitName() {
    final job = _naming;
    if (job == null) return;
    setState(() {
      if (job.isEmpty) {
        if (CustomEasings.add(_nameField.text, _curve) != null) _yours = true;
      } else {
        CustomEasings.rename(job, _nameField.text);
      }
      _naming = null;
    });
  }

  /// A control point in the drawing's coordinates. y is flipped: the curve
  /// rises as the value completes, and screen y grows downward.
  Offset? _pointOf(int handle) {
    final b = _geom.box;
    if (_curve case final DynamicEasingCurve c) return dynamicHandle(c, b, handle);
    final x = handle == 1 ? _curve.x1 : _curve.x2;
    final y = handle == 1 ? _curve.y1 : _curve.y2;
    return Offset(b.left + x * b.width, b.bottom - y * b.height);
  }

  int? _handleAt(Offset local) {
    final first = _pointOf(1);
    final d1 = first == null ? double.infinity : (local - first).distance;
    final d2 = (local - _pointOf(2)!).distance;
    if (d1 > _grabRadius && d2 > _grabRadius) return null;
    return d1 <= d2 ? 1 : 2;
  }

  void _grab(Offset local) {
    final handle = _handleAt(local);
    if (handle == null) return;
    _before = _curve;
    _grabOffset = local - _pointOf(handle)!;
    _escape.begin(_cancel);
    setState(() => _dragging = handle);
  }

  /// Shift snaps to twentieths, Alt mirrors the other handle round the
  /// middle, which keeps an in out shape even.
  void _drag(Offset local) {
    final handle = _dragging;
    if (handle == null) return;
    final b = _geom.box;
    local -= _grabOffset;
    if (_before case DynamicEasingCurve(:final side)) {
      final bounds = dynamicHandleBounds(b);
      final unit = handle == 1
          ? (local.dx - bounds.left) / bounds.width
          : (bounds.bottom - local.dy) / bounds.height;
      final next = side.adjusted(handle, unit,
          snap: HardwareKeyboard.instance.isShiftPressed);
      setState(() => _curve = DynamicEasingCurve(next));
      return;
    }
    var x = (local.dx - b.left) / b.width;
    var y = (b.bottom - local.dy) / b.height;
    final keys = HardwareKeyboard.instance;
    if (keys.isShiftPressed) {
      x = (x * 20).round() / 20;
      y = (y * 20).round() / 20;
    }
    var c = _curve.withHandle(first: handle == 1, x: x, y: y);
    if (keys.isAltPressed) {
      c = handle == 1
          ? EasingCurve(c.x1, c.y1, 1 - c.x1, 1 - c.y1)
          : EasingCurve(1 - c.x2, 1 - c.y2, c.x2, c.y2);
    }
    setState(() => _curve = c);
  }

  void _cancel() {
    if (_before case final original?) {
      setState(() {
        _curve = original;
        _before = null;
        _dragging = null;
      });
    }
  }

  void _release() {
    if (!_escape.end() || _dragging == null) return;
    final changed = _before != _curve;
    _before = null;
    setState(() => _dragging = null);
    if (!changed) return;
    _show(_curve);
    _applyIfLive();
  }

  EasingCurve _directed(EasingCurve curve, EaseSides sides) {
    if (curve is! DynamicEasingCurve || sides == EaseSides.both) return curve;
    return DynamicEasingCurve(curve.side.withValues(
      direction: sides == EaseSides.into ? BridgeEaseDirection.in_ : BridgeEaseDirection.out,
    ));
  }

  String _applyLabel(EasingCurve curve, EaseSides sides, String label) {
    if (curve is! DynamicEasingCurve || sides == EaseSides.both) return label;
    return dynamicShapeName(curve.side.kind,
        sides == EaseSides.into ? BridgeEaseDirection.in_ : BridgeEaseDirection.out);
  }

  void _applyCurve(EasingCurve curve, EaseSides sides) {
    final directed = _directed(curve, sides);
    if (_curve != directed) _show(directed);
    widget.onApply?.call(directed, directed is DynamicEasingCurve ? EaseSides.both : sides);
  }

  String _copyText(EasingCurve c) => c is DynamicEasingCurve
      ? SavedEasing.copyDynamic(c) : 'cubic-bezier(${[
        c.x1,
        c.y1,
        c.x2,
        c.y2
      ].map((v) => v.toStringAsFixed(2)).join(', ')})';

  Future<void> _paste() async {
    final text = (await Clipboard.getData(Clipboard.kTextPlain))?.text ?? '';
    if (!mounted) return;
    if (text.trimLeft().startsWith('{')) {
      final pasted = SavedEasing.pasteDynamic(text);
      if (pasted != null) {
        _show(pasted);
        _applyIfLive();
      }
      return;
    }
    final n = RegExp(r'-?\d*\.?\d+')
        .allMatches(text)
        .map((m) => double.parse(m[0]!))
        .toList();
    if (n.length != 4 || !mounted) return;
    _show(EasingCurve(n[0], n[1], n[2], n[3]));
    _applyIfLive();
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    return LayoutBuilder(builder: (context, c) {
      if (!c.hasBoundedHeight) {
        return Padding(
          padding: const EdgeInsets.all(8),
          child: SizedBox(
            width: _popupWidth,
            child: Column(
              mainAxisSize: MainAxisSize.min,
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                ..._editor(t, _popupWidth, 210),
                const SizedBox(height: _gap),
                ConstrainedBox(
                  constraints: const BoxConstraints(maxHeight: 220),
                  child: SingleChildScrollView(child: _library(t, _popupWidth)),
                ),
              ],
            ),
          ),
        );
      }
      final w = c.maxWidth - 16;
      final h = c.maxHeight - 16;
      final footer = widget.footer;
      if (w >= _sideBySideMinWidth && w >= h * 1.25) {
        final left = (w * 0.42).clamp(240.0, 380.0).toDouble();
        return Padding(
          padding: const EdgeInsets.all(8),
          child: Row(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              SizedBox(
                width: left,
                child: SingleChildScrollView(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.stretch,
                    children: [
                      ..._editor(t, left, h - 76),
                      if (footer != null) footer,
                    ],
                  ),
                ),
              ),
              const SizedBox(width: 10),
              Container(width: 1, color: t.hairline),
              const SizedBox(width: 10),
              Expanded(
                child: SingleChildScrollView(
                  child: Align(
                    alignment: Alignment.topLeft,
                    child: LayoutBuilder(
                        builder: (context, lc) => _library(t, lc.maxWidth)),
                  ),
                ),
              ),
            ],
          ),
        );
      }
      if (h < _pinnedMinHeight) {
        return SingleChildScrollView(
          child: Padding(
            padding: const EdgeInsets.all(8),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                ..._editor(t, w, 220),
                if (footer != null) footer,
                const SizedBox(height: _gap),
                _library(t, w),
              ],
            ),
          ),
        );
      }
      return Padding(
        padding: const EdgeInsets.fromLTRB(8, 8, 8, 0),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            ..._editor(t, w, h * 0.38),
            Expanded(
              child: SingleChildScrollView(
                child: Padding(
                  padding: const EdgeInsets.only(bottom: 8),
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.stretch,
                    children: [
                      if (footer != null) footer,
                      _library(t, w),
                    ],
                  ),
                ),
              ),
            ),
          ],
        ),
      );
    });
  }

  Widget _familiesBar(LumitTheme t) {
    final choices = <BridgeDynamicKind?, String>{
      null: l10n.easingBezierFamily,
      BridgeDynamicKind.bounce: l10n.easingBounceFamily,
      BridgeDynamicKind.elastic: l10n.easingElasticFamily,
      BridgeDynamicKind.back: l10n.easingBackFamily,
    };
    return Segment(
      tall: t.density.laneRow.clamp(24.0, 30.0),
      children: [
        for (final choice in choices.entries)
          Expanded(
            child: SegmentOption(
              key: ValueKey('easing-family-${choice.key?.name ?? 'bezier'}'),
              focusable: true,
              horizontalPadding: 3,
              active: _family == choice.key,
              onTap: () {
                final kind = choice.key;
                if (kind == _family) return;
                _show(_remembered[kind] ?? (kind == null ? easingPresets.first.curve :
                    DynamicEasingCurve(defaultDynamicSide(kind, BridgeEaseDirection.out))));
              },
              child: Text(choice.value, maxLines: 1, overflow: TextOverflow.ellipsis,
                  style: t.small.copyWith(
                      color: _family == choice.key ? t.textPrimary : t.textSecondary)),
            ),
          ),
      ],
    );
  }

  List<Widget> _editor(LumitTheme t, double width, double maxHeight) {
    final g = _geom = _Geometry.fit(width, maxHeight, rails: _dynamic);
    final apply = widget.onApply;
    return [
      _familiesBar(t),
      const SizedBox(height: _gap),
      // The empty drag handlers put the box in the gesture arena, where it
      // beats a scroll view round it: a handle drag must shape the curve, not
      // scroll it away. The Listener does the work, from the first pointer-down.
      HouseContextMenu(
        itemBuilder: (close) => [
          for (final (label, sides) in [
            (l10n.apply, EaseSides.both),
            (l10n.easingApplyIn, EaseSides.into),
            (l10n.easingApplyOut, EaseSides.outOf),
          ])
            MenuRow(
              enabled: apply != null,
              onPressed: () {
                close();
                _applyCurve(_curve, sides);
              },
              child: MenuLabel(_applyLabel(_curve, sides, label), enabled: apply != null),
            ),
          const MenuDivider(),
          MenuRow(
            onPressed: () {
              close();
              Clipboard.setData(ClipboardData(text: _copyText(_curve)));
            },
            child: MenuLabel(_dynamic ? l10n.menuCopy : l10n.easingCopyCss),
          ),
          MenuRow(
            onPressed: () {
              close();
              _paste();
            },
            child: MenuLabel(l10n.menuPaste),
          ),
          const MenuDivider(),
          MenuRow(
            onPressed: () {
              close();
              _show(_curve.reversed);
              _applyIfLive();
            },
            child: MenuLabel(l10n.easingReverse),
          ),
          MenuRow(
            onPressed: () {
              close();
              _startNaming('');
            },
            child: MenuLabel(l10n.easingSaveEllipsis),
          ),
          MenuRow(
            enabled: _curve != _resetCurve,
            onPressed: () {
              close();
              _show(_resetCurve);
              _applyIfLive();
            },
            child: MenuLabel(l10n.reset, enabled: _curve != _resetCurve),
          ),
        ],
        child: MouseRegion(
          cursor: switch (_dragging ?? _hovering) {
            null => MouseCursor.defer,
            1 when _dynamic => SystemMouseCursors.resizeLeftRight,
            2 when _dynamic => SystemMouseCursors.resizeUpDown,
            _ => SystemMouseCursors.grab,
          },
          onHover: (e) {
            final over = _handleAt(e.localPosition);
            if (over != _hovering) setState(() => _hovering = over);
          },
          onEnter: (_) => _point(true),
          onExit: (_) {
            _point(false);
            if (_hovering != null) setState(() => _hovering = null);
          },
          child: GestureDetector(
            supportedDevices: dragDevices,
            behavior: HitTestBehavior.opaque,
            onVerticalDragUpdate: (_) {},
            onHorizontalDragUpdate: (_) {},
            child: Listener(
              key: const ValueKey('easing-box'),
              onPointerDown: (e) {
                if (e.buttons == kPrimaryButton) _grab(e.localPosition);
              },
              onPointerMove: (e) => _drag(e.localPosition),
              onPointerUp: (_) => _release(),
              onPointerCancel: (_) { _escape.end(); _cancel(); },
              child: AnimatedBuilder(
                animation: _play,
                builder: (context, _) => CustomPaint(
                  size: Size(g.width, g.height),
                  painter: EasingBoxPainter(
                    curve: _curve,
                    box: g.box,
                    theme: t,
                    lit: _dragging ?? _hovering,
                    playhead: _play.isAnimating ? _time : null,
                  ),
                ),
              ),
            ),
          ),
        ),
      ),
      MouseRegion(
        onEnter: (_) => _point(true),
        onExit: (_) => _point(false),
        child: AnimatedBuilder(
          animation: _play,
          builder: (context, _) => CustomPaint(
            key: const ValueKey('easing-preview'),
            size: Size(g.width, _previewHeight),
            painter: EasingPreviewPainter(
              curve: _curve,
              box: g.box,
              theme: t,
              time: _play.isAnimating ? _time : 0,
            ),
          ),
        ),
      ),
      const SizedBox(height: _gap),
      _numbers(t),
      const SizedBox(height: _gap),
      Row(
        children: [
          if (widget.span != null)
            ValueListenableBuilder<EasingCurve?>(
              valueListenable: widget.span!,
              builder: (context, span, _) => _iconButton(
                t,
                key: 'easing-read',
                glyph: LumitIcons.eyedropper,
                tip: l10n.easingRead,
                onPressed: span == null ? null : () => _show(span),
              ),
            ),
          _iconButton(
            t,
            key: 'easing-reverse',
            glyph: LumitIcons.loop,
            tip: l10n.easingReverse,
            onPressed: () {
              _show(_curve.reversed);
              _applyIfLive();
            },
          ),
          _iconButton(
            t,
            key: 'easing-live',
            glyph: glyphFor(LumitIcons.link, on: _live),
            tip: l10n.easingLiveApply,
            active: _live,
            onPressed: () => setState(() => _live = !_live),
          ),
          _iconButton(
              t,
              key: 'easing-save',
              glyph: LumitIcons.star,
              tip: l10n.easingSaveEllipsis,
              onPressed: () => _startNaming(''),
            ),
          Builder(
            builder: (button) => _iconButton(
              t,
              key: 'easing-more',
              glyph: LumitIcons.more,
              tip: l10n.easingMore,
              onPressed: () => _showMore(t, button),
            ),
          ),
          if (width < 280)
            const Spacer()
          else
            Expanded(
              child: Padding(
                padding: const EdgeInsets.symmetric(horizontal: _gap),
                child: ValueListenableBuilder<String?>(
                  valueListenable: _hoveredTile,
                  builder: (context, hovered, _) => Text(
                    hovered ?? _curveName ?? '',
                    key: const ValueKey('easing-name-label'),
                    textAlign: TextAlign.end,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: t.small.copyWith(color: t.textMuted),
                  ),
                ),
              ),
            ),
          if (widget.onClose != null) ...[
            HouseButton(
              small: true,
              onPressed: widget.onClose,
              child: Text(l10n.close, style: t.small),
            ),
            const SizedBox(width: _gap),
          ],
          _maybeTip(
            apply == null ? widget.whyNot : null,
            HouseButton(
              key: const ValueKey('easing-apply'),
              small: true,
              onPressed:
                  apply == null ? null : () => apply(_curve, EaseSides.both),
              child: Text(l10n.apply,
                  style: t.small.copyWith(
                      color: apply == null ? t.textDisabled : t.textPrimary)),
            ),
          ),
        ],
      ),
      if (_naming != null) ...[
        const SizedBox(height: _gap),
        HouseTextField(
          key: const ValueKey('easing-name'),
          controller: _nameField,
          width: width,
          autofocus: true,
          hint: l10n.easingNameYours,
          onSubmitted: (_) => _commitName(),
          onTapOutside: _commitName,
          onCancelled: () => setState(() => _naming = null),
        ),
      ],
      const SizedBox(height: _gap),
    ];
  }

  void _showMore(LumitTheme t, BuildContext button) {
    final box = button.findRenderObject();
    if (box is! RenderBox) return;
    Widget row(String label, Future<void> Function() run, VoidCallback close) =>
        MenuRow(
          onPressed: () {
            close();
            run();
          },
          child: Text(label, style: t.small),
        );
    showMenuAt<void>(
      context: context,
      position: box.localToGlobal(Offset(0, box.size.height)),
      rows: (close) => [
        row(l10n.easingImport, () async {
          final path = await pickEasingsToOpen();
          if (path != null && CustomEasings.importFrom(path) > 0 && mounted) {
            setState(() => _yours = true);
          }
        }, () => close(null)),
        if (CustomEasings.all.isNotEmpty)
          row(l10n.easingExport, () async {
            final path = await pickEasingsSaveLocation();
            if (path != null) CustomEasings.exportTo(path);
          }, () => close(null)),
      ],
    );
  }

  Widget _maybeTip(String? tip, Widget child) =>
      tip == null ? child : LumitTooltip(message: tip, child: child);

  Widget _iconButton(
    LumitTheme t, {
    required String key,
    required String glyph,
    required String tip,
    required VoidCallback? onPressed,
    bool active = false,
  }) =>
      LumitTooltip(
        message: tip,
        child: HouseButton(
          key: ValueKey(key),
          small: true,
          frameless: true,
          active: active,
          padding: const EdgeInsets.all(3),
          onPressed: onPressed,
          child: ToggleGlyph(
            glyph,
            colour: onPressed == null
                ? t.textDisabled
                : active
                    ? t.textPrimary
                    : t.textSecondary,
          ),
        ),
      );

  /// Each handle's point in the box, to read off or type: x is how far it
  /// reaches along the time, y how high it lifts. The two pairs stand apart,
  /// and they read in the order the handles do along the curve.
  Widget _numbers(LumitTheme t) {
    if (_curve case DynamicEasingCurve(:final side)) {
      return DynamicSideWells(
        side: side,
        keyPrefix: 'easing',
        showHandles: true,
        activeHandle: _dragging ?? _hovering,
        onChanged: (next) {
          _show(DynamicEasingCurve(next));
          _applyIfLive();
        },
      );
    }
    final defaults = _resetCurve;
    Widget field(String key, String tip, double value, double initial, double min, double max,
            EasingCurve Function(double v) next) =>
        Expanded(
          child: LumitTooltip(
            message: l10n.easingResetValue(tip, initial.toStringAsFixed(2)),
            child: DragValueField(
              key: ValueKey(key),
              value: value,
              min: min,
              max: max,
              decimals: 2,
              speed: 0.01,
              resetTo: initial,
              doubleTapReset: true,
              onChanged: (v) {
                _show(next(v.toDouble()));
                _applyIfLive();
              },
            ),
          ),
        );
    final c = _curve;
    const reach = easingHandleReach;
    return Row(
      children: [
        field('easing-x1', l10n.graphEaseOut, c.x1, defaults.x1, minTangentReach, 1,
            (v) => EasingCurve(v, c.y1, c.x2, c.y2)),
        const SizedBox(width: 2),
        field('easing-y1', l10n.graphEaseOut, c.y1, defaults.y1, -reach, 1 + reach,
            (v) => EasingCurve(c.x1, v, c.x2, c.y2)),
        const SizedBox(width: _gap + 4),
        field('easing-x2', l10n.graphEaseIn, c.x2, defaults.x2, 0, 1 - minTangentReach,
            (v) => EasingCurve(c.x1, c.y1, v, c.y2)),
        const SizedBox(width: 2),
        field('easing-y2', l10n.graphEaseIn, c.y2, defaults.y2, -reach, 1 + reach,
            (v) => EasingCurve(c.x1, c.y1, c.x2, v)),
      ],
    );
  }

  /// The library, in two tabs: the shapes that ship and the person's own. The
  /// tabs only show once something is saved, and open on your own when there
  /// is any, so someone who only uses theirs never scrolls past the rest.
  ///
  /// **A click is an apply.** A tile loads its shape into the box and presses
  /// the same road Apply does, so easing a selection is one click. Shift or
  /// Ctrl eases one side only ([EaseSides]). While there is nowhere to send a
  /// shape a click only loads.
  Widget _library(LumitTheme t, double available) {
    // Past this a wider panel only stretches the thumbnails.
    final width = available.clamp(0.0, 480.0).toDouble();
    final saved = CustomEasings.all.where((s) {
      final curve = s.curve;
      return curve is DynamicEasingCurve ? curve.side.kind == _family : !_dynamic;
    }).toList();
    final yours = saved.isNotEmpty && (_yours ?? true);
    Widget tab(String key, String label, bool on) => HouseButton(
          key: ValueKey(key),
          small: true,
          active: on,
          onPressed: () => setState(() => _yours = key == 'easing-tab-yours'),
          child: Text(label,
              style: t.small.copyWith(color: on ? t.textPrimary : null)),
        );
    return SizedBox(
      width: width,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          if (saved.isNotEmpty) ...[
            Row(
              children: [
                tab('easing-tab-built-in', l10n.easingBuiltIn, !yours),
                const SizedBox(width: 3),
                tab('easing-tab-yours', l10n.easingYours, yours),
              ],
            ),
            const SizedBox(height: _gap),
          ],
          yours
              ? _saved(t, width, saved)
              : _dynamic ? _dynamicTiles(t, width) : _builtIn(t, width),
        ],
      ),
    );
  }

  Widget _builtIn(LumitTheme t, double width) {
    final cell = (width - 2 * _gap) / 3;
    final thumb = (cell * 0.34).clamp(22.0, 38.0).toDouble();
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Row(
          children: [
            for (final id in _basics) ...[
              if (id != _basics.first) const SizedBox(width: _gap),
              Expanded(
                child: _tile(t, 'easing-preset-$id', easingPresetName(id),
                    _presetCurve(id),
                    height: thumb),
              ),
            ],
          ],
        ),
        const SizedBox(height: 12),
        for (final family in _families)
          Padding(
            padding: const EdgeInsets.only(bottom: _gap),
            child: Row(
              children: [
                for (final variant in const ['In', 'Out', 'InOut']) ...[
                  if (variant != 'In') const SizedBox(width: _gap),
                  Expanded(
                    child: _tile(
                        t,
                        'easing-preset-$family$variant',
                        easingPresetName('$family$variant'),
                        _presetCurve('$family$variant'),
                        height: thumb),
                  ),
                ],
              ],
            ),
          ),
      ],
    );
  }

  Widget _dynamicTiles(LumitTheme t, double width) {
    final side = (_curve as DynamicEasingCurve).side;
    final thumb = (width * 0.12).clamp(22.0, 38.0);
    return Row(children: [
      for (final direction in BridgeEaseDirection.values) ...[
        if (direction != BridgeEaseDirection.in_) const SizedBox(width: _gap),
        Expanded(child: _tile(t, 'easing-dynamic-${side.kind.name}-${direction.name}',
            dynamicShapeName(side.kind, direction),
            DynamicEasingCurve(side.withValues(direction: direction)),
            height: thumb)),
      ],
    ]);
  }

  Widget _saved(LumitTheme t, double width, List<SavedEasing> saved) {
    final cell = (width - 2 * _gap) / 3;
    final thumb = (cell * 0.34).clamp(22.0, 38.0).toDouble();
    return Wrap(
      spacing: _gap,
      runSpacing: _gap,
      children: [
        for (final s in saved)
          SizedBox(
            width: cell,
            child: _tile(t, 'easing-saved-${s.name}', s.name, s.curve,
                height: thumb, caption: true, saved: s.name),
          ),
      ],
    );
  }

  List<Widget> _tileRows(
      String name, EasingCurve curve, String? saved, VoidCallback close) {
    final apply = widget.onApply;
    final bezier = curve is! DynamicEasingCurve;
    Widget applyRow(String key, String label, EaseSides sides) {
      final on = apply != null;
      return MenuRow(
        key: ValueKey<String>('easing-menu-$key'),
        enabled: on,
        onPressed: () {
          close();
          _applyCurve(curve, sides);
        },
        child: MenuLabel(_applyLabel(curve, sides, label), enabled: on),
      );
    }

    return [
      applyRow('apply', l10n.apply, EaseSides.both),
      applyRow('apply-in', l10n.easingApplyIn, EaseSides.into),
      applyRow('apply-out', l10n.easingApplyOut, EaseSides.outOf),
      const MenuDivider(),
      MenuRow(
        key: const ValueKey('easing-menu-css'),
        onPressed: () {
          close();
          Clipboard.setData(ClipboardData(text: _copyText(curve)));
        },
        child: MenuLabel(bezier ? l10n.easingCopyCss : l10n.menuCopy),
      ),
      if (saved == null)
        MenuRow(
          key: const ValueKey('easing-menu-save'),
          onPressed: () {
            close();
            _show(curve);
            _startNaming('');
          },
          child: MenuLabel(l10n.easingSaveEllipsis),
        )
      else ...[
        const MenuDivider(),
        MenuRow(
          key: const ValueKey('easing-menu-rename'),
          onPressed: () {
            close();
            _startNaming(saved);
          },
          child: MenuLabel(l10n.rename),
        ),
        MenuRow(
          key: const ValueKey('easing-menu-delete'),
          onPressed: () {
            close();
            setState(() => CustomEasings.delete(saved));
          },
          child: MenuLabel(l10n.delete),
        ),
      ],
    ];
  }

  Widget _tile(LumitTheme t, String key, String name, EasingCurve curve,
      {required double height, bool caption = false, String? saved}) {
    final current = _curve == curve;
    final tile = HouseButton(
      key: ValueKey(key),
      small: true,
      active: current,
      padding: const EdgeInsets.all(2),
      onPressed: () {
        final keys = HardwareKeyboard.instance;
        _applyCurve(
            curve,
            curve is DynamicEasingCurve
                ? EaseSides.both
                : keys.isShiftPressed
                    ? EaseSides.into
                    : ctrlHeld()
                        ? EaseSides.outOf
                        : EaseSides.both);
      },
      child: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          ClipRect(
            child: CustomPaint(
              size: Size.fromHeight(height),
              painter:
                  EasingTilePainter(curve: curve, theme: t, current: current),
            ),
          ),
          if (caption)
            Padding(
              padding: const EdgeInsets.only(top: 1),
              child: Text(
                name,
                textAlign: TextAlign.center,
                maxLines: 1,
                overflow: TextOverflow.ellipsis,
                style:
                    t.caption.copyWith(color: current ? t.textPrimary : t.textMuted),
              ),
            ),
        ],
      ),
    );
    return HouseContextMenu(
      itemBuilder: (close) => _tileRows(name, curve, saved, close),
      child: MouseRegion(
        onEnter: (_) => _hoveredTile.value = name,
        onExit: (_) {
          if (_hoveredTile.value == name) _hoveredTile.value = null;
        },
        child: tile,
      ),
    );
  }
}
