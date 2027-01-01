
import 'dart:async';
import 'dart:math' as math;

import 'package:flutter/material.dart';
import 'package:flutter/scheduler.dart' show SchedulerBinding;

import '../../l10n/strings.dart';
import '../../state/background.dart' show showWindow;
import '../../state/workspace.dart';
import '../../theme/motion.dart';
import '../../theme/theme.dart';
import '../escape_ladder.dart';
import 'base.dart';
import 'menus.dart';
import 'motion.dart';
import 'popups.dart';

/// The overlay of the floating window in front, when one is and is big
/// enough to hold a dialogue. Set by the dock (lib/shell/dock_widget.dart).
OverlayState? Function()? frontWindowOverlay;

/// The main window's overlay, where a dialogue asked for from a floating
/// window too small to hold it opens. A floating window's own lookups stop
/// at its view, so the dock says.
OverlayState? Function()? mainWindowOverlay;

/// Every window's overlay but [own], so a dialogue up in one window stops
/// the pointer in the rest.
List<OverlayState> Function(OverlayState own)? otherWindowOverlays;

final Map<OverlayState, List<VoidCallback>> _modalsIn = {};

bool modalOpenIn(OverlayState? overlay) =>
    _modalsIn[overlay]?.isNotEmpty ?? false;

/// Dismiss every dialogue up in [overlay], unanswered: its window is going,
/// and whoever asked must not wait for ever.
void dismissModalsIn(OverlayState? overlay) {
  for (final dismiss in [...?_modalsIn[overlay]]) {
    dismiss();
  }
}

final List<VoidCallback> _projectModals = [];

void dismissProjectModals() {
  for (final dismiss in [..._projectModals]) {
    dismiss();
  }
}

/// How small a window can be and still hold a dialogue: the main window's
/// own least size.
const Size _roomForDialogue = Size(840, 560);

/// Where a window asked for from [context] opens: the window the work is in.
/// Asked from the main window, by a shortcut or a menu, while a floating
/// window is in front, it opens in that one. Asked from a floating window too
/// small to hold it, it opens in the main window, which comes forward.
OverlayState _overlayFor(BuildContext context) {
  final own = Overlay.of(context);
  final main = WidgetsBinding.instance.platformDispatcher.implicitView?.viewId;
  if (View.maybeOf(own.context)?.viewId == main) {
    return frontWindowOverlay?.call() ?? own;
  }
  final size = MediaQuery.maybeSizeOf(own.context);
  if (size != null &&
      (size.width < _roomForDialogue.width ||
          size.height < _roomForDialogue.height)) {
    final root = mainWindowOverlay?.call();
    if (root != null && root.mounted) {
      unawaited(showWindow());
      return root;
    }
  }
  return own;
}

bool roomForDialogue(Size size) =>
    size.width >= _roomForDialogue.width &&
    size.height >= _roomForDialogue.height;

