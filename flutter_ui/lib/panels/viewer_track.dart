// The camera-track point cloud over the picture, and the gesture that turns a
// handful of its points into a layer (docs/07 §2.3.6).
//
// **In plain terms.** When a shot has been tracked, the solver knows where a few
// hundred little features of the scene are in three dimensions. These are drawn
// as dots on the picture: nearer ones bigger and brighter, further ones smaller
// and fainter, so the shape of the room is readable at a glance. Click one to
// select it, shift-click to add, drag a box round several — and then drop a Null
// or a Solid at the middle of what you picked, which is how anything gets
// attached to a tracked shot.
//
// **The engine does the maths.** Where a point lands on the picture at this
// frame, and how near it is relative to the rest of the cloud, both come across
// the bridge already worked out (`trackedPoints`). This file scales composition
// pixels into the panel and draws circles; it knows nothing about cameras.
//
// **Asked for once per frame**, never per rebuild — the Levels histogram's rule,
// and the bridge-call budget is the gate.

import 'dart:async';
import 'dart:typed_data' show Float64List;
import 'dart:ui' show PointMode, VertexMode, Vertices;

import 'package:flutter/foundation.dart' show listEquals;
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/projection.dart';
import 'package:lumit_flutter/src/rust/api/track.dart';
import 'package:lumit_flutter/src/rust/api/track/pick.dart';
import 'package:provider/provider.dart';
import 'package:uuid/uuid.dart' show UuidValue;

import '../l10n/strings.dart';
import '../state/dock.dart';
import '../theme/theme.dart' show LumitTheme;
import '../widgets/controls.dart';
import '../widgets/escape_ladder.dart';
import '../widgets/marquee.dart';
import 'cut_insert.dart' show openTypeEdit;
import 'status_poller.dart' show statusPoll;
import 'timeline_extras_frb.dart' show showMenuAt;
import 'viewer_menus.dart';

/// How near a click has to land to take a point, in panel pixels. Generous,
/// because a dot is a few pixels across and the thing being aimed at is a
/// feature of the picture rather than a control.
const double _grabRadius = 14;
const double _barGap = 16;

const double _farDot = 1.5;
const double _nearDot = 4.0;

class ViewerTrackLayer extends StatefulWidget {
  /// The tracked layer whose solve is drawn, or null when the comp has none —
  /// or when its Camera track's Show points is off. Found by the panel from
  /// the read model it already holds, so this costs no call of its own.
  final LayerReference? tracked;

  final Rect fitted;
  final Size compSize;

  /// The frame on screen, and the document revision — the two things that move
  /// the cloud, and the only two that make it worth asking again.
  final int playheadFrame;
  final int? revision;

  /// Bumped when an analysis lands a solve. A third thing to key the
  /// read by, because a solve arriving changes what the engine would answer
  /// while changing neither of the other two — the frame is where it was, and
  /// a solve is not an edit, so the document's revision has not moved.
  final int generation;

  final Color accent;
  final Color mark;
  final Color surface;
  final Color poor;

  /// Whether clicks and drags pick points, or pass through to the picture.
  ///
  /// **On only while the tracked layer is the selected one.** The cloud is
  /// drawn whenever Show points is on and there is a solve — that is what the
  /// switch says — but a cloud that always took the pointer would make the
  /// whole shot unclickable, and clicking the picture is how a layer is
  /// selected.
  final bool selecting;

  final VoidCallback onChanged;

  /// Where the cloud comes from. Null is the engine's own
  /// [trackedPoints] — the only thing that ever runs in the application.
  ///
  /// The seam exists because a solve cannot be put into the engine's store from
  /// Dart: it is the answer to a minutes-long analysis of a real media file,
  /// and `lumit-render`'s own tests are where that is driven (§5b). The same
  /// shape the engine uses for the same reason, one level down — its `LumaFrames`
  /// is a trait so the job can be tested with no asset.
  final List<BridgeTrackPoint> Function(LayerReference layer, int frame)? fetch;

  final BridgeTrackSurface? Function(
      LayerReference layer, List<int> tracks, int frame)? fetchSurface;

  final void Function(TapUpDetails)? onPictureMenu;

