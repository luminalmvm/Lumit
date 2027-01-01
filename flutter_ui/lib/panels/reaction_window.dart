import 'dart:async';
import 'dart:math' as math;

import 'package:flutter/gestures.dart' show PointerScrollEvent, kSecondaryButton;
import 'package:flutter/services.dart';
import 'package:flutter/foundation.dart' show setEquals;
import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart' show BridgeScalar;
import 'package:lumit_flutter/src/rust/api/graph.dart' show BridgeNodeRef;
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/layer/reactions.dart';
import 'package:lumit_flutter/src/rust/api/layer/reactions/retimed.dart';
import 'package:lumit_flutter/src/rust/api/state.dart' show ScopedChange;
import 'package:provider/provider.dart';
import 'package:uuid/uuid.dart';

import '../icons/lumit_icon.dart' as glyph;
import '../icons/lumit_icons.dart';
import '../l10n/engine_labels.dart';
import '../l10n/strings.dart';
import '../shell/dialog_frame.dart';
import '../state/copies.dart';
import '../state/dock.dart';
import '../theme/theme.dart';
import '../widgets/controls.dart';
import 'drive_chain.dart';
import 'reaction_dials.dart';
import 'reaction_marks.dart' show carriesSound;
import 'effect_controls_panel_frb.dart' show effectControlsShown;
import 'viewer_panel_frb.dart' show viewerPictureKey;
import 'viewer_strips.dart' show ViewerSpeedPicker;

const Size _opens = Size(560, 580);
const Size _smallest = Size(480, 470);
const double _labels = 96;
const double _meter = 14;
const double _grab = 7;
const double _drawn = 4;
const double _lowest = 20, _highest = 20000;
const double _quietest = -72;
const int _points = 160;

const levelledReactions = {
  'pulse',
  'pulse_running',
  'oscillate',
  'oscillate_running',
  'wiggle',
  'strobe',
};

VoidCallback? _closeOpen;

List<Rect> _keptClear(BuildContext context) => [
      for (final shown in [
        viewerPictureKey?.currentContext,
        effectControlsShown,
      ])
        if (shown?.findRenderObject() case final RenderBox box
            when box.hasSize && View.maybeOf(shown!) == View.maybeOf(context))
          MatrixUtils.transformRect(
              box.getTransformTo(null), Offset.zero & box.size),
    ];

void showReactionWindow(BuildContext context,
    {required LayerReference layer,
    required UuidValue effect,
    required String param}) {
  final app = Provider.of<LumitState>(context, listen: false);
  final ui = Provider.of<LumitUiState>(context, listen: false);
  _closeOpen?.call();
  VoidCallback? own;
  unawaited(showLumitModal<void>(
    context: context,
    id: 'reaction',
    modeless: true,
    initialSize: _opens,
    minSize: _smallest,
    beside: _keptClear(context),
    builder: (close) {
      _closeOpen = own = () => close(null);
      return ReactionWindow(
          app: app,
          ui: ui,
          layer: layer,
          effect: effect,
          param: param,
          onClose: () => close(null));
    },
  ).whenComplete(() {
    if (identical(_closeOpen, own)) _closeOpen = null;
  }));
}

enum _Hold { move, left, right, floor, ceiling, threshold, pan, draw }

class ReactionWindow extends StatefulWidget {
  final LumitState app;
  final LumitUiState ui;
  final LayerReference layer;
  final UuidValue effect;
  final String param;
  final VoidCallback onClose;

  const ReactionWindow(
      {super.key,
      required this.app,
      required this.ui,
      required this.layer,
      required this.effect,
      required this.param,
      required this.onClose});

  @override
  State<ReactionWindow> createState() => _ReactionWindowState();
}

class _ReactionWindowState extends State<ReactionWindow> {
  BridgeReaction? _now;
  BridgeBand? _band;
  double _decay = 0;
  BridgeHeard? _heard;
  bool _asking = false, _again = false;
  double _low = _lowest, _high = _highest;
  Set<_Hold> _held = const {}, _hot = const {};
  Offset? _over;
  MouseCursor _cursor = MouseCursor.defer;
  double _wide = 1, _tall = 1;
  int _writing = 0;
  Future<void> _queue = Future.value();
  Offset _from = Offset.zero;
  BridgeBand? _was;
  (double, double) _view = (_lowest, _highest);
  StreamSubscription<ScopedChange>? _changes;

