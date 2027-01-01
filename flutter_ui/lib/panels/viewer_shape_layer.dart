// The shape tools and the Pen over the picture: the drag that draws a mask, and
// the Pen's point-by-point path (docs/07 §2.3).
//
// **In plain terms.** With a shape tool in hand and a layer selected, dragging
// over the picture draws a mask on that layer — a rectangle, a rounded
// rectangle, an ellipse, a polygon or a star, between the two corners you
// dragged, with Shift keeping it square. The **Pen** is different: it builds a
// path a point at a time, and clicking its first point again closes and applies
// it. Shift holds a new point, or a handle being pulled out, to a horizontal,
// vertical or 45 degree line. Enter, Esc, a click outside the Viewer or another tool applies it open.
// A click on either end of the selected layer's open path carries that path
// on, and a click on its other end closes it.
//
// **What it does with nothing selected.** Makes a *shape layer* — the art
// itself rather than a hole in someone else's picture. It is the same
// gesture and the same geometry; the only difference is which thing the path
// ends up belonging to, and therefore which coordinates it is built in: the
// layer's when there is one, the composition's when there is not. With a
// shape layer selected the drag adds a shape to it, as After Effects does,
// and Alt draws a mask on it instead.
//
// The geometry is in viewer_shapes.dart and is pure; this is the gesture and
// the drawing.

import 'dart:typed_data';

import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/assets.dart' show BridgeColourRgba;
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/cut/place/graphics/native.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/shape.dart';
import 'package:lumit_flutter/state/comp_time.dart' show timeOfFrame;
import 'package:lumit_flutter/state/group_clock.dart';
import 'package:lumit_flutter/state/tools.dart';
import 'package:uuid/uuid.dart';

import '../l10n/strings.dart';
import '../state/os_keys.dart';
import '../widgets/controls.dart';
import 'artwork_target.dart';
import 'layer_fold_frb.dart' show asOneUndoStep, shapeItemWith, stillColour;
import 'shape_entries.dart' show ShapeEntries;
import 'shape_target.dart';
import 'timeline_extras_frb.dart' show showMenuAt;
import 'viewer_gizmo.dart';
import 'viewer_artwork.dart';
import 'viewer_menus.dart' show PathEnd, ViewerMenuHost, viewerRow;
import 'viewer_tool_cursor.dart';
import '../widgets/drag_escape.dart';
import '../widgets/escape_ladder.dart';
import 'viewer_shapes.dart';

/// How big the "this click closes the path" ring is drawn, in screen pixels.
///
/// The same order as the closing tolerance itself (10 screen pixels, see
/// [withinClosingDistance]), so the mark is honest about the target it stands
/// for rather than being a decoration near it.
const double closingRingRadius = 10;

/// How solid a tool draws the thing it is about to make.
///
/// Shared by the shape tools and the Pen so every preview reads the same way.
/// Low enough that the picture underneath still shows — which is what says the
/// shape is not there yet — and high enough to answer "what colour is this?".
const double previewOpacity = 0.5;

class ViewerShapeLayer extends StatefulWidget {
  final bool active;

  final ToolMode tool;
  final LumitState state;
  final LumitUiState uiState;

  /// Every layer with its box, top first — for the layer being masked and the
  /// map that turns the pointer into layer coordinates.
  final List<LayerBox> boxes;
  final ViewerArtworkBox? artwork;
  final bool clipSelected;

  final CompositionReference comp;

  final Rect fitted;
  final Size compSize;

  final Color accent;

  final VoidCallback onChanged;

  final void Function(TapUpDetails)? onPictureMenu;

  final ViewerMenuHost menus;

  const ViewerShapeLayer({
    super.key,
    required this.active,
    required this.tool,
    required this.state,
    required this.uiState,
    required this.boxes,
    this.artwork,
    this.clipSelected = false,
    required this.comp,
    required this.fitted,
    required this.compSize,
    required this.accent,
    required this.onChanged,
    this.onPictureMenu,
    required this.menus,
  });

  @override
  State<ViewerShapeLayer> createState() => _ViewerShapeLayerState();
}

class _ViewerShapeLayerState extends State<ViewerShapeLayer> {
  Offset? _from;
  Offset? _to;

  /// Where the pointer went down, for the same reason every other tool records
  /// it: the framework only reports a drag once it has travelled its
  /// slop, and a shape that started 18px from where you pressed is the wrong
  /// shape.
  Offset? _downAt;

  PathDraft _draft = const PathDraft();

  UuidValue? _begunOn;
  bool _placing = false;
  Offset? _penPointer;

  _Carrying? _carrying;

  /// Where the pointer is, for the drawn cursor. Tracked for every
  /// shape tool, not only the Pen, because every one of them wears one.
  Offset? _pointer;

  Offset? _handleFrom;
  Offset? _handleTo;

  bool get _isPen => widget.tool == ToolMode.pen;

  bool get _live => widget.active || _carrying != null;

  bool _carryAsked(PathEnd end) {
    final box = widget.boxes.where((b) => b.id == end.layer).firstOrNull;
    return _isPen && _draft.isEmpty && box != null && _carryEnd(box, end);
  }

  LayerBox? _boxFor(_Carrying? carrying) => carrying == null
      ? _target
      : widget.boxes.where((b) => b.id == carrying.layer).firstOrNull;

  @override
  void initState() {
    super.initState();
    widget.uiState.penKeys.add(_onKey);
    widget.uiState.tools.fullShape.addListener(_fillComposition);
    widget.menus.carryPath = _carryAsked;
    _escapeRelease = EscapeLadder.register(EscapeRung.gesture, _escape);
  }