  const ViewerTrackLayer({
    super.key,
    required this.tracked,
    required this.fitted,
    required this.compSize,
    required this.playheadFrame,
    required this.revision,
    this.generation = 0,
    required this.accent,
    required this.mark,
    required this.surface,
    required this.poor,
    required this.selecting,
    required this.onChanged,
    this.fetch,
    this.fetchSurface,
    this.onPictureMenu,
  });

  @override
  State<ViewerTrackLayer> createState() => _ViewerTrackLayerState();
}

class _ViewerTrackLayerState extends State<ViewerTrackLayer> {
  List<BridgeTrackPoint> _points = const [];

  /// Which points are picked, by track id. **Panel state**: a selection
  /// of features is a thing you are doing, not a thing the document holds.
  final Set<int> _picked = <int>{};
  (UuidValue, int)? _pickedIn;

  int? _askedFrame;
  int? _askedRevision;
  int? _askedGeneration;

  int? _hovered;
  BridgeTrackSurface? _under, _chosen;
  List<int> _chosenFor = const [];

  LumitUiState? _ui;
  bool Function()? _priorDeleteClaim;
  Timer? _solving;

  @override
  void initState() {
    super.initState();
    _release = EscapeLadder.register(EscapeRung.selection, _escape);
    _ui = Provider.of<LumitUiState>(context, listen: false);
    _priorDeleteClaim = _ui!.deleteClaim;
    _ui!.deleteClaim = _deleteClaim;
    WidgetsBinding.instance.addPostFrameCallback((_) => _read());
  }

  @override
  void didUpdateWidget(ViewerTrackLayer old) {
    super.didUpdateWidget(old);
    _read();
  }

  @override
  void dispose() {
    _solving?.cancel();
    if (_ui?.deleteClaim == _deleteClaim) _ui!.deleteClaim = _priorDeleteClaim;
    _release?.call();
    _release = null;
    super.dispose();
  }

  VoidCallback? _release;

  /// Escape clears the selection — the same thing it does everywhere a
  /// selection is held. The ladder's bottom rung (widgets/escape_ladder.dart):
  /// a drag, a menu or a dialogue is what one press takes first, and the
  /// points are only cleared when there is nothing above them.
  bool _escape() {
    if (!mounted || _picked.isEmpty) return false;
    _pick(_picked.clear);
    return true;
  }

  bool _deleteClaim() {
    if (!mounted ||
        !widget.selecting ||
        _picked.isEmpty ||
        _ui?.activePanel != Panel.viewer) {
      return _priorDeleteClaim?.call() ?? false;
    }
    _delete();
    return true;
  }

  void _pick(VoidCallback change) {
    setState(change);
    _readChosen();
  }

  BridgeTrackSurface? _surfaceOf(List<int> tracks) {
    final tracked = widget.tracked;
    if (tracked == null || tracks.isEmpty) return null;
    try {
      return (widget.fetchSurface ?? _surfaceFromEngine)(
          tracked, tracks, widget.playheadFrame);
    } catch (_) {
      return null;
    }
  }

  void _readChosen({bool again = false}) {
    final tracks = _picked.toList()..sort();
    if (!again && listEquals(tracks, _chosenFor)) return;
    final next = _surfaceOf(tracks);
    setState(() {
      _chosenFor = tracks;
      _chosen = next;
    });
  }

  void _hover(Offset? where) {
    final hit = where == null ? null : _hit(where)?.track;
    if (hit == _hovered) return;
    final next = hit == null ? null : _surfaceOf([hit]);
    setState(() {
      _hovered = hit;
      _under = next;
    });
  }

