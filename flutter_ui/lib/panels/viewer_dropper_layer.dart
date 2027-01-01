
import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart' show HardwareKeyboard;
import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/keymap.dart';

import '../state/dropper.dart';
import '../state/keymap.dart';
import '../state/preview_throttle.dart';
import '../widgets/escape_ladder.dart';
import 'viewer_gizmo.dart' show LayerBox;
import 'viewer_magnifier.dart';

/// The armed dropper over the picture: the magnifier, the sample-size wheel,
/// and the **drag** that picks (docs/07 §6.1).
///
/// **A pick is a drag.** The press does not write anything. It starts a
/// gesture: every move stages the sample under the pointer and previews it, so
/// a colour is *swept* and a point is *slid* into place while the picture
/// answers; the release commits that last sample once, which is the one undo
/// step. Escape puts back what the drag was previewing.
///
/// **Why it lives here.** The pixels being picked are the Viewer's, and only
/// this panel knows where the picture actually sits on screen at the current
/// magnification and pan. What is *done* with the pick is not this panel's
/// business at all: the parameter that armed the tool handed over closures,
/// and this calls them.
///
/// Nothing at all while the tool is not armed — not a hit-test, not a listener.
class DropperLayer extends StatefulWidget {
  final CompositionReference comp;
  final LumitUiState uiState;
  final int viewId;

  final Rect fitted;

  /// Every layer's box as the gizmo has it, asked for only when a point pick
  /// lands, so a point in a layer's own pixels goes through that layer's map.
  final List<LayerBox> Function() boxes;

  const DropperLayer({
    super.key,
    required this.comp,
    required this.uiState,
    required this.viewId,
    required this.fitted,
    required this.boxes,
  });

  @override
  State<DropperLayer> createState() => _DropperLayerState();
}

