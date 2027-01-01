// The Viewer, on the flutter_rust_bridge API.
//
// The composition's transport says play, stop and seek, and draws whichever
// frame last arrived. It runs no clock and schedules nothing: the engine
// chooses frames, paces them against the audio, and stops itself at the end,
// and every frame it publishes says which frame it is — so the playhead follows
// the picture rather than predicting it, except that adaptive playback counts
// it on between pictures at the comp's rate.

import 'dart:async';
import 'dart:math' as math;
import 'dart:typed_data';
// Aliased, and not as `ui`: half this file already calls the session state
// `ui`, and a local of that name would shadow the prefix where it is needed.
import 'dart:ui' as dartui;

import 'package:flutter/gestures.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter/scheduler.dart' show Ticker;
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/keymap.dart';
import 'package:lumit_flutter/src/rust/api/audio.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/footage.dart';
import 'package:lumit_flutter/src/rust/api/project_item.dart';
import 'package:lumit_flutter/src/rust/api/state.dart';
import 'package:lumit_flutter/src/rust/lib.dart';
import 'package:provider/provider.dart';
import 'package:uuid/uuid.dart';

import '../icons/icons.dart';
import '../icons/lumit_icon.dart' as glyph;
import '../icons/lumit_icons.dart';
import '../l10n/strings.dart';
import '../shell/dock_widget.dart' show DockOffTopLine, DockPaneHandle;
import '../shell/model_settings_dialog.dart' show showDroppedModelSettingsFrb;
import '../shell/run_script_frb.dart' show runDroppedScripts;
import '../shell/welcome_frb.dart' show EmptyStageFrb;
import 'media_waveform.dart';
import '../src/rust/api/template/media_library.dart' show scrubSource;
import '../state/audio_notices.dart';
import '../state/dock.dart';
import '../state/drag_payloads.dart';
import '../state/playhead_drag.dart';
import '../state/settings.dart';
import '../state/timecode.dart';
import '../state/viewer_views.dart';
import '../state/viewer_view.dart';
import '../state/workspace.dart';
import '../widgets/controls.dart';
import '../widgets/time_readout.dart';
import '../theme/motion.dart';
import '../theme/theme.dart';
import '../widgets/colour_picker.dart';
import '../widgets/swipe_zoom.dart';
import '../shell/steady_press.dart' show pressReach;
import '../state/tools.dart' show ToolGroup;
import 'viewer_bar.dart';
import 'viewer_camera.dart' show altNavigates;
import 'viewer_compare.dart';
import 'viewer_export.dart';
import 'viewer_view_cube.dart' show ViewLookTag;
import 'viewer_deck.dart';
import 'viewer_item_drop.dart';
import 'viewer_menus.dart';
import 'viewer_rulers.dart' show viewerRulerBand;
import 'viewer_picture.dart'
    if (dart.library.js_interop) 'viewer_picture_web.dart';
import 'viewer_stage.dart';
import 'viewer_strips.dart';
import 'viewer_shape_layer.dart' show ShapeSpace;
import 'viewer_zoom.dart';
import 'angle_viewer_frb.dart';
import 'timeline_extras_frb.dart' show showMenuAt, TimelineAxis, TimelineTicksPainter, PlayheadMarker, Segment, SegmentOption;
import 'timeline_time_selection.dart';
import 'timeline_snap.dart' show PlayheadSnap, SnapTarget, SnapKind;
import 'place_items.dart';
import 'timeline_drop.dart';

// Re-exported: every panel, test and tool that wants a piece of the Viewer
// imports this file.
export 'viewer_bar.dart';
export 'viewer_dropper_layer.dart';
export 'viewer_stage.dart';
export 'viewer_strips.dart';

part 'source_timeline.dart';
part 'source_media.dart';

// --- The project's own picture ----------------------------------------------
//
// In plain terms: when a project is saved, the welcome screen wants a small
// picture of it to show on its recent row next time. The picture it wants is
// the composition as it looks right now — which is exactly what the Viewer is
// already showing, inside the very [RepaintBoundary] the Snapshot button
// photographs.
//
// **The photograph comes first** because it is free when the Viewer is up —
// already painted, already the frame the user is looking at — and
// `Workspace.compThumbnailPng` is what every save falls back to when it is not.

/// The picture boundary of the Viewer currently on screen, or null when there
/// is no Viewer up — the welcome screen's window, or a workspace with the panel
/// closed. Set by the panel while it is mounted; see `_lendPicture`.
GlobalKey? viewerPictureKey;

Rect? viewerPictureRect(BuildContext context) {
  final picture = viewerPictureKey?.currentContext;
  final box = picture?.findRenderObject();
  if (picture == null ||
      box is! RenderBox ||
      !box.hasSize ||
      View.maybeOf(picture) != View.maybeOf(context)) {
    return null;
  }
  return MatrixUtils.transformRect(
      box.getTransformTo(null), Offset.zero & box.size);
}

/// The views holding a snapshot, by engine id, so a menu with no panel in
/// hand knows whether Compare ▸ Snapshot can do anything.
final Set<int> _snapshotViews = {};

bool viewerHasSnapshot(int viewId) => _snapshotViews.contains(viewId);

/// Photograph the composition on screen as a small PNG, for the welcome
/// screen's recent rows.
///
/// Null whenever there is nothing honest to hand back: no Viewer up, a boundary
/// that has not painted yet, or a driver that will not read the picture back.
/// A missing thumbnail is an ordinary state and the row is built for it.
Future<Uint8List?> captureViewerPicturePng() async {
  final boundary = viewerPictureKey?.currentContext?.findRenderObject();
  if (boundary is! RenderRepaintBoundary) return null;
  final size = boundary.size;
  if (size.isEmpty) return null;
  // The boundary is the *whole* picture at the current magnification, not the
  // visible part of it (see the stack in `_stage`), so this is the composition
  // frame however the Viewer happens to be zoomed or panned.
  final ratio =
      (Workspace.projectThumbnailPixels / size.width).clamp(0.001, 1.0);
  final shot = await boundary.toImage(pixelRatio: ratio);
  try {
    final png = await shot.toByteData(format: dartui.ImageByteFormat.png);
    return png?.buffer.asUint8List();
  } finally {
    shot.dispose();
  }
}

/// Which part of [picture] the [panel] around it can actually show, in the
/// picture's own coordinates.
///
/// The whole of it while the picture fits; the panel's own rectangle, slid onto
/// the picture, once magnification has taken the rest off screen. Empty when the
/// two do not meet at all — a picture panned right off the panel.
///
/// Only the offset between the two is used, because between the picture and the
/// panel there is nothing but [Positioned]: the magnification is in the
/// picture's *size*, not in a transform over it.
Rect visiblePictureCrop(RenderRepaintBoundary picture, RenderBox panel) {
  final origin = picture.localToGlobal(Offset.zero, ancestor: panel);
  return (Offset.zero & panel.size)
      .shift(-origin)
      .intersect(Offset.zero & picture.size);
}

class ViewerPanelFrb extends StatefulWidget {
  final PaneId pane;

  const ViewerPanelFrb({
    super.key,
    this.pane = const (panel: Panel.viewer, instance: 0),
  });

  @override
  State<ViewerPanelFrb> createState() => _ViewerPanelLayoutState();
}

class _ViewerPanelLayoutState extends State<ViewerPanelFrb>
    with WidgetsBindingObserver {
  @override
  void initState() {
    super.initState();
    WidgetsBinding.instance.addObserver(this);
  }

  @override
  void dispose() {
    WidgetsBinding.instance.removeObserver(this);
    super.dispose();
  }

  /// Back in front, the frame is asked for again, since a file may have been
  /// saved over from another program meanwhile.
  @override
  void didChangeAppLifecycleState(AppLifecycleState state) {
    if (state == AppLifecycleState.resumed) {
      context.read<LumitUiState>().requestFrame();
    }
  }

  @override
  Widget build(BuildContext context) {
    final ui = context.watch<LumitUiState>();
    return ListenableBuilder(
      listenable: ui.views,
      builder: (context, _) {
        final views = ui.views.forPane(widget.pane);
        final layout = ui.views.layoutOf(widget.pane);
        final compare = ui.views.compareOf(widget.pane);
        if (views.isEmpty) return const EmptyStageFrb();
        // A source side with nothing loaded takes no room: the composition
        // has the pane until a clip is opened into it.
        final shown = [
          for (final view in views)
            if (view.mode != ViewMode.footage || view.sourceKey != null) view,
        ];
        if (shown.length == 2 && ui.selectedComp == null &&
            shown.any((v)=>v.mode==ViewMode.composition && v.compId==null) &&
            shown.any((v)=>v.mode==ViewMode.footage)) {
          return _surface(ui,shown.firstWhere((v)=>v.mode==ViewMode.footage),alone:true);
        }
        if (shown.length < 2) {
          return _surface(ui, shown.isEmpty ? views.first : shown.first,
              alone: true);
        }
        if (compare.pairsViews) {
          // A wipe is one picture under one bar, so neither side wears the
          // active edge.
          final wipe = compare == CompareMode.wipe;
          return ViewerCompare(
            mode: compare,
            at: ui.views.dividerOf(widget.pane),
            onDivider: (at) => ui.views.setDivider(widget.pane, at),
            left: _surface(ui, shown[0], edge: !wipe, wipeLead: wipe),
            right: (side) => _surface(ui, shown[1], wipe: side),
            leftView: shown[0],
            rightView: shown[1],
            swapped: ui.views.paneSwapped.contains(widget.pane),
          );
        }
        return _grid(ui, shown, layout);
      },
    );
  }

  /// One view, wearing the accent edge when it is the active one: with several
  /// pictures on screen, which one the Timeline and the menus are following
  /// has to be visible without hunting for it.
  ///
  /// A press anywhere in it fronts it, before the content sees the event —
  /// the same rule the dock's own pane chrome follows, one level down.
  Widget _surface(LumitUiState ui, ViewerSurface view,
      {bool alone = false,
      bool edge = true,
      bool wipeLead = false,
      ViewerWipe? wipe}) {
    Widget surface = ViewerViewSurface(
      key: ValueKey(view.id),
      pane: widget.pane,
      view: view,
      wipe: wipe,
      wipeLead: wipeLead,
    );
    // One of several pictures, each under its own bars: none of them is a
    // floating window's top line.
    if (!alone) surface = DockOffTopLine(child: surface);
    // One view in the pane is the pane, so it needs no edge of its own: the
    // dock already draws one round the active pane.
    // A wipe's second side lends its picture and takes no presses, so the
    // first view stays the one the app is working in.
    if (wipe != null) return surface;
    if (alone || !edge) {
      return Listener(
          onPointerDown: (_) => ui.frontView(view.id), child: surface);
    }
    final t = ThemeScope.of(context).theme;
    final active = view.id == ui.views.activeId;
    return Listener(
      onPointerDown: (_) => ui.frontView(view.id),
      child: Container(
        foregroundDecoration: BoxDecoration(
          border: Border.all(
            // Always drawn, transparent when it is not the active one: a
            // border that comes and goes resizes the picture under it.
            color: active ? t.m.accentLine : t.m.inkAt(0),
            width: 1,
          ),
        ),
        child: surface,
      ),
    );
  }

  Widget _grid(LumitUiState ui, List<ViewerSurface> views, ViewLayout layout) {
    final t = ThemeScope.of(context).theme;
    final gap = t.tokens.tileGap;
    Widget row(List<ViewerSurface> pair) => Row(
          children: [
            for (var i = 0; i < pair.length; i++) ...[
              if (i > 0) SizedBox(width: gap),
              Expanded(child: _surface(ui, pair[i])),
            ],
          ],
        );
    if (layout == ViewLayout.twoDown) {
      return Column(
        children: [
          Expanded(child: _surface(ui, views[0])),
          SizedBox(height: gap),
          Expanded(child: _surface(ui, views[1])),
        ],
      );
    }
    if (layout == ViewLayout.four && views.length >= 4) {
      return Column(
        children: [
          Expanded(child: row(views.sublist(0, 2))),
          SizedBox(height: gap),
          Expanded(child: row(views.sublist(2, 4))),
        ],
      );
    }
    return row(views);
  }
}

