// The gradient editor: the ramp of a shape's gradient fill, with a handle for
// each colour along it.

import 'dart:math' as math;

import 'package:flutter/foundation.dart' show ValueListenable;
import 'package:flutter/gestures.dart' show kDoubleTapTimeout, kPrimaryButton;
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/main.dart' show LumitUiState;
import 'package:lumit_flutter/src/rust/api/assets.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/project.dart';
import 'package:provider/provider.dart';
import 'package:uuid/uuid.dart';

import '../icons/lumit_icon.dart';
import '../icons/lumit_icons.dart';
import '../l10n/strings.dart';
import '../theme/theme.dart';
import '../widgets/colour_picker.dart';
import '../widgets/controls.dart';
import '../widgets/drag_escape.dart';
import 'gradient_ramp.dart';
import 'timeline_extras_frb.dart' show showMenuAt;

class RampEdits {
  final ValueChanged<GradientRamp> onPreview;
  final ValueChanged<GradientRamp> onCommit;
  final VoidCallback onCancel;

  const RampEdits({
    required this.onPreview,
    required this.onCommit,
    required this.onCancel,
  });
}

int? _readAt;
final Map<UuidValue, int> _projects = {};
final Map<UuidValue, bool> _displays = {};

({int project, bool display}) rampMixing(
    LumitUiState ui, LayerReference layer) {
  final now = ui.model.heldRevision, comp = ui.selectedComp;
  if (now == null || now != _readAt) {
    _projects.clear();
    _displays.clear();
    _readAt = now;
  }
  final project = layer.internalprojectId;
  return (
    project: _projects[project] ??=
        ProjectReference(internalid: project).colourMixing(),
    display: comp != null &&
        (_displays[comp.internalid] ??= comp.blendsInDisplay()),
  );
}

/// A gradient drawn small, as the button that opens its editor.
class RampChip extends StatefulWidget {
  final GradientRamp ramp;
  final RampEdits edits;
  final bool solidEnds;
  final bool rowMenu;
  final double max;

  const RampChip({
    super.key,
    required this.ramp,
    required this.edits,
    this.solidEnds = false,
    this.rowMenu = false,
    this.max = 1,
  });

  @override
  State<RampChip> createState() => _RampChipState();
}

class _RampChipState extends State<RampChip> {
  late final ValueNotifier<GradientRamp> _live = ValueNotifier(widget.ramp);

  @override
  void didUpdateWidget(RampChip old) {
    super.didUpdateWidget(old);
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted) _live.value = widget.ramp;
    });
  }

  @override
  void dispose() {
    _live.dispose();
    super.dispose();
  }

  void _open() {
    final box = context.findRenderObject();
    if (box is! RenderBox) return;
    showGradientEditor(
      context: context,
      position: box.localToGlobal(Offset(0, box.size.height + 4)),
      live: _live,
      edits: RampEdits(
        onPreview: (ramp) => widget.edits.onPreview(ramp),
        onCommit: (ramp) => widget.edits.onCommit(ramp),
        onCancel: () => widget.edits.onCancel(),
      ),
      solidEnds: widget.solidEnds,
      max: widget.max,
    );
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    return LumitTooltip(
      message: l10n.shapeGradientStops,
      child: GestureDetector(
        behavior: HitTestBehavior.opaque,
        onTap: _open,
        onSecondaryTapUp: widget.rowMenu
            ? null
            : (d) => _showRampMenu(
                  context,
                  d.globalPosition,
                  ramp: widget.ramp.held,
                  onCommit: (ramp) => widget.edits.onCommit(ramp),
                ),
        child: HoverMark(
          swells: true,
          onPressed: _open,
          builder: (_, lit) => CustomPaint(
            size: const Size(96, 18),
            painter: GradientRampPainter(
                ramp: widget.ramp, theme: t, edge: swatchEdge(t, lit)),
          ),
        ),
      ),
    );
  }
}