  VoidCallback? _escapeRelease;
  final DragEscape _dragEscape = DragEscape();

  /// Escape ends a path in progress and keeps it open, as After Effects does —
  /// the ladder's gesture rung (widgets/escape_ladder.dart), ahead of every
  /// menu and dialogue, because a half-drawn path is the innermost thing on
  /// screen while it is being drawn.
  bool _escape() {
    if (!_live || !_isPen || _draft.isEmpty) return false;
    _finishOpen();
    return true;
  }

  /// A path left behind by a tool change is kept open, not lost. After the
  /// frame, because the commit tells the Viewer, which is mid-build.
  @override
  void didUpdateWidget(ViewerShapeLayer old) {
    super.didUpdateWidget(old);
    if (old.artwork?.scope.target != widget.artwork?.scope.target) {
      _clearDraft();
      _from = _to = _handleFrom = _handleTo = null;
    }
    final penGone = (old.active || _carrying != null) &&
        old.tool == ToolMode.pen &&
        (!_live || widget.tool != ToolMode.pen);
    if (!penGone || _draft.vertices.length < 2) {
      if (penGone) _clearDraft();
      return;
    }
    final path = _draft.vertices;
    final carrying = _carrying;
    _clearDraft();
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted) _place(path, closed: false, carrying: carrying);
    });
  }

  void _finishOpen() {
    final path = _draft.vertices;
    final carrying = _carrying;
    setState(_clearDraft);
    if (path.length < 2) return;
    _place(path, closed: false, carrying: carrying);
  }

  void _clearDraft() {
    _draft = const PathDraft();
    _carrying = null;
    _handleFrom = null;
    _handleTo = null;
  }

  bool _refused() {
    final why = _draft.isEmpty && _target == null
        ? whyNotDrawnOn(widget.uiState)
        : null;
    if (why != null) widget.state.postNotice(why);
    return why != null;
  }

  /// Whether the path's menu is up: a click on it isn't a click outside the
  /// Viewer, which would end the path it's about.
  bool _menuUp = false;

  Future<void> _onSecondaryTapUp(TapUpDetails details) async {
    if (!_isPen || _draft.isEmpty) {
      widget.onPictureMenu?.call(details);
      return;
    }
    _menuUp = true;
    await showMenuAt<void>(
      context: context,
      position: details.globalPosition,
      rows: (closeWith) {
        void close() => closeWith(null);
        return [
          viewerRow(
              l10n.viewerMenuClosePath,
              _draft.canClose
                  ? () {
                      final path = _draft.vertices;
                      final carrying = _carrying;
                      setState(_clearDraft);
                      _place(path, closed: true, carrying: carrying);
                    }
                  : null,
              close,
              id: 'viewer-pen-close'),
          viewerRow(l10n.viewerMenuFinishPath, _finishOpen, close,
              id: 'viewer-pen-finish'),
          viewerRow(
              l10n.viewerMenuRemoveLastPoint,
              () => setState(() => _draft.vertices.length == _carrying?.had
                  ? _clearDraft()
                  : _draft = _draft.withoutLast()),
              close,
              id: 'viewer-pen-back'),
          const MenuDivider(),
          viewerRow(l10n.viewerMenuDiscardPath, () => setState(_clearDraft),
              close,
              id: 'viewer-pen-discard'),
        ];
      },
    );
    _menuUp = false;
  }

  void _place(List<BridgeVertex> path,
      {required bool closed, required _Carrying? carrying}) {
    _placing = true;
    try {
      _placeOn(_boxFor(carrying), path, closed: closed, carrying: carrying);
    } finally {
      _placing = false;
    }
  }

  void _placeOn(LayerBox? box, List<BridgeVertex> path,
      {required bool closed, required _Carrying? carrying}) {
    if (carrying != null) {
      if (box != null && (closed || path.length > carrying.had)) {
        _carryOn(box, carrying, path, closed);
      }
      return;
    }
    if (box == null && _begunOn != null) {
      widget.state
          .postNotice(whyNotDrawnOn(widget.uiState) ?? l10n.penLayerGone);
    } else if (box == null) {
      _commitShapeLayer(ToolMode.pen, path, closed: closed);
    } else {
      _commit(ToolMode.pen, box, path, closed: closed);
    }
  }

  @override
  void dispose() {
    widget.uiState.penKeys.remove(_onKey);
    widget.uiState.tools.fullShape.removeListener(_fillComposition);
    if (widget.menus.carryPath == _carryAsked) widget.menus.carryPath = null;
    _escapeRelease?.call();
    _escapeRelease = null;
    _dragEscape.dispose();
    super.dispose();
  }

  /// Backspace or Delete takes back the path's last point — what every path tool does,
  /// and part of why a half-drawn path is never a trap. Enter ends the path
  /// open, as Escape does ([_escape], on the ladder).
  ///
  /// **`Ctrl+Z` takes back a point too, while a path is being built**.
  /// This is the one place the application's undo means something narrower than
  /// "undo the last edit": the points are not in the document yet — the path is
  /// applied in one op when it closes — so an undo pressed mid-path used to
  /// sail past every point placed and undo whatever the user had done *before*
  /// picking up the Pen, which is never what was meant. It goes back to the
  /// document's own undo the moment the path is empty.
  ///
  /// The shell asks this first ([LumitUiState.penKeys]), because a handler on
  /// [HardwareKeyboard] cannot stop the shell's own: the same press then also
  /// undid the document, and `Backspace` deleted the selected layer. Redo is
  /// taken too, and a held key's repeats are, so the press that empties the
  /// path does not go on to the document while the key is still down.
  bool _onKey(KeyEvent event) {
    if (_from != null || _handleFrom != null) setState(_noteAlt);
    if (event is KeyDownEvent) _held = null;
    if (event is KeyRepeatEvent && event.logicalKey == _held) return true;
    if (!_live || !_isPen || _draft.isEmpty) return false;
    if (event is! KeyDownEvent) return false;
    final key = event.logicalKey;
    final keys = HardwareKeyboard.instance;
    final command = keys.isControlPressed || keys.isMetaPressed;
    final undo = key == LogicalKeyboardKey.keyZ && command;
    final redo = (undo && keys.isShiftPressed) ||
        (key == LogicalKeyboardKey.keyY && command);
    if (redo) {
      _held = key;
      return true;
    }
    if (undo ||
        key == LogicalKeyboardKey.backspace ||
        key == LogicalKeyboardKey.delete) {
      _held = key;
      setState(() => _draft.vertices.length == _carrying?.had
          ? _clearDraft()
          : _draft = _draft.withoutLast());
      return true;
    }
    if (key == LogicalKeyboardKey.enter ||
        key == LogicalKeyboardKey.numpadEnter) {
      _held = key;
      _finishOpen();
      return true;
    }
    return false;
  }

  /// The key whose press the Pen took last, so its repeats are the Pen's too.
  LogicalKeyboardKey? _held;

  /// Whether a click where the pointer is would **close** the path.
  ///
  /// The closing tolerance is a fixed number of screen pixels, and until this
  /// was drawn there was nothing at all to say how near "near enough" was: you
  /// clicked, and either the path closed or it grew a point you did not want.
  /// The mark is the answer to "how close do I need to be" — the first vertex
  /// grows a ring, and the pointer says a click will close rather than place.
  /// Answered through [_space], so the ring appears whether the path is
  /// becoming a mask or a shape layer.
  bool get _wouldClose {
    if (!_isPen || !_draft.canClose) return false;
    final at = _penPointer;
    final start = _draft.first;
    if (at == null || start == null) return false;
    final space = _space;
    return withinClosingDistance(
      space.ofScreen(at),
      start,
      screenScale: space.screenScale,
    );
  }

  /// Shift holds a new vertex, or a handle, to a horizontal, vertical or 45
  /// degree line from [anchor] (After Effects does the same). Nothing to hold
  /// it against yet when [anchor] is null.
  Offset _locked(Offset at, Offset? anchor) =>
      anchor != null && HardwareKeyboard.instance.isShiftPressed
          ? constrainToAxis(anchor, at)
          : at;

  /// The last vertex of the path in progress, on screen: what a new vertex is
  /// held against.
  Offset? get _lastPoint {
    if (_draft.isEmpty) return null;
    final last = _draft.vertices.last;
    return _space.toScreen(last.x, last.y);
  }

  LayerBox? get _target {
    if (_placing || !_draft.isEmpty) return widget.boxes.where((b) => b.id == _begunOn).firstOrNull;
    if (widget.artwork case final artwork?) return artwork.box;
    if (widget.clipSelected) return widget.boxes.where((b) => b.clipId != null).firstOrNull;
    final target = primarySelectedBox(widget.boxes, widget.uiState.selectedLayerIds);
    return target != null && (!viewerEditsClips(widget.uiState) ||
        _altForMask ||
        viewerRowCanMask(widget.uiState, target.id))
        ? target : null;
  }

  /// Whether what is drawn is art rather than a mask: with nothing selected,
  /// or on a shape layer unless Alt is held.
  bool get _drawsArt {
    final box = _target;
    return box == null ||
        ((widget.artwork?.scope.isShape ?? box.isShape) &&
            !_altForMask);
  }

  bool? _maskHeld;

  bool get _altForMask =>
      _maskHeld ?? altActuallyHeld();

  bool get _altMakesMask {
    if (!altActuallyHeld()) return false;
    _maskHeld = false;
    final plain = (_target?.id, _drawsArt);
    _maskHeld = true;
    final held = (_target?.id, _drawsArt);
    _maskHeld = null;
    return plain != held;
  }

  bool _altIsMasks = false;

  void _noteAlt() {
    if (!altActuallyHeld()) _altIsMasks = false;
  }

  bool get _even => _from != null && !_altIsMasks && altActuallyHeld();

  ShapePaint get _paint {
    final box = _target;
    final tools = widget.uiState.tools.paintOf(widget.uiState.tools.tool.group);
    final held = box == null
        ? null
        : shapeTargets(widget.uiState, only: box.id).firstOrNull;
    return held == null
        ? paintOfTools(tools)
        : paintOfShape(shownShape(held), tools, held.layer, onClock(widget.comp, held.layer),
            widget.uiState.playheadFrame.value);
  }

  /// The space the art being drawn lives in, and how to get it back on screen.
  ///
  /// With nothing selected — the case that makes a *shape layer* — there is no
  /// layer map to place every point, and the composition's own placement is the
  /// map.
  ShapeSpace get _space {
    final box = _boxFor(_carrying);
    if (box != null) return ShapeSpace.ofLayer(box);
    return ShapeSpace.ofComp(fitted: widget.fitted, compSize: widget.compSize);
  }

  @override
  Widget build(BuildContext context) {
    if (!_live || widget.clipSelected && _target == null) {
      return const SizedBox.shrink();
    }
    final t = ThemeScope.of(context).theme;
    // A carried path is already on the picture, so its draft is outline only.
    final art = _drawsArt && _carrying == null;
    final space = _space;
    final paint = _paint;
    return Positioned.fill(
      child: TapRegion(
        onTapOutside: (_) {
          if (_isPen && !_draft.isEmpty && !_menuUp) _finishOpen();
        },
        // The hardware crosshair leads: the OS precise pointer moves at
        // input rate whatever the application's frame rate is doing, so it is
        // the thing to aim with. The badge beside it, drawn by the app, only
        // says which shape.
        child: DrawnPointerRegion(
          cursor: SystemMouseCursors.precise,
          onPointer: (at) => setState(() {
            _pointer = at;
            _penPointer = _isPen ? at : null;
          }),
          child: Listener(
            onPointerDown: (event) => _downAt = event.localPosition,
            child: GestureDetector(
              behavior: HitTestBehavior.opaque,
              onTapUp: _isPen ? _onPenTap : null,
              onSecondaryTapUp: _onSecondaryTapUp,
              onPanStart: _onPanStart,
              onPanUpdate: _onPanUpdate,
              onPanEnd: (_) => _onPanEnd(),
              onPanCancel: _onPanCancel,
              child: Stack(children: [
                Positioned.fill(
                  child: CustomPaint(
                    painter: ShapePreviewPainter(
                      tool: widget.tool,
                      space: space,
                      // What the art would be committed with. A mask has no
                      // colour of its own — it cuts — so a drag on a selected
                      // layer previews in the accent instead of promising a fill
                      // that will never appear.
                      fill: !art
                          ? widget.accent
                              .withValues(alpha: _carrying == null ? 1 : 0)
                          : paint.fillOn
                              ? colourOf(paint.fill)
                              : const Color(0x00000000),
                      stroke: art && paint.strokeOn
                          ? colourOf(paint.stroke)
                          : null,
                      strokeWidth: art ? paint.width * space.screenScale : 0,
                      from: _from,
                      to: _to,
                      square: HardwareKeyboard.instance.isShiftPressed,
                      even: _even,
                      draft: _draft,
                      penPointer: _penPointer == null
                          ? null
                          : _locked(_penPointer!, _lastPoint),
                      handleFrom: _handleFrom,
                      handleTo: _handleTo == null
                          ? null
                          : _locked(_handleTo!, _handleFrom),
                      closing: _wouldClose,
                      accent: widget.accent,
                    ),
                  ),
                ),
                ToolPointer(
                  at: _pointer,
                  tool: widget.tool,
                  caption: _drawsArt ? l10n.toolShape : l10n.shapeMask,
                  mark: _drawsArt ? t.m.ink : widget.accent,
                  outline: t.m.sunk,
                ),
              ]),
            ),
          ),
        ),
      ),
    );
  }

  void _onPanStart(DragStartDetails details) {
    if (_refused()) return;
    if (!_isPen || _draft.isEmpty) _dragEscape.begin(_dropDrag);
    final at = _downAt ?? details.localPosition;
    if (_isPen) {
      setState(() {
        _handleFrom = _locked(at, _lastPoint);
        _handleTo = details.localPosition;
      });
      return;
    }
    final masks = _altMakesMask;
    setState(() {
      _maskHeld = _altIsMasks = masks;
      _from = at;
      _to = details.localPosition;
    });
  }

  void _onPanUpdate(DragUpdateDetails details) {
    final dropped = _from == null && _handleFrom == null;
    setState(() {
      _noteAlt();
      _pointer = details.localPosition;
      if (dropped) return;
      if (_isPen) {
        _handleTo = details.localPosition;
        _penPointer = details.localPosition;
      } else {
        _to = details.localPosition;
      }
    });
  }

  void _onPanEnd() {
    _dragEscape.end();
    if (_isPen) {
      _finishHandleDrag();
      return;
    }
    final from = _from;
    final to = _to;
    final even = _even;
    // A drag of a few pixels is a slip of the hand, not a shape.
    if (from != null && to != null && (to - from).distance >= 4) {
      _finishDrag(from, to, even);
    }
    if (mounted) _dropDrag();
  }

  void _finishDrag(Offset from, Offset to, bool even) {
    // The layer's coordinates when one is selected, the composition's when
    // not — the same path either way, and only what it will belong to differs:
    // a mask on the layer, or a new shape layer at the top of the
    // composition.
    _make(from, to,
        even: even, square: HardwareKeyboard.instance.isShiftPressed);
  }

  void _fillComposition() {
    final tools = widget.uiState.tools;
    if (widget.comp != widget.uiState.selectedComp ||
        tools.fullShape.value != widget.tool ||
        widget.clipSelected && _target == null) {
      return;
    }
    tools.fullShape.value = null;
    if (_refused()) return;
    final box = _target;
    final space = _space;
    final Offset from, to;
    if (box != null && !_drawsArt) {
      from = box.framePoint(0, 0);
      to = box.framePoint(1, 1);
    } else {
      Offset placed(Offset at) {
        final (x, y) = space.ofScreen(at);
        return Offset(x, y);
      }

      final fitted = widget.fitted;
      final corner = placed(fitted.topLeft);
      final half = Offset((placed(fitted.topRight) - corner).distance,
              (placed(fitted.bottomLeft) - corner).distance) / 2;
      from = placed(fitted.center) - half;
      to = placed(fitted.center) + half;
    }
    _make(space.toScreen(from.dx, from.dy), space.toScreen(to.dx, to.dy),
        even: false, square: false);
  }

  void _make(Offset from, Offset to,
      {required bool even, required bool square}) {
    final space = _space;
    final (start, end) =
        shapeCorners(space.ofScreen(from), space.ofScreen(to),
            even: even, square: square);
    final path = shapePath(
      tool: widget.tool,
      from: start,
      to: end,
      square: square,
    );
    // The numbers the same shape is made from, so a shape layer's art keeps
    // its size and corners as rows that key.
    final primitive = shapePrimitive(
      tool: widget.tool,
      from: start,
      to: end,
      square: square,
    );
    final box = _target;
    if (box == null) {
      _commitShapeLayer(widget.tool, path, primitive: primitive);
    } else {
      _commit(widget.tool, box, path, primitive: primitive);
    }
  }

  void _onPanCancel() {
    _dragEscape.end();
    _dropDrag();
  }

  void _dropDrag() => setState(() {
        _maskHeld = null;
        _from = null;
        _to = null;
        _handleFrom = null;
        _handleTo = null;
      });

  void _onPenTap(TapUpDetails details) {
    // The path is built in the layer's coordinates when there is a layer, and
    // in the composition's when there is not — the same path either way, and
    // the difference is only which thing it will belong to.
    if (_refused() || _closesOrCarriesOn(details.localPosition)) return;
    final at =
        _space.ofScreen(_locked(details.localPosition, _lastPoint));
    _begin();
    setState(() => _draft = _draft.withCorner(at));
  }

  bool _closesOrCarriesOn(Offset at) {
    final space = _space;
    final start = _draft.first;
    // Closing is judged on where the pointer is, not where Shift would hold it.
    if (start != null &&
        _draft.canClose &&
        withinClosingDistance(space.ofScreen(at), start,
            screenScale: space.screenScale)) {
      final path = _draft.vertices;
      final carrying = _carrying;
      setState(_clearDraft);
      _place(path, closed: true, carrying: carrying);
      return true;
    }
    return _draft.isEmpty && _startCarrying(at);
  }

  void _begin() {
    if (_draft.isEmpty) _begunOn = _target?.id;
  }

  /// A first click on either end of an open path of the selected layer
  /// carries that path on. Its points become the draft with that end last,
  /// so the other end is the one that closes it.
  bool _startCarrying(Offset at) {
    final box = _target;
    if (box == null) return false;
    final paths = widget.uiState.selectedProperties.value;
    final only = pathBeingEdited(
        box.placement?.editTarget.toLayerPaths(paths) ?? paths, boxes: [box]);
    final hit = pathPointAt([box], at, only: only);

    final PathEnd? end = hit == null
        ? _artOpenEnd(box, at)
        : (layer: box.id, path: hit.pathId, index: hit.index, shape: hit.shape);
    return end != null && _carryEnd(box, end);
  }

  bool _carryEnd(LayerBox box, PathEnd end) {
    final path = end.shape
        ? box.shapeContents.items
            .where((i) => i.id == end.path)
            .map((i) => (vertices: i.vertices, closed: i.closed))
            .firstOrNull
        : box.masks
            .where((m) => m.id == end.path)
            .map((m) => (vertices: m.vertices, closed: m.closed))
            .firstOrNull;
    if (path == null || path.closed) return false;
    final last = path.vertices.length - 1;
    if (end.index != 0 && end.index != last) return false;
    final points =
        _shifted(path.vertices, end.shape ? -box.artOrigin : Offset.zero);
    final turned = end.index == 0 && last > 0;
    setState(() {
      _carrying = (
        layer: box.id,
        id: end.path,
        shape: end.shape,
        turned: turned,
        had: points.length
      );
      _draft = PathDraft(vertices: turned ? _turned(points) : points);
    });
    return true;
  }

  PathEnd? _artOpenEnd(LayerBox box, Offset at) {
    PathEnd? best;
    var bestDistance = gizmoAnchorSlop / 2;
    int? hiddenGroup;
    for (final entry in box.shapeContents) {
      final under = hiddenGroup;
      if (under != null && entry.depth > under) continue;
      hiddenGroup = switch (entry.kind) {
        BridgeShapeEntryKind_Group(:final field0) when field0.hidden =>
          entry.depth,
        _ => null,
      };
      final item = switch (entry.kind) {
        BridgeShapeEntryKind_Item(:final field0) => field0,
        _ => null,
      };
      if (item == null || item.hidden || item.closed || item.vertices.isEmpty) {
        continue;
      }
      final last = item.vertices.length - 1;
      for (final i in {0, last}) {
        final v = item.vertices[i];
        if (!box.map.inFront(v.x - box.artOrigin.dx, v.y - box.artOrigin.dy)) {
          continue;
        }
        final d = (box.shapePoint(v.x, v.y) - at).distance;
        if (d <= bestDistance) {
          bestDistance = d;
          best = (layer: box.id, path: item.id, index: i, shape: true);
        }
      }
    }
    return best;
  }

  void _finishHandleDrag() {
    final from = _handleFrom;
    final raw = _handleTo;
    setState(() {
      _handleFrom = null;
      _handleTo = null;
    });
    if (from == null || raw == null || _closesOrCarriesOn(_downAt ?? from)) {
      return;
    }
    final to = _locked(raw, from);
    final space = _space;
    _begin();
    setState(() => _draft = _draft.withBezier(
          space.ofScreen(from),
          space.ofScreen(to),
          independent: altActuallyHeld(),
        ));
  }

  void _commitShapeLayer(ToolMode tool, List<BridgeVertex> path,
      {BridgeShapePrimitive? primitive, bool closed = true}) {
    if (path.length < 2) return;
    try {
      final made = widget.comp.createArtwork(
        artwork: BridgeArtwork.shape(
          name: shapeMaskName(tool),
          contents: [_item(tool, path, primitive, closed)],
        ),
        span: viewerArtworkSpan(widget.uiState),
      );
      widget.onChanged();
      selectArtwork(widget.uiState, made);
    } catch (error) {
      widget.state.postNotice(l10n.couldNotAddShapeLayer, error: true, cause: error);
    }
  }

  /// A piece of art holding [path], or the shape [primitive] makes, painted
  /// with the toolbar's fill and its stroke when that has a width: the two
  /// swatches that had nothing to paint until there were shape layers.
  BridgeShapeItem _item(ToolMode tool, List<BridgeVertex> path,
      BridgeShapePrimitive? primitive, bool closed) {
    final paint = _paint;
    BridgeColour still(ToolColour c) =>
        stillColour(BridgeColourRgba(r: c.r, g: c.g, b: c.b, a: 1));
    return BridgeShapeItem(
      id: UuidValue.fromString(const Uuid().v4()),
      name: shapeMaskName(tool),
      vertices: path,
      closed: closed,
      fill: paint.fillOn ? still(paint.fill) : null,
      stroke:
          paint.strokeOn && paint.width > 0 ? still(paint.stroke) : null,
      strokeWidth: BridgeScalar.static_(paint.width),
      opacity: const BridgeScalar.static_(100),
      dashes: const [],
      dashOffset: const BridgeScalar.static_(0),
      gradient: 0,
      gradientColour: null,
      gradientStartX: const BridgeScalar.static_(0),
      gradientStartY: const BridgeScalar.static_(0),
      gradientEndX: const BridgeScalar.static_(0),
      gradientEndY: const BridgeScalar.static_(0),
      gradientStartOpacity: const BridgeScalar.static_(100),
      gradientEndOpacity: const BridgeScalar.static_(100),
      gradientStartPosition: const BridgeScalar.static_(0),
      gradientEndPosition: const BridgeScalar.static_(100),
      gradientMidpoints: Float64List(0),
      gradientHighlight: const BridgeScalar.static_(0),
      gradientHighlightAngle: const BridgeScalar.static_(0),
      gradientStops: const [],
      gradientMixing: 0,
      combine: 0,
      hidden: false,
      fillHidden: false,
      strokeHidden: false,
      keepWidth: false,
      pathKeys: const [],
      primitive: primitive,
    );
  }

  void _commit(ToolMode tool, LayerBox box, List<BridgeVertex> path,
      {BridgeShapePrimitive? primitive, bool closed = true}) {
    if (path.length < 2) return;
    if (_drawsArt) {
      _addArt(tool, box, path, primitive, closed);
      return;
    }
    try {
      final mask = shapeMask(
        vertices: path,
        name: maskName(tool, box.masks.length),
        closed: closed,
      );
      if (box.edit(widget.uiState, (layer) => layer.addMask(mask: mask))) {
        widget.onChanged();
        final key = '${box.propertyRoot}/masks/${mask.id}';
        widget.uiState.focusPictureProperty(box.placement?.editTarget.propertyPath(key) ?? key);
      }
    } catch (_) {
      // The layer went away, or the engine refused the path. Nothing on
      // screen: the same calm refusal every other tool gives.
    }
  }

  void _carryOn(LayerBox box, _Carrying carrying, List<BridgeVertex> path,
      bool closed) {
    final points = carrying.turned ? _turned(path) : path;
    final at = timeOfFrame(box.compositionIn(widget.comp),
        box.frameIn(widget.uiState.playheadFrame.value));
    void close(LayerReference layer, UuidValue id) {
      if (closed) layer.setPathClosed(id: id, closed: true);
    }

    try {
      asOneUndoStep(box.placement == null ? widget.state.project : null, () {
        if (carrying.shape) {
          final art = _shifted(points, box.artOrigin);
          box.edit(widget.uiState, (layer) {
            box.writeShapes(layer, [
              for (final entry in box.shapeContents)
                if (entry.kind case BridgeShapeEntryKind_Item(field0: final item)
                    when item.id == carrying.id)
                  BridgeShapeEntry(
                      depth: entry.depth,
                      kind: BridgeShapeEntryKind.item(
                          shapeItemWith(item, vertices: art, closed: closed)))
                else
                  entry,
            ], at: at);
            close(layer, box.member(layer, carrying.id));
          });
        } else {
          final mask = box.masks.firstWhere((m) => m.id == carrying.id);
          box.editMask(widget.uiState, mask.id, (layer, id) {
            layer.setMask(
              mask: maskWith(maskEdited(box, mask, (_, __, ___) => points)!,
                  id: id, closed: closed),
              at: at,
            );
            close(layer, id);
          });
        }
      });
      widget.onChanged();
    } catch (_) {
      // The path went away while it was being carried on.
    }
  }

  /// A new piece of art on top of the shape layer [box]. The path was drawn
  /// in the layer's pixels, and the art's own coordinates sit a bounding box
  /// away from those.
  void _addArt(ToolMode tool, LayerBox box, List<BridgeVertex> path,
      BridgeShapePrimitive? primitive, bool closed) {
    final o = box.artOrigin;
    BridgeScalar moved(BridgeScalar s, double by) =>
        BridgeScalar.static_((s as BridgeScalar_Static).field0 + by);
    try {
      _editLayer(box, (layer) => layer.addShapeItem(
        item: _item(tool, _shifted(path, o), switch (primitive) {
          null => null,
          final p => BridgeShapePrimitive(
              kind: p.kind,
              positionX: moved(p.positionX, o.dx),
              positionY: moved(p.positionY, o.dy),
              width: p.width,
              height: p.height,
              roundness: p.roundness,
              points: p.points,
              rotation: p.rotation,
              outerRadius: p.outerRadius,
              innerRadius: p.innerRadius,
              outerRoundness: p.outerRoundness,
              innerRoundness: p.innerRoundness,
            ),
        }, closed),
      ));
    } catch (_) {
      // The layer went away between the press and the release.
    }
  }

  void _editLayer(LayerBox box, void Function(LayerReference) write) {
    box.edit(widget.uiState, write);
    widget.onChanged();
  }
}