class ViewerViewSurface extends StatefulWidget {
  final PaneId pane;
  final ViewerSurface view;

  /// This view as a wipe's second side: its picture alone, from the line
  /// across, at the first view's zoom and pan.
  final ViewerWipe? wipe;

  /// This view as a wipe's first side, whose zoom and pan the second takes.
  final bool wipeLead;

  const ViewerViewSurface({
    super.key,
    required this.pane,
    required this.view,
    this.wipe,
    this.wipeLead = false,
  });

  @override
  State<ViewerViewSurface> createState() => _ViewerPanelFrbState();
}

class _ViewerPanelFrbState extends State<ViewerViewSurface>
    with SingleTickerProviderStateMixin {
  /// This surface's view. Every piece of "how you are looking" is read from
  /// and written back to it, so it survives a rebuild, a workspace switch and
  /// a reopen, and two views on one composition can differ
  /// (docs/impl/multi-viewer.md §1.3).
  ///
  /// With *share view options* on, the options come from the active view
  /// instead, which is what the switch means.
  ViewerSurface get _view =>
      _uiOrNull?.views.optionsFor(widget.view) ?? widget.view;

  LumitUiState? get _uiOrNull => _boundUi;

  /// Where the picture sits: this view's own place, or in a wipe the first
  /// view's, so the two pictures stay in register.
  ViewerSurface get _place => widget.wipe?.registerTo ?? _view;

  double? get _zoom => _place.magnification;
  set _zoom(double? z) => _place.magnification = z;

  Offset get _pan => Offset(_place.panX, _place.panY);
  set _pan(Offset p) {
    _place.panX = p.dx;
    _place.panY = p.dy;
  }

  /// In a wipe the two sides share one place, so a move on either side
  /// redraws both: once per frame, and only when the place has moved.
  (double?, Offset)? _placeTold;
  bool _placeQueued = false;

  @override
  void setState(VoidCallback fn) {
    if (!mounted) return;
    super.setState(fn);
    if ((widget.wipe == null && !widget.wipeLead) || _placeQueued) return;
    _placeQueued = true;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      _placeQueued = false;
      final now = (_zoom, _pan);
      if (!mounted || now == _placeTold) return;
      _placeTold = now;
      _uiOrNull?.views.touch();
    });
  }

  ViewerChannel get _channel => _view.channel;
  set _channel(ViewerChannel c) => _view.channel = c;

  /// The composition this Viewer has already asked for a frame of — so
  /// fronting another one asks once, not on every rebuild.
  UuidValue? _askedFor;

  /// Edits made anywhere in the document, which are the other reason the
  /// picture has to be asked for again.
  StreamSubscription<ScopedChange>? _changes;

  /// The zoom's own motion.
  ///
  /// A magnification change is a *place* changing, not a value being nudged, so
  /// it is worth animating: jumping the picture from one magnification to
  /// another loses the reader's place, and the whole point of anchored zooming
  /// is that the place is kept. Held here rather than in an implicitly animated
  /// widget because the two things being animated — the magnification and the
  /// pan — have to move together or the anchor point drifts mid-flight.
  final _dropBoxes = ItemDropBoxes();
  late final AnimationController _zoomMotion;

  @override
  void initState() {
    super.initState();
    _lendPicture();
    // Built here rather than lazily on first use: a `late final` field is
    // constructed the first time it is *read*, and the first read on a Viewer
    // that was never zoomed is `dispose` — which builds a ticker against a
    // widget that has already left the tree, and throws.
    _zoomMotion = AnimationController(vsync: this)
      ..addStatusListener((status) {
        // The picture is rendered at the size it is *shown* at, so the frame in
        // hand is the wrong resolution once the magnification has changed.
        // Asked for at the end rather than per tick: a render per frame of a
        // 120 ms animation is a render per frame for no visible gain.
        if (status == AnimationStatus.completed) _afterLayout();
      });
  }

  /// Where the animation started from, resolved to real numbers: the target may
  /// be "fit", which is a rule rather than a number, and a lerp needs both ends.
  double? _zoomFrom;
  Offset _panFrom = Offset.zero;
  (double?, Offset)? _beforeDrag;

  /// How a zoom flies under the shell's shape and motion setting, read in
  /// [build] because that is where the theme scope is in reach.
  MotionSpec _zoomFlight = MotionSpec.still;

  /// How far through a zoom flight the picture is, eased, or null when none
  /// is running.
  double? get _flightAt => _zoomFrom != null && _zoomMotion.value < 1
      ? _zoomFlight.curve.transform(_zoomMotion.value)
      : null;

  // --- Snapshots (docs/07 §2.2 item 14) -------------------------------------
  //
  // A snapshot is a *display* affordance: the picture on screen, kept, and put
  // back over the picture while a button is held, for the before/after read
  // every grade leans on. Nothing crosses the bridge — no engine copy, no cache
  // entry, no export path anywhere near it. What is stored is exactly what the
  // stage's own [RepaintBoundary] rasterised, which is the picture and not the
  // marks over it: the wireframes, the region and every tool layer are siblings
  // of that boundary in the stack rather than children of it.

  /// The boundary the camera photographs: the picture alone.
  final GlobalKey _pictureKey = GlobalKey();

  /// Lend that boundary to [captureViewerPicturePng] while this Viewer is up.
  ///
  /// A field rather than a `GlobalKey` constant because a global key must be
  /// unique in the tree, and nothing stops a workspace from carrying two
  /// Viewers; the last one built is the one photographed, and a Viewer only
  /// gives the slot up if it is still holding it.
  void _lendPicture() => viewerPictureKey = _pictureKey;

  void _returnPicture() {
    if (identical(viewerPictureKey, _pictureKey)) viewerPictureKey = null;
  }

  dartui.Image? _snapshot;

  /// Which slice of the picture that snapshot is, as fractions of the picture's
  /// own rectangle — null while there is no snapshot. Held as fractions rather
  /// than pixels because the picture it goes back over is the one on screen
  /// *now*, at whatever magnification has happened since.
  Rect? _snapshotArea;

  bool _showingSnapshot = false;

  final ViewerMenuHost _menus = ViewerMenuHost();

  @override
  void dispose() {
    playheadDragged(false);
    _returnPicture();
    _unbind();
    _resize?.cancel();
    _zoomMotion.dispose();
    _shownPercent.dispose();
    _dropBoxes.dispose();
    _snapshot?.dispose();
    _snapshotViews.remove(widget.view.engineId);
    super.dispose();
  }

  /// Photograph the picture as it stands — the part of it on screen.
  ///
  /// At the device's own pixel ratio, so a snapshot held against the live
  /// picture is the same sharpness rather than a softer copy of it, and **never
  /// more pixels than the panel itself has**, because the bounds are the panel's
  /// and not the picture's. The boundary is the picture's rectangle, which is
  /// the *comp* at this magnification and not the panel: at 800 % on an HD comp
  /// it is 15360 pixels across, and photographing that whole would ask for
  /// gigabytes of pixels nobody can see, on a button that must never be a risk
  /// to press. What is off screen is what is dropped; what is on screen keeps
  /// every pixel it is drawn with.
  Future<void> _takeSnapshot() async {
    final boundary = _pictureKey.currentContext?.findRenderObject();
    final panel = context.findRenderObject();
    if (boundary is! RenderRepaintBoundary || panel is! RenderBox) return;
    // The layer rather than the render object, because only the layer takes a
    // rectangle: `RenderRepaintBoundary.toImage` is this same call with the
    // whole of the boundary passed in, and there is no other way to ask for
    // part of it. The field is protected for subclasses of [RenderObject]; the
    // cast to [OffsetLayer] is the one the framework's own `toImage` makes.
    // ignore: invalid_use_of_protected_member
    final layer = boundary.layer;
    final picture = boundary.size;
    if (layer is! OffsetLayer || !panel.hasSize || picture.isEmpty) return;
    final crop = visiblePictureCrop(boundary, panel);
    if (crop.isEmpty) return;
    final ratio = MediaQuery.devicePixelRatioOf(context);
    final dartui.Image shot;
    try {
      shot = await layer.toImage(crop, pixelRatio: ratio);
    } catch (_) {
      return;
    }
    if (!mounted) {
      shot.dispose();
      return;
    }
    final old = _snapshot;
    _snapshotViews.add(widget.view.engineId);
    setState(() {
      _snapshot = shot;
      _snapshotArea = Rect.fromLTRB(
        crop.left / picture.width,
        crop.top / picture.height,
        crop.right / picture.width,
        crop.bottom / picture.height,
      );
    });
    // After the frame, not during the swap: the old image may be on screen this
    // very instant (Show held while Take is pressed), and disposing an image a
    // live [RawImage] still points at is a crash rather than a saving.
    WidgetsBinding.instance.addPostFrameCallback((_) => old?.dispose());
  }

  /// Show the stored picture while the button is down, and stop the moment it
  /// is up. Releasing the button is the whole of its lifecycle.
  void _holdSnapshot(bool held) {
    if (_snapshot == null && held) return;
    if (_showingSnapshot == held) return;
    setState(() => _showingSnapshot = held);
  }

  void _clearSnapshot() {
    final old = _snapshot;
    _snapshotViews.remove(widget.view.engineId);
    // A compare against it has nothing left to compare with.
    final ui = _uiOrNull;
    if (ui != null && ui.views.compareOf(widget.pane) == CompareMode.snapshot) {
      ui.views.setCompare(widget.pane, CompareMode.none);
    }
    setState(() {
      _snapshot = null;
      _snapshotArea = null;
      _showingSnapshot = false;
    });
    WidgetsBinding.instance.addPostFrameCallback((_) => old?.dispose());
  }

  /// Take the Viewer to [scale] (null = fit) and [pan], smoothly when the shell
  /// animates at all.
  ///
  /// [from] is the magnification being left, which the caller already knows
  /// from the rectangle it measured — asking for it again here would need the
  /// constraints, which live in the layout builder.
  void _goToZoom(double? scale, Offset pan,
      {required double from, bool fly = true}) {
    // From the pan on screen, as the scale is, so a zoom sent mid-flight
    // carries on from where the picture is rather than jumping.
    final at = _flightAt;
    final panFrom = at == null ? _pan : Offset.lerp(_panFrom, _pan, at)!;
    setState(() {
      _zoomFrom = from;
      _panFrom = panFrom;
      _zoom = scale;
      _pan = pan;
    });
    if (!fly || _zoomFlight.isStill) {
      _zoomMotion.value = 1;
      _afterLayout();
      return;
    }
    _zoomMotion.duration = _zoomFlight.duration;
    _zoomMotion.forward(from: 0);
  }

  void _afterLayout() {
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted) _onPlayheadChanged();
    });
  }

  /// Something changed the document: tell the engine, which decides what to do
  /// about it. Every commit comes through here — this panel makes no edits
  /// itself, so there is no local shortcut to take.
  void _onDocumentChanged() {
    _facts = null;
    final ui = _boundUi;
    if (ui == null) return;
    ui.requestViewerFrame(widget.view, force: ui.views.active == widget.view);
  }

  /// What this panel has to ask the *engine* about the composition, as against
  /// what it reads from the model: its settings and its pixel size.
  ///
  /// Asked once and held until an edit lands. Neither can change
  /// without one, and they were being re-asked on every rebuild — which meant
  /// every pointer movement of a Hand-tool pan crossed the bridge four times
  /// and more. A pan changes where the picture is drawn and nothing else; it
  /// must ask the engine nothing at all.
  ({BridgeCompSettings settings, BridgeCompSize size, int start})? _facts;

  ({BridgeCompSettings settings, BridgeCompSize size, int start})? _factsOf(
      CompositionReference comp) {
    final held = _facts;
    if (held != null) return held;
    try {
      return _facts = (
        settings: comp.getSettings(),
        size: comp.getSize(),
        start: comp.frameAtTime(time: comp.getStartTimecode()),
      );
    } catch (_) {
      // Deleted a moment ago. The shell fronts another comp once the
      // engine's change arrives; until then there is nothing to show.
      return null;
    }
  }

  List<FootageReference> _footageOf(LumitUiState ui) => <FootageReference>[
        for (final entry in ui.model.heldLayers)
          if (entry.info.source case ItemReference_Footage(:final field0))
            field0,
      ];

  LumitUiState? _boundUi;

  void _unbind() {
    final ui = _boundUi;
    if (ui == null) return;
    ui.playheadFrame.removeListener(_onPlayheadChanged);
    ui.viewerZoomRequest.removeListener(_onZoomRequest);
    _changes?.cancel();
    _changes = null;
    _askedFor = null;
    _boundUi = null;
  }

  /// The View menu, a chord or the command palette asked for a magnification
  /// (docs/07 §2.2, §15). The panel answers because only it knows where the
  /// magnification is now and what "fit" would mean at this size.
  ///
  /// A step is taken about the middle of the panel rather than about the
  /// pointer: there is no pointer in a menu choice, and the middle is the one
  /// point a keyboard zoom can promise to keep. That is why the pan goes back
  /// to zero — the picture is re-centred, not left where a drag had pushed it.
  /// A zoom command from a key or a menu lands at once. Keys repeat, and a
  /// flight on every repeat makes a held key feel late.
  void _onZoomRequest() {
    final request = _boundUi?.viewerZoomRequest.value;
    if (request == null || !mounted) return;
    final from = _shownScale;
    switch (request.$2) {
      case ViewerZoomCommand.fit:
        _goToZoom(null, Offset.zero, from: from, fly: false);
      case ViewerZoomCommand.zoomIn:
        _goToZoom(_clampZoom(from * zoomToolStep), Offset.zero,
            from: from, fly: false);
      case ViewerZoomCommand.zoomOut:
        _goToZoom(_clampZoom(from / zoomToolStep), Offset.zero,
            from: from, fly: false);
    }
  }

  static double _clampZoom(double scale) =>
      scale.clamp(minViewerZoom, maxViewerZoom).toDouble();

  @override
  Widget build(BuildContext context) {
    final ui = Provider.of<LumitUiState>(context);
    // **A view of a piece of footage is not a view of a composition**
    // (docs/impl/multi-viewer.md §3.6). It has no playhead, no layers and no
    // transport, so it takes none of the chrome below.
    if (widget.view.mode == ViewMode.footage) {
      _unbind();
      return FootageStageFrb(
        view: widget.view,
        onScale: (scale) => _fitChanged(ui, scale),
      );
    }
    if (!identical(_boundUi, ui)) {
      _unbind();
      _boundUi = ui;
      ui.playheadFrame.addListener(_onPlayheadChanged);
      ui.viewerZoomRequest.addListener(_onZoomRequest);
      _changes = Provider.of<LumitState>(context, listen: false)
          .onChange
          .listen((_) => _onDocumentChanged());
    }
    // **This view's own composition**, not the one: with several views on
    // screen each shows what it is bound to, and only the active one is
    // guaranteed to agree with the panels that follow it
    // (docs/impl/multi-viewer.md §1.4).
    final comp = ui.compFor(widget.view) ?? ui.selectedComp;
    if (comp == null) return const EmptyStageFrb();
    // A newly fronted composition is a new picture to ask for. Nothing else
    // asks: the playhead has not moved and no edit has landed, so without this
    // the Viewer sat on the last comp's frame and — because the engine's idle
    // fill is anchored on the frame last *shown* — the new comp banked nothing
    // ahead of the playhead until the first edit happened to ask for a frame.
    if (_askedFor != comp.internalid) {
      _askedFor = comp.internalid;
      _facts = null;
      _afterLayout();
    }

    final facts = _factsOf(comp);
    if (facts == null) return const EmptyStageFrb();
    final settings = facts.settings;
    // Once per rebuild of the panel rather than per rebuild of the stage: the
    // stage redraws on every arriving frame, and a walk of the model there
    // would be sixty list builds a second to answer a question only an edit
    // changes.
    final footage = _footageOf(ui);
    final scope = ThemeScope.of(context);
    final t = scope.theme;
    _zoomFlight = scope.motion.zoom;
    final round = t.tokens.roomed;

    final arrangement = ui.workspace.interface.viewerBars;
    final split = arrangement == ViewerBars.split;
    final deck = arrangement == ViewerBars.deck;

    // The panel's own header strip: the Viewer's kicker, and the three
    // pickers the drawing puts at its right — the magnification, the preview
    // quality and the colour pipeline. The Viewer docks as a pane of its own,
    // so the dock draws no strip above it and this is the panel's only title.
    //
    // The magnification menu is a jump to a named place, so it flies there
    // like every other zoom — from whatever is on screen, which is
    // what the measured rectangle in the layout builder knows.
    void goToNamedZoom(double? z) {
      _beforeDrag = null;
      _goToZoom(z, Offset.zero, from: _shownScale);
    }
    final viewport = ui.isViewport(widget.view.engineId);
    _menus
      ..comp = comp
      ..viewId = widget.view.engineId
      ..zoom = _zoom
      ..onZoom = goToNamedZoom
      ..onZoomLive = ((z) {
        _beforeDrag ??= (_zoom, _pan);
        _goToZoom(z, Offset.zero, from: _shownScale, fly: false);
      })
      ..onZoomBack = (() {
        if (_beforeDrag case (final zoom, final pan)?) {
          _goToZoom(zoom, pan, from: _shownScale, fly: false);
        }
        _beforeDrag = null;
      })
      ..channel = _channel
      ..onChannel = ((c) {
        setState(() => _channel = c);
        ui.views.touch();
      })
      ..background = ui.model.heldBackground
      ..compSize = Size(facts.size.width.toDouble(), facts.size.height.toDouble())
      ..hasSnapshot = _snapshot != null
      ..snapshotShown = _showingSnapshot
      ..takeSnapshot = _takeSnapshot
      ..clearSnapshot = _clearSnapshot
      ..showSnapshot = _holdSnapshot;
    final header = split
        ? ViewerHeader(
            viewport: viewport,
            viewId: widget.view.engineId,
            name: settings.name,
            host: _menus,
            zoom: _zoom,
            shownPercent: _shownPercent,
            look: ui.viewerLook,
            showToneMap: ui.workspace.interface.showToneMap,
            onToneMap: ui.toggleViewerToneMap,
            onZoom: goToNamedZoom,
            detached: round,
          )
        : null;

    // Whether the transport is running. Where the playhead is goes to the
    // clock alone, so the bar is not rebuilt for every frame.
    final bar = ValueListenableBuilder<bool>(
      valueListenable: ui.playing,
      builder: (context, playing, _) => ValueListenableBuilder<int>(
        valueListenable: ui.previewTier,
        builder: (context, tier, _) => ViewerBar(
          channel: _channel,
          // Session state rather than panel state: the engine has to
          // be told when it flips, and [LumitUiState] is what talks to it.
          grid: ui.viewerGrid,
          look: ui.viewerLook,
          onStops: ui.setViewerStops,
          onStopsLive: (stops) => ui.setViewerStops(stops, live: true),
          playing: playing,
          playhead: ui.playheadFrame,
          settings: settings,
          startFrame: facts.start,
          comp: comp,
          compSize: facts.size,
          tier: tier,
          background: ui.model.heldBackground,
          onGrid: () => ui.setViewerGrid(!ui.viewerGrid),
          onPlayPause: _togglePlay,
          onSeek: (f) => _seek(comp, ui, f),
          hasSnapshot: _snapshot != null,
          onSnapshotTake: _takeSnapshot,
          onSnapshotHold: _holdSnapshot,
          host: _menus,
          detached: round,
          transport: !deck,
          top: !split && (arrangement == ViewerBars.top || deck),
          loop: ui.workspace.performance.loop,
          onLoop: ui.workspace.setLoopMode,
          viewId: widget.view.engineId,
          title: split
              ? null
              : DockPaneHandle(
                  child: viewerTitle(
                    t,
                    Text(
                      t.paneTitleCase(
                          viewport ? l10n.panel3dViewport : l10n.panelViewer),
                      style: t.paneTitleOn,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                    ),
                  ),
                ),
          pickers: split
              ? const []
              : viewerPickers(
                  zoom: _zoom,
                  shownPercent: _shownPercent,
                  look: ui.viewerLook,
                  showToneMap: ui.workspace.interface.showToneMap,
                  onToneMap: ui.toggleViewerToneMap,
                  onZoom: goToNamedZoom,
                  quality: !deck,
                  viewId: widget.view.engineId,
                  host: _menus,
                ),
        ),
      ),
    );

    Widget pictureStage() => LayoutBuilder(
      key: const ValueKey('viewer-stage'),
      builder: (context, constraints) {
        final size = facts.size;
        // Read here, not in [build]: the rulers change what "fit" means, and
        // every measurement in this builder is taken against what they leave.
        _band = ui.viewerOverlays.rulers ? viewerRulerBand : 0.0;
        final fitted = _fittedRect(constraints, size);
        _menus.picture = fitted;
        _reportScale(ui, fitted, size, _fitScale(constraints, size));
        // Through the comp's own camera a viewport is the comp's picture.
        final canvas = viewport && ui.viewPoseOf(widget.view.engineId) != null
            ? _viewportCanvas(ui, fitted, size, constraints)
            : null;

        void applyZoom(ViewerZoom next) => _goToZoom(
              next.scale,
              next.pan,
              from: size.width == 0 ? 1 : fitted.width / size.width,
            );

        final exporting = ui.workspace.activePreset == WorkspacePreset.export;
        final space = ShapeSpace.ofComp(
          fitted: fitted,
          compSize: Size(size.width.toDouble(), size.height.toDouble()),
        );
        Offset? within(Offset global) {
          final box = context.findRenderObject();
          return box is! RenderBox || canvas != null
              ? null
              : box.globalToLocal(global);
        }

        final files = ui.workspace.activePreset != WorkspacePreset.cut &&
            context.read<LumitState>()
                    .compositionKinds[comp.internalid.toString()]?.nodeGraph !=
                true;
        bool takes(Object data) =>
            data is FootageDragData ||
            data is CompDragData ||
            data is SolidDragData ||
            files && data is LibraryDragData;
        final live = TimelineDropTarget(
          files: files,
          onWillAcceptWithDetails: (details) => takes(details.data),
          onMove: (details) {
            if (files && takes(details.data)) {
              _dropBoxes.show(comp, details.data, within(details.offset));
            }
          },
          onLeave: (_) => _dropBoxes.clear(),
          onAcceptWithDetails: (details) {
            _dropBoxes.clear();
            final at = within(details.offset);
            _dropOnPicture(ui, comp, details.data,
                at == null ? null : space.ofScreen(at));
          },
          builder: (context, candidates, rejects) => DropZone(
          lit: candidates.isNotEmpty,
          quiet: true,
          child: CustomPaint(
          foregroundPainter: ItemDropOutline(
              _dropBoxes, space, ThemeScope.of(context).theme.m.drop),
          child: Listener(
          // The middle button pans, like in other software, except where it
          // moves the camera: in a 3D viewport, and with Alt in a 3D scene.
          onPointerMove: (event) {
            if (event.buttons == kMiddleMouseButton &&
                ui.dropper.value == null &&
                !viewport &&
                !(HardwareKeyboard.instance.isAltPressed && altNavigates(ui))) {
              _panBy(event.delta);
            }
          },
          onPointerPanZoomStart: (_) => _swiping = false,
          onPointerPanZoomUpdate: (event) {
            if (viewport ||
                ui.dropper.value != null ||
                ui.tools.tool.group == ToolGroup.camera) {
              return;
            }
            _swiping = _swiping || event.pan.distance > pressReach;
            if (!_swiping) return;
            if (ui.keymap.swipeHeld(BridgeWheelAction.zoomTime)) {
              _zoomAt(event.localPosition, swipeZoomFactor(event.panDelta.dy),
                  constraints, size, fitted);
            } else {
              _panBy(event.panDelta);
            }
          },
          // The wheel zooms about the cursor (docs/07 §2.2): the comp point
          // under the pointer stays under the pointer, which is what makes
          // zooming feel like leaning in rather than teleporting.
          onPointerSignal: (event) {
            if (event is PointerScrollEvent) {
              // Shift+scroll belongs to the armed dropper, which is sizing
              // its sample region with it — zooming as well would move the
              // picture out from under the pixel being aimed at.
              if (ui.dropper.value != null &&
                  ui.keymap.wheelHeld(BridgeWheelAction.dropperSample)) {
                return;
              }
              // Through the resolver, so a camera tool's wheel dolly on the
              // picture takes the notch instead.
              GestureBinding.instance.pointerSignalResolver.register(
                  event,
                  (_) => _scrollZoom(event.localPosition,
                      event.scrollDelta.dy, constraints, size, fitted));
            }
          },
          child: ValueListenableBuilder<bool>(
          valueListenable: ui.playing,
          builder: (context, playing, _) => ViewerStage(
            comp: comp,
            viewId: widget.view.engineId,
            uiState: ui,
            fitted: fitted,
            pictureRect: canvas,
            showPicture: !ui.linesOnly(widget.view.engineId),
            grid: ui.viewerGrid,
            overlays: ui.viewerOverlays,
            pictureKey: _pictureKey,
            snapshot: _showingSnapshot || _comparingSnapshot(ui)
                ? _snapshot
                : null,
            snapshotArea: _snapshotArea,
            snapshotFrom: _comparingSnapshot(ui) && !_showingSnapshot
                ? ui.views.dividerOf(widget.pane)
                : null,
            wireframes: !exporting &&
                ui.viewerLayerControls &&
                !(playing && ui.workspace.interface.hideControlsWhilePlaying),
            channel: _channel,
            compSize: size,
            footage: footage,
            onPan: _panBy,
            // The model is *told* an edit landed, rather than the boxes
            // checking for themselves as they draw: the Viewer
            // commits its own edits, and the drawing path reads the held
            // copy now, so this is what puts the new document on screen
            // without waiting for the change stream's round trip. The same
            // thing every other panel does after committing.
            onChanged: () {
              ui.model.refresh();
              setState(() {});
            },
            // Both in the picture area's frame, for [_scrollZoom]'s
            // reason: the pan that comes back is measured from the middle of
            // what the rulers have left.
            onZoomAt: (at, {required bool out}) => applyZoom(zoomAboutPoint(
              cursor: at - _bandOffset,
              factor: out ? 1 / zoomToolStep : zoomToolStep,
              fitted: fitted.shift(-_bandOffset),
              compSize: Size(size.width.toDouble(), size.height.toDouble()),
              panel: _pictureArea(constraints),
            )),
            onZoomBox: (box, {required bool out}) => applyZoom(zoomToBox(
              box: box.shift(-_bandOffset),
              out: out,
              fitted: fitted.shift(-_bandOffset),
              compSize: Size(size.width.toDouble(), size.height.toDouble()),
              panel: _pictureArea(constraints),
            )),
            menus: _menus,
          ),
          ),
        ))),
        );
        if (!exporting) return live;
        return ExportViewer(ui: ui, comp: comp, fitted: fitted, child: live);
      },
    );

    // The strips above and below the picture, in whichever arrangement is set:
    // the drawing's header above and bar below, or the one gathered strip at
    // the top or at the bottom.
    final stage = AnimatedBuilder(
      animation: _zoomMotion,
      builder: (_, child) => pictureStage(),
    );
    final above = <Widget>[
      if (header != null) header,
      if (!split && (arrangement == ViewerBars.top || deck)) bar
    ];
    final below = <Widget>[
      if (split || (!deck && arrangement == ViewerBars.bottom)) bar,
      if (deck)
        ValueListenableBuilder<bool>(
          valueListenable: ui.playing,
          builder: (context, playing, _) => ValueListenableBuilder<int>(
            valueListenable: ui.playheadFrame,
            builder: (context, frame, _) => ValueListenableBuilder<bool>(
              valueListenable: ui.audioMuted,
              builder: (context, muted, _) => ViewerDeck(
                playing: playing,
                frame: frame,
                settings: settings,
                comp: comp,
                onPlayPause: _togglePlay,
                onSeek: (f) => _seek(comp, ui, f),
                loop: ui.workspace.performance.loop,
                muted: muted,
                detached: round,
              ),
            ),
          ),
        ),
    ];

    // A wipe's second side: the strips keep their room, so the picture sits
    // exactly over the first side's, and draw nothing; the first side's bars
    // run under both.
    final wipe = widget.wipe;
    if (wipe != null) {
      Widget hidden(Widget strip) => Visibility(
          visible: false,
          maintainSize: true,
          maintainAnimation: true,
          maintainState: true,
          child: strip);
      above.setAll(0, above.map(hidden));
      below.setAll(0, below.map(hidden));
    }
    final picture = wipe != null
        ? _wiped(wipe, stage, settings.name)
        : _comparingSnapshot(ui)
            ? _snapshotWiped(ui, stage)
            : stage;

    // Keyed either way: the picture with its strips, which is only here while
    // a composition is shown.
    if (!round) {
      return Column(
        key: const ValueKey('viewer-comp-view'),
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [...above, Expanded(child: picture), ...below],
      );
    }
    // The room shows between the pills and the picture, the same ground that
    // shows between panels; the pane draws no card of its own under Lantern.
    final column = Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        for (final strip in above) ...[
          strip,
          SizedBox(height: t.tokens.tileGap)
        ],
        Expanded(
          child: Container(
            decoration: BoxDecoration(
              borderRadius: BorderRadius.circular(t.tokens.cardRadius),
              boxShadow: wipe == null ? t.m.cardShadow : null,
            ),
            clipBehavior: Clip.antiAlias,
            child: picture,
          ),
        ),
        for (final strip in below) ...[
          SizedBox(height: t.tokens.tileGap),
          strip
        ],
      ],
    );
    if (wipe != null) {
      return KeyedSubtree(
          key: const ValueKey('viewer-comp-view'), child: column);
    }
    return ColoredBox(
      key: const ValueKey('viewer-comp-view'),
      color: t.room,
      child: column,
    );
  }

  Widget _wiped(ViewerWipe wipe, Widget stage, String compName) =>
      LayoutBuilder(builder: (context, box) {
        final side = [
          if (wipe.nameComp) compName,
          if (wipe.sideTag.isNotEmpty) wipe.sideTag,
        ].join(' · ');
        final (left, right) =
            wipe.swapped ? (side, wipe.leadTag) : (wipe.leadTag, side);
        return Stack(
          fit: StackFit.expand,
          children: [
            ClipRect(
                clipper: ViewerWipeClip(wipe.x, swapped: wipe.swapped),
                child: IgnorePointer(child: stage)),
            if (left.isNotEmpty)
              Positioned(
                right: box.maxWidth - wipe.x + _wipeTagGap,
                bottom: _wipeTagGap,
                child: ViewLookTag(look: left),
              ),
            if (right.isNotEmpty)
              Positioned(
                left: wipe.x + _wipeTagGap,
                bottom: _wipeTagGap,
                child: ViewLookTag(look: right),
              ),
            Positioned(
              left: wipe.x - ViewerCompare.grab / 2,
              top: 0,
              bottom: 0,
              width: ViewerCompare.grab,
              child: wipe.seam,
            ),
          ],
        );
      });

  bool _comparingSnapshot(LumitUiState ui) =>
      _snapshot != null &&
      ui.views.compareOf(widget.pane) == CompareMode.snapshot;

  /// The picture wiped against its snapshot: the live picture up to the
  /// line, then the snapshot, which the stage cuts, and the snapshot's side
  /// named. The reference sits right of the line, as another comp's does.
  Widget _snapshotWiped(LumitUiState ui, Widget stage) =>
      LayoutBuilder(builder: (context, box) {
        final t = ThemeScope.of(context).theme;
        final x = box.maxWidth * ui.views.dividerOf(widget.pane);
        return Stack(
          fit: StackFit.expand,
          children: [
            stage,
            Positioned(
              left: x + _wipeTagGap,
              bottom: _wipeTagGap,
              child: ViewLookTag(look: l10n.viewerMenuSnapshot),
            ),
            Positioned(
              left: x - ViewerCompare.grab / 2,
              top: 0,
              bottom: 0,
              width: ViewerCompare.grab,
              child: viewerCompareSeam(context, t, box.maxWidth, x,
                  (at) => ui.views.setDivider(widget.pane, at)),
            ),
          ],
        );
      });

  static const double _wipeTagGap = 8;

  /// The picture a 3D viewport fills, on screen: round the comp's middle out
  /// to the farther edge of the pane each way, in whole steps of 16 comp
  /// pixels and never more than four comps across, so a pane that grows a
  /// pixel is not a new picture. The engine is told the size it draws, and
  /// past twice the comp's pixels it draws it with fewer.
  Rect _viewportCanvas(LumitUiState ui, Rect fitted, BridgeCompSize size,
      BoxConstraints constraints) {
    final (w, h) = (size.width.toDouble(), size.height.toDouble());
    if (w <= 0 || h <= 0 || fitted.width <= 0) return fitted;
    final s = fitted.width / w;
    final c = fitted.center;
    int across(double reach, double own) =>
        (math.min(math.max(2 * reach / s, own), own * 4) / 16).ceil() * 16;
    final cw = across(math.max(c.dx, constraints.maxWidth - c.dx), w);
    final ch = across(math.max(c.dy, constraints.maxHeight - c.dy), h);
    final share = math.min(1.0, math.sqrt(2 * w * h / (cw * ch)));
    ui.reportViewportCanvas(widget.view.engineId, (cw, ch), share);
    return Rect.fromCenter(center: c, width: cw * s, height: ch * s);
  }

  Future<void> _dropOnPicture(LumitUiState ui, CompositionReference comp,
      Object? data, (double, double)? at) async {
    final app = context.read<LumitState>();
    bool insert(List<ItemReference> items) {
      final placed = placeItems(app, ui, comp, items,
          row: 0, position: at, sourceDrags: timelineSources(data));
      if (placed.isEmpty) return false;
      ui.model.refresh();
      ui.selectPlacedLayers(placed);
      showDroppedModelSettingsFrb(context, placed);
      return true;
    }

    if (data is! TimelineFiles) {
      final items = droppedProjectItems(data);
      if (items != null) insert(items);
      return;
    }
    ui.frontView(widget.view.id);
    await data.place(
        context,
        comp,
        (files) => insert(files.map(ItemReference.footage).toList()),
        (items) => insert(items));
    if (mounted) await runDroppedScripts(context, data.paths);
  }

  /// Where the picture sits in the panel, at the current magnification.
  ///
  /// Fit is the default and the only mode that follows the panel; a fixed
  /// magnification draws at that multiple of comp resolution and pans, which is
  /// what "100%" has to mean for it to be worth having.
  Rect _fittedRect(BoxConstraints constraints, BridgeCompSize size) {
    final w = size.width.toDouble();
    final h = size.height.toDouble();
    if (w <= 0 || h <= 0) return Rect.zero;

    // The target, resolved: "fit" is re-resolved every frame rather than
    // captured, so a panel resized mid-animation still lands on its own fit.
    final target = _zoom ?? _fitScale(constraints, size);
    var scale = target;
    var pan = _pan;
    final from = _zoomFrom;
    final t = _flightAt;
    if (from != null && t != null) {
      // Geometric, not linear: magnification is a *ratio*, and lerping the
      // number itself makes the second half of a big zoom crawl while the
      // first half bolts. Interpolating the logarithm is what makes a 1x → 8x
      // flight look like one steady move.
      scale = from * math.pow(target / from, t);
      pan = Offset.lerp(_panFrom, _pan, t) ?? _pan;
    }
    final drawn = Size(w * scale, h * scale);
    final area = _pictureArea(constraints);
    final centre = Offset(
      _band + (area.width - drawn.width) / 2,
      _band + (area.height - drawn.height) / 2,
    );
    // Snapped to the device-pixel grid before anyone sees it: the
    // checkerboard is painted anti-aliased while the platform texture is not,
    // so a fractional edge bled a soft row of board out under the picture at
    // some zooms. Snapping here rather than at a call site keeps the
    // invariant wherever the rect travels.
    return snapToDevicePixels(
      (centre + pan) & drawn,
      MediaQuery.devicePixelRatioOf(context),
    );
  }

  /// One wheel notch is ~12 % in or out, smooth on a trackpad (the delta is
  /// per-pixel there), anchored so the comp point under the cursor does not
  /// move. The anchoring itself is [zoomAboutPoint], shared with the Zoom tool
  /// so the wheel and the tool cannot drift apart.
  ///
  /// Not animated: the wheel already arrives as a stream of small steps, and
  /// animating each of them would make the picture lag the fingers.
  void _scrollZoom(Offset cursor, double dy, BoxConstraints constraints,
          BridgeCompSize size, Rect fitted) =>
      _zoomAt(cursor, math.pow(1.0012, -dy).toDouble(), constraints, size,
          fitted);

  void _zoomAt(Offset cursor, double factor, BoxConstraints constraints,
      BridgeCompSize size, Rect fitted) {
    if (size.width == 0 || fitted.width <= 0) return;
    // In the picture area's own frame, the rulers taken off both ends: the
    // anchoring maths and the pan it returns are measured from the middle of
    // whatever the picture is centred in.
    final next = zoomAboutPoint(
      cursor: cursor - _bandOffset,
      factor: factor,
      fitted: fitted.shift(-_bandOffset),
      compSize: Size(size.width.toDouble(), size.height.toDouble()),
      panel: _pictureArea(constraints),
    );
    setState(() {
      _zoomFrom = null;
      _zoomMotion.value = 1;
      _zoom = next.scale;
      _pan = next.pan;
    });
  }

  bool _swiping = false;

  void _panBy(Offset delta) => setState(() {
        // A pan during a zoom flight would be fighting it, so the flight ends
        // where it is and the drag takes over.
        _zoomFrom = null;
        _zoomMotion.value = 1;
        _pan += delta;
      });

  double _fitScale(BoxConstraints constraints, BridgeCompSize size) {
    final w = size.width.toDouble();
    final h = size.height.toDouble();
    if (w <= 0 || h <= 0) return 1;
    final area = _pictureArea(constraints);
    return area.width / w < area.height / h ? area.width / w : area.height / h;
  }

  /// Tell the engine what fraction of comp resolution the next render should be
  /// made at.
  ///
  /// **Not simply what is on screen**. The magnification the *panel*
  /// implies is what governs it — a Viewer docked small is cheap, which is the
  /// whole point of reporting anything — but zooming inside that panel does
  /// not: zooming out used to lower the preview resolution, which threw away
  /// every cached frame and made the picture visibly coarser for a gesture that
  /// only meant "let me see more of it". Zooming in cannot raise it either;
  /// above comp resolution there is nothing left to render (the clamp lives in
  /// [LumitUiState.reportViewerScale]).
  void _reportScale(
      LumitUiState state, Rect fitted, BridgeCompSize size, double fit) {
    if (size.width == 0) return;
    final shown = fitted.width / size.width;
    _shownScale = shown;
    final percent = shown * 100;
    if (percent != _shownPercent.value) {
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (mounted) _shownPercent.value = percent;
      });
    }
    _fitChanged(state, _shownScale > fit ? _shownScale : fit,
        settled: !_zoomMotion.isAnimating);
  }

  Timer? _resize;

  void _fitChanged(LumitUiState state, double scale, {bool settled = true}) {
    final view = widget.view;
    final first = view.panelScale == null;
    if (!state.reportViewerScale(scale, view: view)) return;
    final moving = _resize?.isActive ?? false;
    _resize?.cancel();
    if (!settled) return;
    void draw() {
      if (mounted && identical(view, widget.view)) {
        state.requestViewerFrame(view);
      }
    }

    if (!moving) WidgetsBinding.instance.addPostFrameCallback((_) => draw());
    if (first) return;
    _resize = Timer(const Duration(milliseconds: 50), () {
      if (moving) draw();
    });
  }

  /// The magnification actually on screen, last time the picture was laid out.
  ///
  /// Kept because the bar is built outside the layout builder that measures it,
  /// and a zoom has to know where it is flying *from*.
  double _shownScale = 1;
  final _shownPercent = ValueNotifier<double>(100);

  /// How much of the stage the rulers are standing on: [viewerRulerBand] down
  /// the top and left edges while they are up, nothing at all otherwise.
  ///
  /// **Every measurement below is taken against what is left.** The picture is
  /// fitted, centred, panned and zoomed inside that smaller rectangle, so
  /// turning the rulers on moves the picture out from under them rather than
  /// covering it — and because the fit, the anchor and the pan all read the
  /// same number, none of them can drift apart from the others.
  double _band = 0;

  Offset get _bandOffset => Offset(_band, _band);

  Size _pictureArea(BoxConstraints constraints) =>
      Size(constraints.maxWidth - _band, constraints.maxHeight - _band);

  /// The playhead moved — from anywhere. The Timeline ruler, an arrow key and
  /// the transport all just set it, and this is what tells the engine.
  ///
  /// It is only ever *told*: moving the playhead is the user's own gesture and
  /// happens the instant they make it, with no round trip to wait on. What
  /// happens next — which frame to render, whether the one in flight is now
  /// worthless — is the engine's to decide.
  void _onPlayheadChanged() => _boundUi?.requestViewerFrame(widget.view);

  /// Move the playhead, taking the sound with it.
  void _seek(CompositionReference comp, LumitUiState state, int frame) {
    final last = comp.durationFrames() - 1;
    final before = state.playheadFrame.value;
    state.scrubTo(frame.clamp(0, last < 0 ? 0 : last));
    audioSeek(secs: state.playheadFrame.value / comp.fps());
    if ((state.playheadFrame.value - before).abs() == 1) {
      PlayheadScrub.step(state, comp, state.playheadFrame.value);
    }
  }

  void _togglePlay() => _boundUi?.togglePlay();
}