/// A centred modal on the app Overlay, with a dimmed backdrop. A click on the
/// backdrop dismisses only a window without an [id].
/// Completes with whatever `close` was given, or null when dismissed.
///
/// **Escape closes it from the ladder's dialogue rung**, with null, which is
/// what a click on the scrim gives, too.
///
/// The window is **movable** — dragging anywhere on it that no control claims
/// moves it — and, when [initialSize] is given, **resizable** from
/// any corner. Give an [id] and where it was left is remembered in
/// the workspace store, so it opens where it was last put, this session and the
/// next. Windows without an id always open centred at their natural
/// size, which is what a one-question confirmation wants.
///
/// A [modeless] window is a panel that floats over the work instead: no
/// scrim, so a click beside it reaches the panels, and neither Escape nor the
/// keyboard is taken from them. Only its own close mark closes it.
///
/// A [still] window is simply there, with no entrance and no wash fading in,
/// for one opened from the keyboard many times a day.
Future<T?> showLumitModal<T>({
  required BuildContext context,
  required Widget Function(void Function(T?) close) builder,
  String? id,
  Size? initialSize,
  Size minSize = const Size(320, 240),
  bool dimBackground = true,
  bool modeless = false,
  bool still = false,
  bool ofProject = true,
  List<Rect> beside = const [],
}) {
  if (!modeless && !inLumitPopup(context)) closeLumitPopups();
  final overlay = _overlayFor(context);
  final completer = Completer<T?>();
  late OverlayEntry entry;
  // One window answering another, a confirmation and then the dialogue it
  // was guarding, opens before the screen has shown the gap between them.
  // The wash is then already up as far as the eye is concerned, so it stays
  // up rather than fading in a second time.
  final takesOver = _modalJustLeft;
  // While it is up, the other windows take no pointer: what the dialogue is
  // about must not change under it from a window it does not cover.
  final others = modeless
      ? const <OverlayState>[]
      : [...?otherWindowOverlays?.call(overlay)];
  final blocks = [
    for (final _ in others)
      OverlayEntry(
        builder: (_) => Positioned.fill(
          child: Listener(
              behavior: HitTestBehavior.opaque,
              child: const SizedBox.expand()),
        ),
      ),
  ];
  final placed = <OverlayEntry>[];
  final ghost = GlobalKey();
  if (takesOver) _ghostDrop?.call();
  late final VoidCallback dismiss;
  void close(T? v) {
    if (completer.isCompleted) return;
    completer.complete(v);
    final scope =
        ghost.currentContext?.getInheritedWidgetOfExactType<ThemeScope>();
    if (scope != null && scope.motion.leaves && !still) {
      _ghostDrop = leaveGhost(ghost, overlay,
          spec: scope.motion.modal.exit,
          scale: scope.motion.modalScale,
          scrim: modeless || !dimBackground ? null : scope.theme.scrim);
    }
    _projectModals.remove(dismiss);
    _modalsIn[overlay]?.remove(dismiss);
    if (_modalsIn[overlay]?.isEmpty ?? false) _modalsIn.remove(overlay);
    // Removing from a window that has gone does nothing, which is right.
    for (final block in placed) {
      block.remove();
    }
    entry.remove();
    _noteModalLeft();
  }

  dismiss = () => close(null);
  if (!modeless) (_modalsIn[overlay] ??= []).add(dismiss);
  if (ofProject) _projectModals.add(dismiss);

  entry = OverlayEntry(
    // The entry's **own** context, not the caller's. The window outlives
    // whatever opened it — a menu item, another dialogue closing as this one
    // opens — and reading the theme off the opener's context left the scrim
    // depending on an element that had since been taken down. The next rebuild
    // then filled the screen with "looking up a deactivated widget's ancestor
    // is unsafe". The overlay's own context is alive for exactly as long as
    // the entry is.
    builder: (overlayContext) {
      final scope = ThemeScope.of(overlayContext);
      final motion = scope.motion;
      return Stack(
        children: [
          if (!modeless)
            Positioned.fill(
              child: GestureDetector(
                behavior: HitTestBehavior.opaque,
                // Only a one-question window goes on a click beside it. One
                // with an id holds work, such as a filled-in export, which a
                // stray click must not throw away.
                onTap: id == null ? () => close(null) : null,
                child: MetaData(
                  metaData: popupPressStops,
                  child: Entrance.scrim(
                    spec: takesOver || still ? MotionSpec.still : motion.scrim,
                    child: ColoredBox(
                      color: dimBackground
                          ? scope.theme.scrim
                          : const Color(0x00000000),
                    ),
                  ),
                ),
              ),
            ),
          _MovableWindow(
            id: id,
            initialSize: initialSize,
            minSize: minSize,
            modeless: modeless,
            beside: beside,
            onDismiss: modeless ? null : () => close(null),
            // The window arrives once and leaves at once (docs/15 §8): what
            // was dismissed is gone, and the caller's next window never opens
            // over one still fading out.
            child: Entrance(
              spec: still ? MotionSpec.still : motion.modal,
              rise: motion.modalRise,
              scale: motion.modalScale,
              leads: true,
              child: RepaintBoundary(key: ghost, child: builder(close)),
            ),
          ),
        ],
      );
    },
  );
  overlay.insert(entry);
  for (final (i, other) in others.indexed) {
    if (!other.mounted) continue;
    other.insert(blocks[i]);
    placed.add(blocks[i]);
  }
  return completer.future;
}

