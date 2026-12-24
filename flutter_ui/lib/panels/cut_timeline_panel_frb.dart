// The Cut timeline panel: the fronted comp arranged for cutting long footage.
//
// Two halves over one time axis, as the Audio timeline stands - the track
// headers down the left, the lanes on the right - with the strip across the
// top carrying the clock, the tools and the snap. Every track is a layer of
// the comp: the picture rows above a heavier line, the audio-only rows below
// it. The clips are painted, not built, and only the ones in view
// (cut_timeline_lane.dart); the arithmetic over them is pure
// (cut_timeline_tracks.dart).
//
// Everything drawn rides in on the read model. The bridge is crossed from a
// released gesture and from the picture fetches for the visible clips alone.

import '../state/os_keys.dart';
import 'dart:math';
import 'dart:ui' as ui;

import 'package:flutter/foundation.dart' show mapEquals, setEquals;
import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_svg/flutter_svg.dart' show SvgStringLoader, SvgTheme, vg;
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/clip_edits.dart'
    show BridgeTransitionKind;
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/cut.dart';
import 'package:lumit_flutter/src/rust/api/cut/multicam.dart';
import 'package:lumit_flutter/src/rust/api/multicam.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart'
    show
        BridgeScalar,
        BridgeScalar_Keyframed,
        BridgeScalar_Expression, BridgeScalar_Static;
import 'package:lumit_flutter/src/rust/api/footage.dart';
import 'package:lumit_flutter/src/rust/api/keymap.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/project_item.dart';
import 'package:desktop_drop/desktop_drop.dart';
import '../shell/run_script_frb.dart' show isScriptFile;
import 'project_panel_frb.dart' show importDroppedPaths;
import 'project_row_frb.dart' show droppedProjectItems;
import 'package:lumit_flutter/src/rust/api/streams.dart'
    show BridgeAudioStreams;
import 'package:provider/provider.dart';
import 'package:uuid/uuid.dart' show Uuid, UuidValue;

import '../icons/icons.dart';
import '../icons/lumit_icon.dart' as glyph;
import '../icons/lumit_icons.dart';
import '../l10n/engine_labels.dart';
import '../l10n/strings.dart';
import '../shell/lottie_import_frb.dart' show importLottieFrb;
import '../shell/menu_bar_frb.dart'
    show exportFrb, insertEmptyLayer, newLayerRow;
import 'cut_buses.dart';
import 'cut_insert.dart';
import 'cut_kinds.dart';
import 'insert_footage.dart' show CutPlaced, FootageDrop, cutPlaceFootage;
import 'template_place.dart' show placeTemplateInCut;
import 'retime_commands.dart' show askToFreezeClips;
import '../shell/menu_layer_frb.dart' show blendModeNames;
import '../shell/number_dialog_frb.dart' show askNumberFrb;
import '../shell/stretch_dialog_frb.dart';
import '../state/comp_model.dart';
import '../state/comp_time.dart';
import '../state/group_clock.dart';
import '../state/copies.dart';
import '../state/dock.dart';
import '../state/drag_payloads.dart';
import '../state/file_dialogs.dart' show itemsIn;
import '../state/keymap.dart';
import '../state/settings.dart';
import '../state/source_asks.dart';
import '../state/staged_edit.dart';
import '../state/timecode.dart';
import '../state/timeline_columns.dart';
import '../state/tools.dart';
import '../theme/motion.dart';
import '../theme/theme.dart';
import '../icons/icon_style.dart';
import '../widgets/controls.dart';
import '../widgets/drag_escape.dart';
import '../widgets/escape_ladder.dart';
import '../widgets/marquee.dart' show MarqueeBox;
import '../widgets/name_direction.dart';
import '../widgets/smooth_zoom.dart';
import '../widgets/time_readout.dart';
import '../widgets/zoom_anchored_scroll.dart';
import '../widgets/swipe_zoom.dart';
import 'audio_routes_frb.dart'
    show
        audioEffectFlyout,
        audioLayerRows,
        audioMenuTargets,
        soundClipRows,
        soundHeadRows;
import 'audio_streams_menu_frb.dart';
import 'audio_timeline_clips_frb.dart' show audioClipGainY;
import 'audio_timeline_fades_frb.dart' show fadeCurveColour, fadeWedgeColour;
import 'audio_timeline_zoom.dart' show waveBandsResolve, waveBuckets;
import 'clip_fade_popover.dart' show clipFadeShapeName;
import 'clip_fades.dart';
import 'cut_timeline_lane.dart';
import 'cut_timeline_tracks.dart';
import 'cut_pan_crop.dart' show showCutPanCrop;
import 'cut_track_mix.dart';
import 'keyframe_controls_frb.dart' show scalarWithValueAt;
import 'graph_maths.dart'
    show envelopeStretchedOnto, keysOf, rationalSeconds;
import 'layer_fold_frb.dart' show asOneUndoStep, timeOfSubframe;
import 'normalise_commands.dart';
import 'placeholder.dart';
import 'speed_envelope.dart';
import 'timeline_bar_frb.dart' show BarGrab;
import 'timeline_clip.dart';
import 'timeline_extras_frb.dart';
import 'timeline_lane_bottom_bar_frb.dart';
import 'timeline_metrics_frb.dart';
import 'timeline_switch.dart';
import 'timeline_navigator.dart';
import 'timeline_outline_frb.dart' show GutterScrollbar;
import 'timeline_outline_row_frb.dart' show RowRenameField;
import 'timeline_razor.dart' show RazorOverlay;
import 'timeline_snap.dart';
import 'timeline_toolbar_frb.dart' show timelineChromeControl;
import 'volume_band_frb.dart'
    show
        BandKind,
        BandTarget,
        EnvelopesShown,
        VolumeBand,
        VolumeBandState,
        clipGainTopDb,
        plantClipGain,
        volumeBandFloorDb;
import 'waveform_frb.dart';

part 'cut_clip_menu.dart';
part 'cut_multicam.dart';

const double cutTimelineOutlineWidth = 180;

const double _laneFloor = 60;

/// One button on the strip, the gap after it, and the room either side of the
/// line between two groups.
const double _stripCell = 26;
const double _stripCellGap = 2;
const double _stripSeamGap = 6;

typedef _StripRow = ({
  String key,
  String mark,
  String label,
  String action,
  bool on,
  VoidCallback press,
});

/// How many frames full zoom-in shows across the lanes, the Timeline's own.
const int _framesAtFullZoom = 20;

const double _clickSlop = 3;

/// The longest edge of a clip's thumbnail, which is a track's own height.
const int _thumbEdge = 96;

typedef _Press = ({
  Offset from,
  Offset at,
  bool moved,
  int? track,
  BridgeClip? clip,
  BarGrab grab,
  bool? fade,
  bool marquee,
  bool additive,
  CutTool tool,
  bool stretch,
});

class CutTimelinePanelFrb extends StatefulWidget {
  const CutTimelinePanelFrb({super.key});

  @override
  State<CutTimelinePanelFrb> createState() => _CutTimelinePanelFrbState();
}