/// **The composition's background colour** (docs/07 §2.2 item 10), and
/// the picker that changes it.
///
/// **A document edit, unlike every other way of looking the Viewer offers.**
/// The exposure, the tone map and the transparency board are ways of *looking*;
/// this is what the comp is actually drawn onto and what an export writes
/// there, so it goes through an op and Ctrl+Z undoes it.
///
/// The drawing gives it no seat on the bar, so it is a row in the view menu,
/// beside the transparency board, because the two answer the same question from
/// opposite sides.
///
/// [background] is the colour to show, off the held read model and never asked
/// for here.
Color viewerBackgroundColour(F32Array4? background) =>
    _backgroundPicked(background).onScreen.clipped;

PickedColour _backgroundPicked(F32Array4? background) {
  final List<double> rgba = background ?? const [0.0, 0.0, 0.0, 1.0];
  return PickedColour(rgba[0], rgba[1], rgba[2]);
}

Future<void> showViewerBackgroundPicker({
  required BuildContext context,
  required CompositionReference comp,
  required F32Array4? background,
  required Offset position,
}) async {
  final t = ThemeScope.of(context).theme;
  final state = Provider.of<LumitState>(context, listen: false);
  await showColourPicker(
    context: context,
    position: position,
    initial: _backgroundPicked(background),
    // Chosen as a display colour, like a solid's, so the fields read 0–255
    // rather than scene-linear floats.
    scale: ColourScale.bytes,
    presets: t.backgroundPresets,
    linear: true,
    onCommit: (picked) {
      try {
        comp.setBackground(
          rgba: F32Array4(Float32List.fromList([
            picked.r.toDouble(),
            picked.g.toDouble(),
            picked.b.toDouble(),
            1.0,
          ])),
        );
      } catch (_) {
        return;
      }
      state.notifyDocumentChanged();
    },
  );
}