bool _modalJustLeft = false;
VoidCallback? _ghostDrop;

void _noteModalLeft() {
  if (_modalJustLeft) return;
  _modalJustLeft = true;
  SchedulerBinding.instance
      .addPostFrameCallback((_) => _modalJustLeft = false);
}

/// Where movable windows remember being left. The shell points this at the one
/// [Workspace] it loaded at start-up; it is null in a widget test, which simply
/// means a window there opens centred and forgets where it was dragged.
Workspace? modalPlacementStore;

int _openModals = 0;

/// Whether a modal window is up.
///
/// The panels register their keyboard commands on the hardware keyboard rather
/// than holding focus, so nothing about a dialogue being open stopped them
/// hearing a keypress meant for it: `Enter` in the Pre-compose dialogue was
/// also `Enter` in the Timeline, and renamed a layer behind the window instead
/// of pressing the button in front of it. A panel command is about the panel,
/// and while a modal is up the panel is not what is being used.
///
/// Counted by the windows themselves as they mount and unmount, rather than by
/// the open and close calls: a window can also leave by having the tree taken
/// down under it, and a count only the close path decremented would stick above
/// zero and leave the keyboard dead for the rest of the session.
///
/// Also true for the length of an arrow key or Enter pressed while a menu is
/// up, which the menu answers, so the panels stand down for those as well.
bool get lumitModalOpen => _openModals > 0 || menuTakesKey;

/// For a modal surface that is not a [_MovableWindow] — the FX console
/// is the one today. Counted from `initState` and `dispose`, for the
/// reason the window count is: a surface can leave by having the tree taken
/// down under it.
void markModalMounted() => _openModals++;
void markModalUnmounted() => _openModals--;

/// A window that can be dragged around the app window and, when it has a size,
/// resized from any corner.
///
/// It sits at the centre and carries an *offset* from there rather than an
/// absolute position: that way it needs to know nothing about how big it is to
/// open centred, and a placement saved on one monitor still opens on screen on
/// another. The offset is clamped so the middle of the window can never leave
/// the app window — drag it as far as you like, it is always grabbable again.
class _MovableWindow extends StatefulWidget {
  final String? id;
  final Size? initialSize;
  final Size minSize;
  final Widget child;

  final VoidCallback? onDismiss;

  final bool modeless;
  final List<Rect> beside;

  const _MovableWindow({
    required this.id,
    required this.initialSize,
    required this.minSize,
    required this.child,
    this.onDismiss,
    this.modeless = false,
    this.beside = const [],
  });

  @override
  State<_MovableWindow> createState() => _MovableWindowState();
}

@visibleForTesting
(Offset, Size) placeBeside(List<Rect> taken, Size room, Size size, Size least) {
  const margin = 12.0;
  final held = (Offset.zero & room).deflate(margin);
  var best = (Offset.zero, size);
  var fewest = double.infinity;
  for (final (width, height) in [
    (size.width, size.height),
    (size.width, least.height),
    (least.width, size.height),
    (least.width, least.height),
  ]) {
    final at = Size(
        math.min(width, held.width), math.min(height, held.height));
    for (final corner in [
      Alignment.bottomRight,
      Alignment.topRight,
      Alignment.bottomLeft,
      Alignment.topLeft,
    ]) {
      final box = corner.inscribe(at, held);
      var area = 0.0;
      for (final each in taken) {
        final over = box.intersect(each);
        area += math.max(over.width, 0) * math.max(over.height, 0);
      }
      if (area >= fewest) continue;
      fewest = area;
      best = (box.center - room.center(Offset.zero), at);
    }
  }
  return best;
}

class _MovableWindowState extends State<_MovableWindow> {
  final FocusScopeNode _focus = FocusScopeNode();
  Offset _offset = Offset.zero;
  Size? _size;
  late bool _placed;
  Size? _room;