typedef _Carrying = ({
  UuidValue layer,
  UuidValue id,
  bool shape,
  bool turned,
  int had
});

List<BridgeVertex> _shifted(List<BridgeVertex> path, Offset by) => [
      for (final v in path)
        BridgeVertex(
            x: v.x + by.dx,
            y: v.y + by.dy,
            tanInX: v.tanInX,
            tanInY: v.tanInY,
            tanOutX: v.tanOutX,
            tanOutY: v.tanOutY),
    ];

List<BridgeVertex> _turned(List<BridgeVertex> path) => [
      for (final v in path.reversed)
        BridgeVertex(
            x: v.x,
            y: v.y,
            tanInX: v.tanOutX,
            tanInY: v.tanOutY,
            tanOutX: v.tanInX,
            tanOutY: v.tanInY),
    ];

/// Where the art being drawn lives, and how to put it on screen.
///
/// A shape tool draws in the selected layer's coordinates when there is one and
/// in the composition's when there is not. Both are a pair of maps and nothing
/// else, so the preview takes the pair rather than a layer it might not have.
class ShapeSpace {
  final Offset Function(double x, double y) toScreen;
  final (double, double) Function(Offset at) ofScreen;

  /// How many screen pixels one of this space's pixels covers — what every
  /// fixed-screen-distance rule (the Pen's closing ring) divides by.
  final double screenScale;