/// **A footage view**: the item drawn on its own, at its own size, standing on
/// its own frame of the file (docs/impl/multi-viewer.md §3.6).
///
/// In plain terms: double-clicking a clip in the Project panel shows the clip.
/// Everything the composition surface carries — the layer outlines, the
/// gizmos, the grid, the transport — is a composition's and not a file's, so
/// none of it is here. A file has a picture and a length, and that is what
/// this draws.
///
/// The picture itself comes down the ordinary transport: the engine builds a
/// scratch composition around the item and composites it, so a footage view is
/// the same pixels at the same quality as everything else.
class FootageStageFrb extends StatelessWidget {
  final ViewerSurface view;
  final ValueChanged<double> onScale;

  const FootageStageFrb({super.key, required this.view, required this.onScale});

  @override
  Widget build(BuildContext context) {
    if (view.angles) return AngleStageFrb(view: view);
    final ui = Provider.of<LumitUiState>(context);
    final facts = ui.factsOfSource(view);
    if (facts == null) {
      if (view.sourceKey == null) return const EmptyStageFrb();
      return Center(child: ui.probingSource(view) ? const SizedBox.shrink() :
        Text(l10n.assetsUnavailable,style:ThemeScope.of(context).theme.body));
    }
    final t = ThemeScope.of(context).theme;
    final frames = LumitUiState.framesOf(facts);
    final round = t.tokens.roomed;
    final header = Container(
      key: const ValueKey('footage-view-header'),
      height: viewerStripHeightFor(t),
      decoration: viewerStripDecoration(t, round),
      padding: EdgeInsets.symmetric(horizontal: viewerStripPaddingFor(t)),
      child: Row(
        children: [
          Text(t.kickerCase(l10n.sourceTitle), style: t.kickerOn),
          const SizedBox(width: viewerBarGap),
          Expanded(
            child: Text(
              ui.sourceNameOf(view),
              style: t.small.copyWith(color: t.textSecondary),
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
            ),
          ),
          if (ui.sourceBesideComposition(view))
            LumitTooltip(
              message: l10n.close,
              child: HouseButton(
                key: const ValueKey('footage-view-close'),
                small: true,
                frameless: true,
                padding: EdgeInsets.zero,
                onPressed: () => ui.clearSourceView(view),
                child: SizedBox(
                  width: iconSize + 4,
                  height: iconSize + 4,
                  child: Center(
                    child: glyph.LumitIcon(LumitIcons.close,
                        colour: t.textSecondary),
                  ),
                ),
              ),
            ),
        ],
      ),
    );
    // The composition stage's own ground, so the two pictures stand side by
    // side on one surround whatever the scheme.
    final markers = ui.sourceMarkers(view, facts);
    List<Widget> rows(VoidCallback close) => [
          ...viewerSourceRows(ui, view, close),
          if (view.library == null) ...[
          const MenuDivider(),
          viewerRow(l10n.sourceAddMarker, () => ui.addSourceMarker(view),
              close,
              id: 'source-menu-add-marker'),
          viewerRow(
              l10n.sourceClearMarkers,
              markers.isEmpty ? null : () => ui.clearSourceMarkers(view),
              close,
              id: 'source-menu-clear-markers'),
          ],
        ];
    final hasVideo = facts.width > 0 && facts.height > 0;
    final path = facts.audioCodec == null ? null : ui.soundPath(view);
    final audioPath = !hasVideo || view.sourceWaveform ? path : null;
    final controls = !view.previewingPackage && view.sourceKey != null;
    final both = hasVideo && path != null;
    final drag = _SourceMedia(ui, view, facts);
    final gutter = round ? t.tokens.tileGap : 0.0;
    final handleOffset = 8.0 + (audioPath == null ? 0 : t.density.ruler + gutter);
    final strip = SourceTimeline(
      key: ValueKey((view.id,view.sourceKey)),
      facts: facts,
      audioPath: audioPath,
      bottomInset: controls ? gutter + 8 + _SourceMedia.height : 0,
      view: view,
      frames: frames,
      detached: round,
      markers: [for (final m in markers) m.frame],
      onSeek: (frame) {
        if(ui.sourcePlaying.value) ui.sourcePlayToggle?.call();
        ui.seekFootageView(view, frame);
      },
      onMenu: (at, near) => showMenuAt<void>(
        context: context,
        position: at,
        rows: (close) => [
          if (near != null) ...[
            viewerRow(
                l10n.deleteMarker,
                () => ui.removeSourceMarker(view, markers[near].id),
                () => close(null),
                id: 'source-menu-delete-marker'),
            const MenuDivider(),
          ],
          ...rows(() => close(null)),
        ],
      ),
    );
    final picture = ColoredBox(
      color: viewerSurroundFor(t,
          themed: ui.workspace.themedViewerSurround),
      child: LayoutBuilder(
        key: const ValueKey('footage-view-picture'),
        builder: (context, box) {
          final Widget content;
          if (audioPath != null) {
            content = strip;
          } else {
            final drawn = _fitted(box, facts);
            if (facts.width > 0) {
              onScale(drawn.width / facts.width);
            }
            final image = SizedBox.fromSize(
              size: drawn,
              child: _FootagePicture(uiState: ui, view: view),
            );
            content = Center(
              child: controls && hasVideo ? drag.picture(t, image, both) : image,
            );
          }
          final room = box.maxHeight - (audioPath == null ? 0 : t.density.ruler + gutter);
          return Stack(fit: StackFit.expand, children: [
            content,
            if (controls && (hasVideo || path != null) &&
                box.maxWidth >= (both ? 86 : 44) && room >= _SourceMedia.height + 8)
              Positioned(
                bottom: handleOffset,
                left: 0,
                right: 0,
                child: Center(child: drag.buttons(t, video: hasVideo, audio: path != null)),
              ),
          ]);
        },
      ),
    );
    final bar = SourceBar(view: view, facts: facts, detached: round);
    Widget menu(Widget child) => ViewerRightClick(rows: rows, child: child);
    if (!round) {
      return menu(Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [header, Expanded(child: picture), if (audioPath == null) strip, bar],
      ));
    }
    final gap = SizedBox(height: t.tokens.tileGap);
    return menu(ColoredBox(
      color: t.m.ground,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          header,
          gap,
          Expanded(
            child: Container(
              decoration: BoxDecoration(
                borderRadius: BorderRadius.circular(t.tokens.cardRadius),
                boxShadow: t.m.cardShadow,
              ),
              clipBehavior: Clip.antiAlias,
              child: picture,
            ),
          ),
          if (audioPath == null) ...[gap, strip],
          gap,
          bar,
        ],
      ),
    ));
  }

  static Size _fitted(BoxConstraints box, BridgeMediaInfo facts) {
    final scale = math.min(
      box.maxWidth / facts.width,
      box.maxHeight / facts.height,
    );
    if (!scale.isFinite || scale <= 0) return Size.zero;
    return Size(facts.width * scale, facts.height * scale);
  }
}