Future<void> _showRampMenu(
  BuildContext context,
  Offset at, {
  required GradientRamp ramp,
  required ValueChanged<GradientRamp> onCommit,
  List<Widget> Function(VoidCallback close)? first,
}) async {
  final paste = await GradientClipboard.read(choice: ramp.choice);
  if (!context.mounted) return;
  await showMenuAt<void>(
    context: context,
    position: at,
    rows: (close) {
      Widget row(String id, String label, VoidCallback? run) =>
          commandRow(label, run, () => close(null), id: 'grad-menu-$id');
      return [
        if (first != null) ...[
          ...first(() => close(null)),
          const MenuDivider(),
        ],
        row('copy', l10n.gradientCopy, () => GradientClipboard.copy(ramp)),
        row('paste', l10n.gradientPaste,
            paste == null ? null : () => onCommit(ramp.taking(paste))),
        const MenuDivider(),
        row('reverse', l10n.gradientReverse, () => onCommit(ramp.reversed)),
        row(
            'even',
            l10n.gradientSpaceEvenly,
            ramp.between.isEmpty
                ? null
                : () => onCommit(ramp.spacedEvenly)),
      ];
    },
  );
}

/// Open the gradient editor at [position].
///
/// `onPreview` is called while a handle or a number is being dragged, and
/// `onCommit` once it is let go, so a drag is one step to undo. With
/// [solidEnds] the two ends are colours of their own that are always opaque.
Future<void> showGradientEditor({
  required BuildContext context,
  required Offset position,
  required ValueListenable<GradientRamp> live,
  required RampEdits edits,
  bool solidEnds = false,
  double max = 1,
}) async {
  GradientRamp? unsettled;
  LumitUiState? ui;
  try {
    ui = Provider.of<LumitUiState>(context, listen: false);
  } catch (_) {}
  await showLumitPopup<void>(
    context: context,
    position: position,
    builder: (_) => _GradientEditor(
      live: live,
      ui: ui,
      solidEnds: solidEnds,
      max: max,
      edits: RampEdits(
        onPreview: (ramp) {
          unsettled = ramp;
          edits.onPreview(ramp);
        },
        onCommit: (ramp) {
          unsettled = null;
          edits.onCommit(ramp);
        },
        onCancel: () {
          unsettled = null;
          edits.onCancel();
        },
      ),
    ),
  );
  if (unsettled case final ramp?) edits.onCommit(ramp);
  edits.onCancel();
}

const double _width = 292;
const double _inset = 14;
const double _barTop = 12;
const double _barHeight = 24;
const double _stripHeight = _barTop + _barHeight + 10;
const double _pad = _barHeight / 2;
const Rect _bar = Rect.fromLTWH(_inset + _pad, _barTop,
    _width - (_inset + _pad) * 2 - 2, _barHeight);

const double _ring = 6;
const double _grabRadius = 9;
const double _pullOff = 34;

class _GradientEditor extends StatefulWidget {
  final ValueListenable<GradientRamp> live;
  final RampEdits edits;
  final LumitUiState? ui;
  final bool solidEnds;
  final double max;

  const _GradientEditor({
    required this.live,
    required this.edits,
    required this.ui,
    required this.solidEnds,
    required this.max,
  });

  @override
  State<_GradientEditor> createState() => _GradientEditorState();
}

typedef _Hold = ({int stop, bool middle});

class _GradientEditorState extends State<_GradientEditor> {
  late GradientRamp _ramp = widget.live.value.held;
  int _selected = 0;

  final FocusScopeNode _scope = FocusScopeNode(debugLabel: 'gradient-editor');
  final DragEscape _escape = DragEscape();
  _Hold? _hold;
  int? _pointer;
  Offset _pressedAt = Offset.zero;
  double _grip = 0;
  bool _made = false;
  bool _moved = false;
  bool _pulledOff = false;
  bool _again = false;
  bool _sliding = false;
  LogicalKeyboardKey? _nudging;
  (int, Duration)? _lastPress;

  final GlobalKey<ColourPickerTapState> _swatch = GlobalKey();
  final ValueNotifier<({double? room, _Hold? hit})> _over =
      ValueNotifier((room: null, hit: null));