  const ShapeSpace({
    required this.toScreen,
    required this.ofScreen,
    this.screenScale = 1,
  });

  factory ShapeSpace.ofLayer(LayerBox box) => ShapeSpace(
        toScreen: box.map.toScreen,
        ofScreen: (at) {
          final p = box.map.layerOf(at);
          return (p.dx, p.dy);
        },
        screenScale: box.map.viewScale * box.map.sx,
      );

  /// The composition's own placement — the space a new shape layer's art is
  /// built in when there is no layer to ask. The same conversion the
  /// Type tool places a click with, so the two cannot drift apart.
  factory ShapeSpace.ofComp({required Rect fitted, required Size compSize}) {
    final scale = compSize.width == 0 ? 1.0 : fitted.width / compSize.width;
    return ShapeSpace(
      toScreen: (x, y) =>
          Offset(fitted.left + x * scale, fitted.top + y * scale),
      ofScreen: (at) =>
          ((at.dx - fitted.left) / scale, (at.dy - fitted.top) / scale),
      screenScale: scale,
    );
  }
}

class ShapePreviewPainter extends CustomPainter {
  final ToolMode tool;
  final ShapeSpace space;

  /// The fill and stroke the art would be committed with, so the preview shows
  /// the shape rather than only its outline. Translucent, because it is
  /// a shape that does not exist yet.
  final Color fill;
  final Color? stroke;
  final double strokeWidth;