  @override
  void initState() {
    super.initState();
    _changes = widget.app.onChange.listen((_) => _refresh());
    widget.ui.model.addListener(_refresh);
    widget.ui.playheadFrame.addListener(_listen);
    widget.ui.playing.addListener(_repaint);
    HardwareKeyboard.instance.addHandler(_onKey);
    _read();
    _listen();
  }

  @override
  void dispose() {
    _changes?.cancel();
    widget.ui.model.removeListener(_refresh);
    widget.ui.playheadFrame.removeListener(_listen);
    widget.ui.playing.removeListener(_repaint);
    HardwareKeyboard.instance.removeHandler(_onKey);
    super.dispose();
  }

  bool _onKey(KeyEvent event) {
    if (event.logicalKey == LogicalKeyboardKey.shiftLeft ||
        event.logicalKey == LogicalKeyboardKey.shiftRight) {
      _point(_over);
    }
    return false;
  }

  void _point(Offset? at) {
    _over = at;
    if (!mounted || _held.isNotEmpty) return;
    final hot = at == null ? const <_Hold>{} : _holdAt(at);
    final cursor = at == null ? MouseCursor.defer : _cursorOf(hot);
    if (setEquals(hot, _hot) && cursor == _cursor) return;
    setState(() {
      _hot = hot;
      _cursor = cursor;
    });
  }

  void _repaint() {
    if (mounted) setState(() {});
  }

  int get _frame => widget.ui.playheadFrame.value;

  void _read() {
    BridgeReaction? now;
    try {
      now = widget.layer.reactionOn(
          effect: widget.effect, param: widget.param, frame: _frame);
    } catch (_) {}
    if (now?.hears != _now?.hears || now?.hearsClip != _now?.hearsClip) {
      _heard = null;
    }
    _now = now;
    if (now == null || _held.isNotEmpty || _writing > 0) return;
    _band = now.band;
    _decay = now.decay;
  }