class _DropperLayerState extends State<DropperLayer>
    with ViewerMagnifier<DropperLayer> {
  @override
  LumitUiState get magnifierUi => widget.uiState;
  @override
  CompositionReference get magnifierComp => widget.comp;
  @override
  int get magnifierView => widget.viewId;
  @override
  Rect get magnifierFitted => widget.fitted;
  @override
  DropperArm? get magnifierArm => widget.uiState.dropper.value;
  @override
  int get magnifierRegion => _region;

  /// How many pixels a side are averaged. One — this pixel and no other —
  /// until Shift+scroll says otherwise, and remembered for as long as the tool
  /// stays armed.
  int _region = dropperRegions.first;

  /// The previews the pick drag itself sends, bounded separately from the reads
  /// above: a render is a great deal more work than a 66 KiB window, and the
  /// two rates have nothing to do with each other.
  final PreviewThrottle _previews = PreviewThrottle();

  /// The sample the drag has staged — what a release would commit, and what a
  /// preview shows. Null before the first covered sample of a gesture, which is
  /// what makes a press on a picture nothing has been read of commit nothing.
  DropperSample? _staged;

  bool get _dragging => widget.uiState.dropperPicking;
  set _dragging(bool picking) => widget.uiState.dropperPicking = picking;

  /// The box of the layer a point pick is in, read once when the press lands
  /// so the drag asks nothing more. Null picks in the composition's pixels.
  LayerBox? _pointBox;

  @override
  void initState() {
    super.initState();
    // Escape puts the tool away wherever the focus happens to be — a tool armed
    // by accident must never need a click on the picture to get rid of.
    _escapeRelease = EscapeLadder.register(EscapeRung.gesture, _escape);
    widget.uiState.dropper.addListener(_onArmChanged);
  }

  @override
  void dispose() {
    _escapeRelease?.call();
    _escapeRelease = null;
    widget.uiState.dropper.removeListener(_onArmChanged);
    // A held preview tick must not fire into a panel that has gone. Nothing is
    // reverted here: reverting renders, and rendering from `dispose` is the
    // setState-while-tearing-down fault transform_rows had to defer round.
    _previews.cancel();
    super.dispose();
  }

  String? _armedId;

  /// Armed or disarmed: forget where the pointer was. The magnifier belongs to
  /// the pointer being over the picture, and nothing else.
  void _onArmChanged() {
    final id = widget.uiState.dropper.value?.id;
    final same = id != null && id == _armedId;
    _armedId = id;
    if (same) return;
    dropMagnifier();
    // Whatever a drag had staged belongs to the arm that is going, not to the
    // one arriving. No revert here: disarming is *also* what a committed pick
    // does, and putting the old value back after a commit would undo it.
    _previews.cancel();
    _staged = null;
    _dragging = false;
    if (mounted) setState(() {});
  }

  @override
  void didUpdateWidget(DropperLayer old) {
    super.didUpdateWidget(old);
    // A different composition is a different picture; a window read against the
    // old one is meaningless now.
    if (old.comp.internalid != widget.comp.internalid) {
      widget.uiState.dropperPatch.value = null;
      hideMagnifier();
    }
    // The picture moved under the pointer (a zoom, a pan, the panel resized):
    // which pixel is under the pointer has changed, so the magnifier has to be
    // redrawn — but AFTER this build, never during it. Marking an overlay entry
    // dirty from inside a build is the "setState() called during build" error.
    if (old.fitted != widget.fitted) redrawMagnifierAfterFrame();
  }

  VoidCallback? _escapeRelease;

  bool _escape() {
    if (widget.uiState.dropper.value == null) return false;
    // Escape mid-drag puts back what was being previewed *and* puts the tool
    // away — the convention every staged gesture keeps (docs/07 §4).
    _abandon();
    widget.uiState.disarmDropper();
    return true;
  }

  /// Throw away a drag in progress: stop the previews, and ask whatever armed
  /// the tool to put its own value back. Nothing was ever committed, so there
  /// is no undo step to unwind — only a picture to correct.
  void _abandon() {
    _previews.cancel();
    final staged = _staged;
    _staged = null;
    _dragging = false;
    if (staged != null) widget.uiState.dropper.value?.onRevert?.call();
  }

  @override
  Widget build(BuildContext context) {
    return ValueListenableBuilder<DropperArm?>(
      valueListenable: widget.uiState.dropper,
      builder: (context, arm, _) =>
          arm == null ? const SizedBox.shrink() : _armed(context, arm),
    );
  }

  Widget _armed(BuildContext context, DropperArm arm) {
    return Positioned.fill(
      child: MouseRegion(
        cursor: SystemMouseCursors.precise,
        onExit: (_) => setState(dropMagnifier),
        child: Listener(
          behavior: HitTestBehavior.opaque,
          onPointerHover: (e) => _moved(e.localPosition, e.position),
          onPointerMove: (e) => _moved(e.localPosition, e.position),
          onPointerSignal: (e) {
            if (e is! PointerScrollEvent) return;
            if (!widget.uiState.keymap
                .wheelHeld(BridgeWheelAction.dropperSample)) {
              return;
            }
            final scroll = wheelDelta(e);
            if (scroll.abs() < 0.5) return;
            // Nothing is asked of the engine here: the window in hand already
            // holds every pixel a wider region could want.
            setState(() =>
                _region = nextDropperRegion(_region, scroll < 0 ? 1 : -1));
            if (magnifierCursor case final at? when _dragging) _stage(arm, at);
            redrawMagnifier();
          },
          onPointerDown: (e) {
            if (e.buttons == kPrimaryButton) {
              _pressed(arm, e.localPosition, e.position);
            }
          },
          onPointerUp: (e) => _released(arm, e.localPosition),
          onPointerCancel: (_) => _abandon(),
          child: const SizedBox.expand(),
        ),
      ),
    );
  }

  /// The pointer moved. Redrawing is free — the magnifier reads the window
  /// already in hand — so the engine is only asked when that window has run out
  /// of pixels under the pointer.
  void _moved(Offset local, Offset global) {
    if (!mounted) return;
    setState(() => magnify(local, global));
    final arm = widget.uiState.dropper.value;
    final inside = widget.fitted.contains(local);
    // A move with the button down is the pick itself moving: stage the sample
    // under the pointer and show it. The read below still happens when the
    // window has run out, so a sweep across the picture keeps answering.
    //
    // A point goes on past the picture's edge. A colour stops there, because
    // there is nothing beyond it to read.
    if (_dragging &&
        arm != null &&
        (inside || arm.reads == DropperReads.position)) {
      _stage(arm, local);
    }
  }

  /// A press **starts** a pick when it lands on the picture, and puts the tool
  /// away when it lands anywhere else — the same escape the egui build gave, so
  /// a dropper armed in error is dismissed by clicking away from the frame.
  ///
  /// A point is the exception: it can sit outside the frame, so a press out
  /// there is a pick like any other, and Escape or the button puts it away.
  ///
  /// Nothing is written here. The press only stages what is under it, so that a
  /// click that never moves still has a value to commit on release.
  ///
  /// **A press is a position too.** A touch or a stylus has no hover, so the
  /// press says where it is like any other movement does.
  void _pressed(DropperArm arm, Offset local, Offset global) {
    if (arm.reads != DropperReads.position && !widget.fitted.contains(local)) {
      widget.uiState.disarmDropper();
      return;
    }
    setState(() => magnify(local, global));
    _dragging = true;
    _staged = null;
    _pointBox = null;
    final layer = arm.pointLayer;
    if (arm.reads == DropperReads.position && layer != null) {
      for (final box in widget.boxes()) {
        if (box.id == layer && !box.bounds.isEmpty) _pointBox = box;
      }
    }
    _stage(arm, local);
  }

  /// One tick of the pick drag: the sample under the pointer, staged and
  /// previewed.
  ///
  /// Nothing is staged off a window that does not answer for this pixel — a
  /// frame the playhead has since left, or one the pointer has outrun. Another
  /// read is asked for instead, and the next move stages off the reply; a
  /// release with nothing staged commits nothing at all rather than a value
  /// lifted from a picture that is not the one on screen.
  void _stage(DropperArm arm, Offset local) {
    final window = widget.uiState.dropperPatch.value;
    if (arm.reads == DropperReads.position) {
      // A point is where the pointer is, not a pixel: it needs no window, and
      // it is not held to the picture's edge.
      final fitted = widget.fitted;
      if (fitted.isEmpty) return;
      // An effect's point is in its layer's own pixels, so the pointer goes
      // back through that layer's map and is a fraction of its own frame.
      final box = _pointBox;
      final at = box == null ? local - fitted.topLeft : box.map.layerOf(local);
      final size = box?.bounds ?? fitted.size;
      _staged = DropperSample(
        r: 0,
        g: 0,
        b: 0,
        depth: 0,
        x: 0,
        y: 0,
        xFrac: at.dx / size.width,
        yFrac: at.dy / size.height,
        frame: box?.bounds,
        region: _region,
      );
    } else if (window == null || !magnifierCovers(local)) {
      readMagnifier(local);
      return;
    } else {
      final (x, y) = windowPixelAt(window, magnifierU(local), magnifierV(local));
      _staged = sampleFromWindow(window, _region, x, y, partName: arm.partName);
    }
    if (arm.onPreview == null) return;
    // Built inside the closure, so a held tick sends where the pointer is now
    // rather than where it was when the interval started ([PreviewThrottle]).
    _previews.request(() {
      final staged = _staged;
      if (staged != null) arm.onPreview!(staged);
    });
  }

  /// The release: **one** commit, of the last sample the drag staged, and the
  /// tool goes away. A press on a picture nothing has been read of stages
  /// nothing, so it commits nothing and stays armed for the next attempt.
  void _released(DropperArm arm, Offset local) {
    if (!_dragging) return;
    _dragging = false;
    // A held preview would otherwise render provisional values *after* the
    // commit and put the pre-commit picture back on screen.
    _previews.cancel();
    final staged = _staged;
    _staged = null;
    if (staged == null) return;
    arm.onPick(staged);
    if (arm.reads == DropperReads.part &&
        HardwareKeyboard.instance.isShiftPressed) {
      return;
    }
    widget.uiState.disarmDropper();
  }
}