  void _read() {
    final tracked = widget.tracked;
    if (!mounted) return;
    if (tracked == null) {
      if (_points.isNotEmpty) {
        setState(() {
          _points = const [];
          _under = _chosen = null;
          _hovered = null;
          _chosenFor = const [];
        });
      }
      _askedFrame = null;
      _askedRevision = null;
      _askedGeneration = null;
      return;
    }
    if (_askedFrame == widget.playheadFrame &&
        _askedRevision == widget.revision &&
        _askedGeneration == widget.generation) {
      return;
    }
    _askedFrame = widget.playheadFrame;
    _askedRevision = widget.revision;
    _askedGeneration = widget.generation;
    List<BridgeTrackPoint> next;
    try {
      next = (widget.fetch ?? _fromEngine)(tracked, widget.playheadFrame);
    } catch (_) {
      next = const [];
    }
    if (!mounted) return;
    final solve = (tracked.internallayerId, widget.generation);
    setState(() {
      _points = next;
      if (_pickedIn != solve) _picked.clear();
      _pickedIn = solve;
      if (!next.any((p) => p.track == _hovered)) _hovered = null;
      _under = _surfaceOf([if (_hovered case final id?) id]);
    });
    _readChosen(again: true);
  }

  Offset _at(BridgeTrackPoint p) => _flat(p.x, p.y);

  BridgeTrackPoint? _hit(Offset where) {
    BridgeTrackPoint? best;
    var bestD = _grabRadius;
    for (final p in _points) {
      final d = (_at(p) - where).distance;
      if (d <= bestD) {
        bestD = d;
        best = p;
      }
    }
    return best;
  }

  void _tapAt(Offset where) {
    final hit = _hit(where);
    final adding = HardwareKeyboard.instance.isShiftPressed;
    _pick(() {
      if (hit == null) {
        // A click on nothing clears, unless it is a shift-click — which is
        // someone adding to a selection and missing.
        if (!adding) _picked.clear();
        return;
      }
      if (!adding) _picked.clear();
      if (!_picked.add(hit.track)) _picked.remove(hit.track);
    });
  }

  Iterable<int> _pointsIn(Rect box) sync* {
    for (final p in _points) {
      if (box.contains(_at(p))) yield p.track;
    }
  }

  Offset _flat(double x, double y) {
    final f = widget.fitted;
    final w = widget.compSize.width == 0 ? 1.0 : widget.compSize.width;
    final h = widget.compSize.height == 0 ? 1.0 : widget.compSize.height;
    return Offset(f.left + x * f.width / w, f.top + y * f.height / h);
  }

  TrackDisc? _discOf(BridgeTrackSurface? surface, double strength) {
    if (surface == null) return null;
    List<Offset> spread(Float64List at) => [
          for (var i = 0; i + 1 < at.length; i += 2) _flat(at[i], at[i + 1]),
        ];
    return (
      rim: spread(surface.rim),
      cross: spread(surface.cross),
      strength: strength,
    );
  }

  Rect _pickedBox() {
    final at = [
      for (final p in _points)
        if (_picked.contains(p.track)) _at(p),
      ...?_discOf(_chosen, 1)?.rim,
    ];
    if (at.isEmpty) return Rect.fromCenter(center: widget.fitted.center, width: 0, height: 0);
    return at.skip(1).fold(Rect.fromPoints(at.first, at.first),
        (box, p) => box.expandToInclude(Rect.fromPoints(p, p)));
  }

  /// The cloud's menu. A point under the pointer joins what's picked, and with
  /// nothing picked or aimed at the click is the picture's.
  void _menu(TapUpDetails details) {
    final hit = _hit(details.localPosition);
    if (hit == null && _picked.isEmpty) {
      widget.onPictureMenu?.call(details);
      return;
    }
    if (hit != null && !_picked.contains(hit.track)) {
      _pick(() => _picked.add(hit.track));
    }
    showMenuAt<void>(
      context: context,
      position: details.globalPosition,
      rows: (closeWith) {
        void close() => closeWith(null);
        return [
          for (final (id, item, _, label) in _items())
            viewerRow(label, () => _create(item), close,
                id: 'viewer-track-menu-$id'),
          viewerRow(l10n.trackCreateCard, _createCard, close,
              id: 'viewer-track-menu-card'),
          const MenuDivider(),
          viewerRow(l10n.delete, _delete, close,
              id: 'viewer-track-menu-delete'),
          const MenuDivider(),
          viewerRow(
              l10n.menuSelectAll,
              () => _pick(() => _picked
                ..clear()
                ..addAll(_points.map((p) => p.track))),
              close,
              id: 'viewer-track-menu-all'),
          viewerRow(l10n.viewerMenuClearSelection,
              () => _pick(_picked.clear), close,
              id: 'viewer-track-menu-clear'),
        ];
      },
    );
  }

