import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/state.dart';

import '../state/dropper.dart';
import '../state/preview_throttle.dart';
import '../widgets/dropper_overlay.dart';

mixin ViewerMagnifier<T extends StatefulWidget> on State<T> {
  LumitUiState get magnifierUi;
  CompositionReference get magnifierComp;
  int get magnifierView;
  Rect get magnifierFitted;
  DropperArm? get magnifierArm;
  int get magnifierRegion => 1;
  int get magnifierReach => dropperGrid ~/ 2;
  (Color, String)? magnifierWord(BridgeSampledPixels window, int x, int y) =>
      null;

  Offset? magnifierCursor;
  OverlayEntry? _entry;
  Offset? _overlayCursor;
  Rect _overlayBounds = Rect.zero;
  final PreviewThrottle _reads = PreviewThrottle();

  @override
  void dispose() {
    hideMagnifier();
    _reads.cancel();
    super.dispose();
  }

  void magnify(Offset local, Offset global) {
    magnifierCursor = local;
    _noteOverlayPosition(global);
    _sync();
    if (!magnifierFitted.contains(local) || magnifierCovers(local)) return;
    _reads.request(() => readMagnifier(local));
  }

  void hideMagnifier() {
    _entry?.remove();
    _entry = null;
  }

  void dropMagnifier() {
    hideMagnifier();
    magnifierCursor = null;
    _overlayCursor = null;
  }

  void redrawMagnifier() => _entry?.markNeedsBuild();

  void redrawMagnifierAfterFrame() {
    if (_entry == null) return;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted) _entry?.markNeedsBuild();
    });
  }

  void _sync() {
    final at = magnifierCursor;
    if (at == null ||
        !magnifierFitted.contains(at) ||
        _overlayCursor == null ||
        magnifierArm == null) {
      hideMagnifier();
      return;
    }
    if (_entry != null) {
      _entry!.markNeedsBuild();
      return;
    }
    final overlay = Overlay.maybeOf(context);
    if (overlay == null) return;
    _entry = OverlayEntry(builder: (_) => _magnifier());
    overlay.insert(_entry!);
  }

  void _noteOverlayPosition(Offset global) {
    final box = Overlay.maybeOf(context)?.context.findRenderObject();
    if (box is! RenderBox || !box.attached || !box.hasSize) {
      _overlayCursor = null;
      return;
    }
    _overlayCursor = box.globalToLocal(global);
    _overlayBounds = Offset.zero & box.size;
  }

  Widget _magnifier() {
    final at = magnifierCursor;
    final overlayAt = _overlayCursor;
    final arm = magnifierArm;
    if (at == null || overlayAt == null || arm == null) {
      return const SizedBox.shrink();
    }
    final origin = dropperViewfinderOrigin(
      overlayAt,
      _overlayBounds,
      size: arm.reads == DropperReads.part
          ? dropperPartTagSize
          : dropperViewfinderSize,
    );
    return Positioned(
      left: origin.dx,
      top: origin.dy,
      child: IgnorePointer(
        child: ValueListenableBuilder<BridgeSampledPixels?>(
          valueListenable: magnifierUi.dropperPatch,
          builder: (context, window, _) {
            final centre = window == null
                ? (0, 0)
                : windowPixelAt(window, magnifierU(at), magnifierV(at));
            return DropperViewfinder(
              arm: arm,
              window: window,
              centre: centre,
              region: magnifierRegion,
              word: window == null
                  ? null
                  : magnifierWord(window, centre.$1, centre.$2),
            );
          },
        ),
      ),
    );
  }

  double magnifierU(Offset local) => magnifierFitted.width <= 0
      ? 0
      : ((local.dx - magnifierFitted.left) / magnifierFitted.width)
          .clamp(0.0, 1.0);

  double magnifierV(Offset local) => magnifierFitted.height <= 0
      ? 0
      : ((local.dy - magnifierFitted.top) / magnifierFitted.height)
          .clamp(0.0, 1.0);

  bool magnifierCovers(Offset local) {
    final ui = magnifierUi;
    final window = ui.dropperPatch.value;
    if (window == null || window.view != magnifierView) return false;
    if (window.frame.toInt() != ui.playheadFrame.value) return false;
    if (ui.dropperRevision != ui.model.heldRevision) return false;
    if (window.layerAlone != (magnifierArm?.sampleLayer != null)) return false;
    final (x, y) =
        windowPixelAt(window, magnifierU(local), magnifierV(local));
    return windowCovers(window, x, y, reach: magnifierReach);
  }

  void readMagnifier(Offset local) {
    final arm = magnifierArm;
    if (arm == null) return;
    magnifierUi.requestDropperSample(arm, magnifierU(local), magnifierV(local),
        comp: magnifierComp, view: magnifierView);
  }
}