  @override
  void initState() {
    super.initState();
    if (!widget.modeless) {
      _openModals++;
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (mounted && !_focus.hasFocus) _focus.requestFocus();
      });
    }
    final dismiss = widget.onDismiss;
    if (dismiss != null) {
      _escapeRelease = EscapeLadder.register(EscapeRung.dialog, () {
        dismiss();
        return true;
      });
    }
    _size = widget.initialSize;
    final id = widget.id;
    final saved = id == null ? null : modalPlacementStore?.windowPlacements[id];
    _placed = saved != null;
    if (saved != null) {
      _offset = saved.offset;
      // A fixed-size window keeps its natural size however big it was when the
      // placement was written — only a resizable one takes a size back.
      if (widget.initialSize != null && saved.size != null) _size = saved.size;
    }
  }

  @override
  void dispose() {
    if (!widget.modeless) _openModals--;
    _escapeRelease?.call();
    _escapeRelease = null;
    _focus.dispose();
    super.dispose();
  }

  /// How to stand down from the ladder. Held here rather than beside the call
  /// that opened the window, for the reason the modal count is: a window can
  /// leave by having the tree taken down under it, and a claim only the close
  /// path released would go on eating Escape for the rest of the session.
  VoidCallback? _escapeRelease;

  void _remember() {
    final id = widget.id;
    if (id == null) return;
    modalPlacementStore?.rememberWindow(id, WindowPlacement(_offset, _size));
  }

  void _reset() {
    setState(() {
      _offset = Offset.zero;
      _size = widget.initialSize;
      _placed = false;
    });
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted) _remember();
    });
  }

  Offset _clampOffset(Offset o, BoxConstraints box) => Offset(
        o.dx.clamp(-box.maxWidth / 2, box.maxWidth / 2),
        o.dy.clamp(-box.maxHeight / 2, box.maxHeight / 2),
      );

  Size? _clampSize(Size? s, BoxConstraints box) => s == null
      ? null
      : Size(
          // The window's minimum gives way to an app window smaller than it.
          s.width.clamp(math.min(widget.minSize.width, box.maxWidth),
              box.maxWidth),
          s.height.clamp(math.min(widget.minSize.height, box.maxHeight),
              box.maxHeight),
        );

  static const _corners = [
    (Alignment.topLeft, SystemMouseCursors.resizeUpLeft),
    (Alignment.topRight, SystemMouseCursors.resizeUpRight),
    (Alignment.bottomLeft, SystemMouseCursors.resizeDownLeft),
    (Alignment.bottomRight, SystemMouseCursors.resizeDownRight),
  ];

  Widget _grip(LumitTheme t, BoxConstraints box, Alignment corner,
      MouseCursor cursor) {
    final marked = corner == Alignment.bottomRight;
    return MouseRegion(
      cursor: cursor,
      child: GestureDetector(
        supportedDevices: dragDevices,
        key: ValueKey(marked
            ? 'window-resize-grip'
            : 'window-resize-grip-${corner.x < 0 ? 'left' : 'right'}'
                '-${corner.y < 0 ? 'top' : 'bottom'}'),
        behavior: HitTestBehavior.opaque,
        onPanUpdate: (d) => setState(() => _resize(d.delta, corner, box)),
        onPanEnd: (_) => _remember(),
        child: marked
            ? CustomPaint(
                size: const Size(14, 14), painter: _GripPainter(t.hairline))
            : const SizedBox(width: 8, height: 8),
      ),
    );
  }

  void _resize(Offset by, Alignment corner, BoxConstraints box) {
    final was = _clampSize(_size, box)!;
    final now = _clampSize(
        Size(was.width + by.dx * corner.x, was.height + by.dy * corner.y),
        box)!;
    // The window is anchored at its centre, so growing it by one pixel means
    // moving it half a pixel towards the held corner for the opposite one to
    // stay put.
    _offset = _clampOffset(
        _offset +
            Offset((now.width - was.width) / 2 * corner.x,
                (now.height - was.height) / 2 * corner.y),
        box);
    _size = now;
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    return LayoutBuilder(
      builder: (context, box) {
        // The gesture handlers accumulate onto the *state*, never onto these:
        // several pointer moves can arrive between two frames, and every one of
        // them would read the same stale value from this build and the window
        // would move a fraction of the distance dragged.
        if (!_placed) {
          _placed = true;
          if (_size case final size? when widget.beside.isNotEmpty) {
            final (at, held) =
                placeBeside(widget.beside, box.biggest, size, widget.minSize);
            _offset = at;
            _size = held;
          }
        }
        final size = _clampSize(_size, box);
        if (size != null && _room != null && _room != box.biggest) {
          final x = (box.maxWidth - size.width) / 2;
          final y = (box.maxHeight - size.height) / 2;
          _offset = Offset(_offset.dx.clamp(-x, x), _offset.dy.clamp(-y, y));
        }
        _room = box.biggest;
        final offset = _clampOffset(_offset, box);

        return Center(
          child: Transform.translate(
            offset: offset,
            // The grip is a *sibling* of the window, not something inside it.
            // Nested drag detectors both join the gesture arena for a pointer
            // that lands on the inner one and neither ends up moving anything;
            // as siblings the topmost — the grip — takes the corner and the
            // window takes everywhere else.
            child: Stack(
              children: [
                GestureDetector(
                  supportedDevices: dragDevices,
                  // Anything with its own drag — a slider, a scrolling list, a
                  // text selection — wins the gesture over this, so dragging a
                  // control still does what the control does and dragging the
                  // window's own chrome moves the window.
                  onPanUpdate: (d) => setState(
                    () => _offset = _clampOffset(_offset + d.delta, box),
                  ),
                  onPanEnd: (_) => _remember(),
                  child: SizedBox(
                    width: size?.width,
                    height: size?.height,
                    // Its own focus scope, so Tab cycles inside the window
                    // rather than wandering into the panels behind it, and
                    // reading order — left to right, then top to bottom —
                    // rather than widget-tree order, which nests columns
                    // inside rows and visits them in whatever order the
                    // layout code happened to compose them.
                    child: FocusScope(
                      node: _focus,
                      child: FocusTraversalGroup(
                        policy: ReadingOrderTraversalPolicy(),
                        child: _WindowScope(window: this, child: widget.child),
                      ),
                    ),
                  ),
                ),
                if (size != null)
                  for (final (corner, cursor) in _corners)
                    Positioned(
                      left: corner.x < 0 ? 0 : null,
                      right: corner.x > 0 ? 0 : null,
                      top: corner.y < 0 ? 0 : null,
                      bottom: corner.y > 0 ? 0 : null,
                      child: _grip(t, box, corner, cursor),
                    ),
              ],
            ),
          ),
        );
      },
    );
  }
}