class _FootagePicture extends StatelessWidget {
  final LumitUiState uiState;
  final ViewerSurface view;

  const _FootagePicture({required this.uiState, required this.view});

  @override
  Widget build(BuildContext context) => ValueListenableBuilder<int?>(
        valueListenable: uiState.textureOf(view.engineId),
        builder: (context, textureId, _) => textureId == null
            ? const SizedBox.expand()
            : pictureChannelFilter(view.channel, viewerPicture(textureId)),
      );
}

/// The source side's own bar: mark the stretch to take, then put it in the
/// cut. Insert moves what follows the playhead along, Overwrite lands on top
/// of it.
///
/// Play runs the item from the frame it stands on. With sound in the file the
/// sound is the clock, as it is for a composition, and the picture follows it.
/// A silent file is counted on at its own rate.
class SourceBar extends StatefulWidget {
  final ViewerSurface view;
  final BridgeMediaInfo facts;

  final bool detached;

  const SourceBar({
    super.key,
    required this.view,
    required this.facts,
    this.detached = false,
  });

  @override
  State<SourceBar> createState() => _SourceBarState();
}

class _SourceBarState extends State<SourceBar>
    with SingleTickerProviderStateMixin {
  late final Ticker _ticker = createTicker(_tick);
  LumitUiState? _ui;

  int _from = 0;
  int _shown = 0;

  /// Whether this run is following the file's sound, and whether that sound
  /// has started: a long file takes a moment to decode, and the picture waits
  /// for it.
  bool _sound = false;
  bool _heard = false;

  bool _canFit = false;
  int? _fitAskedAt;

  ViewerSurface get view => widget.view;
  BridgeMediaInfo get facts => widget.facts;
  double get _rate => facts.fpsNum / (facts.fpsDen <= 0 ? 1 : facts.fpsDen);

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    final ui = Provider.of<LumitUiState>(context, listen: false);
    if (identical(ui, _ui)) return;
    _letGo();
    _ui = ui
      ..playing.addListener(_onTransport)
      ..sourcePlayToggle = _toggle;
  }

  void _letGo() {
    _ui?.playing.removeListener(_onTransport);
    if (_ui?.sourcePlayToggle == _toggle) {
      _ui!.sourcePlayToggle = null;
      if (_ticker.isActive) _ui!.sourcePlaying.value = false;
    }
  }

  @override
  void didUpdateWidget(SourceBar old) {
    super.didUpdateWidget(old);
    if (old.view.sourceKey != view.sourceKey) _stop();
  }

  @override
  void dispose() {
    _letGo();
    if (_ticker.isActive) {
      if (_sound) audioStop();
      _ui?.sourcePlaying.value = false;
    }
    _ticker.dispose();
    super.dispose();
  }

  /// One pair of speakers: the composition starting takes them.
  void _onTransport() {
    if (_ui?.playing.value == true && _ticker.isActive) {
      _ticker.stop();
      _ui?.sourcePlaying.value = false;
      if (mounted) setState(() {});
    }
  }

  void _toggle() => _ticker.isActive ? _stop() : _start();

  void _start() {
    final ui = _ui;
    final listen = view.library?.source.previewAudioFrom ?? ui?.footageOf(view)?.previewAudioFrom;
    if (ui == null || facts.fpsNum <= 0) return;
    ui.stopAudioPreview?.call();
    if (ui.playing.value) ui.stopPlayback();
    final frames = LumitUiState.framesOf(facts);
    if (view.sourceFrame >= frames - 1) ui.seekFootageView(view, 0);
    _from = _shown = view.sourceFrame;
    _heard = false;
    _sound = false;
    // An angle viewer has no footage of its own to hear: counted on silent.
    if (listen != null && (facts.audioCodec != null || view.previewingPackage)) {
      try {
        _sound = listen(
            startSeconds: _from / _rate, arrival: ui.streamsArrival);
      } catch (_) {
      }
    }
    _ticker.start();
    ui
      ..sourceStop = _stop
      ..sourcePlaying.value = true;
    setState(() {});
  }

  void _stop() {
    if (!_ticker.isActive) return;
    _ticker.stop();
    _ui?.sourcePlaying.value = false;
    if (_sound) audioStop();
    if (mounted) setState(() {});
  }

  void _tick(Duration elapsed) {
    final ui = _ui;
    if (ui == null) return;
    if (view.sourceFrame != _shown) return _stop();
    var seconds = _from / _rate + elapsed.inMicroseconds / 1e6;
    if (_sound) {
      final clock = audioClock();
      audioNotices.read(clock, Provider.of<LumitState>(context, listen: false));
      if (clock.playing) {
        _heard = true;
        seconds = clock.seconds;
      } else if (_heard || elapsed > const Duration(seconds: 20)) {
        _stop();
        return;
      } else {
        return;
      }
    }
    final last = LumitUiState.framesOf(facts) - 1;
    final frame = (seconds * _rate).floor();
    ui.seekFootageView(view, _shown = frame.clamp(0, last));
    if (frame >= last) _stop();
  }

  /// The In and Out marks and the length between them, beside the playhead's
  /// time: all three where they fit, the length alone where only it does.
  final _buttonWidths = <(TextStyle, String), double>{};

  double _pairWidth(LumitTheme t, String left, String right) {
    final text = '$left$right';
    return _buttonWidths.putIfAbsent((t.bodyStrong, text), () {
      final painter = TextPainter(text: TextSpan(text: text, style: t.bodyStrong),
          textDirection: TextDirection.ltr)..layout();
      final width = painter.width.ceilToDouble() + 30 + viewerHeaderGap;
      painter.dispose();
      return width;
    });
  }

  Widget _marks(LumitTheme t) {
    final from = view.sourceIn, to = view.sourceOut;
    if (from == null && to == null) return const SizedBox.shrink();
    final start = facts.startFrame.toInt();
    String at(int frame) => timecodeOfRate(
        frame + start, facts.fpsNum, facts.fpsDen,
        dropFrame: facts.startDropFrame);
    final a = from ?? 0;
    final b = to ?? LumitUiState.framesOf(facts) - 1;
    final length = timecodeOfRate(b - a + 1, facts.fpsNum, facts.fpsDen);
    final face = t.mono.copyWith(fontSize: viewerTimecodeSize);
    final label = face.copyWith(color: t.textMuted);
    final value = face.copyWith(color: t.textSecondary);
    final marked = face.copyWith(color: t.accent);
    final whole = TextSpan(children: [
      TextSpan(text: '${l10n.sourceMarkIn} ', style: label),
      TextSpan(text: '${at(a)}   ', style: value),
      TextSpan(text: '${l10n.sourceMarkOut} ', style: label),
      TextSpan(text: '${at(b)}   ', style: value),
      TextSpan(text: '${l10n.duration} ', style: label),
      TextSpan(text: length, style: marked),
    ]);
    final short = TextSpan(children: [
      TextSpan(text: '${l10n.duration} ', style: label),
      TextSpan(text: length, style: marked),
    ]);
    return LayoutBuilder(builder: (context, box) {
      double wide(TextSpan s) {
        final p = TextPainter(text: s, textDirection: TextDirection.ltr)
          ..layout();
        final w = p.width;
        p.dispose();
        return w;
      }

      final shown = wide(whole) <= box.maxWidth
          ? whole
          : wide(short) <= box.maxWidth
              ? short
              : null;
      final text = shown == null
          ? null
          : Text.rich(shown, key: const ValueKey('source-marks'), maxLines: 1);
      return Align(
        alignment: Alignment.centerRight,
        child: text != null && identical(shown, short)
            ? LumitTooltip(
                message: '${l10n.sourceMarkIn} ${at(a)}   '
                    '${l10n.sourceMarkOut} ${at(b)}',
                child: text)
            : text,
      );
    });
  }

  @override
  Widget build(BuildContext context) {
    final ui = Provider.of<LumitUiState>(context, listen: false);
    final t = ThemeScope.of(context).theme;
    Widget button(String id, String label, String tip, VoidCallback? onPressed,
            {String? action}) =>
        LumitTooltip(
          message: tip,
          action: action,
          child: HouseButton(
            key: ValueKey('source-$id'),
            small: true,
            onPressed: onPressed,
            child: Text(label),
          ),
        );
    final canPlace = ui.selectedComp != null && !view.previewingPackage;
    return Container(
      decoration: viewerStripDecoration(t, widget.detached),
      padding: EdgeInsets.symmetric(horizontal: viewerStripPaddingFor(t)),
      child: LayoutBuilder(builder: (context, box) {
      final height = viewerStripHeightFor(t);
      final available = box.maxWidth;
      final insertWidth = _pairWidth(t, l10n.sourceInsert, l10n.sourceOverwrite);
      final fitWidth = _pairWidth(t, l10n.sourceReplace, l10n.sourceFitToFill) + viewerHeaderGap;
      final insert = canPlace && available >= insertWidth;
      final fit = insert && !view.angles && available >= insertWidth + fitWidth;
      final editsWidth = (insert ? insertWidth : 0) + (fit ? fitWidth : 0);
      final clock = monoSlotWidth(t.mono.copyWith(fontSize: viewerTimecodeSize),
          timecodeChars(facts.fpsNum, facts.fpsDen)) + readoutPadding.horizontal + 2;
      final basic = clock + viewerBarIconSize + 2 * viewerMarkEdge + viewerBarGap;
      final marked = basic + viewerBarGap + _pairWidth(t, l10n.sourceMarkIn, l10n.sourceMarkOut);
      final stacked = canPlace && available < editsWidth + marked + 2 * viewerBarGap;
      final room = stacked || !canPlace ? box.maxWidth : available - editsWidth - 2 * viewerBarGap;
      final steps = room >= marked + 4 * (viewerBarIconSize + viewerTransportGap);
      final edits = <Widget>[
        if (insert) ...[
          button('insert', l10n.sourceInsert, l10n.sourceInsertTip,
              () => ui.placeSource(view, insert: true),
              action: 'cut.insert'),
          const SizedBox(width: viewerHeaderGap),
          button('overwrite', l10n.sourceOverwrite, l10n.sourceOverwriteTip,
              () => ui.placeSource(view, insert: false),
              action: 'cut.overwrite'),
          if (fit)
            ListenableBuilder(
              listenable: Listenable.merge(
                  [ui.model, ui.cutClip, ui.cutTimeSelection, ui.workspace]),
              builder: (context, _) {
                final revision = ui.model.revision;
                if (revision == null || revision != _fitAskedAt) {
                  _fitAskedAt = revision;
                  _canFit = ui.selectedComp?.getWorkArea() != null;
                }
                return Row(mainAxisSize: MainAxisSize.min, children: [
                  const SizedBox(width: viewerHeaderGap),
                  button('replace', l10n.sourceReplace, l10n.sourceReplaceTip,
                      canReplace(ui) ? () => ui.replaceSource(view) : null,
                      action: 'cut.replace'),
                  const SizedBox(width: viewerHeaderGap),
                  button('fit', l10n.sourceFitToFill,
                      ui.activeCutTimeSelection != null || ui.isCutEditing
                          ? l10n.sourceFitToFillSelectionTip
                          : l10n.sourceFitToFillTip,
                      (ui.activeCutTimeSelection != null || (!ui.isCutEditing && _canFit))
                          ? () => ui.fitSource(view)
                          : null,
                      action: 'cut.fit.fill'),
                ]);
              },
            ),
        ],
      ];
      final last = LumitUiState.framesOf(facts) - 1;
      final start = facts.startFrame.toInt();
      final n = facts.fpsNum;
      final d = facts.fpsDen;
      // A step or a jump to a mark, the Viewer's own glyphs. A jump with no
      // mark to go to greys.
      Widget mark(String id, LumitIcon icon, String tip, int? frame,
              {String? action}) =>
          viewerBarMark(
            key: ValueKey('source-$id'),
            icon: icon,
            colour: frame == null ? t.textDisabled : t.textMuted,
            onPressed: frame == null
                ? null
                : () => ui.seekFootageView(view, frame.clamp(0, last)),
            tip: tip,
            action: action,
          );
      final transport = SizedBox(height: height, child: Row(
        children: [
          if (steps) ...[
            mark('go-in', LumitIcon.toStart, l10n.sourceGoToIn, view.sourceIn,
                action: 'cut.goto.in'),
            viewerBarGapBox(viewerTransportGap),
            mark('step-back', LumitIcon.previousFrame,
                l10n.tipTransportPrevious, view.sourceFrame - 1),
            viewerBarGapBox(viewerTransportGap),
          ],
          viewerBarMark(
            key: const ValueKey('source-play'),
            icon: _ticker.isActive ? LumitIcon.pause : LumitIcon.play,
            colour: t.textPrimary,
            onPressed: _toggle,
            tip: _ticker.isActive ? l10n.sourceStop : l10n.sourcePlay,
          ),
          if (steps) ...[
            viewerBarGapBox(viewerTransportGap),
            mark('step-forward', LumitIcon.nextFrame, l10n.tipTransportNext,
                view.sourceFrame + 1),
            viewerBarGapBox(viewerTransportGap),
            mark('go-out', LumitIcon.toEnd, l10n.sourceGoToOut, view.sourceOut,
                action: 'cut.goto.out'),
          ],
          if (room >= marked) ...[
          const SizedBox(width: viewerBarGap),
          button('mark-in', l10n.sourceMarkIn, l10n.sourceMarkInTip,
              () => ui.markSource(view, markIn: true),
              action: 'cut.mark.in'),
          const SizedBox(width: viewerHeaderGap),
          button('mark-out', l10n.sourceMarkOut, l10n.sourceMarkOutTip,
              () => ui.markSource(view, markIn: false),
              action: 'cut.mark.out'),
          ],
          if (!stacked && edits.isNotEmpty) ...[
            const SizedBox(width: viewerBarGap * 2),
            ...edits,
          ],
          Expanded(child: _marks(t)),
          const SizedBox(width: viewerBarGap),
          if (room >= basic) TimeReadout(
            key: ValueKey(('source-timecode', view.sourceKey, view.compId)),
            frame: view.sourceFrame,
            format: (frame) => timecodeOfRate(frame + start, n, d,
                dropFrame: facts.startDropFrame),
            widthChars: timecodeChars(n, d),
            parse: (text) => switch (framesOfTimecode(text, n, d)) {
              final frame? => frame - start,
              null => null,
            },
            onCommit: (frame) {
              _stop();
              ui.seekFootageView(view, frame);
            },
            minFrame: 0,
            maxFrame: last,
            tooltip: l10n.tipSourceTime,
            well: true,
            style: t.mono.copyWith(
                fontSize: viewerTimecodeSize, color: t.textSecondary),
          ),
        ],
      ));
      if (!stacked || edits.isEmpty) return transport;
      return Column(mainAxisSize: MainAxisSize.min, children: [
        transport,
        SizedBox(height: height, child: Row(mainAxisAlignment: MainAxisAlignment.center, children: edits)),
      ]);
      }),
    );
  }
}