  void _createCard() {
    final tracked = widget.tracked;
    if (tracked == null || _picked.isEmpty) return;
    try {
      addCardAtPoints(
        tracked: tracked,
        tracks: _picked.toList()..sort(),
        frame: widget.playheadFrame,
      );
    } catch (_) {
      return;
    }
    _pick(_picked.clear);
    widget.onChanged();
  }

  void _create(BridgeTrackItem item) {
    final tracked = widget.tracked;
    if (tracked == null || _picked.isEmpty) return;
    final LayerReference made;
    try {
      made = addItemAtPoints(
        tracked: tracked,
        tracks: _picked.toList()..sort(),
        frame: widget.playheadFrame,
        item: item,
      );
    } catch (_) {
      return;
    }
    _pick(_picked.clear);
    widget.onChanged();
    if (item == BridgeTrackItem.text) openTypeEdit(_ui!, made);
  }

  void _delete() {
    final tracked = widget.tracked;
    if (tracked == null || _picked.isEmpty) return;
    try {
      deleteTrackedPoints(
        tracked: tracked,
        tracks: _picked.toList()..sort(),
        frame: widget.playheadFrame,
      );
    } catch (_) {
      return;
    }
    _pick(_picked.clear);
    widget.onChanged();
    _solving?.cancel();
    _solving = Timer.periodic(statusPoll, (_) => _watch());
  }

  void _watch() {
    final tracked = widget.tracked;
    final ui = _ui;
    final BridgeTrackStage? stage;
    try {
      stage = tracked == null ? null : trackStatus(layer: tracked).stage;
    } catch (_) {
      _solving?.cancel();
      return;
    }
    switch (stage) {
      case BridgeTrackStage.queued ||
            BridgeTrackStage.tracking ||
            BridgeTrackStage.solving:
        return;
      case BridgeTrackStage.done when tracked != null && ui != null:
        _pickedIn = (tracked.internallayerId, ui.solveLanded.value + 1);
        ui.solveLanded.value++;
        ui.requestFrame();
      default:
    }
    _solving?.cancel();
    _solving = null;
  }

  @override
  Widget build(BuildContext context) {
    if (widget.tracked == null || _points.isEmpty) {
      return const SizedBox.shrink();
    }
    // Deliberately **not** wrapped in a `Positioned`: the caller places this
    // over the picture, and a widget that positioned itself could not then sit
    // inside a builder that follows the playhead.
    return Stack(
      children: [
        // The marquee takes the pointer, so it sits *under* the dots'
        // painter — the painter draws and takes nothing.
        if (widget.selecting)
          Positioned.fill(
            child: MouseRegion(
              opaque: false,
              onHover: (e) => _hover(e.localPosition),
              onExit: (_) => _hover(null),
              child: Listener(
                behavior: HitTestBehavior.translucent,
                onPointerDown: (_) => _hover(null),
                child: GestureDetector(
                  behavior: HitTestBehavior.translucent,
                  onSecondaryTapUp: _menu,
                  child: MarqueeSelect(
                    key: const ValueKey('viewer-track-marquee'),
                    selected: () => _picked,
                    hits: _pointsIn,
                    onSelect: (ids) => _pick(
                      () => _picked
                        ..clear()
                        ..addAll(ids),
                    ),
                    onClear: () => _pick(_picked.clear),
                    onTapAt: _tapAt,
                  ),
                ),
              ),
            ),
          ),
        if (widget.selecting)
          Positioned.fill(
            child: IgnorePointer(
              child: CustomPaint(
                key: const ValueKey('viewer-track-surface'),
                painter: TrackSurfacePainter(
                  discs: [
                    if (!_picked.contains(_hovered))
                      if (_discOf(_under, 0.7) case final disc?) disc,
                    if (_discOf(_chosen, 1) case final disc?) disc,
                  ],
                  picture: widget.fitted,
                  colour: widget.surface,
                ),
              ),
            ),
          ),
        Positioned.fill(
          child: IgnorePointer(
            child: SelectionPaint<int>(
              selected: {..._picked},
              builder: (motion) => CustomPaint(
                key: const ValueKey('viewer-track-points'),
                painter: TrackPointPainter(
                  motion: motion,
                  points: [
                    for (final p in _points)
                      (
                        id: p.track,
                        at: _at(p),
                        depth: p.depth,
                        picked: _picked.contains(p.track),
                        poor: p.poor,
                      ),
                  ],
                  picture: widget.fitted,
                  dot: widget.mark,
                  accent: widget.accent,
                  poor: widget.poor,
                ),
              ),
            ),
          ),
        ),
        if (_picked.isNotEmpty && widget.selecting)
          Positioned.fill(
            child: ValueListenableBuilder<bool>(
              valueListenable: _ui!.playing,
              builder: (context, playing, bar) =>
                  playing ? const SizedBox.shrink() : bar!,
              child: CustomSingleChildLayout(
                delegate: _BarPlace(_pickedBox()),
                child: _CreateBar(
                  items: _items(),
                  onCreate: _create,
                  onDelete: _delete,
                ),
              ),
            ),
          ),
      ],
    );
  }
}