  final Offset? from;
  final Offset? to;
  final bool square;
  final bool even;
  final PathDraft draft;
  final Offset? penPointer;
  final Offset? handleFrom;
  final Offset? handleTo;

  final bool closing;
  final Color accent;

  const ShapePreviewPainter({
    required this.tool,
    required this.space,
    required this.fill,
    required this.stroke,
    required this.strokeWidth,
    required this.from,
    required this.to,
    required this.square,
    this.even = false,
    required this.draft,
    required this.penPointer,
    required this.handleFrom,
    required this.handleTo,
    required this.closing,
    required this.accent,
  });

  @override
  void paint(Canvas canvas, Size size) {
    final outline = Paint()
      ..color = accent
      ..style = PaintingStyle.stroke
      ..strokeWidth = 1;

    // The dragged shape, drawn as the real path rather than as its bounding
    // box: an ellipse being dragged should look like an ellipse.
    if (from != null && to != null) {
      final (start, end) =
          shapeCorners(space.ofScreen(from!), space.ofScreen(to!),
              even: even, square: square);
      final path = shapePath(
        tool: tool,
        from: start,
        to: end,
        square: square,
      );
      if (path.isNotEmpty) {
        final screen = _screenPath(path, closed: true);
        _paintPreview(canvas, screen);
        canvas.drawPath(screen, outline);
      }
    }

    if (draft.isEmpty && handleFrom == null) return;

    if (draft.vertices.isNotEmpty) {
      // A path still being built is previewed as it would land if ended now:
      // open, its fill closed by a straight line, as the engine fills it.
      final open = _screenPath(draft.vertices, closed: false);
      if (draft.vertices.length > 1) {
        _paintPreview(
            canvas, _screenPath(draft.vertices, closed: false)..close(),
            edge: open);
      }
      canvas.drawPath(open, outline);
      // Every placed vertex, and the first one larger: it is the one a click
      // has to land on to close the shape.
      for (var i = 0; i < draft.vertices.length; i++) {
        final v = draft.vertices[i];
        final at = space.toScreen(v.x, v.y);
        canvas.drawCircle(at, i == 0 ? 5 : 3, Paint()..color = accent);
      }
      // Near enough to close: the first vertex grows a ring, and the pointer
      // wears one too. Two marks rather than one, because the question
      // has two halves — *which* point closes the path, and whether the click
      // about to be made is that one.
      if (closing) {
        final ring = Paint()
          ..color = accent
          ..style = PaintingStyle.stroke
          ..strokeWidth = 1.5;
        final first = draft.vertices.first;
        canvas.drawCircle(
            space.toScreen(first.x, first.y), closingRingRadius, ring);
        final pointer = penPointer;
        if (pointer != null) {
          canvas.drawCircle(pointer, closingRingRadius * 0.6, ring);
        }
      }
      // The edge that would be drawn if the pointer clicked now — as the curve
      // it would actually be, not as a straight line.
      //
      // The last point placed may have handles pulled out of it, and those
      // handles bend the edge *leaving* it. Drawing that edge straight promised
      // one shape and delivered another the moment the next point landed. The
      // curve is the same cubic the committed path uses, with the pointer
      // standing in for a vertex that has no handles yet.
      //
      // **While the next vertex's own handles are being pulled out**
      // the edge stops being a guess: the vertex is already placed — it is
      // where the press landed — so the curve runs to *there*, and bends into
      // it by the handle facing back along the path, which is the mirror of the
      // one under the pointer. It is the shape that will exist the moment the
      // button comes up, drawn as it is being aimed rather than after.
      final landing = handleFrom ?? penPointer;
      if (landing != null) {
        final last = draft.vertices.last;
        final from = space.toScreen(last.x, last.y);
        final out =
            space.toScreen(last.x + last.tanOutX, last.y + last.tanOutY);
        // The new vertex's *in* handle. A vertex with no handles yet — an
        // ordinary hover — has none, so the curve runs straight into it.
        final into = _incomingHandle(landing);
        canvas.drawPath(
          Path()
            ..moveTo(from.dx, from.dy)
            ..cubicTo(out.dx, out.dy, into.dx, into.dy, landing.dx, landing.dy),
          Paint()
            ..color = accent.withValues(alpha: 0.5)
            ..style = PaintingStyle.stroke
            ..strokeWidth = 1,
        );
      }
    }

    final hFrom = handleFrom;
    final hTo = handleTo;
    if (hFrom != null && hTo != null) {
      final mirrored = hFrom * 2 - hTo;
      canvas.drawLine(hFrom, hTo, outline);
      if (!altActuallyHeld()) {
        canvas.drawLine(hFrom, mirrored, outline);
        canvas.drawCircle(mirrored, 3, Paint()..color = accent);
      }
      canvas.drawCircle(hTo, 3, Paint()..color = accent);
      canvas.drawCircle(hFrom, 4, Paint()..color = accent);
    }
  }