  @override
  void initState() {
    super.initState();
    widget.live.addListener(_onLive);
    widget.ui?.penKeys.insert(0, _takesKey);
    HardwareKeyboard.instance.addHandler(_lifted);
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted) _scope.requestFocus();
    });
  }

  @override
  void dispose() {
    widget.ui?.penKeys.remove(_takesKey);
    HardwareKeyboard.instance.removeHandler(_lifted);
    widget.live.removeListener(_onLive);
    _escape.dispose();
    _over.dispose();
    _scope.dispose();
    super.dispose();
  }

  void _onLive() {
    if (_hold == null && !_sliding) _reload();
  }

  void _reload() {
    if (!mounted) return;
    setState(() {
      _ramp = widget.live.value.held;
      _selected = math.min(_selected, _ramp.stops.length - 1);
    });
  }

  void _cancel() {
    _hold = null;
    _pulledOff = false;
    _sliding = false;
    _nudging = null;
    widget.edits.onCancel();
    _reload();
  }

  GradientRamp _solid(GradientRamp ramp) => widget.solidEnds
      ? ramp.copyWith(
          start: ramp.start.copyWith(opacity: 100),
          end: ramp.end.copyWith(opacity: 100))
      : ramp;

  void _commit(GradientRamp ramp) {
    final next = _solid(ramp);
    _sliding = false;
    _nudging = null;
    if (mounted) {
      setState(() {
        _ramp = next;
        _selected = math.min(_selected, next.stops.length - 1);
      });
    }
    widget.edits.onCommit(next);
  }

  void _preview(GradientRamp ramp) {
    final next = _solid(ramp);
    setState(() => _ramp = next);
    widget.edits.onPreview(next);
  }

  void _settleTyping() {
    if (!typingInField) return;
    FocusManager.instance.primaryFocus?.unfocus();
    FocusManager.instance.applyFocusChangesIfNeeded();
  }

  void _select(int index) {
    if (index == _selected) return;
    _settleTyping();
    setState(() => _selected = index);
  }

  double _x(double place) => _bar.left + place / 100 * _bar.width;

  double _at(double x) => ((x - _bar.left) / _bar.width * 100).clamp(0, 100);

  List<({int stop, double from, double to, double x})> get _middles {
    final all = _ramp.stops, order = _ramp.order;
    const clear = _ring + 7;
    return [
      for (var k = 0; k + 1 < order.length; k++)
        if ((_x(all[order[k]].place), _x(all[order[k + 1]].place))
            case (final from, final to) when to - from >= clear * 2)
          (
            stop: order[k],
            from: from,
            to: to,
            x: (from + (to - from) * all[order[k]].midpoint / 100)
                .clamp(from + clear, to - clear),
          ),
    ];
  }

  _Hold? _hitAt(Offset local) {
    final x = local.dx.clamp(_bar.left, _bar.right);
    _Hold? best;
    var bestD = _grabRadius;
    final all = _ramp.stops;
    for (final i in [_selected, for (var i = 0; i < all.length; i++) i]) {
      final d = (x - _x(all[i].place)).abs();
      if (d >= bestD) continue;
      bestD = d;
      best = (stop: i, middle: false);
    }
    if (best != null) return best;
    bestD = 6;
    for (final m in _middles) {
      final d = (x - m.x).abs();
      if (d >= bestD) continue;
      bestD = d;
      best = (stop: m.stop, middle: true);
    }
    return best;
  }

  double? _roomAt(Offset local) => _ramp.full ||
          local.dx < _bar.left - _pad ||
          local.dx > _bar.right + _pad ||
          _hitAt(local) != null
      ? null
      : _at(local.dx);

  void _grab(PointerDownEvent e) {
    if (_hold != null) return;
    _settleTyping();
    _pointer = e.pointer;
    final local = e.localPosition;
    _pressedAt = local;
    _made = _moved = _pulledOff = _again = false;
    _grip = 0;
    var hit = _hitAt(local);
    _over.value = (room: null, hit: hit);
    final last = _lastPress;
    _lastPress = null;
    if (hit case (:final stop, middle: true)) {
      _grip = _middles.firstWhere((m) => m.stop == stop).x - local.dx;
    } else if (hit case (:final stop, middle: false)) {
      _again = last != null &&
          last.$1 == stop &&
          e.timeStamp - last.$2 < kDoubleTapTimeout;
      _lastPress = (stop, e.timeStamp);
      _grip = _x(_ramp.stops[stop].place) - local.dx;
      if (HardwareKeyboard.instance.isAltPressed && !_ramp.full) {
        final copy = _ramp.stops[stop];
        hit = (stop: _ramp.stops.length, middle: false);
        _ramp = _ramp.added(copy.fresh);
        _made = true;
      }
      _select(hit.stop);
    } else {
      final at = _roomAt(local);
      if (at == null) return;
      hit = (stop: _ramp.stops.length, middle: false);
      _made = _moved = true;
      _preview(_ramp.split(at));
      _select(hit.stop);
    }
    setState(() => _hold = hit);
    _escape.begin(_cancel);
  }

  void _drag(Offset local) {
    final hold = _hold;
    if (hold == null ||
        !_escape.running ||
        !_moved && (local - _pressedAt).distance < 3) {
      return;
    }
    _moved = true;
    _lastPress = null;
    final steps = HardwareKeyboard.instance.isShiftPressed;
    double snap(double v) => steps ? (v / 5).round() * 5.0 : v;
    final stop = _ramp.stops[hold.stop];
    final x = local.dx + _grip;
    if (hold.middle) {
      final m = _middles.firstWhere((m) => m.stop == hold.stop);
      var at = snap(((x - m.from) / (m.to - m.from) * 100).clamp(0.0, 100.0));
      if ((at - 50).abs() / 100 * (m.to - m.from) < 4) at = 50;
      _preview(_ramp.withStop(hold.stop, stop.copyWith(midpoint: at)));
      return;
    }
    final away = math.max(_bar.top - local.dy, local.dy - _stripHeight);
    final next =
        _ramp.withStop(hold.stop, stop.copyWith(position: snap(_at(x))));
    final left = away > _pullOff ? next.removed(hold.stop) : null;
    setState(() {
      _pulledOff = left != null;
      _ramp = next;
    });
    widget.edits.onPreview(_solid(left ?? next));
  }

  void _release() {
    final hold = _hold;
    if (!_escape.end() || hold == null) return;
    final off = _pulledOff;
    _hold = null;
    _pulledOff = false;
    if (off ? _made : !_moved) {
      if (_made) {
        _cancel();
      } else {
        setState(() {});
        if (hold.middle) _addAt(_at(_pressedAt.dx));
        if (_again) _swatch.currentState?.open();
      }
    } else if (off) {
      _remove(hold.stop);
    } else {
      _commit(_ramp);
    }
  }

  void _remove(int index) {
    final left = _ramp.removed(index);
    if (left == null) return;
    final order = _ramp.order;
    final k = order.indexOf(index);
    final next = order[k > 0 ? k - 1 : k + 1];
    _selected = index < 2
        ? index
        : next > index
            ? next - 1
            : next;
    _commit(left);
  }

  void _addAt(double position) {
    if (_ramp.full) return;
    _select(_ramp.stops.length);
    _commit(_ramp.split(position));
  }

  void _step(int by) {
    final order = _ramp.order;
    _select(order[(order.indexOf(_selected) + by).clamp(0, order.length - 1)]);
  }

  void _addBeside() {
    final all = _ramp.ordered;
    final here = _ramp.order.indexOf(_selected);
    final k = math.min(here, all.length - 2);
    _addAt((all[k].place + all[k + 1].place) / 2);
  }

  static final Set<LogicalKeyboardKey> _keys = {
    LogicalKeyboardKey.arrowLeft,
    LogicalKeyboardKey.arrowRight,
    LogicalKeyboardKey.arrowUp,
    LogicalKeyboardKey.arrowDown,
    LogicalKeyboardKey.delete,
    LogicalKeyboardKey.backspace,
    LogicalKeyboardKey.enter,
    LogicalKeyboardKey.numpadEnter,
  };

  bool _lifted(KeyEvent event) {
    if (event is KeyUpEvent && event.logicalKey == _nudging) _commit(_ramp);
    return false;
  }

  bool _takesKey(KeyEvent event) {
    final keys = HardwareKeyboard.instance;
    final key = event.logicalKey;
    if (_hold != null) return _keys.contains(key);
    if (keys.isAltPressed) return false;
    if (keys.isControlPressed || keys.isMetaPressed) {
      if (key == LogicalKeyboardKey.keyC) {
        GradientClipboard.copy(_ramp);
        return true;
      }
      if (key == LogicalKeyboardKey.keyV) {
        if (event is! KeyRepeatEvent) _paste();
        return true;
      }
      return false;
    }
    if (event is KeyRepeatEvent &&
        (key == LogicalKeyboardKey.enter ||
            key == LogicalKeyboardKey.numpadEnter ||
            key == LogicalKeyboardKey.delete ||
            key == LogicalKeyboardKey.backspace)) {
      return true;
    }
    void nudge(double by) {
      final stop = _ramp.stops[_selected];
      final to = stop.place + (keys.isShiftPressed ? by * 10 : by);
      _nudging = key;
      _sliding = true;
      _preview(_ramp.withStop(
          _selected, stop.copyWith(position: to.clamp(0.0, 100.0))));
    }

    switch (key) {
      case LogicalKeyboardKey.arrowLeft:
        nudge(-1);
      case LogicalKeyboardKey.arrowRight:
        nudge(1);
      case LogicalKeyboardKey.arrowUp:
        _step(-1);
      case LogicalKeyboardKey.arrowDown:
        _step(1);
      case LogicalKeyboardKey.delete || LogicalKeyboardKey.backspace:
        _remove(_selected);
      case LogicalKeyboardKey.enter || LogicalKeyboardKey.numpadEnter:
        _addBeside();
      default:
        return false;
    }
    return true;
  }

  Future<void> _paste() async {
    final paste = await GradientClipboard.read(choice: _ramp.choice);
    if (paste != null && mounted) _commit(_ramp.taking(paste));
  }

  void _menu(Offset local, Offset global) {
    final hit = _hitAt(local);
    final stop = hit == null || hit.middle ? null : hit.stop;
    if (stop != null) _select(stop);
    Widget row(String id, String label, VoidCallback? run, VoidCallback close) =>
        commandRow(label, run, close, id: 'grad-menu-$id');
    _showRampMenu(
      context,
      global,
      ramp: _ramp,
      onCommit: _commit,
      first: (close) => [
        if (stop == null)
          row('add', l10n.gradientAddStop,
              _ramp.full ? null : () => _addAt(_at(local.dx)), close)
        else
          row('remove', l10n.shapeGradientStopRemove,
              _ramp.removed(stop) == null ? null : () => _remove(stop), close),
      ],
    );
  }

  @override
  Widget build(BuildContext context) {
    final scope = ThemeScope.of(context);
    final t = scope.theme;
    return FocusScope(
      node: _scope,
      onKeyEvent: (_, event) => event is! KeyUpEvent &&
              FocusManager.instance.primaryFocus is ControlFocusNode &&
              _takesKey(event)
          ? KeyEventResult.handled
          : KeyEventResult.ignored,
      child: Container(
        key: const ValueKey<String>('grad-editor'),
        width: _width,
        padding: const EdgeInsets.all(1),
        decoration: t.m.overlayBox(context),
        clipBehavior: Clip.antiAlias,
        child: Entrance.content(
          spec: scope.motion.content,
          rise: scope.motion.contentRise,
          blur: scope.motion.contentBlur,
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              _strip(t),
              Padding(
                padding: const EdgeInsets.fromLTRB(_inset, 0, _inset, 8),
                child: _controls(t),
              ),
            ],
          ),
        ),
      ),
    );
  }

  Widget _strip(LumitTheme t) {
    final all = _ramp.stops;
    final off = _pulledOff ? _hold?.stop : null;
    final left = off == null ? null : _ramp.removed(off);
    // The empty drag handlers put the ramp in the gesture arena ahead of an
    // enclosing scroll, and the Listener hears the first pointer-down rather
    // than waiting out the drag slop.
    return GestureDetector(
      supportedDevices: dragDevices,
      behavior: HitTestBehavior.opaque,
      onVerticalDragUpdate: (_) {},
      onHorizontalDragUpdate: (_) {},
      onSecondaryTapUp: (d) => _menu(d.localPosition, d.globalPosition),
      child: Listener(
        key: const ValueKey<String>('grad-ramp'),
        onPointerDown: (e) {
          if (e.buttons == kPrimaryButton) _grab(e);
        },
        onPointerMove: (e) {
          if (e.pointer == _pointer) _drag(e.localPosition);
        },
        onPointerUp: (e) {
          if (e.pointer == _pointer) _release();
        },
        onPointerCancel: (e) {
          if (e.pointer == _pointer) _escape.revert();
        },
        child: ValueListenableBuilder(
          valueListenable: _over,
          builder: (_, over, painted) => MouseRegion(
            cursor: over.hit == null
                ? SystemMouseCursors.click
                : SystemMouseCursors.resizeLeftRight,
            onHover: (e) => _over.value = (
              room: _roomAt(e.localPosition),
              hit: _hitAt(e.localPosition),
            ),
            onExit: (_) => _over.value = (room: null, hit: null),
            child: painted,
          ),
          child: CustomPaint(
            size: const Size(_width - 2, _stripHeight),
            painter: GradientRampPainter(
                ramp: left ?? _ramp, theme: t, bar: _bar, pad: _pad),
            foregroundPainter: _HandlesPainter(
              ramp: _ramp,
              selected: _selected,
              leaving: off,
              handles: [for (final s in all) (x: _x(s.place), at: s)],
              middles: off == null
                  ? [for (final m in _middles) (x: m.x, stop: m.stop)]
                  : const [],
              over: _over,
            ),
          ),
        ),
      ),
    );
  }

  Widget _tool(LumitTheme t, String id, String icon, String label,
          VoidCallback? run) =>
      LumitTooltip(
        message: label,
        child: SizedBox(
          height: 26,
          child: HouseButton(
            key: ValueKey<String>('grad-$id'),
            frameless: true,
            small: true,
            padding: const EdgeInsets.symmetric(horizontal: 6),
            onPressed: run,
            child: RotatedBox(
              quarterTurns: id == 'reverse' ? 1 : 0,
              child: LumitIcon(icon,
                  colour: run == null ? t.textDisabled : t.textSecondary,
                  semanticLabel: label),
            ),
          ),
        ),
      );

  Widget _controls(LumitTheme t) {
    final index = _selected;
    final stop = _ramp.stops[index];
    final c = stop.colour;
    Widget under(String label, double width, Widget child) => SizedBox(
          width: width,
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Text(label,
                  style: t.small,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis),
              const SizedBox(height: 1),
              SizedBox(
                height: 26,
                child: Align(alignment: Alignment.centerLeft, child: child),
              ),
            ],
          ),
        );
    Widget number(String id, String label, double value,
            RampStop Function(double) to) =>
        under(
          label,
          64,
          Semantics(
            container: true,
            label: label,
            child: DragValueField(
              key: ValueKey<String>('grad-stop-$id'),
              value: value,
              min: 0,
              max: 100,
              decimals: 1,
              suffix: '%',
              onDragCancel: _cancel,
              stageLive: false,
              onChanged: (v) =>
                  _commit(_ramp.withStop(index, to(v.toDouble()))),
              onChangeLive: (v) {
                _sliding = true;
                _preview(_ramp.withStop(index, to(v.toDouble())));
              },
            ),
          ),
        );
    GradientRamp painted(PickedColour p) => _ramp.withStop(
        index,
        stop.copyWith(
            colour: BridgeColourRgba(r: p.r, g: p.g, b: p.b, a: c.a)));
    return Row(
      crossAxisAlignment: CrossAxisAlignment.end,
      children: [
        under(
          l10n.shapeGradientStopColour,
          42,
          ColourSwatchButton(
            key: const ValueKey<String>('grad-stop-colour'),
            picker: _swatch,
            beside: () => context.findRenderObject(),
            colour: stop.solid,
            initial: PickedColour(c.r, c.g, c.b),
            max: [widget.max, c.r, c.g, c.b].reduce(math.max),
            linear: true,
            scale: ColourScale.unit,
            onPreview: (p) {
              _sliding = true;
              _preview(painted(p));
            },
            onPicked: (p) => _commit(painted(p)),
          ),
        ),
        const SizedBox(width: 8),
        if (widget.solidEnds && index < 2)
          under(
            l10n.shapeGradientStopOpacity,
            64,
            Text('100%', style: t.mono.copyWith(color: t.textDisabled)),
          )
        else
          number('opacity', l10n.shapeGradientStopOpacity, stop.opacity,
              (v) => stop.copyWith(opacity: v)),
        const SizedBox(width: 8),
        number('position', l10n.shapeGradientStopPosition, stop.place,
            (v) => stop.copyWith(position: v)),
        const Spacer(),
        _tool(t, 'reverse', LumitIcons.swap, l10n.gradientReverse,
            () => _commit(_ramp.reversed)),
        _tool(t, 'remove', LumitIcons.delete, l10n.shapeGradientStopRemove,
            _ramp.removed(index) == null ? null : () => _remove(index)),
      ],
    );
  }
}