List<BridgeTrackPoint> _fromEngine(LayerReference layer, int frame) =>
    trackedPoints(layer: layer, frame: frame);

BridgeTrackSurface? _surfaceFromEngine(
        LayerReference layer, List<int> tracks, int frame) =>
    trackSurface(tracked: layer, tracks: tracks, frame: frame);

List<(String, BridgeTrackItem, String, String)> _items() => [
      ('null', BridgeTrackItem.nullLayer, l10n.menuNull, l10n.trackCreateNull),
      ('text', BridgeTrackItem.text, l10n.menuText, l10n.trackCreateText),
      ('solid', BridgeTrackItem.solid, l10n.menuSolid, l10n.trackCreateSolid),
      (
        'shadow',
        BridgeTrackItem.shadow,
        l10n.fxShadow,
        l10n.trackCreateShadow
      ),
    ];

class _BarPlace extends SingleChildLayoutDelegate {
  final Rect over;

  const _BarPlace(this.over);

  @override
  BoxConstraints getConstraintsForChild(BoxConstraints constraints) =>
      constraints.loosen();

  @override
  Offset getPositionForChild(Size size, Size child) {
    double within(double at, double room) =>
        at.clamp(4.0, (room - 4).clamp(4.0, double.infinity));
    final below = over.bottom + _barGap;
    final fits = below + child.height + 4 <= size.height;
    return Offset(
      within(over.center.dx - child.width / 2, size.width - child.width),
      within(fits ? below : over.top - _barGap - child.height,
          size.height - child.height),
    );
  }

  @override
  bool shouldRelayout(_BarPlace old) => old.over != over;
}

class _CreateBar extends StatelessWidget {
  final List<(String, BridgeTrackItem, String, String)> items;
  final void Function(BridgeTrackItem) onCreate;
  final VoidCallback onDelete;

  const _CreateBar({
    required this.items,
    required this.onCreate,
    required this.onDelete,
  });

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    Widget button(String id, String label, VoidCallback onPressed) =>
        HouseButton(
          key: ValueKey('viewer-track-create-$id'),
          small: true,
          frameless: true,
          onPressed: onPressed,
          child: Text(label, style: t.small),
        );
    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 5, vertical: 3),
      decoration: t.m.overlayBox(context),
      child: Row(
        mainAxisSize: MainAxisSize.min,
        spacing: 4,
        children: [
          for (final (id, item, label, _) in items)
            button(id, label, () => onCreate(item)),
          Container(width: 1, height: 14, color: t.m.inkAt(0.2)),
          button('delete', l10n.delete, onDelete),
        ],
      ),
    );
  }
}

typedef TrackDisc = ({List<Offset> rim, List<Offset> cross, double strength});

class TrackSurfacePainter extends CustomPainter {
  final List<TrackDisc> discs;
  final Rect picture;
  final Color colour;

  const TrackSurfacePainter({
    required this.discs,
    required this.picture,
    required this.colour,
  });