class _CutTimelinePanelFrbState extends State<CutTimelinePanelFrb>
    with TickerProviderStateMixin, CutClipMenu<CutTimelinePanelFrb> {
  @override
  LumitUiState? get cutUi => _ui;
  @override
  List<CutTrack> get cutTracks => _tracks;
  @override
  Map<String, int> get cutTrackOf => _trackOfClip;
  @override
  Map<String, Set<String>> get cutMates => _mates;
  @override
  Set<String> get cutPicked => _selected;
  @override
  set cutPicked(Set<String> picked) => setState(() => _selected = picked);
  @override
  bool get cutPicksMany => true;
  @override
  bool cutHeard(CutTrack track, BridgeClip clip) => _heard(track, clip);
  @override
  Set<String>? get cutSpeedShown => _speedShown;
  @override
  LayerReference? cutPasteTarget(LumitUiState ui) => _selectedTrackLayer(ui);

  /// The two halves' vertical scrolls, kept in step: they are one table.
  final ScrollController _vOutline = ScrollController();
  final ScrollController _vLane = ScrollController();
  bool _syncingScroll = false;

  /// The lanes' horizontal scroll, anchored so a zoom holds a frame still.
  final ZoomAnchoredScrollController _hLane = ZoomAnchoredScrollController();

  late final SmoothZoom _zoomMotion;
  double _zoomAnchorFrame = 0;
  double _zoomAnchorViewportX = 0;
  bool _zoomAnchorHeld = false;
  bool _pullingBackZoom = false;
  Motion? _motion;

  double _laneViewport = 0;
  double _laneHeight = 0;
  int _laneFrames = 1;

  /// The height a track has until it is dragged to another, each track's
  /// own, and where each one's top stands with the foot of the last on the
  /// end.
  double _trackHeight = 0;
  List<double> _tops = const [0];

  late final AnimationController _settle;
  ({String track, double from})? _settling;

  final ValueNotifier<String?> _edge = ValueNotifier<String?>(null);

  final ValueNotifier<String?> _dropOn = ValueNotifier<String?>(null);

  /// The engine's blend mode names, read once, and as they are said, made
  /// once so the lanes' painters see the same list from one build to the
  /// next and repaint only for what changed.
  List<String> _blendNames = const [];
  late final List<String> _blendLabels = [
    for (final name in _blendNames) engineLabel(name)
  ];

  bool get _multiwave =>
      _ui?.workspace.interface.multiwaveWaveforms ?? true;

  double get _zoom => _zoomMotion.value;
  double get _maxZoom => max(1.0, _laneFrames / _framesAtFullZoom.toDouble());

  /// The tracks the last model gave, rebuilt once per document revision, and
  /// which track each clip stands on so a selection across tracks resolves
  /// without a walk.
  List<CutTrack> _tracks = const [];
  Map<String, int> _trackOfClip = const {};
  int? _tracksRevision;
  CompositionReference? _tracksComp;

  /// Whether the tracks stand in stack order with no dividing line, as
  /// Settings says. Read with the tracks, and part of their key.
  bool _anyOrder = false;

  int? _reorderFrom;
  double _reorderTravel = 0;
  final ValueNotifier<int?> _reorderTo = ValueNotifier(null);

  final Map<String, bool> _hasAudio = {};
  final SourceAsks _asks = SourceAsks();

  /// The clips that share a link, by clip id: a picture clip and the clip
  /// carrying its sound, which select and travel together while the strip's
  /// Linked switch is on.
  Map<String, Set<String>> _mates = const {};

  /// Whether each clip on a picture track plays something with a picture,
  /// by clip id, asked once a clip and off the build. The ones that do not
  /// are sound on that track, and draw as sound clips do.
  final Map<String, bool> _pictured = {};
  Set<String> _soundOnPicture = const {};

  /// The tool armed on the strip, other than the razor, which rides the
  /// shell's own tool state so the toolbar and its chord arm it too.
  CutTool _localTool = CutTool.select;

  /// A tool key held down: which key, the tool it armed, the tool it
  /// displaced, and whether a gesture was made while it was down. A tap
  /// switches tool for good; a hold with a gesture under it gives the tool
  /// back on release.
  ({PhysicalKeyboardKey key, CutTool tool, CutTool before, bool used})?
      _heldTool;

  /// The zoom the fit key left, so pressing it again goes back there.
  double? _zoomBeforeFit;

  /// The picked clips by id. The panel's own: nothing about a picked clip is
  /// in the document. Delete takes them while this panel holds the keys.
  Set<String> _selected = {};

  /// The gesture in flight, the drag the painters read off it, what the
  /// drag has snapped to, the readout beside the pointer, the edges under
  /// the pointer at rest, and the box a marquee is sweeping. The notifiers
  /// repaint the lanes without a rebuild.
  _Press? _press;
  final ValueNotifier<CutDrag?> _drag = ValueNotifier<CutDrag?>(null);
  final ValueNotifier<SnapTarget?> _caught = ValueNotifier<SnapTarget?>(null);

  /// Where something dragged from the Project panel would land, drawn as a
  /// clip that is not there yet. The drop puts it down exactly there.
  final ValueNotifier<CutLanding?> _landing = ValueNotifier<CutLanding?>(null);
  final ValueNotifier<({Offset at, int row, String text})?> _hint =
      ValueNotifier<({Offset at, int row, String text})?>(null);
  final ValueNotifier<CutHover?> _hover = ValueNotifier<CutHover?>(null);

  final ValueNotifier<String?> _overClip = ValueNotifier<String?>(null);

  final ValueNotifier<({String clip, double db})?> _gainLive =
      ValueNotifier(null);

  final ValueNotifier<bool> _overGain = ValueNotifier(false);

  final ValueNotifier<bool> _overBadge = ValueNotifier(false);

  ({CutTrack track, BridgeClip clip, double travelled, double height})?
      _gainHeld;
  final ValueNotifier<Rect?> _marquee = ValueNotifier<Rect?>(null);
  final DragEscape _escape = DragEscape();

  /// The strip's Snap. Ctrl held suspends it for the length of a gesture.
  bool _snap = true;

  /// Each visible clip's picture, by thumbnail key or clip id, and what the
  /// peaks were fetched for. A key is claimed before its fetch starts, so a
  /// rebuild mid-decode asks nothing twice; an arrival bumps [_pictures], and
  /// only the lanes repaint.
  final Map<String, ui.Image?> _thumbs = {};
  final Map<String, int> _thumbsAskedAt = {};
  final Map<String, BridgeAudioPeaks> _peaks = {};
  final Map<String, String> _peakKeys = {};
  final CutBusPeaks _busPeaks = CutBusPeaks();
  final ValueNotifier<int> _pictures = ValueNotifier<int>(0);
  bool _refreshQueued = false;

  final Map<String, TextPainter> _names = {};
  TextStyle? _nameStyle;

  /// The composition glyph in the name colour, for the clips that play a
  /// composition, made once per colour and shared by every painter.
  CutGlyph? _compGlyph;
  Color? _glyphColour;

  /// Alt was down when a Select drag took hold of a clip's body: the release
  /// puts copies down and leaves the clips where they were.
  bool _duplicating = false;

  final DoubleTap _doubleTap = DoubleTap();

  /// Clicks on the speed lines, counted apart from the clips' own.
  final DoubleTap _speedTaps = DoubleTap();

  /// Clicks on a gain line, counted apart too.
  final DoubleTap _gainTaps = DoubleTap();

  /// Whether the last press was on a track's head rather than on its lane,
  /// which is the one time Delete may take the track itself.
  bool _headPicked = false;

  /// The work area, held between document revisions.
  ({int start, int end, bool whole})? _workArea;
  int? _workRevision;
  CompositionReference? _workComp;
  final ValueNotifier<({int start, int end, bool whole})?> _workPreview =
      ValueNotifier<({int start, int end, bool whole})?>(null);

  List<SnapTarget> _snapTargets = const [];

  Listenable? _cacheRevision;
  LumitUiState? _ui;
  ToolsState? _boundTools;
  VoidCallback? _escapeRelease;
  bool _claimed = false;
  bool Function()? _heldDelete;
  bool Function()? _heldCopy;
  bool Function()? _heldCut;
  bool Function()? _heldPaste;

  /// The lanes' scrolled content, so a drop can be turned into a track and a
  /// frame.
  final GlobalKey _laneContent = GlobalKey();

  @override
  void initState() {
    super.initState();
    _escapeRelease = EscapeLadder.register(EscapeRung.selection, _escapeClaim);
    _zoomMotion = SmoothZoom(vsync: this, initial: 1, min: 1, max: 64)
      ..addListener(_onZoomTick);
    _settle = AnimationController(vsync: this)
      ..addListener(() {
        if (mounted) setState(() {});
      });
    _blendNames = blendModeNames();
    _vOutline.addListener(() => _followScroll(_vOutline, _vLane));
    _vLane.addListener(() => _followScroll(_vLane, _vOutline));
    // A scroll moves which clips are on screen, and their pictures are
    // fetched for what is on screen alone.
    _hLane.addListener(_queueRefresh);
    _vLane.addListener(_queueRefresh);
    _ui = Provider.of<LumitUiState>(context, listen: false);
    _cacheRevision = Listenable.merge([_ui!.frameArrived, _ui!.cacheChanged]);
    _ui!.cutLinked.addListener(_onToolChanged);
    _ui!.workspace.addListener(_onToolChanged);
    _ui!.selectedLayer.addListener(_onLayerPicked);
    _ui!.selectAllRequest.addListener(_onSelectAll);
    _ui!.cutPickRequest.addListener(_onPickRequest);
    _ui!.multicam.divided.addListener(_onAngleCut);
    // The playhead stays on screen while the transport runs, as it does in
    // the Timeline.
    _ui!.playheadFrame.addListener(_edgeFollow);
    _claimKeys();
    HardwareKeyboard.instance.addHandler(_onKey);
  }

  @override
  void dispose() {
    HardwareKeyboard.instance.removeHandler(_onKey);
    _escapeRelease?.call();
    _escape.dispose();
    _staged.cancel();
    _boundTools?.removeListener(_onToolChanged);
    _ui?.cutLinked.removeListener(_onToolChanged);
    _ui?.workspace.removeListener(_onToolChanged);
    _ui?.selectedLayer.removeListener(_onLayerPicked);
    _ui?.selectAllRequest.removeListener(_onSelectAll);
    _ui?.cutPickRequest.removeListener(_onPickRequest);
    _ui?.multicam.divided.removeListener(_onAngleCut);
    _ui?.playheadFrame.removeListener(_edgeFollow);
    // After the frame: letting go of the clip tells Effect controls, which
    // must not be told to rebuild while the tree is being taken down.
    final ui = _ui;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      ui
        ?..cutClip.value = null
        ..cutClips.value = const []
        ..cutOverlap.value = null;
    });
    _releaseKeys();
    _settle.dispose();
    _busPeaks.dispose();
    _rename?.dispose();
    _edge.dispose();
    _dropOn.dispose();
    _reorderTo.dispose();
    _zoomMotion.dispose();
    _vOutline.dispose();
    _vLane.dispose();
    _hLane.dispose();
    _drag.dispose();
    _caught.dispose();
    _landing.dispose();
    _hint.dispose();
    _hover.dispose();
    _overClip.dispose();
    _gainLive.dispose();
    _overGain.dispose();
    _overBadge.dispose();
    _marquee.dispose();
    _pictures.dispose();
    _workPreview.dispose();
    for (final image in _thumbs.values) {
      image?.dispose();
    }
    for (final text in _names.values) {
      text.dispose();
    }
    _compGlyph?.picture.dispose();
    super.dispose();
  }

  void _onToolChanged() {
    if (mounted) setState(() {});
  }

  /// A cut to an angle lets the selection go, so its pieces are not all
  /// picked for the next Angle on a clip's menu.
  void _onAngleCut() {
    if (mounted && _selected.isNotEmpty) setState(() => _selected = {});
  }

  void _onSelectAll() {
    if (!mounted || !(_ui?.selectAllRequestIsFor(Panel.cutTimeline) ?? false)) {
      return;
    }
    setState(() => _selected = {
          for (final track in _tracks)
            for (final clip in track.clips) clip.id.toString(),
        });
  }

  /// The Transcript panel asks for the clips under its selected words to be
  /// picked here, with their mates while Linked is on. The request is put
  /// back once taken, so the next one is seen as new.
  void _onPickRequest() {
    final asked = _ui?.cutPickRequest.value;
    if (asked == null) return;
    _ui!.cutPickRequest.value = null;
    if (!mounted) return;
    setState(() => _selected = {
          for (final id in asked) ..._withMates(id),
        });
  }

  /// Every change of the selection goes through a `setState`, so this is
  /// where the one picked clip is told to the rest of the app.
  @override
  void setState(VoidCallback fn) {
    super.setState(fn);
    _publishPick();
  }

  /// The clip Effect controls shows: the pressed clip when the selection is
  /// that clip and no more than the clips linked to it, else none.
  void _publishPick() {
    final ui = _ui;
    if (ui == null) return;
    ({LayerReference layer, UuidValue clip})? pick;
    final first = _selected.contains(_lastPressed)
        ? _lastPressed
        : _selected.isEmpty
            ? null
            : _selected.first;
    if (first != null && _withMates(first).containsAll(_selected)) {
      final at = _trackOfClip[first];
      final clip = at == null ? null : _tracks[at].clip(first);
      if (clip != null) pick = (layer: _tracks[at!].entry.layer, clip: clip.id);
    }
    _publishPicked(ui, first);
    if (ui.cutClip.value?.clip == pick?.clip) return;
    ui.cutClip.value = pick;
    // Effect controls goes with the clip, so an overlap's rows go with it too.
    ui.cutOverlap.value = null;
    // The clip's layer is the picked layer, so the Viewer and the menus are
    // on the same thing Effect controls is.
    if (pick == null) return;
    if (ui.selectedLayer.value?.internallayerId != pick.layer.internallayerId) {
      ui.setSelection([pick.layer]);
    } else {
      ui.clearEffectSelection();
    }
  }

  /// Every picked picture clip, the pressed one first, for the Retime panel.
  void _publishPicked(LumitUiState ui, String? first) {
    final picked = [
      for (final (track, clip) in _pickedPicture())
        (layer: track.entry.layer, clip: clip.id),
    ];
    if (first != null) {
      final at = picked.indexWhere((p) => p.clip.toString() == first);
      if (at > 0) picked.insert(0, picked.removeAt(at));
    }
    final now = ui.cutClips.value;
    if (now.length == picked.length &&
        Iterable<int>.generate(now.length)
            .every((i) => now[i].clip == picked[i].clip)) {
      return;
    }
    ui.cutClips.value = picked;
  }

  /// Another layer picked anywhere lets the clips go: Effect controls is
  /// then showing that layer, and a clip still lit here would say otherwise.
  void _onLayerPicked() {
    final ui = _ui;
    final overlap = ui?.cutOverlap.value;
    if (overlap != null &&
        ui?.selectedLayer.value?.internallayerId !=
            overlap.layer.internallayerId) {
      ui?.cutOverlap.value = null;
    }
    final pick = ui?.cutClip.value;
    if (!mounted || ui == null || pick == null) return;
    if (ui.selectedLayer.value?.internallayerId == pick.layer.internallayerId) {
      return;
    }
    setState(() => _selected = {});
  }

  late final Map<String, String> _transitionNames = {
    for (final kind in transitionKinds)
      kind.matchName: kindLabel(kind),
  };
  bool get _quantise => _settings.quantiseSound;

  void _toggle(void Function(InterfaceSettings s) flip) {
    flip(_settings);
    _ui!.workspace.settingsChanged();
  }

  void _saySwitch(String name, bool on) =>
      Provider.of<LumitState>(context, listen: false).postNotice(
          on ? l10n.cutSwitchOn(name) : l10n.cutSwitchOff(name));

  /// The fronted composition's row heights, which the session keeps.
  /// How wide the heads stand this build.
  double _outlineWidth = cutTimelineOutlineWidth;

  /// Every track at its least height, as Vegas's Minimize All Tracks, or
  /// back to the usual height when they already all are.
  void _minimiseTracks() {
    final heights = _heightsHere;
    if (heights == null) return;
    final least = _trackHeight * cutTrackMinScale;
    final all = _tracks.every((t) => (heights[t.id] ?? _usualOf(t)) <= least);
    setState(() {
      if (all) {
        heights.clear();
      } else {
        for (final track in _tracks) {
          heights[track.id] = least;
        }
      }
    });
    _ui?.rememberSession();
    _queueRefresh();
  }

  Map<String, double>? get _heightsHere {
    final ui = _ui;
    final comp = ui?.selectedComp?.internalid.toString();
    return comp == null ? null : ui!.cutTrackHeights.putIfAbsent(comp, () => {});
  }

  /// The height a track opens at. A plain bar that isn't footage, a title, a
  /// solid, an adjustment or a composition, opens at the least height, so the
  /// sound tracks under it stay in sight, and so does every picture track
  /// while the panel is too short for them.
  double _usualOf(CutTrack track) => !track.below &&
          (_squeezed ||
              (track.kind == CutTrackKind.plain &&
                  track.entry.info.kind != BridgeLayerKind.footage))
      ? _trackHeight * cutTrackMinScale
      : _trackHeight;

  /// Whether the panel is too short to show the first sound track with the
  /// picture tracks at their usual height. Worked out as the tracks are laid.
  bool _squeezed = false;

  /// A track's height as it stands: where it was dragged to, the usual
  /// height otherwise, and on its way back while it settles.
  double _heightOf(CutTrack track) {
    final usual = _usualOf(track);
    final settling = _settling;
    if (settling != null && settling.track == track.id) {
      final curve = _motion?.makeWay.curve ?? Curves.linear;
      return settling.from +
          (usual - settling.from) * curve.transform(_settle.value);
    }
    return (_heightsHere?[track.id] ?? usual).clamp(
        _trackHeight * cutTrackMinScale, _trackHeight * cutTrackMaxScale);
  }

  /// An edge taken hold of: the size it had and where the pointer was, so the
  /// edge stays under the pointer past a limit and on the way back.
  ({double size, double at})? _sizeFrom;

  /// While an edge is dragged the pictures are not asked for again: the
  /// release asks once.
  bool _sizing = false;

  void _startSizing(double size, double at) {
    _sizeFrom = (size: size, at: at);
    _sizing = true;
  }

  void _endSizing() {
    _sizeFrom = null;
    _sizing = false;
    _queueRefresh();
  }

  void _resizeTrack(CutTrack track, double at) {
    final from = _sizeFrom;
    if (from == null) return;
    final usual = _trackHeight;
    _settle.stop();
    _settling = null;
    setState(() {
      _heightsHere?[track.id] = (from.size + at - from.at)
          .clamp(usual * cutTrackMinScale, usual * cutTrackMaxScale);
    });
  }

  void _resetTrack(CutTrack track) {
    final from = _heightOf(track);
    _heightsHere?.remove(track.id);
    _ui!.rememberSession();
    if (from == _usualOf(track)) return;
    // Every track below moves with it, so it eases in without the landing's
    // overshoot, which wobbled them all.
    final settle = _motion?.makeWay ?? MotionSpec.still;
    if (settle.isStill) {
      setState(() {});
      _queueRefresh();
      return;
    }
    _settling = (track: track.id, from: from);
    _settle
      ..duration = settle.duration
      ..forward(from: 0).whenCompleteOrCancel(() {
        if (!mounted) return;
        setState(() => _settling = null);
        _queueRefresh();
      });
  }

  void _bindTools(LumitUiState ui) {
    if (identical(_boundTools, ui.tools)) return;
    _boundTools?.removeListener(_onToolChanged);
    _boundTools = ui.tools..addListener(_onToolChanged);
  }

  /// The tool in hand. Razor rides the shell's own tool, so the toolbar and
  /// its chord arm it here as well; the rest are the strip's own.
  CutTool _toolOf(LumitUiState ui) =>
      ui.tools.tool.group == ToolGroup.razor ? CutTool.razor : _localTool;

  void _armTool(LumitUiState ui, CutTool tool) {
    ui.tools.selectGroup(
        tool == CutTool.razor ? ToolGroup.razor : ToolGroup.select);
    if (tool != CutTool.razor) setState(() => _localTool = tool);
    _retool(tool);
  }

  /// An edge drag in flight follows the Ripple key as it goes down and comes
  /// up: the trim in hand becomes a ripple trim, or a plain one again, the
  /// preview follows at once, and the release commits whichever is in force.
  void _retool(CutTool tool) {
    final held = _press;
    const trims = {CutTool.select, CutTool.ripple};
    if (held == null ||
        held.clip == null ||
        held.grab == BarGrab.move ||
        held.fade != null ||
        held.tool == tool ||
        !trims.contains(held.tool) ||
        !trims.contains(tool)) {
      return;
    }
    _press = (
      from: held.from,
      at: held.at,
      moved: held.moved,
      track: held.track,
      clip: held.clip,
      grab: held.grab,
      fade: held.fade,
      marquee: held.marquee,
      additive: held.additive,
      tool: tool,
      stretch: held.stretch,
    );
    if (held.moved) _showDrag(_press!);
  }

  /// Escape with clips picked lets them go, and nothing else.
  bool _escapeClaim() {
    if (!mounted || _selected.isEmpty) return false;
    setState(() => _selected = {});
    return true;
  }

  /// The Cut context's keys: the tools, the trims to the playhead, the cut
  /// at the playhead, the nudges, the selection and the view. On the
  /// hardware keyboard, because a panel holds no focus, and answered only
  /// while this is the focused panel; the shell marks the chord handled and
  /// does nothing else with it. A key coming up is read whichever panel has
  /// the keys, so a held tool key always gives its tool back.
  bool _onKey(KeyEvent event) {
    if (!mounted) return false;
    final ui = _ui;
    if (ui == null) return false;
    if (event is KeyUpEvent) return _onKeyUp(event, ui);
    if (lumitModalOpen || ui.activePanel != Panel.cutTimeline) return false;
    final focused = FocusManager.instance.primaryFocus?.context;
    if (focused != null &&
        (focused.widget is EditableText ||
            focused.findAncestorWidgetOfExactType<EditableText>() != null)) {
      return false;
    }
    // Enter names the track in hand, as it names a row in the layer Timeline.
    if (event is KeyDownEvent &&
        _renaming == null &&
        ui.keymap.actionFor(BridgeKeyContext.timeline, event) ==
            'layer.rename' &&
        ui.selectedLayers.value.length == 1) {
      final picked = ui.selectedLayers.value.single.internallayerId;
      for (final track in _tracks) {
        if (track.kind == CutTrackKind.layerSound ||
            track.entry.layer.internallayerId != picked ||
            track.entry.info.switches.locked) {
          continue;
        }
        _startRename(track);
        return true;
      }
    }
    final action = ui.keymap.actionFor(BridgeKeyContext.cut, event);
    if (action == null) return false;
    // A held key repeats a nudge, a zoom and a step to the next edit point;
    // everything else of this panel's is pressed once however long it is
    // held. A transport key bound here is the shell's to answer, repeats
    // and all.
    if (event is KeyRepeatEvent &&
        !action.startsWith('playback.') &&
        !action.startsWith('cut.nudge.') &&
        !action.startsWith('timeline.zoom.') &&
        !action.startsWith('edit.point.')) {
      return true;
    }
    final comp = ui.selectedComp;
    switch (action) {
      case 'cut.tool.select':
        _holdTool(ui, CutTool.select, event);
      case 'cut.tool.razor':
        _holdTool(ui, CutTool.razor, event);
      case 'cut.tool.ripple':
        _holdTool(ui, CutTool.ripple, event);
      case 'cut.tool.roll':
        _holdTool(ui, CutTool.roll, event);
      case 'cut.tool.slip':
        _holdTool(ui, CutTool.slip, event);
      case 'cut.tool.slide':
        _holdTool(ui, CutTool.slide, event);
      case 'cut.trim.start.ripple':
        _trimToPlayhead(ui, comp, start: true, ripple: true);
      case 'cut.trim.end.ripple':
        _trimToPlayhead(ui, comp, start: false, ripple: true);
      case 'cut.trim.start':
        _trimToPlayhead(ui, comp, start: true, ripple: false);
      case 'cut.trim.end':
        _trimToPlayhead(ui, comp, start: false, ripple: false);
      case 'cut.roll.prev':
        _rollToPlayhead(ui, comp, next: false);
      case 'cut.roll.next':
        _rollToPlayhead(ui, comp, next: true);
      case 'cut.add.edit':
        _addEdit(ui, comp, all: false);
      case 'cut.add.edit.all':
        _addEdit(ui, comp, all: true);
      case 'cut.nudge.left':
        _nudge(comp, frames: -1);
      case 'cut.nudge.right':
        _nudge(comp, frames: 1);
      case 'cut.nudge.left.many':
        _nudge(comp, frames: -5);
      case 'cut.nudge.right.many':
        _nudge(comp, frames: 5);
      case 'cut.nudge.up':
        _nudge(comp, tracks: -1);
      case 'cut.nudge.down':
        _nudge(comp, tracks: 1);
      case 'cut.select.at.playhead':
        _selectAtPlayhead(ui);
      case 'cut.snap.toggle':
        setState(() => _snap = !_snap);
      case 'cut.linked.toggle':
        ui.cutLinked.value = !ui.cutLinked.value;
      // A switch thrown from the keyboard says where it now stands, since
      // the eye is not on the strip.
      case 'cut.ripple.toggle':
        _toggle((s) => s.cutAutoRipple = !s.cutAutoRipple);
        _saySwitch(l10n.cutAutoRipple, _autoRipple);
      case 'cut.crossfade.toggle':
        _toggle((s) => s.cutAutoCrossfade = !s.cutAutoCrossfade);
        _saySwitch(l10n.cutAutoCrossfade, _autoCrossfade);
      case 'cut.quantise.toggle':
        _toggle((s) => s.quantiseSound = !s.quantiseSound);
        _saySwitch(l10n.cutQuantise, _quantise);
      case 'cut.speed.toggle':
        _toggle((s) => s.cutSpeedLines = !s.cutSpeedLines);
        _saySwitch(l10n.cutSpeedLines, _speedLines);
      case 'cut.take.next' || 'cut.take.prev':
        if (comp == null || _selected.isEmpty) return true;
        _afterCut(_cut(() => comp.cutNextTake(
            clips: _selectedIds(), back: action == 'cut.take.prev')));
      case 'cut.paste.attributes':
        if (comp == null || _selected.isEmpty) return true;
        _afterCut(_cut(() => comp.cutPasteAttributes(clips: _selectedIds())));
      case 'cut.tracks.minimise':
        _minimiseTracks();
      case 'cut.envelope.volume':
        _toggleEnvelope(BandKind.volume);
      case 'cut.envelope.pan':
        _toggleEnvelope(BandKind.pan);
      case 'cut.group':
        _group(join: true);
      case 'cut.ungroup':
        _group(join: false);
      case 'cut.delete.ripple':
        _deleteSelected(ripple: true);
      case 'cut.lift':
        _removeWorkArea(ui, comp, ripple: false);
      case 'cut.extract':
        _removeWorkArea(ui, comp, ripple: true);
      case 'cut.match.frame':
        _matchFrame(ui, comp);
      case 'cut.transition.default':
        _defaultTransition(ui, comp);
      case 'cut.duplicate':
        if (comp != null && cutPicked.isNotEmpty) _duplicatePicked(comp);
      case 'cut.insert.title':
        if (comp != null) {
          insertTitle(
              context, ui, comp, ui.playheadFrame.value, newLayerRow(ui, comp));
          _afterWrite();
        }
      // The zoom keys, as the Timeline answers them: `=` in and `-` out
      // about the playhead, `\` between the whole composition and wherever
      // the zoom was before. They land at once, as the Timeline's do.
      case 'timeline.zoom.in' || 'timeline.zoom.out':
        _zoomBeforeFit = null;
        _setZoom(
            zoomNudged(_zoomMotion.target,
                inward: action == 'timeline.zoom.in', maxZoom: _maxZoom),
            fly: false);
      case 'timeline.zoom.fit':
        final was = _zoomBeforeFit;
        if (_zoomMotion.target > 1) {
          _zoomBeforeFit = _zoomMotion.target;
          _setZoom(1, fly: false);
        } else {
          _zoomBeforeFit = null;
          _setZoom((was ?? 1).clamp(1.0, _maxZoom), fly: false);
        }
      case 'edit.point.prev' || 'edit.point.next':
        _toEditPoint(ui, before: action.endsWith('prev'));
      default:
        return false;
    }
    return true;
  }

  /// A tool key down. The tool is armed at once; whether it stays is
  /// decided when the key comes up, by whether a gesture was made under it.
  /// Pressed during a drag, the drag counts as that gesture, which is what
  /// lets the Ripple key turn a trim in hand into a ripple trim and back.
  void _holdTool(LumitUiState ui, CutTool tool, KeyEvent event) {
    if (event is KeyRepeatEvent) return;
    final was = _toolOf(ui);
    if (was == tool) return;
    _heldTool =
        (key: event.physicalKey, tool: tool, before: was, used: _press != null);
    _armTool(ui, tool);
  }

  bool _onKeyUp(KeyUpEvent event, LumitUiState ui) {
    final held = _heldTool;
    if (held == null || held.key != event.physicalKey) return false;
    _heldTool = null;
    // Given back only when the hold was used as a hold, and only when the
    // tool it armed is still in hand: a click on the strip meanwhile wins.
    if (held.used && _toolOf(ui) == held.tool) _armTool(ui, held.before);
    return true;
  }

  /// The clips whose speed line is shown while the Speed switch is off, as
  /// Vegas inserts a velocity envelope on one event.
  final Set<String> _speedShown = {};

  final EnvelopesShown _envelopes = EnvelopesShown();

  bool _bandShown(CutTrack track, BandKind kind) =>
      _envelopes.of(track.entry, track.id, kind);

  /// V or P, as Vegas has them: the line shows or hides on [on], else the
  /// sound rows of the picked clips, else the row last pressed, else every
  /// one.
  void _toggleEnvelope(BandKind kind, {List<CutTrack>? on}) {
    final rows = [
      for (final track in _candidateTracks())
        if (track.below) track
    ];
    final last = _tracks.where((t) => t.id == _lastTrack && t.below);
    final aim = on ??
        (_selected.isNotEmpty && rows.isNotEmpty
            ? rows
            : last.isNotEmpty
                ? last.toList()
                : [for (final t in _tracks) if (t.below) t]);
    if (aim.isEmpty) return;
    setState(() => _envelopes
        .toggle([for (final track in aim) (track.entry, track.id)], kind));
  }

  /// The layer a command with a track in mind means: the picked layer when
  /// it is one of the tracks, else the top-most track the picked clips stand
  /// on, which is a picture track when they stand on one, else the track
  /// last pressed, so a paste after a cut lands where the clips came from,
  /// else none.
  LayerReference? _selectedTrackLayer(LumitUiState ui) {
    final picked = ui.selectedLayer.value?.internallayerId;
    if (picked != null) {
      for (final track in _tracks) {
        if (track.entry.layer.internallayerId == picked) {
          return track.entry.layer;
        }
      }
    }
    if (_selected.isNotEmpty) return _candidateTracks().first.entry.layer;
    for (final track in _tracks) {
      if (track.id == _lastTrack) return track.entry.layer;
    }
    return null;
  }

  String? _lastTrack;

  /// `;` and `'`: the work area is lifted out, leaving its room, or
  /// extracted, closing it, on the picked clips' tracks or every unlocked
  /// track. Quietly nothing while the work area is the whole composition.
  void _removeWorkArea(LumitUiState ui, CompositionReference? comp,
      {required bool ripple}) {
    final work = _workArea;
    if (comp == null || work == null || work.whole) return;
    var result = BridgeCutResult.nothing;
    asOneUndoStep(Provider.of<LumitState>(context, listen: false).project, () {
      result = _cut(() => comp.cutRemoveSpan(
            startFrame: work.start,
            endFrame: work.end,
            layers: _selected.isEmpty
                ? const []
                : [for (final track in _candidateTracks()) track.entry.layer],
            ripple: ripple,
          ));
    }, name: ripple ? 'Extract work area' : 'Lift work area');
    if (ripple && result == BridgeCutResult.done) ui.scrubTo(work.start);
    _afterCut(result);
  }

  /// Mod+D: a transition of one second on the edit point nearest the
  /// playhead. With clips picked the edit points are their own edges, on
  /// their tracks; with nothing picked, every edge on every unlocked track.
  /// The clip ending there takes it, or the one starting there where
  /// nothing ends, which the engine makes a fade in; a picked clip with
  /// no neighbour at the edge gets a fade the same way. One call per track
  /// at that frame, the links left to the engine.
  void _defaultTransition(LumitUiState ui, CompositionReference? comp) {
    if (comp == null) return;
    final at = ui.playheadFrame.value;
    final picked = _selected.isNotEmpty;
    final tracks = picked ? _candidateTracks() : _unlockedTracks();
    int? nearest;
    void offer(int frame) {
      if (nearest == null || (frame - at).abs() < (nearest! - at).abs()) {
        nearest = frame;
      }
    }

    if (picked) {
      for (final id in _selected) {
        final track =
            _trackOfClip[id] == null ? null : _tracks[_trackOfClip[id]!];
        final clip = track?.clip(id);
        if (track == null || clip == null) continue;
        offer(cutShownAt(track, clip.startFrame.toInt(), near: at).floorNear);
        offer(cutShownAt(track, clip.endFrame.toInt(), near: at).floorNear);
      }
    } else {
      for (final track in tracks) {
        if (cutClipUnder(track, at) case final under?) {
          offer(cutShownAt(track, under.startFrame.toInt(), near: at).floorNear);
          offer(cutShownAt(track, under.endFrame.toInt(), near: at).floorNear);
        }
        for (final before in const [true, false]) {
          if (cutEditPointNear(track, at, before: before) case final frame?) {
            offer(frame);
          }
        }
      }
    }
    final point = nearest;
    if (point == null) {
      ui.reportCut(BridgeCutResult.nothing);
      return;
    }
    final done = <String>{};
    asOneUndoStep(
        Provider.of<LumitState>(context, listen: false).project, () {
      for (final track in tracks) {
        BridgeClip? clip;
        var endEdge = true;
        bool here(num edge) =>
            cutShownAt(track, edge, near: point).floorNear == point;
        final slack = cutClock(track) == null ? 0.0 : 1.0;
        final (from, to) = cutOwnWindow(track, point - slack, point + slack);
        final (lo, hi) = track.window(from.floor(), to.ceil());
        for (var i = lo; i < hi; i++) {
          final each = track.clips[i];
          if (here(each.endFrame.toInt())) {
            clip = each;
            endEdge = true;
            break;
          }
          if (here(each.startFrame.toInt())) {
            clip = each;
            endEdge = false;
          }
        }
        if (clip == null || done.contains(clip.id.toString())) continue;
        done.addAll(_withMates(clip.id.toString()));
        // A kind wants an edit point to be, and a lone edge just fades.
        final kind = _settings.cutDefaultTransition;
        if (kind != null &&
            track.kind == CutTrackKind.picture &&
            cutClipAcross(track, clip, endEdge: endEdge) != null) {
          _setKind(comp, track, clip, endEdge, kind, _secondFrames(ui));
        } else {
          _transition(ui, comp, clip,
              endEdge: endEdge, frames: _secondFrames(ui));
        }
      }
    }, name: 'Transition');
  }

  /// F: what the clip under the playhead is showing, on the track in hand
  /// or the top-most one with a clip there, loaded into the source view and
  /// stood on that frame, which puts a source side in the Viewer if none is
  /// there.
  void _matchFrame(LumitUiState ui, CompositionReference? comp) {
    if (comp == null) return;
    final hit = _match(comp, ui.playheadFrame.value, _selectedTrackLayer(ui));
    if (hit == null) {
      ui.reportCut(BridgeCutResult.nothing);
      return;
    }
    ui.showSourceView();
    ui.openFootageViewAt(hit.footage, hit.sourceTime);
  }

  /// Shift+Q and Shift+W: the edit point either side of the playhead on
  /// its track rolls to the playhead. The clip under the playhead owns
  /// both, its start and its end; the engine says when nothing stands
  /// across one.
  void _rollToPlayhead(LumitUiState ui, CompositionReference? comp,
      {required bool next}) {
    if (comp == null) return;
    final at = ui.playheadFrame.value;
    final clip = _underPlayhead(at);
    if (clip == null) {
      ui.reportCut(BridgeCutResult.nothing);
      return;
    }
    _afterCut(_cut(() => comp.cutRoll(
          clip: clip.id,
          endEdge: next,
          toFrame: at,
          linked: _linked,
        )));
  }

  /// Alt with an arrow: the picked clips move by a frame or five, or up or
  /// down one track of their kind. The grabbed clip is the top-most picked
  /// for a move up and the bottom-most for a move down, so the engine
  /// carries the rest of its kind across as many tracks as it goes.
  void _nudge(CompositionReference? comp, {int frames = 0, int tracks = 0}) {
    if (comp == null) return;
    final ids = _selectedIds();
    if (ids.isEmpty) return;
    final rows = _candidateTracks();
    final row = tracks > 0
        ? rows.lastWhere((row) => row.kind == rows.first.kind)
        : rows.first;
    final at = _tracks.indexOf(row);
    final grabbed = row.clips.firstWhere(
        (clip) => _selected.contains(clip.id.toString()));
    LayerReference? target;
    if (tracks != 0) {
      final to = at + tracks;
      if (to < 0 || to >= _tracks.length || _tracks[to].kind != row.kind) {
        return;
      }
      target = _tracks[to].entry.layer;
    }
    _afterCut(_cut(() => comp.cutMove(
          clips: ids,
          grabbed: grabbed.id,
          byFrames: frames,
          target: target,
          linked: _linked,
          how: _how(),
        )));
  }

  /// D: the clips under the playhead become the selection, on the picked
  /// clips' tracks or on every track, with their links while Linked is on.
  void _selectAtPlayhead(LumitUiState ui) {
    final at = ui.playheadFrame.value;
    final caught = <String>{};
    for (final track in _candidateTracks()) {
      final clip = cutClipUnder(track, at);
      if (clip != null) caught.addAll(_withMates(clip.id.toString()));
    }
    setState(() => _selected = caught);
  }

  /// Up and Down: the playhead to the nearest edit point before or after
  /// it, on the picked clips' tracks or on every track. From the sorted
  /// clips, so no track is walked and nothing crosses the bridge.
  void _toEditPoint(LumitUiState ui, {required bool before}) {
    final at = ui.playheadFrame.value;
    final last = ui.model.durationFrames;
    int? to;
    for (final track in _candidateTracks()) {
      final frame = cutEditPointNear(track, at, before: before);
      if (frame == null || frame < 0 || frame >= last) continue;
      if (to == null || (before ? frame > to : frame < to)) to = frame;
    }
    if (to != null) ui.scrubTo(to);
  }

  /// Chain onto the shell's key claims once, at mount, as every other panel
  /// does. Taken with the focus instead, a second take found the slot held by
  /// a panel mounted meanwhile and kept that as what it passes to, so the
  /// claims beneath were lost and Delete on an effect took the layer.
  void _claimKeys() {
    final ui = _ui;
    if (ui == null || _claimed) return;
    _claimed = true;
    // A slot still holding this panel's own claim keeps what it held.
    if (ui.deleteClaim != _deleteClaim) _heldDelete = ui.deleteClaim;
    if (ui.copyClaim != _copyClaim) _heldCopy = ui.copyClaim;
    if (ui.cutClaim != _cutClaim) _heldCut = ui.cutClaim;
    if (ui.duplicateClaim != _duplicateClaim) {
      _heldDuplicate = ui.duplicateClaim;
    }
    if (ui.pasteClaim != _pasteClaim) _heldPaste = ui.pasteClaim;
    ui.deleteClaim = _deleteClaim;
    ui.copyClaim = _copyClaim;
    ui.cutClaim = _cutClaim;
    ui.duplicateClaim = _duplicateClaim;
    ui.pasteClaim = _pasteClaim;
  }

  void _releaseKeys() {
    final ui = _ui;
    if (ui == null || !_claimed) return;
    _claimed = false;
    // Only what is still ours: a panel that has taken a slot since keeps it.
    if (ui.deleteClaim == _deleteClaim) ui.deleteClaim = _heldDelete;
    if (ui.copyClaim == _copyClaim) ui.copyClaim = _heldCopy;
    if (ui.cutClaim == _cutClaim) ui.cutClaim = _heldCut;
    if (ui.duplicateClaim == _duplicateClaim) {
      ui.duplicateClaim = _heldDuplicate;
    }
    if (ui.pasteClaim == _pasteClaim) ui.pasteClaim = _heldPaste;
  }

  bool get _keysAreOurs => mounted && _ui?.activePanel == Panel.cutTimeline;

  /// A key that is not this panel's goes to the claim held beneath it. Two
  /// panels can hold each other's, so a question already passing stops.
  bool _passing = false;
  bool _pass(bool Function()? held) {
    if (_passing || held == null) return false;
    _passing = true;
    try {
      return held();
    } finally {
      _passing = false;
    }
  }

  /// Delete: the picked clips go, and leave a gap, or close it while the
  /// Ripple switch is on.
  ///
  /// With no clip picked the key is taken and nothing goes, unless the track
  /// itself was picked by its head: a clip let go of must never turn the next
  /// Delete into one that removes its whole track.
  bool _deleteClaim() {
    if (!_keysAreOurs) return _pass(_heldDelete);
    if (_selected.isEmpty) return !_headPicked;
    return _deleteSelected(ripple: _autoRipple);
  }

  /// Copy: the picked clips, and their links while Linked is on, are held
  /// by the engine for a paste. Says whether it took any.
  bool _copyClaim() {
    if (!_keysAreOurs) return _pass(_heldCopy);
    final ui = _ui;
    final comp = ui?.selectedComp;
    if (!_keysAreOurs || ui == null || comp == null || _selected.isEmpty) {
      return false;
    }
    return _copyPicked(ui, comp);
  }

  bool Function()? _heldDuplicate;

  bool _duplicateClaim() {
    if (!_keysAreOurs) return _pass(_heldDuplicate);
    final comp = _ui?.selectedComp;
    if (comp == null || _selected.isEmpty) return false;
    _duplicatePicked(comp);
    return true;
  }

  /// Cut: a copy, then the picked clips go and leave their room.
  bool _cutClaim() {
    // Passed on before the copy, so another panel's answer deletes no clips.
    if (!_keysAreOurs) return _pass(_heldCut);
    if (!_copyClaim()) return false;
    _deleteSelected(ripple: false);
    return true;
  }

  /// Paste: the held clips land at the playhead, on the track in hand when
  /// there is one, and the playhead moves to their end. Nothing held leaves
  /// the chord to the layer clipboard.
  bool _pasteClaim() {
    if (!_keysAreOurs) return _pass(_heldPaste);
    final ui = _ui;
    final comp = ui?.selectedComp;
    if (!_keysAreOurs || ui == null || comp == null) return false;
    return _pasteAtPlayhead(ui, comp);
  }

  /// The tracks, once per document revision. The selection is pruned to the
  /// clips that are still there, and the thumbnails of clips that have gone
  /// are let go.
  void _refreshTracks(CompModel model, CompositionReference comp,
      {required bool anyOrder}) {
    final revision = model.revision;
    // The revision is the document's, so fronting another composition
    // without an edit between keeps it: the composition is part of the key.
    if (revision != null &&
        revision == _tracksRevision &&
        comp == _tracksComp &&
        anyOrder == _anyOrder) {
      return;
    }
    // The document changed under a gesture, an undo mid-drag say: the
    // gesture is let go, since the rows and clips it holds may be gone. The
    // painters are told now; the readouts after the frame.
    if (_tracksRevision != null &&
        revision != _tracksRevision &&
        (_press != null || _gainHeld != null)) {
      _press = null;
      _gainHeld = null;
      _escape.end();
      _drag.value = null;
      _gainLive.value = null;
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (mounted) _clearDrag();
      });
    }
    // The picked clips as they stood, so a cut that gives a picked clip new
    // pieces leaves the pieces picked: an S on the selection keeps it.
    final picked = <String, (String, int, int)>{
      for (final track in _tracks)
        for (final clip in track.clips)
          if (_selected.contains(clip.id.toString()))
            clip.id.toString(): (
              track.id,
              clip.startFrame.toInt(),
              clip.endFrame.toInt()
            ),
    };
    final known = _trackOfClip;
    _tracksRevision = revision;
    _tracksComp = comp;
    _anyOrder = anyOrder;
    _tracks = cutTimelineTracks(model.layers,
        hasAudio: _hasAudio, anyOrder: anyOrder);
    final of = <String, int>{};
    final keys = <String>{};
    final byLink = <String, Set<String>>{};
    for (var i = 0; i < _tracks.length; i++) {
      for (final clip in _tracks[i].clips) {
        final id = clip.id.toString();
        of[id] = i;
        keys.add(cutThumbKey(clip));
        if (clip.link case final link?) {
          byLink.putIfAbsent(link.toString(), () => {}).add(id);
        }
        if (clip.group case final group?) {
          byLink.putIfAbsent('group $group', () => {}).add(id);
        }
      }
    }
    _trackOfClip = of;
    _pictured.removeWhere((id, _) => !of.containsKey(id));
    final sounding = <String>{};
    for (final track in _tracks) {
      if (track.kind != CutTrackKind.picture) continue;
      for (final clip in track.clips) {
        if (clip.sourceIsComp || clip.sourceIsSolid) continue;
        final id = clip.id.toString();
        switch (_pictured[id]) {
          case false:
            sounding.add(id);
          case null:
            // Claimed first, so a rebuild mid-probe does not ask twice.
            _pictured[id] = true;
            track.entry.layer.clipHasPicture(clip: clip.id).then((has) {
              if (!mounted || has) return;
              setState(() {
                _pictured[id] = false;
                _tracksRevision = null;
              });
            }, onError: (Object _) {});
          case true:
        }
      }
    }
    _soundOnPicture = sounding;
    // A row that has gone takes its height with it, or it would be written
    // back out with the project for ever.
    // A layer's own sound row arrives after its file has been asked about
    // sound, so its height is kept while the layer itself is here.
    final rows = {
      for (final track in _tracks) ...[track.id, '${track.id}-sound'],
    };
    _heightsHere?.removeWhere((id, _) => !rows.contains(id));
    // A clip's link and its group, and the links of the clips in its group,
    // so a grouped picture clip brings its sound along.
    final direct = <String, Set<String>>{};
    for (final set in byLink.values) {
      for (final id in set) {
        (direct[id] ??= {}).addAll(set);
      }
    }
    _mates = {
      for (final MapEntry(key: id, value: near) in direct.entries)
        id: {for (final m in near) ...?direct[m]},
    };
    final kept = {
      for (final id in _selected)
        if (of.containsKey(id)) id
    };
    for (final MapEntry(key: id, value: (row, from, to)) in picked.entries) {
      if (of.containsKey(id)) continue;
      for (final track in _tracks) {
        if (track.id != row) continue;
        for (final clip in track.clips) {
          final piece = clip.id.toString();
          if (known.containsKey(piece)) continue;
          if (clip.startFrame.toInt() < to && clip.endFrame.toInt() > from) {
            kept.add(piece);
          }
        }
      }
    }
    if (!setEquals(kept, _selected)) {
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (mounted) _publishPick();
      });
    }
    _selected = kept;
    _thumbs.removeWhere((key, image) {
      if (keys.contains(key.split('+').first)) return false;
      image?.dispose();
      return true;
    });
  }

  /// A laid-out name, kept across paints. The cache empties when the style
  /// changes, which is a theme change.
  TextPainter _nameOf(String name, [Color? ink]) => _names.putIfAbsent(
        ink == null ? name : '$name\x00${ink.toARGB32()}',
        () => TextPainter(
          text: TextSpan(text: name, style: _nameStyle?.copyWith(color: ink)),
          textDirection: TextDirection.ltr,
          maxLines: 1,
        )..layout(),
      );

  void _setNameStyle(TextStyle style) {
    if (_nameStyle == style) return;
    _nameStyle = style;
    for (final text in _names.values) {
      text.dispose();
    }
    _names.clear();
    if (style.color case final colour?) _makeGlyph(colour);
  }

  /// The composition glyph as a picture in the name colour, once per colour;
  /// its arrival rebuilds the lanes.
  void _makeGlyph(Color colour) {
    if (_glyphColour == colour) return;
    _glyphColour = colour;
    final t = ThemeScope.of(context).theme;
    final svg = IconStyle.resolve(LumitIcons.composition, t);
    final own = IconStyle.keepsColours(svg);
    vg
        .loadPicture(
            SvgStringLoader(own ? IconStyle.themed(svg, t) : svg,
                theme: SvgTheme(currentColor: colour)),
            null)
        .then((info) {
      if (!mounted || _glyphColour != colour) {
        info.picture.dispose();
        return;
      }
      // The lanes hold the glyph they were built with, so they are rebuilt
      // with the new one before the old is let go: a lane repainting with a
      // disposed picture throws.
      final old = _compGlyph;
      // A person's own one-colour file not drawn in `currentColor` is
      // tinted as it is painted.
      setState(() => _compGlyph = (
            picture: info.picture,
            size: info.size,
            tint: own || svg.contains('currentColor') ? null : colour,
          ));
      WidgetsBinding.instance
          .addPostFrameCallback((_) => old?.picture.dispose());
    });
  }

  /// Fetch the picture of every clip in view, and nothing else: thumbnails
  /// for the picture rows, peaks over the visible stretch for the sound
  /// rows. Called after the frame and from the scrolls, never from a build.
  void _queueRefresh() {
    if (_refreshQueued || _sizing) return;
    _refreshQueued = true;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      _refreshQueued = false;
      if (!mounted) return;
      _probeSound();
      _refreshPictures();
    });
  }

  /// Ask whether each uncut footage layer's file carries sound, once per
  /// layer. The answer opens the file, so it is asked after the frame and
  /// never from a build; a yes makes the rows again, with the layer's sound
  /// row among them.
  void _probeSound() {
    for (final track in _tracks) {
      if (track.kind != CutTrackKind.plain ||
          track.entry.info.kind != BridgeLayerKind.footage ||
          !_asks.due(context, track.entry)) {
        continue;
      }
      _hasAudio.putIfAbsent(track.id, () => false);
      track.entry.layer.hasAudio().then((has) {
        if (!mounted || _hasAudio[track.id] == has) return;
        setState(() {
          _hasAudio[track.id] = has;
          // The document has not moved: forget the revision so the rows
          // are made again.
          _tracksRevision = null;
        });
        // A layer deleted mid-probe has no answer, and wants no row.
      }, onError: (Object _) {});
    }
  }

  void _refreshPictures() {
    final ui = _ui;
    if (ui == null || _trackHeight <= 0 || _laneViewport <= 0) return;
    final axis = _laneAxis;
    final fps = ui.model.heldFps;
    if (axis.perFrame <= 0 || fps <= 0) return;
    final viewLeft = _hLane.hasClients ? _hLane.offset : 0.0;
    final viewRight = viewLeft + _laneViewport;
    final top = _vLane.hasClients ? _vLane.offset : 0.0;
    if (_tops.length != _tracks.length + 1) return;
    final (first, last) =
        cutTracksBetween(_tops, top, top + max(_laneHeight, _trackHeight));
    final live = <String>{};
    final film = <String>{};
    for (var i = first; i < last; i++) {
      final track = _tracks[i];
      final (inView, outOfView) = cutOwnWindow(
          track, axis.frameAtExact(viewLeft), axis.frameAtExact(viewRight));
      if (track.kind == CutTrackKind.layerSound) {
        live.add(track.id);
        _wantLayerPeaks(ui, track, inView / fps, outOfView / fps);
        continue;
      }
      if (track.bus) {
        live.add(track.id);
        _wantBusPeaks(ui, track, axis.frameAtExact(viewLeft) / fps,
            axis.frameAtExact(viewRight) / fps);
        continue;
      }
      final axes = cutAxesOf(track, axis);
      final perFrame = axes.map((on) => on.perFrame).reduce(max);
      final secondsPerPixel = 1 / (perFrame * fps);
      final (lo, hi) = track.window(inView.floor(), outOfView.ceil());
      for (var k = lo; k < hi; k++) {
        final clip = track.clips[k];
        final id = clip.id.toString();
        if (!track.sound && !_soundOnPicture.contains(id)) {
          _wantThumb(track, clip);
          for (final on in axes) {
            final (left, right) = on is ClockedAxis && on.mirrored
                ? (axis.width - viewRight, axis.width - viewLeft)
                : (viewLeft, viewRight);
            _wantFilm(track, clip, on, fps, left, right, film);
          }
          // A picture clip that is heard brings its sound as well, for the
          // band along the foot of its box.
          final heard = track.entry.info.switches.audible &&
              clip.audible &&
              !clip.retimed &&
              (!clip.sourceIsComp || clip.angle != null) &&
              !clip.sourceIsSolid;
          if (!heard) continue;
        }
        live.add(id);
        final start = clip.startFrame.toDouble();
        final a = max(start, inView);
        final b = min(clip.endFrame.toDouble(), outOfView);
        if (!(b > a)) continue;
        final origin = rationalSeconds(clip.placeStart);
        final request = WaveformRequest.forView(
          startSeconds: origin + (a - start) / fps,
          endSeconds: origin + (b - start) / fps,
          pixels: (b - a) * perFrame,
        );
        if (request == null) continue;
        final key = '${request.key}|${clip.startFrame}|${clip.endFrame}'
            '|$_multiwave|${waveSource(context, track.entry, clip)}';
        if (_peakKeys[id] == key) continue;
        _peakKeys[id] = key;
        track.entry.layer
            .clipAudioPeaks(
          clip: clip.id,
          startSeconds: request.startSeconds,
          endSeconds: request.endSeconds,
          buckets: waveBuckets(request),
          multiwave: _multiwave && waveBandsResolve(secondsPerPixel),
          stereo: true,
        )
            .then((peaks) => withSamples(peaks, secondsPerPixel, request,
                (a, b) => track.entry.layer.clipAudioSamples(
                    clip: clip.id, startSeconds: a, endSeconds: b, stereo: true)))
            .then((peaks) {
          if (!mounted || _peakKeys[id] != key) return;
          _peaks[id] = peaks;
          _pictures.value++;
        }, onError: (Object _) {});
      }
    }
    // A clip that has left the view keeps nothing: its window is stale by
    // the time it comes back.
    _peaks.removeWhere((id, _) => !live.contains(id));
    _peakKeys.removeWhere((id, _) => !live.contains(id));
    _busPeaks.keep(live);
    _thumbs.removeWhere((key, image) {
      if (!key.contains('+') || film.contains(key)) return false;
      image?.dispose();
      return true;
    });
  }

  /// The peaks of a layer's own sound row over the comp seconds in view,
  /// as the Audio timeline asks for an uncut layer's.
  void _wantLayerPeaks(
      LumitUiState ui, CutTrack track, double viewStart, double viewEnd) {
    final info = track.entry.info;
    // The layer's own clock: comp time less where its source starts.
    final startOffset = rationalSeconds(info.span.startOffset);
    final request = WaveformRequest.forView(
      startSeconds: viewStart - startOffset,
      endSeconds: viewEnd - startOffset,
      pixels: _laneViewport,
    );
    if (request == null) return;
    // A retimed layer's buckets go through its Retime map, so reshaping the
    // map changes the answer without moving the window.
    final key = '${request.key}|$_multiwave'
        '|${waveSource(context, track.entry)}'
        '${info.retime == null ? '' : '|${ui.model.heldRevision}'}';
    if (_peakKeys[track.id] == key) return;
    _peakKeys[track.id] = key;
    track.entry.layer
        .audioPeaks(
      startSeconds: request.startSeconds,
      endSeconds: request.endSeconds,
      buckets: request.buckets,
      multiwave: _multiwave,
    )
        .then((peaks) {
      if (!mounted || _peakKeys[track.id] != key) return;
      _peaks[track.id] = peaks;
      _pictures.value++;
    }, onError: (Object _) {});
  }

  void _wantBusPeaks(
      LumitUiState ui, CutTrack track, double viewStart, double viewEnd) {
    final comp = ui.selectedComp;
    final request = WaveformRequest.forView(
        startSeconds: viewStart, endSeconds: viewEnd, pixels: _laneViewport);
    if (comp == null || request == null) return;
    _busPeaks.want(
      comp: comp,
      track: track,
      request: request,
      revision: ui.model.heldRevision,
      alive: () => mounted,
      onPeaks: (peaks) {
        _peaks[track.id] = peaks;
        _pictures.value++;
      },
      onRetry: _refreshPictures,
    );
  }

  void _wantThumb(CutTrack track, BridgeClip clip) =>
      _fetchThumb(track, clip, cutThumbKey(clip), null);

  /// The pictures along a picture clip, as Vegas draws its frames across an
  /// event: one a step apart, for the steps on screen. A retimed clip's are
  /// read through its speed, so a ramp shows in its pictures.
  void _wantFilm(CutTrack track, BridgeClip clip, TimelineAxis axis,
      double fps, double viewLeft, double viewRight, Set<String> wanted) {
    // A multicam clip's frames are its angle's footage, so it has a strip.
    if (clip.sourceIsComp && clip.angle == null) return;
    if (clip.sourceIsSolid || fps <= 0 || axis.perFrame <= 0) return;
    final start = clip.startFrame.toInt();
    final length = clip.endFrame.toInt() - start;
    final step = cutFilmFrames(axis.perFrame);
    // The steps on screen, and one either side.
    final first =
        max(1, ((axis.frameAtExact(viewLeft) - start) / step).floor() - 1);
    final last = ((axis.frameAtExact(viewRight) - start) / step).ceil() + 1;
    for (var k = first; k <= last; k++) {
      final offset = cutFilmOffset(k, axis.perFrame);
      if (offset >= length) break;
      final key = cutFilmKey(clip, offset);
      wanted.add(key);
      _fetchThumb(track, clip, key, offset / fps);
    }
  }

  void _fetchThumb(
      CutTrack track, BridgeClip clip, String key, double? along) {
    final items =
        Provider.of<LumitState?>(context, listen: false)?.itemsRevision ?? 0;
    if (_thumbs.containsKey(key) && _thumbsAskedAt[key] == items) return;
    _thumbs.putIfAbsent(key, () => null);
    _thumbsAskedAt[key] = items;
    track.entry.layer
        .clipThumbnail(clip: clip.id, maxEdge: _thumbEdge, along: along)
        .then((frame) {
      if (!mounted || frame == null || frame.width == 0) return;
      ui.decodeImageFromPixels(
          frame.rgba, frame.width, frame.height, ui.PixelFormat.rgba8888,
          (image) {
        if (!mounted || !_thumbs.containsKey(key)) {
          image.dispose();
          return;
        }
        _thumbs[key]?.dispose();
        _thumbs[key] = image;
        _pictures.value++;
      });
    }, onError: (Object _) {});
  }

  void _followScroll(ScrollController from, ScrollController to) {
    if (_syncingScroll || !from.hasClients || !to.hasClients) return;
    if ((to.offset - from.offset).abs() < 0.5) return;
    _syncingScroll = true;
    to.jumpTo(from.offset.clamp(0.0, to.position.maxScrollExtent));
    _syncingScroll = false;
  }

  void _onZoomTick() {
    if (_laneFrames <= 0) return;
    _hLane.hold(ZoomAnchor(
      frame: _zoomAnchorFrame,
      viewportX: _zoomAnchorViewportX,
      frames: _laneFrames,
      pad: TimelineAxis.pad,
    ));
  }

  /// Point the flight's anchor at the playhead: held where it is if it is on
  /// screen, brought to the middle if it is not.
  void _anchorOnPlayhead() {
    final viewport =
        _hLane.hasClients ? _hLane.position.viewportDimension : _laneViewport;
    final offset = _hLane.hasClients ? _hLane.offset : 0.0;
    final perFrame = _hLane.hasClients && _laneFrames > 0
        ? max(
                0.0,
                _hLane.position.viewportDimension +
                    _hLane.position.maxScrollExtent -
                    TimelineAxis.pad * 2) /
            _laneFrames
        : 0.0;
    final playhead = (_ui?.playheadFrame.value ?? 0).toDouble();
    _zoomAnchorFrame = playhead;
    final x = TimelineAxis.pad + playhead * perFrame - offset;
    _zoomAnchorViewportX =
        perFrame > 0 && x >= 0 && x <= viewport ? x : viewport / 2;
  }

  void _setZoom(double z, {bool fly = true}) {
    if (!_zoomAnchorHeld) _anchorOnPlayhead();
    _zoomMotion.goTo(z,
        motion: fly ? _motion?.zoom ?? MotionSpec.still : MotionSpec.still);
  }

  void _zoomDragStart() {
    _anchorOnPlayhead();
    _zoomAnchorHeld = true;
  }

  void _zoomDragEnd() => _zoomAnchorHeld = false;

  void _navigateTo(double start, double span, {required bool pan}) {
    if (_laneFrames <= 0 || span <= 0) return;
    if (pan) {
      _scrollFrameToLeftEdge(start);
      return;
    }
    _zoomAnchorFrame = start;
    _zoomAnchorViewportX = 0;
    _zoomAnchorHeld = true;
    final want = navigatorZoom(
      span: span,
      frames: _laneFrames,
      viewport: positionOf(_hLane)?.viewportDimension ?? _laneViewport,
    ).clamp(1.0, _maxZoom);
    if ((want - _zoomMotion.target).abs() > 1e-9) {
      _setZoom(want, fly: false);
    } else {
      _scrollFrameToLeftEdge(start);
    }
  }

  void _scrollFrameToLeftEdge(double frame) {
    final position = positionOf(_hLane);
    if (position == null || _laneFrames <= 0) return;
    final span = position.viewportDimension +
        position.maxScrollExtent -
        TimelineAxis.pad * 2;
    if (span <= 0) return;
    _hLane.jumpTo((TimelineAxis.pad + frame * span / _laneFrames)
        .clamp(0.0, position.maxScrollExtent));
  }

  static final Set<LogicalKeyboardKey> _modifierKeys = {
    LogicalKeyboardKey.shiftLeft,
    LogicalKeyboardKey.shiftRight,
    LogicalKeyboardKey.controlLeft,
    LogicalKeyboardKey.controlRight,
    LogicalKeyboardKey.altLeft,
    LogicalKeyboardKey.altRight,
    LogicalKeyboardKey.metaLeft,
    LogicalKeyboardKey.metaRight,
  };

  /// Keep the playhead in view during playback, as the Timeline does: when
  /// it leaves the viewport the lanes jump so it lands back at the left
  /// edge, and the next page plays out under a still picture. Stopped, only
  /// a key that moved it does the same, an edit point or the end, as in
  /// Vegas, so a scrub in the ruler is never fought.
  void _edgeFollow() {
    final ui = _ui;
    if (ui == null || !mounted) return;
    if (!ui.playing.value &&
        !HardwareKeyboard.instance.logicalKeysPressed
            .any((key) => !_modifierKeys.contains(key))) {
      return;
    }
    final position = positionOf(_hLane);
    if (position == null || position.maxScrollExtent <= 0) return;
    final viewport = position.viewportDimension;
    final span =
        viewport + position.maxScrollExtent - TimelineAxis.pad * 2;
    if (_laneFrames <= 0 || span <= 0) return;
    final x = TimelineAxis.pad + ui.playheadFrame.value * span / _laneFrames;
    final at = x - position.pixels;
    if (at >= 0 && at <= viewport) return;
    _hLane.jumpTo(
        (x - TimelineAxis.pad).clamp(0.0, position.maxScrollExtent));
  }

  void _pullZoomBackToCeiling() {
    if (_pullingBackZoom || _zoomMotion.target <= _maxZoom) return;
    _pullingBackZoom = true;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      _pullingBackZoom = false;
      if (mounted && _zoomMotion.target > _maxZoom) _setZoom(_maxZoom);
    });
  }

  void _scrollBy(ScrollController c, double by) {
    if (!c.hasClients || by == 0) return;
    c.jumpTo((c.offset + by).clamp(0.0, c.position.maxScrollExtent));
  }

  void _anchorZoom(double contentX, TimelineAxis axis) {
    final ui = Provider.of<LumitUiState>(context, listen: false);
    if (ui.workspace.interface.wheelZoomAtPlayhead) {
      _anchorOnPlayhead();
    } else {
      _zoomAnchorViewportX =
          contentX - (_hLane.hasClients ? _hLane.offset : 0);
      _zoomAnchorFrame = axis.frameAtExact(contentX);
    }
  }

  void _swipeZoom(double dy) => _zoomMotion.scaleBy(swipeZoomFactor(dy));

  void _wheel(PointerScrollEvent event, double contentX, TimelineAxis axis) {
    final ui = Provider.of<LumitUiState>(context, listen: false);
    final keymap = ui.keymap;
    if (keymap.wheelHeld(BridgeWheelAction.zoomTime)) {
      _anchorZoom(contentX, axis);
      _zoomMotion.nudge(
        wheelDelta(event) < 0 ? 1.2 : 1 / 1.2,
        motion: _motion?.zoom ?? MotionSpec.still,
      );
      return;
    }
    if (keymap.wheelHeld(BridgeWheelAction.scrollSideways)) {
      _scrollBy(_hLane, wheelDelta(event));
    }
  }

  /// The axis the lanes were last drawn with: what a drag and a drop are
  /// measured against.
  TimelineAxis get _laneAxis =>
      TimelineAxis(frames: _laneFrames, width: _laneViewport * _zoom);

  /// Snapping, unless held off: by Ctrl, or by Shift with Vegas's drags,
  /// where Ctrl drags a copy.
  bool get _magnet {
    final keys = HardwareKeyboard.instance;
    return _snap &&
        !snapSuspended(
            controlPressed: _vegasDrags
                ? keys.isShiftPressed
                : ctrlHeld());
  }

  bool get _vegasDrags => _ui?.workspace.interface.cutVegasDrags ?? false;

  /// A clip Ctrl was pressed on that was picked already. With Vegas's drags
  /// a drag copies the selection, so the clip leaves it only if the press
  /// turns out to be a click.
  String? _toggleOnUp;

  /// Where a razor cut at lane x lands: the one answer the blade's line and
  /// the cut both read.
  double _razorFrameAt(double x) {
    final axis = _laneAxis;
    return snapFrame(
      frame: axis.frameAtExact(x),
      targets: _snapTargets,
      perFrame: axis.perFrame,
      magnet: _magnet,
    ).frame.roundToDouble();
  }

  /// The pointer went down on the lanes. A raw listener, never a drag
  /// recogniser: the lanes sit inside two scroll views, which would win the
  /// arena from one.
  void _down(PointerDownEvent event, LumitUiState ui) {
    if (_press != null) return;
    if (VolumeBandState.claimed == event.pointer) return;
    // Pressing a clip puts Effect controls back on it, off an overlap's rows.
    if (event.buttons != kSecondaryMouseButton) ui.cutOverlap.value = null;
    _headPicked = false;
    final at = event.localPosition;
    final index = cutTrackAt(_tracks, at.dy, _tops);
    final track = index == null ? null : _tracks[index];
    final (on, x) = cutAxisAt(track, _laneAxis, at.dx);
    var hit = track == null ? null : cutClipGrabAt(track, on, x);
    if (event.buttons == kSecondaryMouseButton) {
      if (track != null) {
        _menu(ui, track, hit?.clip, at, event.position);
      } else {
        _insertMenu(ui, event.position, frame: _laneAxis.frameAt(at.dx));
      }
      return;
    }
    if (event.buttons != kPrimaryMouseButton) return;
    final keys = HardwareKeyboard.instance;
    final vegas = _vegasDrags;
    var tool = _toolOf(ui);
    _toggleOnUp = null;
    // A fade handle, with Select: it takes its corner from the edge, the
    // body and the empty ground outside, as the Audio timeline's handle
    // does. The edge is still trimmed from anywhere below the handle.
    final fade = _fadeAt(ui, track, index, at, tool);
    if (fade != null) hit = (clip: fade.clip, grab: fade.grab);
    // A clip's own buttons, with Select, after its fade handles, which share
    // the clip's top corners with them.
    if (fade == null &&
        tool == CutTool.select &&
        hit != null &&
        index != null &&
        track != null) {
      if (_badgeAt(track, index, hit.clip, at) case final kind?) {
        final id = hit.clip.id.toString();
        _lastPressed = id;
        setState(() => _selected = _withMates(id));
        _badge(ui, track, hit.clip, kind);
        return;
      }
    }
    // A clip's level line, with Select: gain on a sound clip, opacity on a
    // picture clip. Dragged, the clip is turned down or back up, as Vegas's
    // event level and opacity are.
    if (fade == null &&
        hit != null &&
        index != null &&
        track != null &&
        tool == CutTool.select &&
        !keys.isShiftPressed &&
        !keys.isAltPressed &&
        (!ctrlHeld() || _heard(track, hit.clip)) &&
        _onGainLine(track, index, hit.clip, at)) {
      final id = hit.clip.id.toString();
      _lastPressed = id;
      setState(() => _selected = _withMates(id));
      if ((keys.isControlPressed || keys.isMetaPressed) &&
          _heard(track, hit.clip)) {
        _plantGain(track, hit.clip, at);
        return;
      }
      // Two clicks put the level back at 0 dB or full, as Vegas's envelopes
      // do.
      if (_gainTaps.tap(at: at, slop: _clickSlop * 2)) {
        final full = _heard(track, hit.clip) ? 0.0 : 1.0;
        if (_levelOf(track, hit.clip) != full) {
          _setLevel(track, hit.clip, full);
        }
        return;
      }
      _gainHeld = (
        track: track,
        clip: hit.clip,
        travelled: 0,
        height: _tops[index + 1] - _tops[index],
      );
      _gainLive.value = (clip: id, db: _levelOf(track, hit.clip));
      _escape.begin(() {
        _gainHeld = null;
        _gainLive.value = null;
        _hint.value = null;
      });
      return;
    }
    // Shift on an edge, with Select or Ripple, changes the clip's speed
    // instead of its trim, and leaves the selection alone. Vegas has Ctrl.
    final stretch = (vegas ? ctrlHeld() : keys.isShiftPressed) &&
        fade == null &&
        hit != null &&
        hit.grab != BarGrab.move &&
        (tool == CutTool.select || tool == CutTool.ripple);
    final additive =
        !stretch && (keys.isShiftPressed || ctrlHeld());
    if (hit != null && tool != CutTool.razor) {
      final id = hit.clip.id.toString();
      // A press picks the clip and, while Linked is on, the clips linked to
      // it; Alt picks the one alone. Shift or Ctrl toggles them in the
      // selection; a plain press on a clip not yet picked makes them the
      // selection, and one on a picked clip keeps the set so the whole of
      // it can be dragged.
      final these = keys.isAltPressed && !vegas ? {id} : _withMates(id);
      final range = vegas && keys.isShiftPressed && !ctrlHeld()
          ? _rangeTo(id)
          : null;
      if (!keys.isShiftPressed) _rangeAnchor = id;
      setState(() {
        if (range != null) {
          _selected = range;
        } else if (additive &&
            vegas &&
            ctrlHeld() &&
            _selected.contains(id)) {
          _toggleOnUp = id;
        } else if (additive) {
          _selected = {..._selected};
          _selected.contains(id)
              ? _selected.removeAll(these)
              : _selected.addAll(these);
        } else if (!_selected.contains(id)) {
          _selected = these;
        }
      });
    }
    // What the press can do with the tool in hand. Roll wants an edit
    // point, which is an edge; Slip and Slide want a body. A press that
    // the tool has no use for still picks, and drags nothing.
    final grab = hit?.grab ?? BarGrab.move;
    if (_autoRipple &&
        tool == CutTool.select &&
        fade == null &&
        hit != null &&
        grab != BarGrab.move) {
      tool = CutTool.ripple;
    }
    _lastPressed = hit?.clip.id.toString();
    if (track != null) _lastTrack = track.id;
    // Alt on a body with Select: the drag puts copies down. A click without
    // a drag has already picked the one clip alone. Vegas copies on Ctrl,
    // slips on Alt and slides on both.
    final body = hit != null && grab == BarGrab.move && tool == CutTool.select;
    _duplicating = body &&
        (vegas
            ? ctrlHeld() && !keys.isAltPressed
            : keys.isAltPressed);
    if (body && vegas && keys.isAltPressed) {
      tool = ctrlHeld() ? CutTool.slide : CutTool.slip;
    }
    final usable = switch (tool) {
      CutTool.roll => grab != BarGrab.move,
      CutTool.slip || CutTool.slide => grab == BarGrab.move,
      _ => true,
    };
    _ranging = vegas &&
        hit == null &&
        tool == CutTool.select &&
        !ctrlHeld() &&
        !keys.isShiftPressed;
    _press = (
      from: at,
      at: at,
      moved: false,
      track: index,
      clip: tool == CutTool.razor || !usable ? null : hit?.clip,
      grab: grab,
      fade: fade?.into,
      marquee: hit == null && tool != CutTool.razor,
      additive: additive,
      tool: tool,
      stretch: stretch,
    );
    // A gesture under a held tool key: the key gives its tool back on
    // release.
    if (_heldTool case final held?) {
      _heldTool =
          (key: held.key, tool: held.tool, before: held.before, used: true);
    }
    _escape.begin(_clearDrag);
  }

  /// Whether [clip] is drawn as sound, so its line is gain rather than
  /// opacity.
  bool _heard(CutTrack track, BridgeClip clip) =>
      track.sound || _soundOnPicture.contains(clip.id.toString());

  /// A clip's level as its line reads it: gain in dB on a sound clip, opacity
  /// from 0 to 1 on a picture clip.
  double _levelOf(CutTrack track, BridgeClip clip) =>
      _heard(track, clip) ? clip.gainDb : clip.opacity;

  /// Whether [at] is on [clip]'s level line, within a few pixels of where the
  /// painter draws it: gain on a sound clip, opacity on a picture clip.
  bool _onGainLine(CutTrack track, int index, BridgeClip clip, Offset at) {
    if (track.kind != CutTrackKind.picture && !track.sound) return false;
    if (_heard(track, clip) && clip.gain is BridgeScalar_Keyframed) {
      return false;
    }
    final tall = _tops[index + 1] - _tops[index];
    final y = _tops[index] +
        (_heard(track, clip)
            ? audioClipGainY(clip.gainDb, tall)
            : cutOpacityY(clip.opacity, tall));
    return (at.dy - y).abs() <= 3.5;
  }

  /// The level line followed: gain from 0 dB down to the band's floor, or
  /// opacity from 100% down to none, said beside the pointer.
  void _gainMove(Offset at, double dy) {
    final held = _gainHeld;
    if (held == null || !_escape.running) return;
    // Ctrl moves it a tenth as far, as the speed line does.
    final keys = HardwareKeyboard.instance;
    final fine = keys.isControlPressed || keys.isMetaPressed;
    final travelled = held.travelled + dy * (fine ? 0.1 : 1);
    final tall = max(3.0, held.height - 4);
    final heard = _heard(held.track, held.clip);
    final value = heard
        ? (held.clip.gainDb -
                travelled / (tall - 2) * (clipGainTopDb - volumeBandFloorDb))
            .clamp(volumeBandFloorDb, clipGainTopDb)
        : (held.clip.opacity - travelled / (tall - 2)).clamp(0.0, 1.0);
    _gainHeld = (
      track: held.track,
      clip: held.clip,
      travelled: travelled,
      height: held.height,
    );
    _gainLive.value = (clip: held.clip.id.toString(), db: value);
    _hint.value = (
      at: at,
      row: max(0, _tracks.indexWhere((t) => t.id == held.track.id)),
      text: !heard
          ? '${(value * 100).round()}${l10n.unitSymbolPercent}'
          : value <= volumeBandFloorDb
              ? l10n.volumeNegInf
              : '${value.toStringAsFixed(1)} ${l10n.unitSymbolDb}',
    );
  }

  void _plantGain(CutTrack track, BridgeClip clip, Offset at) {
    final (fpsNum, fpsDen) = _ui!.model.fpsExact;
    final (on, x) = cutAxisAt(track, _laneAxis, at.dx);
    try {
      plantClipGain(track.entry, clip, on.frameAtExact(x), fpsNum, fpsDen);
    } catch (_) {}
    _afterSound();
  }

  void _setLevel(CutTrack track, BridgeClip clip, double value) {
    try {
      if (_heard(track, clip)) {
        track.entry.layer.setClipGain(clip: clip.id, db: value);
      } else {
        track.entry.layer.setClipOpacity(clip: clip.id, opacity: value);
      }
    } catch (_) {}
    _afterCut(BridgeCutResult.done);
  }

  /// Let go: the level is written once, and only where it moved.
  void _gainUp() {
    final held = _gainHeld;
    final live = _gainLive.value;
    final commit = _escape.end();
    _gainHeld = null;
    _gainLive.value = null;
    _hint.value = null;
    _overGain.value = false;
    if (held == null || live == null || !commit) return;
    if (live.db == _levelOf(held.track, held.clip)) return;
    _setLevel(held.track, held.clip, live.db);
  }

  CutBadge? _badgeAt(CutTrack track, int index, BridgeClip clip, Offset at) {
    final (on, x) = cutAxisAt(track, _laneAxis, at.dx);
    final (left, width) =
        cutClipBox(on, clip.startFrame.toInt(), clip.endFrame.toInt());
    final box = Rect.fromLTWH(left, _tops[index] + cutClipInset, width,
        _tops[index + 1] - _tops[index] - cutClipInset * 2);
    final picture =
        !(track.sound || _soundOnPicture.contains(clip.id.toString()));
    for (final (kind, rect)
        in cutBadgesOf(track, clip, box, on, picture: picture)) {
      if (rect.inflate(1).contains(Offset(x, at.dy))) return kind;
    }
    return null;
  }

  /// Nothing in flight: what Escape, the release and a cancel all leave.
  /// The edge or handle lit under the pointer stays lit through the drag
  /// and goes out here.
  void _clearDrag() {
    _staged.cancel();
    _press = null;
    _drag.value = null;
    _caught.value = null;
    _hint.value = null;
    _marquee.value = null;
    _hover.value = null;
    _overGain.value = false;
    _overBadge.value = false;
    // The Viewer goes back to the playhead's frame after a trim's preview.
    if (_edgeShown) {
      _edgeShown = false;
      _ui?.requestFrame();
    }
    if (_ranging) {
      _ranging = false;
      _workPreview.value = null;
    }
  }

  /// A drag on empty track space with Vegas's mouse draws a time selection
  /// rather than a box. Ctrl held keeps the box.
  bool _ranging = false;

  MouseCursor _laneCursor(bool razor) {
    if (razor) return SystemMouseCursors.none;
    final held = _press;
    if (_drag.value != null && held != null && held.clip != null) {
      return held.fade != null || held.grab != BarGrab.move
          ? SystemMouseCursors.resizeLeftRight
          : SystemMouseCursors.grabbing;
    }
    final over = _hover.value;
    if (over != null && (over.fade != null || over.grab != BarGrab.move)) {
      return SystemMouseCursors.resizeLeftRight;
    }
    if (_overGain.value) return SystemMouseCursors.resizeUpDown;
    if (_overBadge.value) return SystemMouseCursors.click;
    return MouseCursor.defer;
  }

  /// The fade handle under [at] on [track], or null: only with Select.
  /// Answers the clip, the end, and the grab that end is.
  ({BridgeClip clip, bool into, BarGrab grab})? _fadeAt(LumitUiState ui,
      CutTrack? track, int? index, Offset at, CutTool tool) {
    if (track == null || index == null || tool != CutTool.select) return null;
    final (on, x) = cutAxisAt(track, _laneAxis, at.dx);
    final fade =
        cutFadeGrabAt(track, on, x, at.dy - _tops[index], ui.model.heldFps);
    if (fade == null) return null;
    return (
      clip: fade.clip,
      into: fade.into,
      grab: fade.into ? BarGrab.trimIn : BarGrab.trimOut,
    );
  }

  /// The drag as it stands, published for the lanes: the frames, what it
  /// snapped to, and the readout beside the pointer, which says how far a
  /// clip has gone, or how long a fade in hand now is.
  /// A trim's edge frame is asked of the Viewer once a frame, the newest
  /// edge, as Vegas shows it while an edge is dragged.
  bool _edgeDue = false;
  bool _edgeShown = false;

  void _showEdge() {
    if (_edgeDue) return;
    _edgeDue = true;
    WidgetsBinding.instance.scheduleFrameCallback((_) {
      _edgeDue = false;
      final held = _press;
      final drag = _drag.value;
      final comp = _ui?.selectedComp;
      final clip = held?.clip;
      final row = held?.track;
      if (held == null || drag == null || comp == null || clip == null) return;
      if (row == null || row >= _tracks.length) return;
      final head = held.grab == BarGrab.trimIn;
      final start = clip.startFrame.toInt() + (head ? drag.shift : 0);
      final end = clip.endFrame.toInt() + (head ? 0 : drag.shift);
      if (end <= start) return;
      try {
        final edge = max(0, head ? start : end - 1);
        comp.renderStagedAt(
            frame: cutShownAt(_tracks[row], edge,
                    near: _laneAxis.frameAtExact(held.at.dx))
                .floorNear);
        _edgeShown = true;
      } catch (_) {}
    });
  }

  void _showDrag(_Press held) {
    final drag = _dragOf(held);
    final was = _drag.value;
    if (was == null || !_sameDrag(was, drag)) _drag.value = drag;
    if (held.fade == null &&
        !held.stretch &&
        held.clip != null &&
        held.grab != BarGrab.move &&
        (held.tool == CutTool.select || held.tool == CutTool.ripple)) {
      _showEdge();
    }
    final row = cutTrackAt(_tracks, held.at.dy, _tops) ?? held.track ?? 0;
    final String text;
    if (held.fade case final into?) {
      final frames = cutFadeFrames(held.clip!, _ui?.model.heldFps ?? 0,
          into: into, shift: drag.shift);
      text = l10n.cutFadeLength('$frames');
    } else if (held.stretch && held.clip != null) {
      // A stretch says the speed it leaves, against the clip's speed now.
      final clip = held.clip!;
      final length = clip.endFrame.toInt() - clip.startFrame.toInt();
      final now = held.grab == BarGrab.trimIn
          ? length - drag.shift
          : length + drag.shift;
      final rate = now > 0 ? length / now * 100 : 0.0;
      text = '${rate.toStringAsFixed(1)}${l10n.unitSymbolPercent}';
    } else if (drag.sub != 0) {
      // Between two frames: said to the hundredth of one.
      final gone = drag.shift + drag.sub;
      text = l10n
          .cutDragDelta('${gone > 0 ? '+' : ''}${gone.toStringAsFixed(2)}');
    } else {
      text = l10n.cutDragDelta(
          drag.shift > 0 ? '+${drag.shift}' : '${drag.shift}');
    }
    _hint.value = (at: held.at, row: row, text: text);
  }

  /// The pointer at rest over the lanes: an edge under it is marked, and
  /// while Linked is on the same edge of the clips linked to it, so it is
  /// plain both will move; a fade handle the same way, the handle rather
  /// than the edge. Not with Alt held, which takes the one clip alone, and
  /// not with a tool that has no use for an edge.
  void _hoverAt(Offset at, LumitUiState ui) {
    final row = cutTrackAt(_tracks, at.dy, _tops);
    final (on, x) =
        cutAxisAt(row == null ? null : _tracks[row], _laneAxis, at.dx);
    final under = row == null ? null : cutClipGrabAt(_tracks[row], on, x);
    _overGain.value = _press == null &&
        row != null &&
        under != null &&
        _toolOf(ui) == CutTool.select &&
        _onGainLine(_tracks[row], row, under.clip, at);
    _overBadge.value = _press == null &&
        row != null &&
        under != null &&
        _toolOf(ui) == CutTool.select &&
        _fadeAt(ui, _tracks[row], row, at, CutTool.select) == null &&
        _badgeAt(_tracks[row], row, under.clip, at) != null;
    _overClip.value = _press == null ? under?.clip.id.toString() : null;
    CutHover? next;
    if (_press == null && !HardwareKeyboard.instance.isAltPressed) {
      final tool = _toolOf(ui);
      final index = cutTrackAt(_tracks, at.dy, _tops);
      final track = index == null ? null : _tracks[index];
      final hit = track == null ? null : cutClipGrabAt(track, on, x);
      // The handle before the edge, the order a press takes them in.
      if (_fadeAt(ui, track, index, at, tool) case final fade?) {
        next = (
          clips: _withMates(fade.clip.id.toString()),
          grab: fade.grab,
          fade: fade.into,
        );
      } else if (hit != null &&
          hit.grab != BarGrab.move &&
          (tool == CutTool.select ||
              tool == CutTool.ripple ||
              tool == CutTool.roll)) {
        next = (
          clips: _withMates(hit.clip.id.toString()),
          grab: hit.grab,
          fade: null,
        );
      }
    }
    final was = _hover.value;
    if (was?.grab == next?.grab &&
        was?.fade == next?.fade &&
        setEquals(was?.clips, next?.clips)) {
      return;
    }
    _hover.value = next;
  }

  void _move(PointerMoveEvent event) {
    if (_gainHeld != null) {
      _gainMove(event.localPosition, event.delta.dy);
      return;
    }
    if (event.buttons == kMiddleMouseButton) {
      _scrollBy(_hLane, -event.delta.dx);
      _scrollBy(_vLane, -event.delta.dy);
      return;
    }
    final held = _press;
    if (held == null || !_escape.running) return;
    final at = event.localPosition;
    // A trackpad or Magic Mouse click drifts a few pixels. The razor still
    // cuts where it was pressed. A real drag cuts nothing.
    final slop = held.tool == CutTool.razor ? kTouchSlop : _clickSlop;
    final moved = held.moved || (at - held.from).distance > slop;
    _press = (
      from: held.from,
      at: at,
      moved: moved,
      track: held.track,
      clip: held.clip,
      grab: held.grab,
      fade: held.fade,
      marquee: held.marquee,
      additive: held.additive,
      tool: held.tool,
      stretch: held.stretch,
    );
    if (!moved) return;
    if (held.marquee && _ranging) {
      // Vegas: a drag over empty track space draws the time selection,
      // which is the work area here, snapped as an edge is.
      final a = _razorFrameAt(held.from.dx).toInt();
      final b = _razorFrameAt(at.dx).toInt();
      _workPreview.value = (start: min(a, b), end: max(a, b), whole: false);
    } else if (held.marquee) {
      _marquee.value = Rect.fromPoints(held.from, at);
    } else if (held.clip != null) {
      _showDrag(_press!);
      _stageDrag(_press!);
    }
  }

  void _up(PointerUpEvent event, LumitUiState ui) {
    if (_gainHeld != null) {
      _gainUp();
      return;
    }
    final held = _press;
    final ranging = _ranging;
    final range = _workPreview.value;
    final commit = _escape.end();
    _clearDrag();
    if (held == null || !commit) return;
    if (ranging && held.moved) {
      final comp = ui.selectedComp;
      if (comp != null && range != null && range.end > range.start) {
        try {
          comp.setWorkArea(
              span: BridgeSpan(
            inPoint: comp.timeOfFrame(frame: range.start),
            outPoint: comp.timeOfFrame(frame: range.end),
            startOffset: comp.timeOfFrame(frame: 0),
          ));
        } catch (_) {}
        _afterWrite();
      }
      return;
    }
    if (held.tool == CutTool.razor) {
      if (held.moved || held.track == null) return;
      _razorCut(
          _tracks[held.track!].entry, _razorFrameAt(held.from.dx).round());
      return;
    }
    // A second click on the same clip opens it, and one on a Precomp
    // layer's bar opens the composition it plays.
    if (!held.moved &&
        held.track != null &&
        (_lastPressed != null || _onPrecompBar(held)) &&
        _doubleTap.tap(at: held.from, slop: _clickSlop * 2)) {
      final track = _tracks[held.track!];
      final comp = ui.selectedComp;
      if (_lastPressed == null) {
        _openPrecomp(ui, track);
        return;
      }
      final clip = track.clip(_lastPressed!);
      if (clip == null || comp == null) return;
      // A copy of a graphics template with words to type: the cursor goes
      // to its first text box in Effect controls. Its composition is opened
      // from its card there, or from the clip's menu.
      if (clip.angle == null && copyHasWords(clip.copy)) {
        focusCopyWords(ui, track.entry.layer, clip: clip.id);
        return;
      }
      _openClip(ui, comp, track, clip);
      return;
    }
    if (_toggleOnUp case final id? when !held.moved) {
      setState(() => _selected = {..._selected}..removeAll(_withMates(id)));
    }
    // A plain click on a clip already in a larger selection: the press kept
    // the selection so it could be dragged, and letting go without a drag
    // narrows it to the clip, as every editor does.
    if (held.clip case final clip?
        when !held.moved && !held.additive && _toggleOnUp == null) {
      final id = clip.id.toString();
      final alone = HardwareKeyboard.instance.isAltPressed && !_vegasDrags
          ? {id}
          : _withMates(id);
      if (!setEquals(_selected, alone)) setState(() => _selected = alone);
    }
    // Vegas's mouse: a click on the tracks puts the cursor there as well,
    // snapped as an edge is.
    if (_vegasDrags && !held.moved && held.tool == CutTool.select) {
      final last = max(0, ui.model.durationFrames - 1);
      ui.scrubTo(_razorFrameAt(held.from.dx).round().clamp(0, last));
    }
    if (held.marquee) {
      if (!held.moved) {
        if (_selected.isNotEmpty) setState(() => _selected = {});
        return;
      }
      _selectIn(Rect.fromPoints(held.from, held.at), held.additive);
      return;
    }
    if (held.moved && held.clip != null) {
      _commit(_dragOf(held), stretch: held.stretch);
    }
  }

  void _cancel() {
    _gainHeld = null;
    _gainLive.value = null;
    _escape.end();
    _clearDrag();
  }

  bool _onPrecompBar(_Press held) {
    final track = held.track == null ? null : _tracks[held.track!];
    if (track == null ||
        track.kind != CutTrackKind.plain ||
        track.entry.info.kind != BridgeLayerKind.precomp) {
      return false;
    }
    final (on, x) = cutAxisAt(track, _laneAxis, held.from.dx);
    final frame = on.frameAtExact(x);
    final info = track.entry.info;
    return frame >= info.inFrame.toInt() && frame < info.outFrame.toInt();
  }

  /// Front the composition a Precomp layer plays, on the frame it is
  /// showing, as a double-click on its bar does in the Timeline.
  void _openPrecomp(LumitUiState ui, CutTrack track) {
    final ItemReference? source;
    try {
      source = track.entry.layer.getSourceItem();
    } catch (_) {
      return;
    }
    if (source is! ItemReference_Composition) return;
    ui.openNestedComp(track.entry.layer, source.field0);
  }

  /// Shift and a click with Vegas's mouse: every clip from the one last
  /// pressed to [id], across the tracks between them and the time between
  /// them, or null with nothing pressed before.
  Set<String>? _rangeTo(String id) {
    final anchor = _rangeAnchor;
    final a = anchor == null ? null : _trackOfClip[anchor];
    final b = _trackOfClip[id];
    if (a == null || b == null) return null;
    final first = _tracks[a].clip(anchor!);
    final last = _tracks[b].clip(id);
    if (first == null || last == null) return null;
    final (firstFrom, firstTo) = cutShownSpan(_tracks[a], first);
    final (lastFrom, lastTo) = cutShownSpan(_tracks[b], last);
    final (from, to) = (min(firstFrom, lastFrom), max(firstTo, lastTo));
    bool within((double, double) span) => span.$2 > from && span.$1 < to;
    // Clips that only touch the span at an end are not in it.
    return {
      for (var i = min(a, b); i <= max(a, b); i++)
        for (final clip in _tracks[i].clips)
          if (within(cutShownSpan(_tracks[i], clip)))
            ..._withMates(clip.id.toString()),
    };
  }

  /// The clip a Shift-click range runs from: the last one clicked without
  /// Shift, so further Shift-clicks all run from it.
  String? _rangeAnchor;

  void _selectIn(Rect box, bool additive) {
    final axis = _laneAxis;
    if (_tracks.isEmpty || box.top >= _tops[_tracks.length]) {
      setState(() => _selected = additive ? _selected : {});
      return;
    }
    final first = cutTrackAt(_tracks, max(0.0, box.top), _tops) ?? 0;
    final last = cutTrackAt(_tracks, box.bottom, _tops) ?? _tracks.length - 1;
    final caught = <String>{if (additive) ..._selected};
    for (var i = first; i <= last && i < _tracks.length; i++) {
      final (from, to) = cutOwnWindow(_tracks[i],
          axis.frameAtExact(box.left), axis.frameAtExact(box.right));
      for (final id
          in cutClipsBetween(_tracks[i], from.floor(), to.ceil())) {
        caught.addAll(_withMates(id));
      }
    }
    setState(() => _selected = caught);
  }

  /// What the drag has done so far: the travel in whole frames with the
  /// magnet applied, taken afresh from the raw pixels every time so an edge
  /// caught on a target can still be pulled off it, the tracks crossed, and
  /// what else the engine will move. What the drag snapped to is published
  /// on the way, for the line the lanes draw through it.
  CutDrag _dragOf(_Press held) {
    final clip = held.clip!;
    final id = clip.id.toString();
    final from = clip.startFrame.toInt();
    final to = clip.endFrame.toInt();
    final tool = held.tool;
    final move = held.grab == BarGrab.move && tool != CutTool.slip;
    final track = held.track == null ? null : _tracks[held.track!];
    final (axis, _) = cutAxisAt(track, _laneAxis, held.from.dx);
    final clock = track == null ? null : cutClock(track);
    final next = track == null || tool != CutTool.roll
        ? null
        : held.grab == BarGrab.trimOut
            ? cutClipAfter(track, clip)
            : _clipBefore(track, clip);
    // The clips that travel: the selection for a move; the pressed clip
    // and, while Linked is on, its links for an edge, a slip or a slide; a
    // roll takes the clips either side of the edit point and their links.
    final Set<String> clips;
    if (tool == CutTool.roll) {
      clips = {
        ..._withMates(id),
        if (next != null) ..._withMates(next.id.toString()),
      };
    } else if (move && tool != CutTool.slide && _selected.contains(id)) {
      clips = {for (final each in _selected) ..._withMates(each)};
    } else {
      clips = _withMates(id);
    }
    // The dragged clips' own ends are dropped from the targets: a target
    // standing where a source already is pins the drag where it started.
    final own = <double>{};
    BridgeClip? earliest;
    var slideLeft = -1 << 30;
    var slideRight = 1 << 30;
    for (final id in clips) {
      final at = _trackOfClip[id];
      final c = at == null ? null : _tracks[at].clip(id);
      if (c == null) continue;
      if (earliest == null || c.startExact < earliest.startExact) earliest = c;
      if (tool == CutTool.slide) {
        if (_clipBefore(_tracks[at!], c) case final before?) {
          slideLeft = max(
              slideLeft, (before.startFrame - before.endFrame).toInt() + 1);
        }
        if (cutClipAfter(_tracks[at], c) case final after?) {
          slideRight =
              min(slideRight, (after.endFrame - after.startFrame).toInt() - 1);
        }
      }
      own
        ..add(cutShownAt(_tracks[at!], c.startFrame.toInt()))
        ..add(cutShownAt(_tracks[at], c.endFrame.toInt()));
    }
    final edge = switch (held.fade) {
      final into? =>
        clipFadeEdge(clip, into: into, fps: _ui?.model.heldFps ?? 0),
      null => held.grab == BarGrab.trimOut ? to : from,
    };
    final rawFrames =
        axis.travel(axis.xOf(edge), axis.drag(held.at.dx - held.from.dx));
    final open = _snapTargets.where((t) => !own.contains(t.frame));
    final landings = {
      if (clock != null)
        for (final t in open)
          SnapTarget(clock.ownAt(t.frame), t.kind,
              minPerFrame: t.minPerFrame): t,
    };
    final targets = clock == null ? open : landings.keys;
    SnapTarget? shown(SnapTarget? caught) => landings[caught] ?? caught;
    // A fade handle moves the ramp's inner end, held inside the clip, and
    // no box at all.
    if (held.fade case final into?) {
      final fps = _ui?.model.heldFps ?? 0;
      final now = cutFadeFrames(clip, fps, into: into);
      final snapped = snappedDelta(
        rawFrames: rawFrames,
        perFrame: axis.perFrame,
        sources: [(into ? from + now : to - now).toDouble()],
        targets: targets,
        magnet: _magnet,
      );
      final length = cutFadeFrames(clip, fps, into: into, shift: snapped.delta);
      final shift = into ? length - now : now - length;
      _caught.value = shift == snapped.delta ? shown(snapped.caught) : null;
      return (
        tool: tool,
        clips: clips,
        grab: held.grab,
        shift: shift,
        track: held.track,
        trackShift: 0,
        editPoint: null,
        rippleFrom: null,
        others: const {},
        fade: into,
        sub: 0,
        copy: false,
        overlap: false,
      );
    }
    // A slip moves frames inside the box, so nothing on the axis is a place
    // for it to land.
    final snapped = snappedDelta(
      rawFrames: rawFrames,
      perFrame: axis.perFrame,
      sources: switch (held.grab) {
        BarGrab.move => [from.toDouble(), to.toDouble()],
        BarGrab.trimIn => [from.toDouble()],
        BarGrab.trimOut => [to.toDouble()],
      },
      targets: targets,
      magnet: _magnet && tool != CutTool.slip,
    );
    // A stretch isn't held to the media, only to a frame of length.
    var shift = !held.stretch
        ? cutClampShift(
            clip: clip,
            grab: held.grab,
            tool: tool,
            shift: snapped.delta,
            next: next)
        : held.grab == BarGrab.trimIn
            ? min(snapped.delta, to - from - 1)
            : max(snapped.delta, -(to - from - 1));
    final headMoves = held.grab == BarGrab.move
        ? tool != CutTool.slip
        : held.grab == BarGrab.trimIn &&
            (held.stretch || tool == CutTool.select);
    if (headMoves && earliest != null) {
      final trims = held.grab == BarGrab.trimIn;
      final part = trims ? clip.startExact - clip.startFrame.toInt() : 0.0;
      final least = (part - earliest.startExact - 1e-6).ceil();
      shift = max(shift, trims ? min(least, 0) : least);
    }
    shift = min(max(shift, slideLeft), slideRight);
    // A move of sound alone, with Select. Frames off, it goes where the
    // pointer is, to the part of a frame, unless it has caught on something.
    // Frames on, a clip that sat between two frames lands on one.
    var whole = shift;
    var sub = 0.0;
    final plainMove = move && tool == CutTool.select;
    if (plainMove && track != null && track.sound && _soundAlone(clips)) {
      if (!_quantise && snapped.caught == null) {
        whole = rawFrames.floor();
        sub = rawFrames - whole;
      } else if (_quantise) {
        sub = -(clip.startExact - clip.startFrame.toInt());
      }
      if (earliest != null && earliest.startExact + whole + sub < -1e-6) {
        if (_quantise) {
          whole += 1;
        } else {
          whole = -earliest.startFrame.toInt();
          sub = -(earliest.startExact - earliest.startFrame.toInt());
        }
      }
    }
    // A target the clamp pulled the drag off is no longer where it landed.
    _caught.value = whole == snapped.delta ? shown(snapped.caught) : null;
    final moveRipple = plainMove && _autoRipple && !_duplicating
        ? earliest?.startFrame.toInt()
        : null;
    var trackShift = 0;
    if (move && tool != CutTool.slide && held.track != null) {
      final over = cutTrackAt(_tracks, held.at.dy, _tops);
      // A layer's own sound row takes no clips, so over it they stay on
      // their own track, as they do below the last row.
      trackShift =
          over == null || !_tracks[over].takesClips ? 0 : over - held.track!;
    }
    // A slide's neighbours trim and extend to stay against each sliding
    // clip: the one ending where it starts by its end, the one starting
    // where it ends by its start.
    final others = <String, (int, int)>{};
    if (tool == CutTool.slide) {
      for (final each in clips) {
        final at = _trackOfClip[each];
        final c = at == null ? null : _tracks[at].clip(each);
        if (c == null) continue;
        if (_clipBefore(_tracks[at!], c) case final before?) {
          others[before.id.toString()] = (0, shift);
        }
        if (cutClipAfter(_tracks[at], c) case final after?) {
          others[after.id.toString()] = (shift, 0);
        }
      }
    }
    return (
      tool: tool,
      clips: clips,
      grab: held.grab,
      shift: whole,
      track: held.track,
      trackShift: trackShift,
      editPoint: tool != CutTool.roll
          ? null
          : held.grab == BarGrab.trimOut
              ? to
              : from,
      rippleFrom: tool == CutTool.ripple && held.grab != BarGrab.move
          ? to
          : moveRipple,
      others: others.isEmpty ? const {} : others,
      fade: null,
      sub: sub,
      copy: _duplicating,
      overlap: _autoCrossfade,
    );
  }

  /// Whether two drags draw the same, so a pointer move that changes no
  /// frame repaints no lane.
  static bool _sameDrag(CutDrag a, CutDrag b) =>
      a.tool == b.tool &&
      a.grab == b.grab &&
      a.shift == b.shift &&
      a.sub == b.sub &&
      a.track == b.track &&
      a.trackShift == b.trackShift &&
      a.editPoint == b.editPoint &&
      a.rippleFrom == b.rippleFrom &&
      a.fade == b.fade &&
      setEquals(a.clips, b.clips) &&
      mapEquals(a.others, b.others);

  bool _soundAlone(Set<String> clips) {
    for (final id in clips) {
      final at = _trackOfClip[id];
      if (at == null || !_tracks[at].sound) return false;
    }
    return true;
  }

  BridgeClip? _clipBefore(CutTrack track, BridgeClip clip) {
    final start = clip.startFrame.toInt();
    final (lo, hi) = track.window(start, start);
    for (var i = lo; i < hi; i++) {
      if (track.clips[i].endFrame.toInt() == start) return track.clips[i];
    }
    return null;
  }

  /// A gesture let go: written through the one Cut call the tool means, so
  /// the links hold and the whole of it is one undo step. The engine decides
  /// what it will take, and says why when it will not.
  void _commit(CutDrag drag, {bool stretch = false}) {
    final write = _cutWrite(drag, stretch: stretch);
    final result = write == null ? null : _cut(write);
    _staged.cancel();
    if (result != null) _afterCut(result);
  }

  void _stageDrag(_Press held) => _staged.tick(
      Provider.of<LumitState>(context, listen: false).project,
      () => _cutWrite(_dragOf(held), stretch: held.stretch)?.call());

  final StagedEdit _staged = StagedEdit();

  BridgeCutResult Function()? _cutWrite(CutDrag drag, {bool stretch = false}) {
    final comp = _ui?.selectedComp;
    if (comp == null) return null;
    if (drag.shift == 0 && drag.trackShift == 0 && drag.sub == 0) return null;
    final pressed = _pressedClip(drag);
    if (pressed == null) return null;
    // A fade handle let go: the fade at that end is the length the handle
    // was dragged to, and none at all back at the corner.
    if (drag.fade case final into?) {
      final ui = _ui!;
      final fps = ui.model.fps;
      final frames = cutFadeFrames(pressed, fps, into: into, shift: drag.shift);
      if (frames == cutFadeFrames(pressed, fps, into: into)) return null;
      return () => _named(
          'Transition',
          () => comp.cutTransition(
                clip: pressed.id,
                endEdge: !into,
                frames: frames,
                linked: _linked,
              ));
    }
    final linked = _linked;
    // Shift on an edge: the clip plays faster or slower to fill its new
    // length.
    if (stretch && drag.grab != BarGrab.move) {
      final into = drag.grab == BarGrab.trimIn;
      return () => comp.cutStretch(
            clip: pressed.id,
            startFrame: pressed.startFrame + (into ? drag.shift : 0),
            endFrame: pressed.endFrame + (into ? 0 : drag.shift),
            ripple: drag.tool == CutTool.ripple,
            linked: linked,
          );
    }
    return () => switch ((drag.tool, drag.grab)) {
          (CutTool.roll, _) => comp.cutRoll(
              clip: pressed.id,
              endEdge: drag.grab == BarGrab.trimOut,
              toFrame: drag.editPoint! + drag.shift,
              linked: linked,
            ),
          (CutTool.slip, _) =>
            comp.cutSlip(clip: pressed.id, byFrames: drag.shift, linked: linked),
          (CutTool.slide, _) => comp.cutSlide(
              clip: pressed.id, byFrames: drag.shift, linked: linked),
          (_, BarGrab.trimIn) => comp.cutTrim(
              clip: pressed.id,
              startFrame: pressed.startFrame + drag.shift,
              endFrame: pressed.endFrame,
              ripple: drag.tool == CutTool.ripple,
              linked: linked,
              overlap: _autoCrossfade,
              transition: _settings.cutDefaultTransition,
            ),
          (_, BarGrab.trimOut) => comp.cutTrim(
              clip: pressed.id,
              startFrame: pressed.startFrame,
              endFrame: pressed.endFrame + drag.shift,
              ripple: drag.tool == CutTool.ripple,
              linked: linked,
              overlap: _autoCrossfade,
              transition: _settings.cutDefaultTransition,
            ),
          (_, BarGrab.move) =>
            (_duplicating ? comp.cutDuplicate : comp.cutMove)(
              clips: [
                for (final id in drag.clips)
                  if (_trackOfClip[id] case final at?)
                    if (_tracks[at].clip(id) case final c?) c.id,
              ],
              grabbed: pressed.id,
              byFrames: drag.shift,
              target: _moveTarget(pressed, drag.trackShift),
              linked: linked,
              how: _how(sub: drag.sub, copy: _duplicating),
            ),
        };
  }

  /// The clip the press began on, which [_press] no longer holds once the
  /// pointer is up: what a move of several is grabbed by, and what an edge
  /// gesture acts on.
  BridgeClip? _pressedClip(CutDrag drag) {
    final id = _lastPressed;
    if (id == null || !drag.clips.contains(id)) return null;
    final at = _trackOfClip[id];
    return at == null ? null : _tracks[at].clip(id);
  }

  String? _lastPressed;

  /// The layer a moved clip was dropped on, or null to stay on its own.
  LayerReference? _moveTarget(BridgeClip grabbed, int trackShift) {
    if (trackShift == 0) return null;
    final at = _trackOfClip[grabbed.id.toString()];
    if (at == null) return null;
    final target = at + trackShift;
    if (target < 0 || target >= _tracks.length) return null;
    return _tracks[target].entry.layer;
  }

  /// The razor, aimed at the track that was clicked, or with Shift at every
  /// unlocked track, which an empty list means to the engine.
  void _razorCut(BridgeLayerEntry clicked, int frame) {
    final comp = _ui?.selectedComp;
    if (comp == null) return;
    final all = HardwareKeyboard.instance.isShiftPressed;
    var result = BridgeCutResult.nothing;
    // Named here, or a footage layer's step takes its first op's name.
    asOneUndoStep(Provider.of<LumitState>(context, listen: false).project, () {
      result = _cut(() => comp.cutRazor(
            layers: all ? const [] : [clicked.layer],
            atFrame: frame,
            linked: _linked,
          ));
    }, name: all ? 'Split all tracks' : 'Split');
    _afterCut(result);
  }

  /// The Cut ruler's own rows under its marker and work area: the work area
  /// lifted or extracted, as `;` and `'` do, and every track split at the
  /// playhead.
  List<Widget> _rulerRows(
      LumitUiState ui, CompositionReference comp, VoidCallback close) {
    final set = !(_workArea?.whole ?? true);
    final at = ui.playheadFrame.value;
    final splits = _tracks.any((track) {
      final own = cutClock(track)?.ownAt(at.toDouble()) ?? at;
      return track.clips.any(
          (c) => c.startFrame.toInt() < own && own < c.endFrame.toInt());
    });
    return [
      _row((_) => close(), 'ctl-ruler-lift', l10n.cutLiftWorkArea,
          () => _removeWorkArea(ui, comp, ripple: false),
          action: 'cut.lift', enabled: set),
      _row((_) => close(), 'ctl-ruler-extract', l10n.cutExtractWorkArea,
          () => _removeWorkArea(ui, comp, ripple: true),
          action: 'cut.extract', enabled: set),
      const MenuDivider(),
      _row((_) => close(), 'ctl-ruler-split-all', l10n.cutSplitAllTracks,
          () => _addEdit(ui, comp, all: true),
          action: 'cut.add.edit.all', enabled: splits),
    ];
  }

  /// A right click on the ground under the last track: a new empty one, and
  /// what the room between clips offers that a ground can mean too. [frame]
  /// is the time under the pointer, where there is one.
  void _insertMenu(LumitUiState ui, Offset global, {int? frame}) {
    final comp = ui.selectedComp;
    if (comp == null) return;
    showMenuAt<void>(
      context: context,
      position: global,
      width: 230,
      // The gap's order, less what needs a track.
      rows: (close) => [
        _row(close, 'ctl-ground-paste', l10n.menuPaste,
            () => _pasteAt(ui, comp, frame ?? ui.playheadFrame.value),
            action: 'edit.paste', enabled: _clipsHeld),
        const MenuDivider(),
        ...cutInsertRows(context, ui, comp,
            close: () => close(null),
            frame: frame ?? ui.playheadFrame.value,
            row: newLayerRow(ui, comp),
            onDone: _afterWrite),
        for (final (action, label) in [
          ('layer.new.audio', l10n.insertAudioLayer),
          ('layer.new.bus', l10n.insertBus),
          ('layer.new.sequence', l10n.insertVideoLayer),
          ('layer.new.adjustment', l10n.insertAdjustmentLayer),
        ])
          _row(close, 'insert-$action', label, () {
            insertEmptyLayer(ui, comp, action);
            _afterWrite();
          }, action: action),
        const MenuDivider(),
        _row(close, 'ctl-ground-select-all', l10n.menuSelectAll, _selectEvery,
            action: 'edit.select.all'),
        if (frame != null) ...[
          const MenuDivider(),
          ..._timeRows(close, comp, frame),
        ],
      ],
    );
  }

  List<Widget> _timeRows(void Function(void) close, CompositionReference comp,
      int frame) {
    void workEdge(bool isStart) {
      // A comp with no frames has no valid span: it keeps the one it has.
      try {
        comp.setWorkArea(
            span: workAreaWith(
          comp: comp,
          current: comp.getWorkArea(),
          wanted: isStart ? frame : frame + 1,
          isStart: isStart,
        ));
      } catch (_) {}
      _afterWrite();
    }

    return [
      _row(close, 'ctl-menu-marker', l10n.menuAddMarkerHere, () {
        addMarkerFrb(comp, frame: frame);
        _afterWrite();
      }, action: 'marker.add'),
      _row(close, 'ctl-menu-work-in', l10n.workAreaStart, () => workEdge(true)),
      _row(close, 'ctl-menu-work-out', l10n.workAreaEnd,
          () => workEdge(false)),
      if (!(_workArea?.whole ?? true))
        _row(close, 'ctl-menu-work-clear', l10n.workAreaClear, () {
          comp.setWorkArea(span: null);
          _afterWrite();
        }),
    ];
  }

  bool _canLand(int from, int to) =>
      to >= 0 &&
      to < _tracks.length &&
      _tracks[to].kind != CutTrackKind.layerSound &&
      (_anyOrder || cutSameSide(_tracks[from], _tracks[to]));

  Future<void> _headMenu(LumitTheme t, CutTrack track, Offset global) {
    final info = track.entry.info;
    final layer = track.entry.layer;
    final s = info.switches;
    final at = _tracks.indexOf(track);
    // A layer's own sound row is the layer, so the layer's own commands are
    // kept to its picture row.
    final own = track.kind != CutTrackKind.layerSound;
    final tall = _heightsHere?.containsKey(track.id) ?? false;
    Iterable<Widget> envelopes(void Function(void) close) => [
          for (final (kind, label, action) in [
            (BandKind.volume, l10n.cutVolumeEnvelope, 'cut.envelope.volume'),
            (BandKind.pan, l10n.cutPanEnvelope, 'cut.envelope.pan'),
          ])
            _row(close, 'ctl-head-${kind.name}', label,
                () => _toggleEnvelope(kind, on: [track]),
                action: action, ticked: _bandShown(track, kind)),
        ];

    // A sound track is the same layer the Audio timeline and the Mixer show,
    // so it wears their menu, with the track rows the Audio timeline's head
    // has too.
    final ui = _ui;
    final comp = _tracksComp;
    if ((track.sound || track.bus) && ui != null && comp != null) {
      return showMenuAt<void>(
        context: context,
        position: global,
        width: 230,
        rows: (close) => audioLayerRows(
          theme: t,
          comp: comp,
          app: Provider.of<LumitState>(context, listen: false),
          entry: track.entry,
          targets: audioMenuTargets(
              track.entry,
              [
                for (final other in _tracks)
                  if (other.sound || other.bus) other.entry
              ],
              ui.selectedLayerIds),
          buses: [
            for (final l in ui.model.layers)
              if (l.info.kind == BridgeLayerKind.bus) l,
          ],
          frame: ui.playheadFrame.value,
          normaliseTargetDb: ui.workspace.normaliseTargetDb,
          closeParent: () => close(null),
          onRename: () => _startRename(track),
          onChanged: () {
            Provider.of<LumitState>(context, listen: false)
                .notifyDocumentChanged();
            _afterSound();
          },
          duplicateAction: null,
          extra: [
            ...soundHeadRows(
              close: () => close(null),
              envelopeShown: (kind) => _bandShown(track, kind),
              toggleEnvelope: (kind) => _toggleEnvelope(kind, on: [track]),
              select: track.clips.isEmpty ? null : () => _selectTrack(track),
              moveUp:
                  _canLand(at, at - 1) ? () => _moveTrack(at, at - 1) : null,
              moveDown:
                  _canLand(at, at + 1) ? () => _moveTrack(at, at + 1) : null,
              minimise: _minimiseTracks,
              resetHeight: tall ? () => _resetTrack(track) : null,
            ),
            ..._syncAngleRows(close, ui, comp, track),
          ],
        ),
      );
    }

    void flip(BridgeLayerSwitch which, bool on) {
      try {
        _tracksComp?.setSwitchOnLayers(
          clicked: layer.internallayerId,
          layers: [layer.internallayerId],
          switch_: which,
          on_: on,
        );
      } catch (_) {
        // A locked layer refuses, and quietly.
      }
      _afterWrite();
    }

    void convert(void Function() to) {
      try {
        to();
      } catch (_) {
        // A locked layer refuses, and quietly.
      }
      _afterCut(BridgeCutResult.done);
    }

    final isFootage = info.kind == BridgeLayerKind.footage;
    final isSequence = info.kind == BridgeLayerKind.sequence;
    final frame = ui?.playheadFrame.value ?? 0;
    final opacity = info.transform.opacity;
    final level = opacity is BridgeScalar_Static
        ? opacity.field0
        : comp == null
            ? 100.0
            : sampledScalar(opacity, timeOfFrame(comp, frame));
    return showMenuAt<void>(
      context: context,
      position: global,
      width: 230,
      rows: (close) => [
        if (own) ...[
          _row(close, 'ctl-head-rename', l10n.rename,
              () => _startRename(track),
              action: 'layer.rename', ticked: false),
          if (isFootage)
            _row(close, 'ctl-head-to-sequence', l10n.menuConvertToSequenceLayer,
                () => convert(layer.convertToSequenced),
                ticked: false),
          if (isSequence)
            _row(close, 'ctl-head-to-footage', l10n.menuConvertToFootageLayer,
                () => convert(layer.convertFromSequenced),
                ticked: false),
          if (ui != null && comp != null)
            ..._syncAngleRows(close, ui, comp, track),
          const MenuDivider(),
        ],
        if (track.kind == CutTrackKind.picture || track.below)
          _row(close, 'ctl-head-mute', l10n.audioMute,
              () => flip(BridgeLayerSwitch.audible, !s.audible),
              ticked: !s.audible),
        if (track.kind == CutTrackKind.picture)
          _row(close, 'ctl-head-solo', l10n.switchSolo,
              () => flip(BridgeLayerSwitch.solo, !s.solo),
              ticked: s.solo),
        if (!track.below)
          _row(close, 'ctl-head-visible', l10n.switchVisible,
              () => flip(BridgeLayerSwitch.visible, !s.visible),
              ticked: s.visible),
        _row(close, 'ctl-head-lock', l10n.switchLock,
            () => flip(BridgeLayerSwitch.locked, !s.locked),
            action: 'layer.lock.toggle', ticked: s.locked),
        const MenuDivider(),
        if (track.below) ...envelopes(close),
        if (own && comp != null)
          _row(close, 'ctl-head-reset-level', l10n.cutResetLevel, () {
            try {
              layer.setTransform(
                  prop: BridgeTransformProp.opacity,
                  value: opacity is BridgeScalar_Expression
                      ? const BridgeScalar.static_(100)
                      : scalarWithValueAt(opacity, 100, comp, frame));
            } catch (_) {
              // A locked layer refuses, and quietly.
            }
            _afterWrite();
          },
              enabled:
                  opacity is BridgeScalar_Expression || level != 100,
              ticked: false),
        const MenuDivider(),
        if (own) ...[
          _row(close, 'ctl-head-select', l10n.cutSelectTrack,
              () => _selectTrack(track),
              enabled: track.clips.isNotEmpty, ticked: false),
          _row(close, 'ctl-head-up', l10n.moveUp, () => _moveTrack(at, at - 1),
              enabled: _canLand(at, at - 1), ticked: false),
          _row(close, 'ctl-head-down', l10n.moveDown,
              () => _moveTrack(at, at + 1),
              enabled: _canLand(at, at + 1), ticked: false),
        ],
        _row(close, 'ctl-head-minimise', l10n.cutMinimiseTracks,
            _minimiseTracks,
            action: 'cut.tracks.minimise', ticked: false),
        if (tall)
          _row(close, 'ctl-head-height', l10n.cutResetHeight,
              () => _resetTrack(track),
              ticked: false),
        if (own) ...[
          const MenuDivider(),
          _row(close, 'ctl-head-duplicate', l10n.menuDuplicate, () {
            try {
              layer.duplicate();
            } catch (_) {}
            _afterCut(BridgeCutResult.done);
          }, ticked: false),
          SubmenuRow(
            key: const ValueKey('ctl-head-label'),
            closeParent: () => close(null),
            submenu: (dismiss) => FloatSurface(
              child: labelChips(t, keyPrefix: 'ctl-head-label',
                  onPick: (label) {
                dismiss();
                try {
                  // The colour it already has makes no undo step.
                  if (layer.getLabel() != label) layer.setLabel(label: label);
                } catch (_) {}
                Provider.of<LumitState>(context, listen: false)
                    .notifyDocumentChanged();
                _afterWrite();
              }),
            ),
            child: MenuLabel(l10n.tipLabelColour, ticked: false),
          ),
          const MenuDivider(),
          _row(close, 'ctl-head-delete', l10n.delete, () {
            try {
              layer.delete();
            } catch (_) {}
            _afterCut(BridgeCutResult.done);
          }, action: 'edit.delete.selection', ticked: false),
        ],
      ],
    );
  }

  String? _renaming;
  TextEditingController? _rename;

  final DoubleTap _nameTaps = DoubleTap();

  void _startRename(CutTrack track) {
    _rename?.dispose();
    setState(() {
      _renaming = track.id;
      _rename = TextEditingController(text: track.entry.info.name);
    });
  }

  void _cancelRename() {
    if (!mounted || _rename == null) return;
    setState(() {
      _rename?.dispose();
      _rename = null;
      _renaming = null;
    });
  }

  void _commitRename(CutTrack track) {
    if (!mounted || _rename == null) return;
    final text = _rename!.text.trim();
    _cancelRename();
    if (text.isEmpty || text == track.entry.info.name) return;
    try {
      track.entry.layer.rename(name: text);
    } catch (_) {
      // A locked layer refuses, and quietly.
    }
    _afterCut(BridgeCutResult.done);
  }

  void _selectEvery() => setState(() => _selected = {
        for (final track in _tracks)
          for (final clip in track.clips) clip.id.toString(),
      });

  Future<void> _menu(LumitUiState ui, CutTrack track, BridgeClip? clip,
      Offset at, Offset global) async {
    final comp = ui.selectedComp;
    if (comp == null) return;
    if (track.kind == CutTrackKind.plain ||
        track.kind == CutTrackKind.layerSound ||
        track.clips.isEmpty) {
      await _headMenu(ThemeScope.of(context).theme, track, global);
      return;
    }
    if (clip == null) {
      await _gapMenu(ui, comp, track, _laneAxis.frameAt(at.dx), global);
      return;
    }
    final (on, x) = cutAxisAt(track, _laneAxis, at.dx);
    if (_fadeUnder(track, clip, on.frameAtExact(x), ui.model.fps)
        case final into?) {
      await _fadeMenu(ui, comp, track, clip, into, global);
      return;
    }
    await openCutClipMenu(
        ui, comp, track, clip, on.frameAtExact(x), global);
  }

  Future<void> _gapMenu(LumitUiState ui, CompositionReference comp,
      CutTrack track, int frame, Offset global) {
    final own = cutClock(track)?.ownAt(frame.toDouble()).floorNear ?? frame;
    final isGap = track.clips.any((clip) => clip.startFrame.toInt() > own);
    return showMenuAt<void>(
      context: context,
      position: global,
      width: 220,
      rows: (close) => [
        _row(close, 'ctl-menu-paste-here', l10n.menuPaste, () {
          _lastTrack = track.id;
          _pasteAt(ui, comp, frame, onto: track.entry.layer);
        }, action: 'edit.paste', enabled: _clipsHeld),
        _row(
            close,
            'ctl-menu-close-gap',
            l10n.cutCloseGap,
            () => _afterCut(_cut(() =>
                comp.cutCloseGap(layer: track.entry.layer, atFrame: own))),
            enabled: isGap),
        const MenuDivider(),
        ...cutInsertRows(context, ui, comp,
            close: () => close(null),
            frame: frame,
            row: ui.model.layers.indexWhere((l) =>
                l.layer.internallayerId == track.entry.layer.internallayerId),
            track: track.entry.info.switches.locked ? null : track.entry.layer,
            soundTrack: track.kind == CutTrackKind.sound,
            onDone: _afterWrite),
        const MenuDivider(),
        _row(close, 'ctl-menu-select-track', l10n.cutSelectTrack,
            () => _selectTrack(track),
            enabled: track.clips.isNotEmpty),
        _row(close, 'ctl-menu-select-all', l10n.menuSelectAll, _selectEvery,
            action: 'edit.select.all'),
        const MenuDivider(),
        ..._timeRows(close, comp, frame),
      ],
    );
  }

  /// Which of [clip]'s fades [frame] is inside, counting an overlap with the
  /// clip either side as the fade it is: true for the fade in, false for
  /// the fade out, null for neither.
  bool? _fadeUnder(CutTrack track, BridgeClip clip, double frame, double fps) {
    final before = clipFadePartner(track.clips, clip, into: true);
    final after = clipFadePartner(track.clips, clip, into: false);
    final inEnd = max(clipFadeEdge(clip, into: true, fps: fps),
        before?.endFrame.toDouble() ?? 0);
    if (frame < inEnd) return true;
    final outStart = min(clipFadeEdge(clip, into: false, fps: fps),
        after?.startFrame.toDouble() ?? double.infinity);
    if (frame > outStart) return false;
    return null;
  }

  /// The five fade curves, for one end of [clip] and the clip it overlaps
  /// there, and the same end of the clips linked to it while Linked is on.
  /// One undo step. Under them, the fade or dissolve taken off.
  Future<void> _fadeMenu(LumitUiState ui, CompositionReference comp,
      CutTrack track, BridgeClip clip, bool into, Offset global) async {
    final current = (into ? clip.fadeIn : clip.fadeOut).shape;
    final partner = clipFadePartner(track.clips, clip, into: into);
    final dissolve = partner != null;
    final kinds = dissolve && track.kind == CutTrackKind.picture;
    final incoming = into ? clip : partner;
    final picked = await showMenuAt<Object>(
      context: context,
      position: global,
      width: 200,
      rows: (close) => [
        if (kinds) ...[
          ..._kindRows((_) => close(null), 'ctl-fade-kind', comp, track, clip,
              !into, 0),
          const MenuDivider(),
        ],
        for (final preset in clipFadeShapes)
          MenuRow(
            key: ValueKey<String>('ctl-fade-shape-${preset.id}'),
            onPressed: () => close(preset.shape),
            child: MenuLabel(clipFadeShapeName(preset.id),
                ticked: current == preset.shape),
          ),
        const MenuDivider(),
        if (kinds && incoming?.transition != null)
          _row((_) => close(null), 'ctl-fade-rows', l10n.effectControls,
              () => _showOverlap(track, incoming),
              ticked: false),
        MenuRow(
          key: const ValueKey('ctl-fade-length'),
          onPressed: () => close('length'),
          child: MenuLabel(l10n.cutFadeLengthMenu, ticked: false),
        ),
        MenuRow(
          key: const ValueKey('ctl-fade-remove'),
          onPressed: () => close('remove'),
          child: MenuLabel(
              kinds
                  ? l10n.cutRemoveTransition
                  : dissolve
                  ? l10n.cutRemoveDissolve
                  : into
                      ? l10n.cutRemoveFadeIn
                      : l10n.cutRemoveFadeOut,
              ticked: false),
        ),
      ],
    );
    if (picked == null || !mounted) return;
    if (picked == 'length') {
      final now = cutFadeFrames(clip, ui.model.fps, into: into);
      final typed = await askNumberFrb(
        context: context,
        title: l10n.cutFadeLengthTitle,
        value: now.toDouble(),
        min: 0,
        decimals: 0,
      );
      if (typed == null || !mounted || typed.round() == now) return;
      _transition(ui, comp, clip, endEdge: !into, frames: typed.round());
      return;
    }
    if (picked is! BridgeClipFadeShape) {
      _transition(ui, comp, clip, endEdge: !into, frames: 0);
      return;
    }
    final shape = picked;
    // Each fade keeps its own length: an overlap takes its length from the
    // clips, and a stored 0 stays 0 when they are pulled apart.
    void write(CutTrack on, BridgeClip c, {required bool rising}) {
      final held = rising ? c.fadeIn : c.fadeOut;
      final fade = BridgeClipFade(seconds: held.seconds, shape: shape);
      try {
        on.entry.layer.setClipFade(
            clip: c.id,
            fadeIn: rising ? fade : null,
            fadeOut: rising ? null : fade);
      } catch (_) {}
    }

    asOneUndoStep(Provider.of<LumitState>(context, listen: false).project, () {
      for (final id in _withMates(clip.id.toString())) {
        final at = _trackOfClip[id];
        final each = at == null ? null : _tracks[at].clip(id);
        if (at == null || each == null) continue;
        final on = _tracks[at];
        final other = clipFadePartner(on.clips, each, into: into);
        // A clip the menu reaches through its links or its group, with no
        // fade or overlap at that end, is left as it is.
        final held = into ? each.fadeIn : each.fadeOut;
        if (each.id != clip.id && held.seconds <= 0 && other == null) continue;
        write(on, each, rising: into);
        if (other != null) write(on, other, rising: !into);
      }
    });
    _afterCut(BridgeCutResult.done);
  }

  Offset? _pointOnLanes(Offset global) {
    final box = _laneContent.currentContext?.findRenderObject();
    return box is RenderBox ? box.globalToLocal(global) : null;
  }

  /// Where [data] held at [global] would land: on the track under the
  /// pointer when it can go there and on a new one below the rest when it
  /// cannot, at the frame under the pointer, its start or its end caught by
  /// what a clip move catches. Null for anything else.
  int _itemFrames(LumitUiState ui, ItemReference item) {
    final still = (5 * ui.model.fps).round();
    return switch (item) {
      ItemReference_Footage(:final field0) =>
        ui.footageFramesHere(field0) ?? still,
      ItemReference_Composition(:final field0) => ui.framesHere(field0),
      ItemReference_Solid() => still,
      _ => 0,
    };
  }

  CutLanding? _landingOf(Object? data, Offset global) {
    final ui = _ui;
    final at = _pointOnLanes(global);
    if (ui == null || at == null) return null;
    final fps = ui.model.fps;
    // A still or a file not yet probed has no length of its own, so it is
    // drawn as long as a still lands.
    final still = (5 * fps).round();
    final (length, label, picture) = switch (data) {
      FootageDragData(:final label) ||
      CompDragData(:final label) ||
      SolidDragData(:final label) =>
        (
          droppedProjectItems(data)!
              .fold<int>(0, (n, item) => n + _itemFrames(ui, item)),
          label,
          data is! FootageDragData,
        ),
      TemplateDragData(:final label, :final seconds) => (
          seconds > 0 ? (seconds * fps).round() : still,
          label,
          true,
        ),
      // Files from outside: where they land, with no length yet.
      _Files() => (0, '', false),
      _ => (-1, '', false),
    };
    if (length < 0 || cutOverBus(_tracks, _tops, at)) return null;
    final index = cutTrackAt(_tracks, at.dy, _tops);
    final kind = index == null ? null : _tracks[index].kind;
    final fits = picture
        ? kind == CutTrackKind.picture
        : kind != null &&
            kind != CutTrackKind.plain &&
            kind != CutTrackKind.layerSound;
    final axis = _laneAxis;
    final snapped = at.dx < (_hLane.hasClients ? _hLane.offset : 0)
        ? (delta: ui.playheadFrame.value, caught: null)
        : snappedDelta(
            rawFrames: axis.frameAtExact(at.dx),
            perFrame: axis.perFrame,
            sources: [0, length.toDouble()],
            targets: _snapTargets,
            magnet: _magnet,
          );
    return (
      track: fits ? index : null,
      frame: max(0, snapped.delta),
      length: length,
      label: label,
      caught: snapped.caught,
    );
  }

  /// A bus track takes no clips, so what is let go on one is refused, and
  /// said so.
  bool _busRefuses(Offset global) {
    if (!cutOverBus(_tracks, _tops, _pointOnLanes(global))) return false;
    cutRefuseOnBus(Provider.of<LumitState>(context, listen: false));
    return true;
  }

  bool _filesOver = false;

  Future<void> _dropFiles(
      CompositionReference comp, List<String> paths, Offset global,
      {int? atFrame}) async {
    final state = Provider.of<LumitState>(context, listen: false);
    final project = state.project;
    if (project == null) return;
    final held = (
      takes: HardwareKeyboard.instance.isAltPressed,
      across: HardwareKeyboard.instance.isShiftPressed,
    );
    UuidValue? idOf(ItemReference item) => switch (item) {
          ItemReference_Footage(:final field0) => field0.internalid,
          ItemReference_Composition(:final field0) => field0.internalid,
          _ => null,
        };
    final known = itemsIn(project.getItems()).map(idOf).toSet();
    final rest = await importLottieFrb(
        context, state, paths.where((path) => !isScriptFile(path)).toList(),
        front: false);
    if (rest.isNotEmpty) await importDroppedPaths(state, rest);
    if (!mounted) return;
    final parts = {
      for (final item in itemsIn(project.getItems()))
        if (item is ItemReference_Composition && !known.contains(idOf(item)))
          '${item.name()} layers',
    };
    final fresh = [
      for (final item in itemsIn(project.getItems(), except: parts))
        if (!known.contains(idOf(item)) && !item.isUsed()) item,
    ];
    if (fresh.isNotEmpty) {
      await _dropItems(comp, fresh, global, atFrame: atFrame, held: held);
    }
  }

  /// Files from outside Lumit can be let go anywhere on the lanes too.
  /// Files from outside Lumit have no length until they are read, so they
  /// are shown as the point they will land at rather than as a clip.
  Widget _filesTarget(CompositionReference comp, Widget child) => DropTarget(
        onDragEntered: (_) => setState(() => _filesOver = true),
        onDragUpdated: (details) {
          final landing = _landingOf(const _Files(), details.globalPosition);
          _landing.value = landing;
          _caught.value = landing?.caught;
        },
        onDragExited: (_) {
          setState(() => _filesOver = false);
          _landing.value = null;
          _caught.value = null;
        },
        onDragDone: (details) {
          final frame =
              _landingOf(const _Files(), details.globalPosition)?.frame;
          setState(() => _filesOver = false);
          _landing.value = null;
          _caught.value = null;
          if (_busRefuses(details.globalPosition)) return;
          _dropFiles(comp, [for (final f in details.files) f.path],
              details.globalPosition,
              atFrame: frame);
        },
        child: child,
      );

  /// Footage let go on the table: the whole of it put down on the track it
  /// landed on at the frame under the pointer, overwriting what is there, or
  /// on a new track when it landed on none. Each item is one Cut call; the
  /// first refusal is said and stops the rest.
  Future<void> _dropFootage(CompositionReference comp,
      List<FootageReference> footage, Offset global,
      {int? atFrame, ({bool takes, bool across})? held}) async {
    final ui = _ui;
    if (ui == null) return;
    final at = _pointOnLanes(global);
    final index = at == null ? null : cutTrackAt(_tracks, at.dy, _tops);
    final track = index == null ? null : _tracks[index];
    final target = track == null ||
            track.kind == CutTrackKind.plain ||
            track.kind == CutTrackKind.layerSound
        ? null
        : track.entry.layer;
    // Alt held over a clip: the footage becomes takes of it, as Vegas's Add
    // as takes, the last one showing.
    final under = _clipAt(global)?.clip;
    if (under != null &&
        (held?.takes ?? HardwareKeyboard.instance.isAltPressed)) {
      var result = BridgeCutResult.nothing;
      asOneUndoStep(Provider.of<LumitState>(context, listen: false).project,
          () {
        for (final f in footage) {
          result = _cut(() => comp.cutAddTake(clip: under.id, footage: f));
          if (result != BridgeCutResult.done) break;
        }
      });
      _afterCut(result);
      return;
    }
    // Shift lays each file on a track of its own, all at one frame, as
    // Vegas's Add across tracks.
    final across = held?.across ?? HardwareKeyboard.instance.isShiftPressed;
    final drops = <FootageDrop>[];
    for (final f in footage) {
      // The item's length is what the Project panel has usually probed
      // already. One it has not is probed here, and one that will not probe
      // has no length to place.
      var facts = ui.itemFacts(f);
      try {
        facts ??= await f.mediaInfo();
      } catch (_) {
        continue;
      }
      if (facts != null) drops.add((f, facts));
    }
    if (!mounted) return;
    final frame = atFrame ??
        (at == null ? ui.playheadFrame.value : _laneAxis.frameAt(at.dx));
    late final CutPlaced done;
    asOneUndoStep(Provider.of<LumitState>(context, listen: false).project,
        () => done = cutPlaceFootage(ui, comp, drops,
            target: target, frame: frame, across: across));
    _afterCut(done.result);
    // A refusal part way leaves the files before it down.
    if (done.placed && done.result != BridgeCutResult.done) {
      _afterCut(BridgeCutResult.done);
    }
  }

  Future<void> _dropItems(
      CompositionReference comp, List<ItemReference> items, Offset global,
      {int? atFrame, ({bool takes, bool across})? held}) async {
    final ui = _ui;
    if (ui == null) return;
    final footage = [
      for (final item in items)
        if (item case ItemReference_Footage(:final field0)) field0,
    ];
    if (!items.any((item) =>
        item is ItemReference_Composition || item is ItemReference_Solid)) {
      return _dropFootage(comp, footage, global, atFrame: atFrame, held: held);
    }
    final facts = <FootageReference, BridgeMediaInfo>{};
    for (final f in footage) {
      try {
        final read = ui.itemFacts(f) ?? await f.mediaInfo();
        if (read != null) facts[f] = read;
      } catch (_) {}
    }
    if (!mounted) return;
    final at = _pointOnLanes(global);
    final index = at == null ? null : cutTrackAt(_tracks, at.dy, _tops);
    final track = index == null ? null : _tracks[index];
    var onto = track?.kind == CutTrackKind.picture ? track!.entry.layer : null;
    var frame = atFrame ??
        (at == null ? ui.playheadFrame.value : _laneAxis.frameAt(at.dx));
    var result = BridgeCutResult.nothing;
    var placed = false;
    asOneUndoStep(Provider.of<LumitState>(context, listen: false).project, () {
      for (final item in items) {
        final CutPlaced done;
        switch (item) {
          case ItemReference_Footage(:final field0):
            final read = facts[field0];
            if (read == null) continue;
            done = cutPlaceFootage(ui, comp, [(field0, read)],
                target: onto, frame: frame);
          case ItemReference_Composition() || ItemReference_Solid():
            final landed = _cut(() => item is ItemReference_Composition
                ? comp.cutPlaceComp(
                    target: onto, comp: item.field0, atFrame: frame)
                : comp.cutPlaceSolid(
                    target: onto,
                    solid: (item as ItemReference_Solid).field0,
                    atFrame: frame));
            final went = landed == BridgeCutResult.done;
            done = (
              result: landed,
              placed: went,
              onto: onto ?? (went ? comp.getLayers().firstOrNull : null),
              frame: frame + _itemFrames(ui, item),
            );
          default:
            continue;
        }
        result = done.result;
        placed |= done.placed;
        if (result != BridgeCutResult.done) break;
        (onto, frame) = (done.onto, done.frame);
      }
    });
    _afterCut(result);
    if (placed && result != BridgeCutResult.done) {
      _afterCut(BridgeCutResult.done);
    }
  }

  Future<void> _dropTemplate(
      CompositionReference comp, String path, Offset global,
      {int? atFrame}) async {
    final ui = _ui;
    if (ui == null) return;
    final at = _pointOnLanes(global);
    final index = at == null ? null : cutTrackAt(_tracks, at.dy, _tops);
    final track = index == null ? null : _tracks[index];
    final target =
        track?.kind == CutTrackKind.picture ? track!.entry.layer : null;
    final frame = atFrame ??
        (at == null ? ui.playheadFrame.value : _laneAxis.frameAt(at.dx));
    await placeTemplateInCut(
        Provider.of<LumitState>(context, listen: false), ui, comp, path,
        target: target, frame: frame);
    if (mounted) _afterWrite();
  }

  Widget _onClock(CutTrack track, TimelineAxis axis,
          Widget Function(TimelineAxis axis) lane) =>
      track.bus
          ? lane(axis)
          : ClockedRows(
              layer: track.entry.layer,
              axis: axis,
              builder: (axis, _) => lane(axis));

  Widget _landingBox(LumitTheme t, TimelineAxis axis, CutLanding landing) {
    final track = landing.track;
    final top = track == null ? _tops.last : _tops[track];
    final height = track == null
        ? _trackHeight
        : _tops[track + 1] - _tops[track];
    if (landing.length == 0) {
      return Positioned(
        key: const ValueKey<String>('ctl-landing'),
        left: axis.xOf(landing.frame.toDouble()) - 1,
        top: top + 1,
        width: 2,
        height: max(2.0, height - 2),
        child: IgnorePointer(child: ColoredBox(color: t.m.drop)),
      );
    }
    final left = axis.xOf(landing.frame.toDouble());
    final (on, x) =
        cutAxisAt(track == null ? null : _tracks[track], axis, left);
    final width = max(2.0, on.xOf(on.frameAtExact(x) + landing.length) - x);
    return Positioned(
      key: const ValueKey<String>('ctl-landing'),
      left: on is ClockedAxis && on.mirrored ? left - width : left,
      top: top + 1,
      width: width,
      height: max(2.0, height - 2),
      child: IgnorePointer(
        child: Container(
          padding: const EdgeInsets.symmetric(horizontal: 6),
          alignment: Alignment.centerLeft,
          decoration: BoxDecoration(
            color: t.m.drop.withValues(alpha: 0.16),
            border: Border.all(color: t.m.drop, width: 1.5),
            borderRadius: BorderRadius.circular(t.m.timeline.barRadius),
          ),
          child: Text(landing.label,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: t.small.copyWith(color: t.textPrimary)),
        ),
      ),
    );
  }

  ({CutTrack track, BridgeClip clip})? _clipAt(Offset global) {
    final at = _pointOnLanes(global);
    final index = at == null ? null : cutTrackAt(_tracks, at.dy, _tops);
    if (at == null || index == null) return null;
    final (on, x) = cutAxisAt(_tracks[index], _laneAxis, at.dx);
    final hit = cutClipGrabAt(_tracks[index], on, x);
    return hit == null ? null : (track: _tracks[index], clip: hit.clip);
  }

  /// An effect or a preset let go on a clip: onto that clip's own stack, and
  /// the clip picked so Effect controls shows what landed.
  Future<void> _dropEffect(EffectDragData data, Offset global) async {
    final hit = _clipAt(global);
    _dropOn.value = null;
    if (hit == null) return;
    await data.landOn(hit.track.entry.layer,
        clip: hit.clip.id, atFrame: _ui?.playheadFrame.value ?? 0);
    if (!mounted) return;
    Provider.of<LumitState>(context, listen: false).notifyDocumentChanged();
    _afterWrite();
    _lastPressed = hit.clip.id.toString();
    setState(() => _selected = {hit.clip.id.toString()});
  }

  @override
  Widget build(BuildContext context) {
    final ui = Provider.of<LumitUiState>(context);
    final comp = ui.selectedComp;
    if (comp == null) {
      return PlaceholderPanel(
        icon: LumitIcon.razor,
        title: l10n.panelCutTimeline,
        hint: l10n.selectACompositionFirst,
      );
    }
    // Everything drawn comes from the read model: zero bridge calls per
    // rebuild.
    return ListenableBuilder(
      listenable: ui.model,
      builder: (context, _) => _body(context, ui, comp),
    );
  }

  Widget _body(
      BuildContext context, LumitUiState ui, CompositionReference comp) {
    final scope = ThemeScope.of(context);
    final t = scope.theme;
    _motion = scope.motion;
    final frames = ui.model.durationFrames;
    final fps = ui.model.fps;
    _bindTools(ui);
    _refreshTracks(ui.model, comp,
        anyOrder: ui.workspace.interface.cutTracksAnyOrder);
    _setNameStyle(t.small.copyWith(fontSize: 10, color: t.textSecondary));
    _trackHeight = t.density.laneRow * 2;
    // In a short panel the picture tracks give way too, so the first sound
    // track stays in sight.
    _squeezed = false;
    var heights = [for (final track in _tracks) _heightOf(track)];
    final firstSound = _tracks.indexWhere((track) => track.below);
    if (firstSound > 0 && _laneHeight > 0) {
      final upTo = heights.take(firstSound + 1).fold(0.0, (a, b) => a + b);
      if (upTo > _laneHeight) {
        _squeezed = true;
        heights = [for (final track in _tracks) _heightOf(track)];
      }
    }
    _tops = cutTrackTops(heights);

    final revision = ui.model.revision;
    if (_workArea == null || revision != _workRevision || comp != _workComp) {
      _workRevision = revision;
      _workComp = comp;
      _workArea = workAreaFrames(comp);
    }
    final work = _workPreview.value ?? _workArea!;
    _snapTargets = snapTargetsOf(
      layers: [for (final track in _tracks) track.entry],
      compMarkers: markersOf(comp),
      keyRows: const [],
      playheadFrame: ui.playheadFrame.value,
      work: work,
      fps: fps,
      grid: beatGridOf(comp),
      frames: ui.model.durationFrames,
    );
    _queueRefresh();

    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        CompTabsFrb(
          state: Provider.of<LumitState>(context, listen: false),
          uiState: ui,
          onExport: () => exportFrb(context),
          title: l10n.panelCutTimeline,
        ),
        _strip(t, ui),
        Expanded(
          child: _filesTarget(comp, DragTarget<Object>(
            onWillAcceptWithDetails: (details) =>
                details.data is FootageDragData ||
                details.data is CompDragData ||
                details.data is SolidDragData ||
                details.data is TemplateDragData ||
                details.data is EffectDragData,
            onMove: (details) {
              if (details.data is! EffectDragData) {
                final landing = _landingOf(details.data, details.offset);
                _landing.value = landing;
                _caught.value = landing?.caught;
                return;
              }
              _dropOn.value = _clipAt(details.offset)?.clip.id.toString();
            },
            onLeave: (_) {
              _dropOn.value = null;
              _landing.value = null;
              _caught.value = null;
            },
            onAcceptWithDetails: (details) async {
              final frame = _landingOf(details.data, details.offset)?.frame;
              _landing.value = null;
              _caught.value = null;
              if (details.data is! EffectDragData &&
                  _busRefuses(details.offset)) {
                return;
              }
              switch (details.data) {
                case FootageDragData() || CompDragData() || SolidDragData():
                  await _dropItems(
                      comp, droppedProjectItems(details.data)!, details.offset,
                      atFrame: frame);
                case TemplateDragData(:final path):
                  await _dropTemplate(comp, path, details.offset,
                      atFrame: frame);
                case final EffectDragData effect:
                  await _dropEffect(effect, details.offset);
              }
            },
            builder: (context, candidate, _) => DropZone(
              // Always there, clear until something is over it:
              // adding one only then rebuilt the lanes from nothing, which
              // lost their scroll and had two scroll views on one controller
              // for a frame.
              // Footage or a comp lands anywhere on the table, so the table
              // is ringed.
              // An effect lands on one clip, and the clip is.
              lit: _filesOver ||
                  candidate.any((data) =>
                      data is FootageDragData ||
                      data is CompDragData ||
                      data is SolidDragData ||
                      data is TemplateDragData),
              child: LayoutBuilder(
                builder: (context, box) {
                  final outlineWidth = min(
                    _settings.cutHeadWidth,
                    // Room for the colour bar and three switches at the least.
                    max(100.0, box.maxWidth - scrollGutterWidth - _laneFloor),
                  );
                  _outlineWidth = outlineWidth;
                  final laneViewport = (box.maxWidth -
                          outlineWidth -
                          scrollGutterWidth -
                          t.m.timeline.trayInset)
                      .clamp(1.0, 1e6);
                  _laneFrames = frames;
                  _zoomMotion.max = _maxZoom;
                  _pullZoomBackToCeiling();
                  _laneViewport = laneViewport;
                  final navigator = TimelineNavigator(
                    trailing: scrollGutterWidth,
                    frames: frames,
                    zoom: _zoomMotion,
                    hScroll: _hLane,
                    playhead: ui.playheadFrame,
                    onWindow: _navigateTo,
                    onWindowEnd: _zoomDragEnd,
                  );
                  return ScrollConfiguration(
                    behavior: ScrollConfiguration.of(context).copyWith(
                        dragDevices: const {PointerDeviceKind.trackpad},
                        // macOS bounces past the ends by default, and the
                        // other half stops there, so the rows come apart.
                        physics: const ClampingScrollPhysics(),
                        scrollbars: false),
                    child: Row(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        _outlineHalf(t, ui, comp,
                            heights: heights, width: outlineWidth),
                        Expanded(
                          // Only this half rebuilds when the zoom moves.
                          child: ListenableBuilder(
                            listenable: _zoomMotion,
                            builder: (context, _) => _laneHalf(
                              t,
                              ui,
                              comp,
                              top: navigator,
                              axis: TimelineAxis(
                                  frames: frames, width: laneViewport * _zoom),
                              heights: heights,
                              work: work,
                              frames: frames,
                              fps: fps,
                            ),
                          ),
                        ),
                      ],
                    ),
                  );
                },
              ),
            ),
          )),
        ),
      ],
    );
  }

  List<_StripRow> _toolRows(LumitUiState ui) {
    final tool = _toolOf(ui);
    _StripRow row(CutTool each, String mark, String label, String action) => (
          key: 'ctl-tool-${each.name}',
          mark: mark,
          label: label,
          action: action,
          on: tool == each,
          press: () => _armTool(ui, each),
        );
    return [
      row(CutTool.select, LumitIcons.select, l10n.cutToolSelect,
          'cut.tool.select'),
      row(CutTool.razor, LumitIcons.razor, l10n.cutToolRazor, 'cut.tool.razor'),
      row(CutTool.ripple, LumitIcons.rippleTrim, l10n.cutToolRipple,
          'cut.tool.ripple'),
      row(CutTool.roll, LumitIcons.roll, l10n.cutToolRoll, 'cut.tool.roll'),
      row(CutTool.slip, LumitIcons.slip, l10n.cutToolSlip, 'cut.tool.slip'),
      row(CutTool.slide, LumitIcons.slide, l10n.cutToolSlide, 'cut.tool.slide'),
    ];
  }

  /// The switches, the ones used most first, since a tight strip folds from
  /// its far end.
  List<_StripRow> _switchRows(LumitUiState ui) => [
        (
          key: 'ctl-snap',
          mark: LumitIcons.snap,
          label: l10n.cutSnap,
          action: 'cut.snap.toggle',
          on: _snap,
          press: () => setState(() => _snap = !_snap),
        ),
        (
          key: 'ctl-linked',
          mark: _linked ? LumitIcons.link : LumitIcons.unlink,
          label: l10n.cutLinked,
          action: 'cut.linked.toggle',
          on: _linked,
          press: () => ui.cutLinked.value = !ui.cutLinked.value,
        ),
        (
          key: 'ctl-ripple',
          mark: LumitIcons.autoRipple,
          label: l10n.cutAutoRipple,
          action: 'cut.ripple.toggle',
          on: _autoRipple,
          press: () => _toggle((s) => s.cutAutoRipple = !s.cutAutoRipple),
        ),
        (
          key: 'ctl-crossfade',
          mark: LumitIcons.crossfade,
          label: l10n.cutAutoCrossfade,
          action: 'cut.crossfade.toggle',
          on: _autoCrossfade,
          press: () =>
              _toggle((s) => s.cutAutoCrossfade = !s.cutAutoCrossfade),
        ),
        (
          key: 'ctl-quantise',
          mark: LumitIcons.quantise,
          label: l10n.cutQuantise,
          action: 'cut.quantise.toggle',
          on: _quantise,
          press: () => _toggle((s) => s.quantiseSound = !s.quantiseSound),
        ),
        (
          key: 'ctl-speed',
          mark: LumitIcons.speed,
          label: l10n.cutSpeedLines,
          action: 'cut.speed.toggle',
          on: _speedLines,
          press: () => _toggle((s) => s.cutSpeedLines = !s.cutSpeedLines),
        ),
      ];

  void _stripMenu(LumitUiState ui, Offset global) {
    List<Widget> rows(List<_StripRow> of, void Function(void) close) => [
          for (final row in of)
            MenuRow(
              key: ValueKey<String>('${row.key}-menu'),
              onPressed: () {
                close(null);
                row.press();
              },
              child: MenuLabel(row.label, action: row.action, ticked: row.on),
            ),
        ];
    showMenuAt<void>(
      context: context,
      position: global,
      width: 210,
      rows: (close) => [
        ...rows(_toolRows(ui), close),
        const MenuDivider(),
        ...rows(_switchRows(ui), close),
      ],
    );
  }

  /// The strip across the top: the clock at the left, the tools beside it, and
  /// the switches at the right. A tight strip folds from the far end into the
  /// overflow mark, the tool in hand and the razor being the last to go.
  Widget _strip(LumitTheme t, LumitUiState ui) {
    final (fpsNum, fpsDen) = ui.model.fpsExact;
    final lastFrame = ui.model.durationFrames - 1;
    final clockFace = t.mono.copyWith(fontSize: 11, color: t.textPrimary);
    final cell = t.density.timelineChromeControl ?? t.density.timelineChromeRow;
    Widget button(_StripRow row, {bool seam = false}) {
      final face = row.on ? t.textPrimary : t.textSecondary;
      final pressable = LumitTooltip(
        message: row.label,
        action: row.action,
        child: SizedBox(
          width: _stripCell,
          height: cell,
          child: HouseButton(
            key: ValueKey<String>(row.key),
            frameless: !row.on,
            active: row.on,
            padding: EdgeInsets.zero,
            onPressed: row.press,
            child: Center(
                child: ToggleGlyph(row.mark, on: row.on, colour: face)),
          ),
        ),
      );
      return Row(mainAxisSize: MainAxisSize.min, children: [
        if (seam) ...[
          const SizedBox(width: _stripSeamGap),
          Container(width: 1, height: iconSize, color: t.hairline),
          const SizedBox(width: _stripSeamGap),
        ],
        pressable,
        const SizedBox(width: _stripCellGap),
      ]);
    }

    final tools = _toolRows(ui);
    final switches = _switchRows(ui);
    FoldItem item(_StripRow row, {bool seam = false, bool keep = false}) =>
        FoldItem(
          child: button(row, seam: seam),
          label: row.label,
          icon: glyph.LumitIcon(row.mark, colour: t.textSecondary),
          onPressed: row.press,
          selected: row.on,
          keep: keep || row.on && tools.contains(row),
        );
    final fullWidth = (tools.length + switches.length) *
            (_stripCell + _stripCellGap) +
        (_stripSeamGap * 2 + 1) * 2;
    return GestureDetector(
      behavior: HitTestBehavior.translucent,
      onSecondaryTapDown: (d) => _stripMenu(ui, d.globalPosition),
      child: Container(
        height: t.density.timelineChromeRow,
        color: t.surface1,
        padding: const EdgeInsets.symmetric(horizontal: 8),
        child: Row(
          children: [
            ValueListenableBuilder<int>(
              valueListenable: ui.playheadFrame,
              builder: (context, frame, _) => timelineChromeControl(
                  t,
                  TimeReadout(
                    key: const ValueKey('ctl-timecode'),
                    frame: frame,
                    format: (f) =>
                        timecodeOfRate(f + ui.model.startFrame, fpsNum, fpsDen),
                    widthChars: timecodeChars(fpsNum, fpsDen),
                    style: clockFace,
                    parse: (text) => switch (
                        framesOfTimecode(text, fpsNum, fpsDen)) {
                      final f? => f - ui.model.startFrame,
                      null => null,
                    },
                    onCommit: ui.scrubTo,
                    minFrame: 0,
                    maxFrame: lastFrame,
                    tooltip: l10n.tipPlayheadTime,
                    well: true,
                  )),
            ),
            const SizedBox(width: outlineGap),
            Expanded(
              child: LayoutBuilder(
                builder: (context, box) => FoldingRow(
                  markKey: const ValueKey('ctl-strip-more'),
                  markWidth: _stripCell,
                  markHeight: cell,
                  items: [
                    item(tools[0], keep: true),
                    item(tools[1], keep: true),
                    item(tools[2], seam: true),
                    for (final tool in tools.skip(3)) item(tool),
                    FoldItem(
                      child: SizedBox(
                          width: max(0.0, box.maxWidth - fullWidth)),
                      label: '',
                      keep: true,
                    ),
                    item(switches[0]),
                    item(switches[1]),
                    item(switches[2], seam: true),
                    for (final each in switches.skip(3)) item(each),
                  ],
                ),
              ),
            ),
          ],
        ),
      ),
    );
  }

  Widget _outlineHalf(
    LumitTheme t,
    LumitUiState ui,
    CompositionReference comp, {
    required List<double> heights,
    required double width,
  }) {
    final divider = _tops[cutPictureCount(_tracks)];
    return SizedBox(
      width: width,
      child: Stack(children: [
        Positioned.fill(child: _outlineColumn(t, ui, comp, heights, divider)),
        // The heads' right edge: dragged, they grow or give the lanes room, as
        // Vegas's track list does. A double-click puts them back.
        Positioned(
          top: 0,
          bottom: 0,
          right: 0,
          width: 5,
          child: HoverMark(
            cursor: SystemMouseCursors.resizeLeftRight,
            builder: (context, lit) => GestureDetector(
              supportedDevices: dragDevices,
              key: const ValueKey('ctl-head-edge'),
              behavior: HitTestBehavior.opaque,
              onHorizontalDragStart: (d) =>
                  _startSizing(width, d.globalPosition.dx),
              onHorizontalDragUpdate: (d) {
                final from = _sizeFrom;
                if (from == null) return;
                setState(() => _settings.cutHeadWidth =
                    (from.size + d.globalPosition.dx - from.at)
                        .clamp(120.0, 480.0));
              },
              onHorizontalDragEnd: (_) {
                _endSizing();
                _ui?.workspace.settingsChanged();
              },
              onHorizontalDragCancel: _endSizing,
              onDoubleTap: () =>
                  _toggle((s) => s.cutHeadWidth = cutTimelineOutlineWidth),
              onSecondaryTapDown: (d) => showMenuAt<void>(
                context: context,
                position: d.globalPosition,
                width: 160,
                rows: (close) {
                  final moved = _settings.cutHeadWidth != cutTimelineOutlineWidth;
                  return [
                    _row(
                        close,
                        'ctl-head-edge-reset',
                        l10n.cutResetWidth,
                        () => _toggle(
                            (s) => s.cutHeadWidth = cutTimelineOutlineWidth),
                        enabled: moved),
                  ];
                },
              ),
              // Lit like the lower edges, so the five pixels read as live.
              child: Align(
                alignment: Alignment.centerRight,
                child: Container(
                    width: 2, color: t.m.drop.withValues(alpha: lit)),
              ),
            ),
          ),
        ),
      ]),
    );
  }

  Widget _outlineColumn(LumitTheme t, LumitUiState ui,
      CompositionReference comp, List<double> heights, double divider) {
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        // Level with the lane side's navigator and ruler, so both halves
        // spend the same height above their first track.
        GestureDetector(
          behavior: HitTestBehavior.opaque,
          onSecondaryTapDown: (d) => _insertMenu(ui, d.globalPosition),
          child: Container(
            height: t.density.navigatorBand + t.density.ruler,
            color: t.surface1,
          ),
        ),
        Expanded(
          child: Stack(
            children: [
              LayoutBuilder(
                builder: (context, box) => SingleChildScrollView(
                  controller: _vOutline,
                  child: ConstrainedBox(
                    constraints: BoxConstraints(minHeight: box.maxHeight),
                    child: Listener(
                      behavior: HitTestBehavior.translucent,
                      onPointerDown: (e) {
                        if (e.buttons != kSecondaryMouseButton ||
                            e.pointer == cutMixMenuPointer) {
                          return;
                        }
                        final y = e.localPosition.dy;
                        if (y >= _tops.last) {
                          _insertMenu(ui, e.position);
                          return;
                        }
                        for (var i = 0; i < _tracks.length; i++) {
                          if (y < _tops[i + 1]) {
                            _headMenu(t, _tracks[i], e.position);
                            return;
                          }
                        }
                      },
                      child: LazyBlocks(
                        key: const ValueKey<String>('ctl-outline-blocks'),
                        controller: _vOutline,
                        heights: heights,
                        viewport: box.maxHeight,
                        builder: (context, i) =>
                            _trackHead(t, ui, comp, _tracks[i], heights[i]),
                      ),
                    ),
                  ),
                ),
              ),
              Positioned.fill(
                child: IgnorePointer(
                  child: AnimatedBuilder(
                    animation: _vOutline,
                    builder: (context, _) {
                      final scrolled = positionOf(_vOutline)?.pixels ?? 0;
                      return Stack(children: [
                        Positioned.fill(
                          child: CustomPaint(
                            painter: _SeamsPainter(
                              tops: _tops,
                              colour: t.m.timeline.seam,
                              scrolled: scrolled,
                            ),
                          ),
                        ),
                        if (!_anyOrder && _tracks.any((track) => track.below))
                          _divider(t, divider - scrolled),
                        ValueListenableBuilder<int?>(
                          valueListenable: _reorderTo,
                          builder: (context, to, _) {
                            final from = _reorderFrom;
                            if (to == null || from == null || to == from) {
                              return const SizedBox.shrink();
                            }
                            final y = to > from ? _tops[to + 1] : _tops[to];
                            return Positioned(
                              left: 0,
                              right: 0,
                              top: y - scrolled - 1,
                              height: 2,
                              child: ColoredBox(color: t.m.drop),
                            );
                          },
                        ),
                      ]);
                    },
                  ),
                ),
              ),
            ],
          ),
        ),
        SizedBox(height: t.density.secondaryRow + t.m.timeline.trayInset),
      ],
    );
  }

  Widget _divider(LumitTheme t, double y) => Positioned(
        left: 0,
        right: 0,
        top: y - 1,
        height: 2,
        child: IgnorePointer(child: ColoredBox(color: t.hairlineStrong)),
      );

  void _reorderStart(CutTrack track) {
    _reorderFrom = _tracks.indexOf(track);
    _reorderTravel = 0;
    _reorderTo.value = _reorderFrom;
    _escape.begin(_reorderDrop);
  }

  void _reorderDrop() {
    _reorderFrom = null;
    _reorderTo.value = null;
  }

  /// The track the one in hand would land on: one on its own side of the
  /// line while there is a line, and never a layer's own sound row.
  void _reorderBy(double dy) {
    final from = _reorderFrom;
    if (from == null) return;
    _reorderTravel += dy;
    final y = (_tops[from] + _tops[from + 1]) / 2 + _reorderTravel;
    final last = _tops.last - 1;
    final over = cutTrackAt(_tracks, y.clamp(0, last < 0 ? 0 : last), _tops);
    if (over == null) return;
    final to = _tracks[over];
    final fits = to.kind != CutTrackKind.layerSound &&
        (_anyOrder || cutSameSide(_tracks[from], to));
    if (fits) _reorderTo.value = over;
  }

  /// Let the header go: the layer takes the place in the stack of the one it
  /// landed on. One undo step, and none where it landed where it started.
  void _reorderEnd() {
    final from = _reorderFrom;
    final to = _reorderTo.value;
    _escape.end();
    _reorderDrop();
    if (from == null || to == null || from == to) return;
    _moveTrack(from, to);
  }

  void _moveTrack(int from, int to) {
    final ui = _ui;
    if (ui == null) return;
    final id = _tracks[to].entry.layer.internallayerId;
    final index =
        ui.model.heldLayers.indexWhere((e) => e.layer.internallayerId == id);
    if (index < 0) return;
    try {
      _tracks[from].entry.layer.reorder(newIndex: index);
    } catch (_) {
      // A locked layer refuses, and quietly.
    }
    _afterWrite();
  }

  static bool _usuallyOn(BridgeLayerSwitch which) =>
      which == BridgeLayerSwitch.visible || which == BridgeLayerSwitch.audible;

  /// One switch cell, written as the other timelines write theirs: one
  /// `setSwitchOnLayers`, and so one undo step.
  Widget _switch(
    LumitTheme t,
    CompositionReference comp,
    CutTrack track,
    String name,
    bool on,
    BridgeLayerSwitch which, {
    required String mark,
    required String offMark,
    required String tip,
    required double height,
  }) =>
      LumitTooltip(
        message: tip,
        child: GestureDetector(
          key: ValueKey<String>('ctl-$name-${track.id}'),
          behavior: HitTestBehavior.opaque,
          onTap: () {
            try {
              comp.setSwitchOnLayers(
                clicked: track.entry.layer.internallayerId,
                layers: [track.entry.layer.internallayerId],
                switch_: which,
                on_: !on,
              );
            } catch (_) {
              // A locked layer refuses, and quietly.
            }
            _afterWrite();
          },
          child: SwitchFace(
            on: on,
            height: height,
            loud: _usuallyOn(which),
            mark: mark,
            offMark: mark == offMark ? null : offMark,
          ),
        ),
      );

  /// A track's head: its name, and the switches its kind can use. A press on
  /// the name picks the layer, so the Effect controls panel follows it.
  Widget _trackHead(LumitTheme t, LumitUiState ui, CompositionReference comp,
      CutTrack track, double height) {
    return SizedBox(
      key: ValueKey<String>('ctl-row-${track.id}'),
      height: height,
      child: Stack(children: [
        Positioned.fill(child: _trackHeadRow(t, ui, comp, track, height)),
        // The lower edge: dragged, the track stands taller or shorter, and a
        // double-click puts it back. It lights while the pointer is on it.
        Positioned(
          left: 0,
          right: 0,
          bottom: 0,
          height: 5,
          child: MouseRegion(
            cursor: SystemMouseCursors.resizeUpDown,
            onEnter: (_) => _edge.value = track.id,
            onExit: (_) {
              if (_edge.value == track.id) _edge.value = null;
            },
            child: GestureDetector(
              supportedDevices: dragDevices,
              key: ValueKey<String>('ctl-height-${track.id}'),
              behavior: HitTestBehavior.opaque,
              onVerticalDragStart: (d) =>
                  _startSizing(_heightOf(track), d.globalPosition.dy),
              onVerticalDragUpdate: (d) =>
                  _resizeTrack(track, d.globalPosition.dy),
              // Written down once, when the edge is let go.
              onVerticalDragEnd: (_) {
                _endSizing();
                _ui?.rememberSession();
              },
              onVerticalDragCancel: _endSizing,
              onDoubleTap: () => _resetTrack(track),
              child: ValueListenableBuilder<String?>(
                valueListenable: _edge,
                builder: (context, over, _) => AnimatedOpacity(
                  opacity: over == track.id ? 1 : 0,
                  duration: (over == track.id
                          ? _motion?.hoverIn
                          : _motion?.hoverOut)
                      ?.duration ??
                      Duration.zero,
                  curve: (over == track.id
                          ? _motion?.hoverIn
                          : _motion?.hoverOut)
                      ?.curve ??
                      Curves.linear,
                  child: Align(
                    alignment: Alignment.bottomCenter,
                    child: Container(height: 2, color: t.m.drop),
                  ),
                ),
              ),
            ),
          ),
        ),
      ]),
    );
  }

  Widget _trackHeadRow(LumitTheme t, LumitUiState ui,
      CompositionReference comp, CutTrack track, double height) {
    final info = track.entry.info;
    final s = info.switches;
    // Vegas's sliders under the name, where the track is tall enough: Vol
    // and Pan on a sound row, stacked or side by side, and Level on a
    // picture one.
    final sound = track.below;
    final room = height - _headTop(t) - 4;
    final inline = sound && room < CutTrackMix.heightFor(true);
    final mix = room >= CutTrackMix.heightFor(sound, inline: inline)
        ? CutTrackMix(
            key: ValueKey<String>('ctl-mix-${track.id}'),
            comp: onClock(comp, track.entry.layer),
            entry: track.entry,
            sound: sound,
            inline: inline,
            onChanged: _afterSound,
            bandShown: (kind) => _bandShown(track, kind),
            onBand: (kind) => _toggleEnvelope(kind, on: [track]),
          )
        : null;
    final top = mix == null ? height : _headTop(t);
    // The name, and the sliders under it, take the track: a press picks it
    // and a drag up or down moves it in the stack. A layer's own sound row
    // moves with its bar and is not dragged itself.
    Widget grip(Widget child) => GestureDetector(
          supportedDevices: dragDevices,
          onVerticalDragStart: track.kind == CutTrackKind.layerSound
              ? null
              : (_) => _reorderStart(track),
          onVerticalDragUpdate: track.kind == CutTrackKind.layerSound
              ? null
              : (d) => _reorderBy(d.delta.dy),
          onVerticalDragEnd: track.kind == CutTrackKind.layerSound
              ? null
              : (_) => _reorderEnd(),
          onVerticalDragCancel: () {
            if (_reorderFrom == null) return;
            _escape.end();
            _reorderDrop();
          },
          child: Listener(
            behavior: HitTestBehavior.opaque,
            // The track itself: its clips are let go, so Effect controls
            // shows the track's own stack.
            onPointerDown: (_) {
              if (_selected.isNotEmpty) setState(() => _selected = {});
              _headPicked = true;
              ui.setSelection([track.entry.layer]);
            },
            child: child,
          ),
        );
    Widget row(bool over) => Row(children: [
          if (track.bus)
            Padding(
              padding: const EdgeInsetsDirectional.only(end: 4),
              child: lumitIcon(iconForKind(BridgeLayerKind.bus),
                  size: iconSize, color: t.textMuted),
            ),
          Expanded(
            child: _renaming == track.id
                ? RowRenameField(
                    key: ValueKey<String>('ctl-rename-${track.id}'),
                    controller: _rename!,
                    onCommit: () => _commitRename(track),
                    onCancel: _cancelRename,
                  )
                : Listener(
                    // Two clicks on the name open it for typing, except on a
                    // layer's own sound row, which is named from its bar.
                    onPointerDown: (e) {
                      if (e.buttons == kPrimaryMouseButton &&
                          track.kind != CutTrackKind.layerSound &&
                          _nameTaps.tap(at: e.position, slop: _clickSlop * 2)) {
                        _startRename(track);
                      }
                    },
                    child: grip(ValueListenableBuilder<List<LayerReference>>(
                      valueListenable: ui.selectedLayers,
                      builder: (context, picked, _) => Text(
                        info.name,
                        key: ValueKey<String>('ctl-name-${track.id}'),
                        textDirection: nameDirection(info.name),
                        textAlign: TextAlign.left,
                        style: picked.any((l) =>
                                l.internallayerId ==
                                track.entry.layer.internallayerId)
                            ? t.bodyPrimary
                            : t.body,
                        overflow: TextOverflow.ellipsis,
                      ),
                    )),
                  ),
          ),
          // A picture track may carry sound, and is muted as a sound track is.
          if (track.kind == CutTrackKind.picture) ...[
            _switch(t, comp, track, 'audible', s.audible,
                BridgeLayerSwitch.audible,
                mark: LumitIcons.audio,
                offMark: LumitIcons.muted,
                height: top,
                tip: s.audible ? l10n.switchAudible : l10n.switchMuted),
            // Solo, as a Vegas video track has, where the head is wide
            // enough to leave the name readable beside four switches.
            if (_outlineWidth >= 150 || s.solo)
              _switch(t, comp, track, 'solo', s.solo, BridgeLayerSwitch.solo,
                  mark: LumitIcons.solo,
                  offMark: LumitIcons.solo,
                  height: top,
                  tip: s.solo ? l10n.switchSoloed : l10n.switchSolo),
          ],
          if (track.below) ...[
            _switch(t, comp, track, 'audible', s.audible,
                BridgeLayerSwitch.audible,
                mark: LumitIcons.audio,
                offMark: LumitIcons.muted,
                height: top,
                tip: s.audible ? l10n.switchAudible : l10n.switchMuted),
            // Not on a layer's own sound row: solo there would solo its
            // picture too.
            if (track.sound || track.bus)
              _switch(t, comp, track, 'solo', s.solo, BridgeLayerSwitch.solo,
                  mark: LumitIcons.solo,
                  offMark: LumitIcons.solo,
                  height: top,
                  tip: s.solo ? l10n.switchSoloed : l10n.switchSolo),
          ] else
            _switch(t, comp, track, 'visible', s.visible,
                BridgeLayerSwitch.visible,
                mark: LumitIcons.visible,
                offMark: LumitIcons.hidden,
                height: top,
                tip: s.visible ? l10n.switchVisible : l10n.switchHidden),
          _switch(t, comp, track, 'locked', s.locked, BridgeLayerSwitch.locked,
              mark: LumitIcons.lock,
              offMark: LumitIcons.unlocked,
              height: top,
              tip: s.locked ? l10n.switchLocked : l10n.switchLock),
        ]);
    return SizedBox(
      height: height,
      child: ValueListenableBuilder<List<LayerReference>>(
        valueListenable: ui.selectedLayers,
        builder: (context, picked, _) => HoverFill(
          selected: picked.any(
              (l) => l.internallayerId == track.entry.layer.internallayerId),
          inset: true,
          builder: (over) => Padding(
          padding: const EdgeInsets.only(right: 4),
          child: Row(children: [
            TrackEdge(
              key: ValueKey<String>('ctl-label-${track.id}'),
              colour: t.labelColour(info.label),
            ),
            const SizedBox(width: outlineGap + 1),
            Expanded(
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  SizedBox(height: top, child: row(over)),
                  if (mix != null)
                    Expanded(
                      child: grip(Align(
                        alignment: Alignment.topCenter,
                        child: Padding(
                            padding: const EdgeInsets.only(right: 2),
                            child: mix),
                      )),
                    ),
                ],
              ),
            ),
          ]),
          ),
        ),
      ),
    );
  }

  double _headTop(LumitTheme t) => t.density.laneRow + 2;

  /// A level or a pan written: the sound is made again, as the Mixer does.
  void _afterSound() {
    try {
      _tracksComp?.audioPrepare();
    } catch (_) {}
    _afterWrite();
  }

  Widget _laneHalf(
    LumitTheme t,
    LumitUiState ui,
    CompositionReference comp, {
    required Widget top,
    required TimelineAxis axis,
    required List<double> heights,
    required ({int start, int end, bool whole}) work,
    required int frames,
    required double fps,
  }) =>
      Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Expanded(
            child: LaneTray(
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  top,
                  Expanded(
                    child: Row(
                      crossAxisAlignment: CrossAxisAlignment.stretch,
                      children: [
                        Expanded(
                          child: Stack(fit: StackFit.passthrough, children: [
                            SingleChildScrollView(
                              scrollDirection: Axis.horizontal,
                              controller: _hLane,
                              child: SizedBox(
                                width: axis.width,
                                child: _laneArea(t, ui, comp,
                                    axis: axis,
                                    heights: heights,
                                    work: work,
                                    frames: frames,
                                    fps: fps),
                              ),
                            ),
                            LaneEdgeFades(
                                scroll: _hLane,
                                extent: axis.width,
                                top: t.density.ruler),
                          ]),
                        ),
                        SizedBox(
                          width: scrollGutterWidth,
                          child: Column(
                            children: [
                              SizedBox(height: t.density.ruler),
                              Expanded(
                                  child: GutterScrollbar(controller: _vLane)),
                            ],
                          ),
                        ),
                      ],
                    ),
                  ),
                ],
              ),
            ),
          ),
          LaneBottomBar(
            zoom: _zoomMotion.target,
            maxZoom: _maxZoom,
            hScroll: _hLane,
            onZoom: _setZoom,
            onZoomLive: (z) => _setZoom(z, fly: false),
            onZoomDragStart: _zoomDragStart,
            onZoomDragEnd: _zoomDragEnd,
          ),
        ],
      );

  /// One picture track's speed lines. A clip shows its line while the Speed
  /// switch is on, and always once it has been retimed, so a ramp is never
  /// hidden.
  Widget _speedLine(LumitUiState ui, CompositionReference comp, CutTrack track,
      {required TimelineAxis axis, required double fps}) {
    final (fpsNum, fpsDen) = ui.model.fpsExact;
    final lines = _speedLines;
    final index = _tracks.indexOf(track);
    final back = axis is ClockedAxis && axis.mirrored;
    return SpeedEnvelope(
      entry: track.entry,
      comp: comp,
      axis: axis,
      hScroll: back ? null : _hLane,
      fps: fps,
      fpsNum: fpsNum,
      fpsDen: fpsDen,
      onClip: true,
      shows: (clip) =>
          lines || clip.retimed || _speedShown.contains(clip.id.toString()),
      // A clip's fx and Pan/Crop buttons keep their clicks; the line is
      // three pixels down the track.
      blocked: (local) {
        final at = Offset(back ? axis.width - local.dx : local.dx,
            local.dy + _tops[index] + 3);
        final hit = cutClipGrabAt(track, axis, local.dx);
        return hit != null && _badgeAt(track, index, hit.clip, at) != null;
      },
      onTapped: _speedTaps.tap,
      onChanged: () => _afterCut(BridgeCutResult.done),
    );
  }

  Widget _laneArea(
    LumitTheme t,
    LumitUiState ui,
    CompositionReference comp, {
    required TimelineAxis axis,
    required List<double> heights,
    required ({int start, int end, bool whole}) work,
    required int frames,
    required double fps,
  }) {
    final razor = _toolOf(ui) == CutTool.razor;
    final m = t.m;
    final look = ClipLook(context, m);
    final soundLook = ClipLook(context, m, strength: 0.7);
    final chip = m.raisedBox(context, const {}, radius: m.rSm);
    final style = WaveformStyle(
      multiwave: _multiwave,
      scale: ui.workspace.interface.waveformScale,
      fromBottom: ui.workspace.interface.waveformsFromBottom,
    );
    final repaint =
        Listenable.merge(
            [_drag, _hover, _overClip, _hLane, _pictures, _dropOn, _gainLive]);
    final divider = _tops[cutPictureCount(_tracks)];
    final blendNames = _blendLabels;
    return RazorOverlay(
      active: razor,
      snapX: (x) => axis.xOf(_razorFrameAt(x)),
      mark: t.textPrimary,
      outline: t.m.sunk,
      child: Stack(
        children: [
          Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              TimelineRuler(
                comp: comp,
                axis: axis,
                fps: fps,
                height: t.density.ruler,
                work: work,
                onSeek: (f) =>
                    ui.scrubTo(f.clamp(0, frames == 0 ? 0 : frames - 1)),
                onWorkArea: (span) {
                  comp.setWorkArea(span: span);
                  _afterWrite();
                },
                onWorkPreview: (span) => _workPreview.value = span,
                onMarkersChanged: _afterWrite,
                groundRows: (close) => _rulerRows(ui, comp, close),
                snapTargets: _snapTargets,
                magnet: _snap,
                cache: TimelineCacheBar(
                    comp: comp, axis: axis, revision: _cacheRevision!),
              ),
              Expanded(
                child: LayoutBuilder(
                  builder: (context, box) {
                    // The tracks were laid for the height the lanes had: a
                    // new one lays them again, as a short panel squeezes.
                    if (box.maxHeight != _laneHeight) {
                      _laneHeight = box.maxHeight;
                      WidgetsBinding.instance.addPostFrameCallback((_) {
                        if (mounted) setState(() {});
                      });
                    }
                    return SingleChildScrollView(
                      controller: _vLane,
                      child: ConstrainedBox(
                        constraints: BoxConstraints(minHeight: box.maxHeight),
                        child: Listener(
                          onPointerSignal: (event) {
                            if (event is! PointerScrollEvent) return;
                            final keymap = ui.keymap;
                            if (!keymap.wheelHeld(BridgeWheelAction.zoomTime) &&
                                !keymap.wheelHeld(
                                    BridgeWheelAction.scrollSideways)) {
                              return;
                            }
                            GestureBinding.instance.pointerSignalResolver
                                .register(event, (resolved) {
                              if (resolved is PointerScrollEvent) {
                                _wheel(resolved, resolved.localPosition.dx,
                                    axis);
                              }
                            });
                          },
                          child: SwipeZoom(
                            onStart: (at) => _anchorZoom(at.dx, axis),
                            onZoom: _swipeZoom,
                            child: Stack(
                            // The box a released drag and a dropped file are
                            // measured in: x along the axis, y down from the
                            // top of the first track.
                            key: _laneContent,
                            children: [
                              WorkAreaGround(
                                key: const ValueKey<String>('ctl-lane-ground'),
                                preview: _workPreview,
                                committed: work,
                                axis: axis,
                                inside: t.m.timeline.ground,
                                outside: t.m.timeline.outside,
                                edge: t.m.line,
                              ),
                              if (_tracks.isEmpty)
                                Positioned.fill(
                                  child: Center(
                                    child: Text(l10n.cutNoTracks,
                                        key: const ValueKey('ctl-empty'),
                                        style: t.small),
                                  ),
                                ),
                              LazyBlocks(
                                key: const ValueKey<String>('ctl-lane-blocks'),
                                controller: _vLane,
                                heights: heights,
                                viewport: box.maxHeight,
                                builder: (context, i) => RepaintBoundary(
                                  child: _onClock(_tracks[i], axis,
                                    (axis) => CustomPaint(
                                    key: ValueKey<String>(
                                        'ctl-lane-${_tracks[i].id}'),
                                    size: Size(axis.width, heights[i]),
                                    painter: CutTrackPainter(
                                      track: _tracks[i],
                                      index: i,
                                      tracks: _tracks,
                                      axis: axis,
                                      fps: fps,
                                      hScroll: _hLane,
                                      selected: _selected,
                                      drag: _drag,
                                      hover: _hover,
                                      overClip: _overClip,
                                      thumbs: _thumbs,
                                      peaks: _peaks,
                                      soundOnPicture: _soundOnPicture,
                                      compGlyph: _compGlyph,
                                      nameOf: _nameOf,
                                      transitionNames: _transitionNames,
                                      handles: _toolOf(ui) == CutTool.select,
                                      dropOn: _dropOn,
                                      gain: _gainLive,
                                      blendNames: blendNames,
                                      colours: (
                                        label: t.labelColour(
                                            _tracks[i].entry.info.label),
                                        labels: t.labels,
                                        edge: m.sunk,
                                        cross: fadeCurveColour(t),
                                        lift: m.ink,
                                        curve: fadeCurveColour(t),
                                        wedge: fadeWedgeColour(t),
                                        centre: m.line,
                                        handle: m.ink,
                                        handleFill: m.sunk,
                                        plate: m.raised,
                                        quiet: t.textDisabled,
                                        drop: t.m.drop,
                                        full: t.error,
                                      ),
                                      look: look,
                                      soundLook: soundLook,
                                      chip: chip,
                                      style: style,
                                      radius: t.m.timeline.barRadius,
                                      repaint: repaint,
                                    ),
                                  )),
                                ),
                              ),
                              Positioned.fill(
                                child: IgnorePointer(
                                  child: CustomPaint(
                                    painter: _SeamsPainter(
                                      tops: _tops,
                                      colour: t.m.timeline.seam,
                                    ),
                                  ),
                                ),
                              ),
                              if (!_anyOrder &&
                                  _tracks.any((track) => track.below))
                                _divider(t, divider),
                              ValueListenableBuilder<Rect?>(
                                valueListenable: _marquee,
                                builder: (context, rect, _) => rect == null
                                    ? const SizedBox.shrink()
                                    : Positioned.fromRect(
                                        rect: rect, child: const MarqueeBox()),
                              ),
                              ValueListenableBuilder<CutLanding?>(
                                valueListenable: _landing,
                                builder: (context, landing, _) =>
                                    landing == null
                                        ? const SizedBox.shrink()
                                        : _landingBox(t, axis, landing),
                              ),
                              ValueListenableBuilder<SnapTarget?>(
                                valueListenable: _caught,
                                builder: (context, caught, _) => caught == null
                                    ? const SizedBox.shrink()
                                    : Positioned(
                                        key: const ValueKey<String>(
                                            'ctl-snap-caught'),
                                        left: axis.xOf(caught.frame) - 0.5,
                                        top: 0,
                                        bottom: 0,
                                        width: 1,
                                        child: IgnorePointer(
                                            child: ColoredBox(
                                                color: t.m.accentLine)),
                                      ),
                              ),
                              ValueListenableBuilder<
                                  ({Offset at, int row, String text})?>(
                                valueListenable: _hint,
                                builder: (context, hint, _) {
                                  if (hint == null) {
                                    return const SizedBox.shrink();
                                  }
                                  final x = hint.at.dx;
                                  final pill = hint.text.length * 5.0 + 8;
                                  // Flipped by the window's right edge, not
                                  // the comp's, so it never goes off screen.
                                  final right = _hLane.hasClients
                                      ? _hLane.offset +
                                          _hLane.position.viewportDimension
                                      : axis.width;
                                  return Positioned(
                                    key: const ValueKey<String>(
                                        'ctl-drag-hint'),
                                    left: x + 8 + pill > right
                                        ? x - 8 - pill
                                        : x + 8,
                                    top: _tops[min(hint.row,
                                            _tops.length - 1)] +
                                        1,
                                    child: HintPill(text: hint.text),
                                  );
                                },
                              ),
                              // The one pointer over the lanes: picks, drags,
                              // trims, sweeps and cuts, through the pure hit
                              // tests. A raw listener, so the scroll views
                              // around it cannot win the drag away. Over a
                              // fade handle the cursor is the Audio
                              // timeline's for the same handle.
                              Positioned.fill(
                                child: ListenableBuilder(
                                  listenable: Listenable.merge(
                                      [_hover, _overGain, _overBadge, _drag]),
                                  builder: (context, child) => MouseRegion(
                                    cursor: _laneCursor(razor),
                                    onHover: (e) =>
                                        _hoverAt(e.localPosition, ui),
                                    onExit: (_) {
                                      _hover.value = null;
                                      _overClip.value = null;
                                    },
                                    child: child,
                                  ),
                                  child: Listener(
                                    key: const ValueKey('ctl-lane-pointer'),
                                    behavior: HitTestBehavior.opaque,
                                    onPointerDown: (e) => _down(e, ui),
                                    onPointerMove: _move,
                                    onPointerUp: (e) => _up(e, ui),
                                    onPointerCancel: (_) => _cancel(),
                                  ),
                                ),
                              ),
                              // Each picture clip's speed, drawn across it and
                              // taken hold of there, as Vegas draws velocity.
                              // Above the lanes' pointer, but only a line or a
                              // point takes a press: the rest falls through.
                              for (var i = 0; i < _tracks.length; i++)
                                if (_tracks[i].kind == CutTrackKind.picture &&
                                    _tracks[i].clips.isNotEmpty &&
                                    _toolOf(ui) == CutTool.select)
                                  Positioned(
                                    key: ValueKey<String>(
                                        'ctl-speed-${_tracks[i].id}'),
                                    left: 0,
                                    width: axis.width,
                                    top: _tops[i] + 3,
                                    height: max(0, heights[i] - 6),
                                    // Its own layer, so a readout or a box
                                    // moving over the lanes repaints none of
                                    // the lines.
                                    child: RepaintBoundary(
                                      child: _onClock(
                                          _tracks[i],
                                          axis,
                                          (axis) => _speedLine(
                                              ui, comp, _tracks[i],
                                              axis: axis, fps: fps)),
                                    ),
                                  ),
                              for (var i = 0; i < _tracks.length; i++)
                                if (_toolOf(ui) == CutTool.select &&
                                    heights[i] > 8)
                                  for (final clip in _tracks[i].clips)
                                    if (clip.gain is BridgeScalar_Keyframed &&
                                        _heard(_tracks[i], clip))
                                      Positioned(
                                        key: ValueKey<String>(
                                            'ctl-gain-${clip.id}'),
                                        left: 0,
                                        width: axis.width,
                                        top: _tops[i] + 2,
                                        height: heights[i] - 4,
                                        child: RepaintBoundary(
                                          child: _onClock(_tracks[i], axis,
                                            (axis) => VolumeBand(
                                            target: BandTarget.clip(
                                                _tracks[i].entry, clip),
                                            axis: axis,
                                            fps: fps,
                                            fpsNum: ui.model.fpsExact.$1,
                                            fpsDen: ui.model.fpsExact.$2,
                                            barShift: 0,
                                            rowHeight: heights[i] - 4,
                                            onChanged: _afterSound,
                                            line: fadeCurveColour(t),
                                          )),
                                        ),
                                      ),
                              // A sound row's volume and pan, as Vegas's track
                              // envelopes: lines across the whole row, over
                              // the clips, taking only presses on themselves.
                              for (var i = 0; i < _tracks.length; i++)
                                if (_tracks[i].below &&
                                    heights[i] > 36 &&
                                    _toolOf(ui) == CutTool.select)
                                  for (final kind in BandKind.values)
                                    if (_bandShown(_tracks[i], kind))
                                      // Under the strip the fade handles and
                                      // gain line are taken in, so both stay
                                      // in reach with an envelope showing.
                                      Positioned(
                                        key: ValueKey<String>(
                                            'ctl-${kind.name}-${_tracks[i].id}'),
                                        left: 0,
                                        width: axis.width,
                                        top: _tops[i] + cutFadeHandleHeight,
                                        height: heights[i] -
                                            cutFadeHandleHeight -
                                            2,
                                        child: RepaintBoundary(
                                          child: _onClock(_tracks[i], axis,
                                            (axis) => VolumeBand(
                                            entry: _tracks[i].entry,
                                            axis: axis,
                                            fps: fps,
                                            fpsNum: ui.model.fpsExact.$1,
                                            fpsDen: ui.model.fpsExact.$2,
                                            barShift: 0,
                                            rowHeight: heights[i] - cutFadeHandleHeight - 2,
                                            onChanged: _afterSound,
                                            kind: kind,
                                            onHide: () => _toggleEnvelope(kind,
                                                on: [_tracks[i]]),
                                          )),
                                        ),
                                      ),
                            ],
                          ),
                          ),
                        ),
                      ),
                    );
                  },
                ),
              ),
            ],
          ),
          MarkerLinesGround(
              comp: comp, axis: axis, hScroll: _hLane, regions: true),
          Positioned.fill(
            top: t.density.ruler,
            child: IgnorePointer(
              child: ValueListenableBuilder<({int start, int end})?>(
                valueListenable: ui.transcriptSpan,
                builder: (context, span, _) => span == null
                    ? const SizedBox.shrink()
                    : Stack(children: [
                        Positioned(
                          key: const ValueKey('ctl-transcript-span'),
                          left: axis.xOf(span.start),
                          width: max(1.0,
                              axis.xOf(span.end) - axis.xOf(span.start)),
                          top: 0,
                          bottom: 0,
                          child: ColoredBox(
                              color: t.m.drop.withValues(alpha: 0.1)),
                        ),
                      ]),
              ),
            ),
          ),
          PlayheadOverlay(playhead: ui.playheadFrame, xOf: axis.xOf),
        ],
      ),
    );
  }
}

/// The hairline under each track, for rows that are not all one height.
/// [scrolled] is how far the rows have gone up under a painter that is pinned
/// to the panel and not riding with them.
class _SeamsPainter extends CustomPainter {
  final List<double> tops;
  final Color colour;
  final double scrolled;

  const _SeamsPainter(
      {required this.tops, required this.colour, this.scrolled = 0});

  @override
  void paint(Canvas canvas, Size size) {
    final paint = Paint()
      ..color = colour
      ..strokeWidth = 1;
    for (var i = 1; i < tops.length; i++) {
      // On the pixel, so a seam is one crisp line at any scroll.
      final y = (tops[i] - scrolled).roundToDouble() - 0.5;
      if (y < 0 || y > size.height) continue;
      canvas.drawLine(Offset(0, y), Offset(size.width, y), paint);
    }
  }

  @override
  bool shouldRepaint(_SeamsPainter old) =>
      old.tops != tops || old.colour != colour || old.scrolled != scrolled;
}

class _Files {
  const _Files();
}