class _HandlesPainter extends CustomPainter {
  final GradientRamp ramp;
  final int selected;
  final int? leaving;
  final List<({double x, RampStop at})> handles;
  final List<({double x, int stop})> middles;
  final ValueNotifier<({double? room, _Hold? hit})> over;

  _HandlesPainter({
    required this.ramp,
    required this.selected,
    required this.leaving,
    required this.handles,
    required this.middles,
    required this.over,
  }) : super(repaint: over);

  @override
  void paint(Canvas canvas, Size size) {
    for (final m in middles) {
      final centre = Offset(m.x, _bar.center.dy);
      final r = over.value.hit == (stop: m.stop, middle: true) ? 3.5 : 2.5;
      canvas.drawCircle(centre, r + 1, Paint()..color = _black);
      canvas.drawCircle(centre, r, Paint()..color = _white);
    }
    if (over.value.room case final at?) {
      _handle(canvas, _bar.left + at / 100 * _bar.width, ramp.at(at).solid,
          fade: 0.5);
    }
    for (final (i, h) in handles.indexed) {
      if (i != selected) _draw(canvas, i, h);
    }
    if (handles.elementAtOrNull(selected) case final h?) {
      _draw(canvas, selected, h);
    }
  }

  static final Color _black = documentColour(0, 0, 0, 0xff);
  static final Color _white = documentColour(0xff, 0xff, 0xff, 0xff);

  void _draw(Canvas canvas, int index, ({double x, RampStop at}) h) =>
      _handle(canvas, h.x, h.at.solid,
          lit: index == selected, fade: index == leaving ? 0.3 : 1);

  void _handle(Canvas canvas, double x, Color colour,
      {bool lit = false, double fade = 1}) {
    final centre = Offset(x, _bar.center.dy);
    final r = lit ? _ring + 2 : _ring;
    final wide = lit ? 2.5 : 1.5;
    Paint line(Color c, double width) => Paint()
      ..color = c.withValues(alpha: fade)
      ..style = PaintingStyle.stroke
      ..strokeWidth = width;
    canvas.drawCircle(
        centre, r, Paint()..color = colour.withValues(alpha: fade));
    canvas.drawCircle(centre, r, line(_black, wide + 1.5));
    canvas.drawCircle(centre, r, line(_white, wide));
  }

  @override
  bool shouldRepaint(_HandlesPainter old) => true;
}