  void _refresh() {
    if (!mounted) return;
    setState(_read);
    if (_now == null) {
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (mounted && _now == null) widget.onClose();
      });
      return;
    }
    _listen();
  }

  Future<void> _listen() async {
    if (_asking) {
      _again = true;
      return;
    }
    _asking = true;
    do {
      _again = false;
      final band = _band;
      if (band == null) break;
      BridgeHeard? heard;
      try {
        heard = await widget.layer.hearBand(
            band: band,
            decay: _decay,
            frame: _frame,
            low: _low,
            high: _high,
            points: _points);
      } catch (_) {}
      if (!mounted) return;
      setState(() => _heard = heard);
    } while (_again);
    if (mounted) setState(() => _asking = false);
  }

  void _write(void Function() write) {
    try {
      write();
    } catch (_) {
      sayDriveRefused(context);
      _refresh();
      return;
    }
    widget.app.notifyDocumentChanged();
    widget.ui.model.refresh();
    _refresh();
  }

  void _bake(BridgeRetimeChange change) {
    setState(() => _writing++);
    _queue = _queue.then((_) async {
      var refused = false;
      try {
        await widget.layer.reactRetime(
            change: change, linked: carriesSound(widget.ui, widget.layer));
      } catch (_) {
        refused = true;
      }
      _writing--;
      widget.app.notifyDocumentChanged();
      widget.ui.model.refresh();
      if (!mounted) return;
      if (refused) sayDriveRefused(context);
      _refresh();
    });
  }

  void _keep() {
    final band = _band;
    if (band == null) return;
    if (_retime) {
      _bake(BridgeRetimeChange.shape(band: band, decay: _decay));
      return;
    }
    _write(() =>
        widget.layer.shapeBand(band: band, decay: _decay, frame: _frame));
  }

  void _draft(BridgeBand band) {
    setState(() => _band = band);
    _listen();
  }

  void _tune(BridgeDial dial, num value) {
    final now = _now;
    if (now == null) return;
    if (_retime) {
      _bake(BridgeRetimeChange.tune(dial: dial, value: value.toDouble()));
      return;
    }
    _write(() => widget.layer.tuneReaction(
        effect: now.effect,
        param: widget.param,
        dial: dial,
        value: value.toDouble()));
  }

  void _bend(BridgeHitSide side, BridgeScalar curve) {
    final now = _now;
    if (now == null) return;
    if (_retime) {
      _bake(BridgeRetimeChange.bend(side: side, curve: curve));
      return;
    }
    _write(() => widget.layer.bendReaction(
        effect: now.effect, param: widget.param, side: side, curve: curve));
  }

  bool get _retime => _now?.retime ?? false;

  bool get _locked =>
      widget.ui.model
          .byId(widget.layer.internallayerId)
          ?.info
          .switches
          .locked ??
      false;

  bool get _fixed => (_now?.keyed ?? true) || _locked;

  double _x(double hz) => math.log(hz / _low) / math.log(_high / _low) * _wide;
  double _hz(double x) => _low * math.pow(_high / _low, x / _wide).toDouble();
  double _y(double db) => db / _quietest * _tall;
  double _db(double y) => y / _tall * _quietest;

  bool get _uses => !levelledReactions.contains(_now?.reaction);

  Set<_Hold> _holdAt(Offset at) {
    final band = _band;
    if (band == null || _fixed) return const {_Hold.pan};
    if (HardwareKeyboard.instance.isShiftPressed) return const {_Hold.move};
    final box = Rect.fromLTRB(
        _x(band.from), _y(band.ceiling), _x(band.to), _y(band.floor));
    if (!box.inflate(_grab).contains(at)) return const {_Hold.pan};
    final (across, down) =
        (math.min(_grab, box.width / 4), math.min(_grab, box.height / 4));
    final sides = {
      if (at.dx <= box.left + across)
        _Hold.left
      else if (at.dx >= box.right - across)
        _Hold.right,
    };
    final line = box.bottom - box.height * band.threshold / 100;
    if (_uses &&
        sides.isEmpty &&
        at.dy >= box.top &&
        at.dy <= box.bottom &&
        (at.dy - line).abs() <= down) {
      return const {_Hold.threshold};
    }
    if (at.dy <= box.top + down) {
      sides.add(_Hold.ceiling);
    } else if (at.dy >= box.bottom - down) {
      sides.add(_Hold.floor);
    }
    return sides.isEmpty ? const {_Hold.move} : sides;
  }

  MouseCursor _cursorOf(Set<_Hold> hold) {
    if (hold.contains(_Hold.pan)) return MouseCursor.defer;
    if (hold.contains(_Hold.move)) return SystemMouseCursors.move;
    final across = hold.contains(_Hold.left) || hold.contains(_Hold.right);
    final down = hold.contains(_Hold.ceiling) || hold.contains(_Hold.floor);
    if (across && down) {
      return hold.contains(_Hold.left) == hold.contains(_Hold.ceiling)
          ? SystemMouseCursors.resizeUpLeftDownRight
          : SystemMouseCursors.resizeUpRightDownLeft;
    }
    return across
        ? SystemMouseCursors.resizeLeftRight
        : SystemMouseCursors.resizeUpDown;
  }

  void _grabAt(Offset at, Set<_Hold> hold) {
    _from = at;
    _was = _band;
    _view = (_low, _high);
    setState(() => _held = _hot = hold);
  }

  void _drawTo(Offset at) {
    final was = _was;
    if (was == null || (at - _from).distance < _drawn) return;
    double hz(double x) => _hz(x).clamp(_lowest, _highest).toDouble();
    double db(double y) => _db(y).clamp(-60.0, 0.0).toDouble();
    final from = math.min(
        hz(math.min(at.dx, _from.dx)), _highest / 1.05);
    final floor = math.min(db(math.max(at.dy, _from.dy)), -1.0);
    _draft(BridgeBand(
        id: was.id,
        from: from,
        to: math.max(hz(math.max(at.dx, _from.dx)), from * 1.05),
        floor: floor,
        ceiling: math.max(db(math.min(at.dy, _from.dy)), floor + 1),
        threshold: was.threshold));
  }

  void _dragTo(Offset at) {
    final was = _was;
    if (was == null) return;
    if (_held.contains(_Hold.pan)) {
      _look(_view.$1, _view.$2, (_from.dx - at.dx) / _wide);
      return;
    }
    final times = _hz(at.dx) / _hz(_from.dx);
    final rise = _db(at.dy) - _db(_from.dy);
    var (from, to) = (was.from, was.to);
    var (floor, ceiling) = (was.floor, was.ceiling);
    var threshold = was.threshold;
    if (_held.contains(_Hold.move)) {
      final by = times.clamp(_lowest / from, _highest / to);
      from *= by;
      to *= by;
      final up = rise.clamp(-60 - floor, -ceiling);
      floor += up;
      ceiling += up;
    }
    if (_held.contains(_Hold.left)) from = (from * times).clamp(_lowest, to / 1.05);
    if (_held.contains(_Hold.right)) to = (to * times).clamp(from * 1.05, _highest);
    if (_held.contains(_Hold.floor)) floor = (floor + rise).clamp(-60, ceiling - 1);
    if (_held.contains(_Hold.ceiling)) ceiling = (ceiling + rise).clamp(floor + 1, 0);
    if (_held.contains(_Hold.threshold)) {
      threshold = (threshold + rise / (ceiling - floor) * 100).clamp(0, 100);
    }
    _draft(BridgeBand(
        id: was.id,
        from: from,
        to: to,
        floor: floor,
        ceiling: ceiling,
        threshold: threshold));
  }

  void _drop({bool keep = true}) {
    final changed = _held.isNotEmpty && !_held.contains(_Hold.pan) && _band != _was;
    final was = _was;
    _held = const {};
    _was = null;
    _point(_over);
    if (!changed) return;
    keep ? _keep() : _draft(was!);
  }

  void _look(double low, double high, double by) {
    final span = high / low;
    final from = (low * math.pow(span, by)).clamp(_lowest, _highest / span);
    setState(() {
      _low = from.toDouble();
      _high = _low * span;
    });
    _listen();
  }

  void _zoom(double x, double by) {
    final at = _hz(x);
    final span = math
        .pow(_high / _low, by)
        .clamp(4.0, _highest / _lowest)
        .toDouble();
    final low = (at / math.pow(span, x / _wide)).clamp(_lowest, _highest / span);
    setState(() {
      _low = low.toDouble();
      _high = _low * span;
    });
    _listen();
  }

  void _range(double from, double to) {
    final band = _band;
    if (band == null || _fixed) return;
    _band = _with(band, from: from, to: to);
    _keep();
  }

  BridgeBand _with(BridgeBand b,
          {double? from,
          double? to,
          double? floor,
          double? ceiling,
          double? threshold}) =>
      BridgeBand(
          id: b.id,
          from: from ?? b.from,
          to: to ?? b.to,
          floor: floor ?? b.floor,
          ceiling: ceiling ?? b.ceiling,
          threshold: threshold ?? b.threshold);

  Widget _edge(LumitTheme t, _Hold edge, String name, double value,
      (double, double) within, BridgeBand Function(double) put) {
    final hertz = edge == _Hold.left || edge == _Hold.right;
    return Expanded(
      child: MergeSemantics(
        child: Row(children: [
          Flexible(
            child: Text(engineLabel(name),
                style: t.small.copyWith(color: t.textMuted),
                overflow: TextOverflow.ellipsis),
          ),
          const SizedBox(width: 4),
          DragValueField(
            key: ValueKey<String>('reaction-${name.toLowerCase()}'),
            value: value,
            min: within.$1,
            max: within.$2,
            speed: hertz ? math.max(value / 100, 1) : 0.5,
            suffix: hertz ? ' Hz' : ' dB',
            stageLive: false,
            onChangeStart: () => _grabAt(Offset.zero, {edge}),
            onChangeLive: (v) => _draft(put(v.toDouble())),
            onChangeEnd: (v) {
              _draft(put(v.toDouble()));
              _drop();
            },
            onDragCancel: () => _drop(keep: false),
            onChanged: (v) {
              _band = put(v.toDouble());
              _keep();
            },
          ),
        ]),
      ),
    );
  }

  Widget _edges(LumitTheme t, BridgeBand b) => reactionHeld(
      _fixed,
      Row(children: [
        _edge(t, _Hold.left, 'From', b.from, (_lowest, b.to / 1.05),
            (v) => _with(b, from: v)),
        _edge(t, _Hold.right, 'To', b.to, (b.from * 1.05, _highest),
            (v) => _with(b, to: v)),
        _edge(t, _Hold.floor, 'Floor', b.floor, (-60, b.ceiling - 1),
            (v) => _with(b, floor: v)),
        _edge(t, _Hold.ceiling, 'Ceiling', b.ceiling, (b.floor + 1, 0),
            (v) => _with(b, ceiling: v)),
      ]));

  Widget _plot(LumitTheme t) => LayoutBuilder(builder: (context, box) {
        _wide = math.max(box.maxWidth, 1);
        _tall = math.max(box.maxHeight, 1);
        return Listener(
          onPointerSignal: (e) {
            if (e is PointerScrollEvent) {
              _zoom(e.localPosition.dx,
                  e.scrollDelta.dy > 0 ? 1.15 : 1 / 1.15);
            }
          },
          onPointerDown: (e) {
            if (e.buttons == kSecondaryButton && !_fixed && _band != null) {
              _grabAt(e.localPosition, const {_Hold.draw});
            }
          },
          onPointerMove: (e) {
            _over = e.localPosition;
            if (_held.contains(_Hold.draw)) _drawTo(e.localPosition);
          },
          onPointerUp: (_) {
            if (_held.contains(_Hold.draw)) _drop();
          },
          onPointerCancel: (_) {
            if (_held.contains(_Hold.draw)) _drop(keep: false);
          },
          child: MouseRegion(
              cursor: _cursor,
              onHover: (e) => _point(e.localPosition),
              onExit: (_) => _point(null),
              child: GestureDetector(
                key: const ValueKey('reaction-plot'),
                behavior: HitTestBehavior.opaque,
                supportedDevices: dragDevices,
                onPanDown: (e) =>
                    _grabAt(e.localPosition, _holdAt(e.localPosition)),
                onPanUpdate: (e) => _dragTo(e.localPosition),
                onPanEnd: (_) => _drop(),
                onPanCancel: () => _drop(keep: false),
                onDoubleTap: () => setState(() {
                  _low = _lowest;
                  _high = _highest;
                  _listen();
                }),
                child: CustomPaint(
                  size: box.biggest,
                  painter: _PlotPainter(
                    curve: _heard?.curve ?? const [],
                    band: _band,
                    level: _heard?.level ?? 0,
                    open: _heard?.open ?? false,
                    threshold: _uses,
                    hot: {for (final h in _hot) h.name},
                    low: _low,
                    high: _high,
                    ground: t.m.sunk,
                    line: t.hairline,
                    wave: t.textMuted,
                    accent: _fixed ? t.textMuted : t.accent,
                    words: t.mono.copyWith(fontSize: 9, color: t.textMuted),
                  ),
                ),
              ),
            ),
        );
      });

  Widget _levelMeter(LumitTheme t) => CustomPaint(
        key: const ValueKey('reaction-level'),
        size: const Size(_meter, double.infinity),
        painter: _MeterPainter(
          level: _heard?.level ?? 0,
          threshold: _uses ? (_band?.threshold ?? 0) / 100 : null,
          ground: t.m.sunk,
          fill: (_heard?.open ?? false) || !_uses ? t.accent : t.textMuted,
          line: t.textPrimary,
        ),
      );

  Widget _slider(String key, double value, double max,
          {String? suffix,
          int decimals = 0,
          required void Function(double) live}) =>
      HouseSlider(
        key: ValueKey<String>(key),
        value: value.clamp(0, max),
        min: 0,
        max: max,
        width: 200,
        decimals: decimals,
        suffix: suffix,
        onChanged: (v) {
          live(v);
          _keep();
        },
        onChangeStart: () {
          _was = _band;
          _held = const {_Hold.threshold};
        },
        onChangeLive: live,
        onChangeEnd: () {
          _held = const {};
          _was = null;
          _keep();
        },
        onChangeCancel: () {
          _held = const {};
          _was = null;
          _refresh();
        },
      );

  void _setThreshold(double v) {
    final b = _band;
    if (b == null) return;
    _draft(_with(b, threshold: v));
  }

  void _setDecay(double v) {
    setState(() => _decay = v);
    _listen();
  }

  Widget _sound(LumitTheme t, BridgeReaction now) {
    final layers = soundLayers(widget.ui);
    final names = {
      for (final (name, id) in layers) '$id': name,
      if (now.hearsClip) 'clip': l10n.reactionOneClip,
      '': l10n.driveWholeComposition,
    };
    final heard = now.hearsClip ? 'clip' : '${now.hears ?? ''}';
    names.putIfAbsent(heard, () => l10n.reactionNoSound);
    return dialogDropdown<String>(t,
        id: 'reaction-sound',
        value: heard,
        options: names.keys.toList(),
        label: (id) => names[id] ?? '',
        onChanged: _locked
            ? null
            : (id) {
                if (id == 'clip' || id == heard) return;
                final at = id.isEmpty ? null : UuidValue.fromString(id);
                if (_retime) {
                  _bake(BridgeRetimeChange.aim(at: at));
                  return;
                }
                _write(
                    () => widget.layer.aimBand(id: now.band.id, at: at));
              });
  }

  String get _subject {
    final model = widget.ui.model;
    final clip = model.placement('${widget.layer.graphClip}')?.clip;
    if (clip != null) return shownClipName(clip);
    final info = model.byId(widget.layer.internallayerId)?.info;
    return info == null ? '' : shownLayerName(info);
  }

  Widget _kind(LumitTheme t, BridgeReaction now) {
    final names = {
      if (now.reaction == null) '': l10n.reactionCustom,
      for (final (id, name) in reactionKinds)
        if (now.colours.isEmpty || colourReactions.contains(id)) id: name,
    };
    final kind = reactionKindOf(now.reaction) ?? '';
    return dialogDropdown<String>(t,
        id: 'reaction-kind',
        value: kind,
        options: names.keys.toList(),
        label: (id) => names[id] ?? '',
        face: Row(mainAxisSize: MainAxisSize.min, children: [
          glyph.LumitIcon(reactionGlyph(now.reaction)),
          const SizedBox(width: 6),
          Text(names[kind] ?? ''),
        ]),
        mark: (id) => glyph.LumitIcon(reactionGlyph(id)),
        onChanged: _locked
            ? null
            : (id) {
                if (id.isNotEmpty && id != kind) _swap(now, id);
              });
  }

  void _swap(BridgeReaction now, String id) {
    if (_retime) {
      _bake(BridgeRetimeChange.swap(reaction: id));
      return;
    }
    _write(() => widget.layer.swapReaction(
        effect: now.effect,
        param: widget.param,
        reaction: id,
        frame: _frame));
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final now = _now;
    final band = _band;
    if (now == null || band == null) return const SizedBox.shrink();
    Widget row(String label, Widget control) =>
        dialogRow(t, label, Align(
            alignment: AlignmentDirectional.centerStart, child: control),
            labelColumn: _labels);
    final playing = widget.ui.playing.value;
    final (says, warns) = switch (_heard) {
      null when _asking && _writing == 0 => (l10n.reactionListening, false),
      _ when now.keyed => (l10n.reactionKeyed, false),
      BridgeHeard(sounds: false) => (l10n.reactionSilent, true),
      _ when _writing > 0 => (l10n.reactionWriting, false),
      _ when now.shared => (l10n.reactionShared, false),
      _ => ('', false),
    };
    return DialogFrame(
      children: [
        dialogTitleBar(t,
            title: l10n.reactionMenu,
            subject: _subject,
            onClose: widget.onClose,
            keyPrefix: 'reaction'),
        Expanded(
          child: Padding(
          padding: dialogBodyPadding,
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Expanded(
                child: Row(
                    crossAxisAlignment: CrossAxisAlignment.stretch,
                    children: [
                      Expanded(
                        child: Semantics(
                          image: true,
                          label: l10n.reactionSpectrum(bandName(band)),
                          excludeSemantics: true,
                          child: _plot(t),
                        ),
                      ),
                      const SizedBox(width: 8),
                      Semantics(
                        label: l10n.reactionLevel,
                        value: '${((_heard?.level ?? 0) * 100).round()}%',
                        child: _levelMeter(t),
                      ),
                    ]),
              ),
              const SizedBox(height: 6),
              _edges(t, band),
              const SizedBox(height: 6),
              Row(children: [
                HouseButton(
                  key: const ValueKey('reaction-play'),
                  small: true,
                  onPressed: widget.ui.togglePlay,
                  child: glyph.LumitIcon(
                      playing ? LumitIcons.pause : LumitIcons.play,
                      size: 12,
                      semanticLabel:
                          playing ? l10n.reactionPause : l10n.reactionPlay),
                ),
                const SizedBox(width: 6),
                const SizedBox(width: 56, child: ViewerSpeedPicker()),
                const Spacer(),
                for (final (id, name, from, to) in [
                  ('kick', l10n.reactionKick, 40.0, 120.0),
                  ('bass', l10n.reactionBass, 30.0, 250.0),
                  ('mid', l10n.reactionMid, 250.0, 4000.0),
                  ('treble', l10n.reactionTreble, 4000.0, 16000.0),
                ]) ...[
                  const SizedBox(width: 6),
                  HouseButton(
                    key: ValueKey<String>('reaction-range-$id'),
                    small: true,
                    onPressed: _fixed ? null : () => _range(from, to),
                    child: Text(name),
                  ),
                ],
              ]),
              SizedBox(
                height: 20,
                child: Align(
                  alignment: AlignmentDirectional.centerStart,
                  child: Text(says,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: t.small
                          .copyWith(color: warns ? t.warning : t.textMuted)),
                ),
              ),
              row(
                  l10n.reactionKind,
                  Row(mainAxisSize: MainAxisSize.min, children: [
                    Flexible(child: _kind(t, now)),
                    if (reactionSwitch(now.reaction,
                            colour: now.colours.isNotEmpty)
                        case final way?) ...[
                      const SizedBox(width: 12),
                      HouseCheckbox(
                        key: const ValueKey('reaction-switch'),
                        value: way.on,
                        label: way.label,
                        onChanged:
                            _locked ? null : (_) => _swap(now, way.other),
                      ),
                    ],
                  ])),
              row(l10n.reactionSound, _sound(t, now)),
              for (final dial in reactionDials(
                  reaction: now.reaction,
                  retime: now.retime,
                  amount: now.amount,
                  base: now.base,
                  speed: now.speed,
                  steps: now.steps,
                  shape: now.shape))
                row(
                    dial.label,
                    reactionHeld(
                        _locked,
                        ReactionDialControl(dial,
                            shape: now.shape,
                            keyPrefix: 'reaction',
                            onChanged: (v) => _tune(dial.dial, v),
                            onBend: _bend))),
              if (now.colours.isNotEmpty)
                row(
                    l10n.reactionColours,
                    reactionHeld(
                        _locked,
                        ReactionColours(
                          colours: now.colours,
                          one: now.reaction == 'gate',
                          keyPrefix: 'reaction',
                          onChanged: (to) => _write(() => widget.layer
                              .paintReaction(
                                  effect: now.effect,
                                  param: widget.param,
                                  colours: to)),
                        ))),
              if (!_uses || now.reaction == null)
                row(l10n.reactionSmooth,
                    reactionHeld(
                        _fixed,
                        _slider('reaction-decay', _decay, 2,
                            suffix: ' s', decimals: 2, live: _setDecay))),
              if (_uses)
                row(l10n.reactionThreshold,
                    reactionHeld(
                        _fixed,
                        _slider(
                            'reaction-threshold', band.threshold, 100,
                            suffix: '%', live: _setThreshold))),
            ],
          ),
          ),
        ),
        dialogFooter(t,
            keyPrefix: 'reaction',
            leading: HouseButton(
              key: const ValueKey('reaction-remove'),
              onPressed: _writing > 0 || _locked
                  ? null
                  : () => _write(() => now.retime
                      ? widget.layer.removeRetimeReaction(
                          linked: carriesSound(widget.ui, widget.layer))
                      : widget.layer.removeReaction(
                          effect: now.effect, param: widget.param)),
              child: Text(l10n.reactionRemove),
            ),
            actions: [
              if (now.retime)
                LumitTooltip(
                  message: l10n.reactionUpdateWhen,
                  child: HouseButton(
                    key: const ValueKey('reaction-update'),
                    onPressed: _writing > 0 || _locked
                        ? null
                        : () => _bake(const BridgeRetimeChange.again()),
                    child: Text(l10n.reactionUpdate),
                  ),
                )
              else
                HouseButton(
                key: const ValueKey('reaction-nodes'),
                onPressed: () => widget.ui.showNodeIn(Panel.graph, widget.layer,
                    BridgeNodeRef.driver(now.band.id)),
                child: Text(l10n.reactionShowNodes),
              ),
            ]),
      ],
    );
  }
}