class _WindowScope extends InheritedWidget {
  const _WindowScope({required this.window, required super.child});
  final _MovableWindowState window;

  @override
  bool updateShouldNotify(_WindowScope old) => false;
}

void showWindowMenu(BuildContext context, Offset at, {VoidCallback? onClose}) {
  final window = context.getInheritedWidgetOfExactType<_WindowScope>()?.window;
  if (window == null) return;
  showLumitPopup<void>(
    context: context,
    position: at,
    builder: (close) => FloatSurface(
      child: IntrinsicWidth(
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            commandRow(
                window.widget.initialSize == null
                    ? l10n.windowResetPlace
                    : l10n.windowResetSizeAndPlace,
                window._reset,
                () => close(null),
                id: 'window-menu-reset'),
            if (onClose != null) ...[
              const MenuDivider(),
              commandRow(l10n.close, onClose, () => close(null),
                  id: 'window-menu-close'),
            ],
          ],
        ),
      ),
    ),
  );
}

class _GripPainter extends CustomPainter {
  final Color color;
  const _GripPainter(this.color);

  @override
  void paint(Canvas canvas, Size size) {
    final p = Paint()
      ..color = color
      ..strokeWidth = 1
      ..strokeCap = StrokeCap.round;
    for (final inset in [3.0, 6.5, 10.0]) {
      canvas.drawLine(
        Offset(size.width - 2, size.height - inset),
        Offset(size.width - inset, size.height - 2),
        p,
      );
    }
  }

  @override
  bool shouldRepaint(_GripPainter old) => old.color != color;
}