  @override
  void paint(Canvas canvas, Size size) {
    final area = picture.intersect(Offset.zero & size);
    if (area.isEmpty) return;
    canvas.save();
    canvas.clipRect(area);
    for (final disc in discs) {
      _disc(canvas, disc);
    }
    canvas.restore();
  }

  void _disc(Canvas canvas, TrackDisc disc) {
    if (disc.rim.length < 3 || disc.cross.length != 4) return;
    Color at(double alpha) => colour.withValues(alpha: alpha * disc.strength);
    final middle = disc.cross.reduce((a, b) => a + b) / 4;
    canvas.drawVertices(
      Vertices(
        VertexMode.triangleFan,
        [middle, ...disc.rim, disc.rim.first],
        colors: [at(0.5), for (var i = 0; i <= disc.rim.length; i++) at(0.22)],
      ),
      BlendMode.dst,
      Paint(),
    );
    final rim = Path()..addPolygon(disc.rim, true);
    final shade =
        LumitTheme.opaqueBlack.withValues(alpha: 0.35 * disc.strength);
    final line = Paint()
      ..style = PaintingStyle.stroke
      ..strokeCap = StrokeCap.round;
    for (final (wide, ink) in [(3.0, shade), (1.25, at(0.95))]) {
      line
        ..strokeWidth = wide
        ..color = ink;
      canvas.drawPath(rim, line);
      canvas.drawPoints(PointMode.lines, disc.cross, line);
    }
  }

  @override
  bool shouldRepaint(TrackSurfacePainter old) =>
      old.picture != picture ||
      old.colour != colour ||
      !listEquals(old.discs.map((d) => d.strength).toList(),
          discs.map((d) => d.strength).toList()) ||
      discs.indexed.any((d) => !listEquals(old.discs[d.$1].rim, d.$2.rim));
}

/// The dots.
///
/// **Depth is a cue, not a number**: nearer points are drawn bigger and at full
/// strength, further ones smaller and faded, so the cloud reads as a room
/// rather than as a spray. The nearness itself arrives normalised over the
/// cloud on this frame — the engine's decision, not this painter's.
class TrackPointPainter extends CustomPainter {
  final List<({int id, Offset at, double depth, bool picked, bool poor})>
      points;

  /// The picture's rectangle: nothing is drawn outside it, for the reason the
  /// guides overlay clips too — at a high magnification most of the cloud is
  /// off the panel.
  final Rect picture;
  final Color dot;
  final Color accent;
  final Color poor;

  final SelectionMotion<int> motion;

  TrackPointPainter({
    required this.motion,
    required this.points,
    required this.picture,
    required this.dot,
    required this.accent,
    required this.poor,
  }) : super(repaint: motion);

  @override
  void paint(Canvas canvas, Size size) {
    final area = picture.intersect(Offset.zero & size);
    if (area.isEmpty) return;
    canvas.save();
    canvas.clipRect(area);
    for (final p in points) {
      final near = p.depth.clamp(0.0, 1.0);
      final radius = _farDot + (_nearDot - _farDot) * near;
      final amount = motion.amount(p.id, p.picked);
      final quiet = p.poor
          ? poor.withValues(alpha: 0.6 + 0.4 * near)
          : dot.withValues(alpha: 0.25 + 0.55 * near);
      canvas.drawCircle(
        p.at,
        radius,
        Paint()..color = Color.lerp(quiet, accent, amount)!,
      );
      if (amount > 0) {
        canvas.drawCircle(
          p.at,
          radius + 2.5,
          Paint()
            ..color = accent.withValues(alpha: accent.a * amount)
            ..style = PaintingStyle.stroke
            ..strokeWidth = 1,
        );
      }
    }
    canvas.restore();
  }

  @override
  bool shouldRepaint(TrackPointPainter old) =>
      old.picture != picture ||
      old.dot != dot ||
      old.accent != accent ||
      old.poor != poor ||
      old.points.length != points.length ||
      // Short-circuits on the first dot that moved, and builds nothing to do
      // it: this runs on every repaint with a few hundred points in hand.
      points.indexed.any((p) => old.points[p.$1] != p.$2);
}