class _PlotPainter extends CustomPainter {
  final List<double> curve;
  final BridgeBand? band;
  final double level, low, high;
  final bool open, threshold;
  final Set<String> hot;
  final Color ground, line, wave, accent;
  final TextStyle words;

  const _PlotPainter({
    required this.curve,
    required this.band,
    required this.level,
    required this.open,
    required this.threshold,
    required this.hot,
    required this.low,
    required this.high,
    required this.ground,
    required this.line,
    required this.wave,
    required this.accent,
    required this.words,
  });

  @override
  void paint(Canvas canvas, Size size) {
    canvas.clipRect(Offset.zero & size);
    canvas.drawRect(Offset.zero & size, Paint()..color = ground);
    double x(double hz) =>
        math.log(hz / low) / math.log(high / low) * size.width;
    double y(double db) => (db / _quietest * size.height).clamp(0, size.height);
    final rule = Paint()..color = line;
    void word(String text, Offset at) {
      final paint = TextPainter(
          text: TextSpan(text: text, style: words),
          textDirection: TextDirection.ltr)
        ..layout();
      paint.paint(canvas, at);
      paint.dispose();
    }

    for (final db in [-12.0, -24.0, -36.0, -48.0, -60.0]) {
      canvas.drawLine(Offset(0, y(db)), Offset(size.width, y(db)), rule);
      word('${db.round()}', Offset(3, y(db) - 11));
    }
    for (final hz in [50, 100, 200, 500, 1000, 2000, 5000, 10000]) {
      if (hz <= low || hz >= high) continue;
      final at = x(hz.toDouble());
      canvas.drawLine(Offset(at, 0), Offset(at, size.height), rule);
      word(hz < 1000 ? '$hz' : '${hz ~/ 1000}k', Offset(at + 3, size.height - 12));
    }
    if (curve.isNotEmpty) {
      final path = Path()..moveTo(0, size.height);
      for (final (i, db) in curve.indexed) {
        path.lineTo((i + 0.5) / curve.length * size.width, y(db));
      }
      path
        ..lineTo(size.width, size.height)
        ..close();
      canvas.drawPath(path, Paint()..color = wave.withValues(alpha: 0.35));
    }
    final b = band;
    if (b == null) return;
    final box = Rect.fromLTRB(x(b.from), y(b.ceiling), x(b.to), y(b.floor));
    canvas.drawRect(box, Paint()..color = accent.withValues(alpha: 0.1));
    canvas.drawRect(
        Rect.fromLTRB(box.left,
            box.bottom - box.height * level.clamp(0, 1), box.right, box.bottom),
        Paint()..color = accent.withValues(alpha: open || !threshold ? 0.35 : 0.18));
    canvas.drawRect(
        box,
        Paint()
          ..color = accent
          ..style = PaintingStyle.stroke
          ..strokeWidth = 1.5);
    if (threshold) {
      final at = box.bottom - box.height * b.threshold / 100;
      canvas.drawLine(
          Offset(box.left, at),
          Offset(box.right, at),
          Paint()
            ..color = accent
            ..strokeWidth = 1.5);
    }
    final at = box.bottom - box.height * b.threshold / 100;
    for (final (side, from, to) in [
      ('left', box.topLeft, box.bottomLeft),
      ('right', box.topRight, box.bottomRight),
      ('ceiling', box.topLeft, box.topRight),
      ('floor', box.bottomLeft, box.bottomRight),
      ('threshold', Offset(box.left, at), Offset(box.right, at)),
    ]) {
      if (!hot.contains(side)) continue;
      canvas.drawLine(
          from,
          to,
          Paint()
            ..color = accent.withValues(alpha: 0.7)
            ..strokeWidth = 7
            ..maskFilter = const MaskFilter.blur(BlurStyle.normal, 4));
      canvas.drawLine(
          from,
          to,
          Paint()
            ..color = accent
            ..strokeWidth = 3);
    }
  }

  @override
  bool shouldRepaint(_PlotPainter old) =>
      old.curve != curve ||
      old.band != band ||
      old.level != level ||
      old.open != open ||
      old.threshold != threshold ||
      !setEquals(old.hot, hot) ||
      old.low != low ||
      old.high != high ||
      old.accent != accent ||
      old.ground != ground;
}

class _MeterPainter extends CustomPainter {
  final double level;
  final double? threshold;
  final Color ground, fill, line;

  const _MeterPainter({
    required this.level,
    required this.threshold,
    required this.ground,
    required this.fill,
    required this.line,
  });

  @override
  void paint(Canvas canvas, Size size) {
    canvas.drawRect(Offset.zero & size, Paint()..color = ground);
    final top = size.height * (1 - level.clamp(0, 1));
    canvas.drawRect(Rect.fromLTRB(0, top, size.width, size.height),
        Paint()..color = fill);
    if (threshold case final at?) {
      final y = size.height * (1 - at);
      canvas.drawLine(Offset(0, y), Offset(size.width, y),
          Paint()..color = line);
    }
  }

  @override
  bool shouldRepaint(_MeterPainter old) =>
      old.level != level ||
      old.threshold != threshold ||
      old.fill != fill ||
      old.ground != ground;
}