  /// The shape as it would be committed — the fill, then the stroke — under the
  /// accent outline that says it is still being drawn.
  ///
  /// **Translucent on purpose.** A solid preview is indistinguishable from a
  /// shape that already exists, and this one does not: nothing is in the
  /// document until the drag ends. Half opacity reads as "this is what you are
  /// about to get" while still showing the colour, which is the thing the fill
  /// swatch could not answer before.
  void _paintPreview(Canvas canvas, Path path, {Path? edge}) {
    canvas.drawPath(
      path,
      Paint()
        ..color = fill.withValues(alpha: fill.a * previewOpacity)
        ..style = PaintingStyle.fill,
    );
    final colour = stroke;
    if (colour == null || strokeWidth <= 0) return;
    canvas.drawPath(
      edge ?? path,
      Paint()
        ..color = colour.withValues(alpha: colour.a * previewOpacity)
        ..style = PaintingStyle.stroke
        ..strokeWidth = strokeWidth
        ..strokeJoin = StrokeJoin.round,
    );
  }

  /// The control point the edge *arrives* at [landing] through.
  ///
  /// While a vertex's handles are being dragged out, the one that faces back
  /// along the path is the mirror of the one under the pointer — unless Alt has
  /// broken the pair, in which case the incoming side keeps where it was, which
  /// is the vertex itself. With no drag in flight there are no handles yet and
  /// the edge arrives straight.
  Offset _incomingHandle(Offset landing) {
    final hTo = handleTo;
    if (handleFrom == null || hTo == null) return landing;
    if (altActuallyHeld()) return landing;
    return landing * 2 - hTo;
  }

  /// A mask path in layer space, as a screen path — cubics between each pair of
  /// vertices, using their facing handles, which is exactly how the engine
  /// reads the same numbers. The cubic walk itself is [bezierPath], shared
  /// with the gizmo's outlines.
  Path _screenPath(List<BridgeVertex> vertices, {required bool closed}) =>
      bezierPath(
        count: vertices.length,
        at: (i) => space.toScreen(vertices[i].x, vertices[i].y),
        tangentOut: (i) => space.toScreen(vertices[i].x + vertices[i].tanOutX,
            vertices[i].y + vertices[i].tanOutY),
        tangentIn: (i) => space.toScreen(vertices[i].x + vertices[i].tanInX,
            vertices[i].y + vertices[i].tanInY),
        closed: closed,
      );

  @override
  bool shouldRepaint(ShapePreviewPainter old) => true;
}
