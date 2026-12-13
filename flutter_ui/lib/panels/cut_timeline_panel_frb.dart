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

import 'dart:async';
import 'dart:math';

import 'package:flutter/foundation.dart' show kIsWeb, mapEquals, setEquals;
import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';
import 'package:flutter/scheduler.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_svg/flutter_svg.dart' show SvgStringLoader, SvgTheme, vg;
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/clip_edits.dart'
    show BridgeTransitionKind;
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/cut/place/graphics.dart';
import 'package:lumit_flutter/src/rust/api/cut.dart';
import 'package:lumit_flutter/src/rust/api/cut/multicam.dart';
import 'package:lumit_flutter/src/rust/api/multicam.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart'
    show BridgeKeyframe, BridgeRational, BridgeScalar, BridgeScalar_Static;
import 'package:lumit_flutter/src/rust/api/footage.dart';
import 'package:lumit_flutter/src/rust/api/keymap.dart';
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/project_item.dart';
import 'package:lumit_flutter/src/rust/api/solid.dart';
import 'package:desktop_drop/desktop_drop.dart';
import '../shell/run_script_frb.dart' show isScriptFile;
import 'project_panel_frb.dart' show importDroppedPaths;
import 'package:lumit_flutter/src/rust/api/streams.dart'
    show BridgeAudioStreams;
import 'package:provider/provider.dart';
import 'package:uuid/uuid.dart' show Uuid, UuidValue;

import '../icons/icons.dart';
import '../icons/lumit_icon.dart' as glyph;
import '../icons/lumit_icons.dart';
import '../l10n/engine_labels.dart';
import '../l10n/strings.dart';
import '../shell/menu_bar_frb.dart'
    show cutSelectionFrb, exportFrb, insertEmptyLayer, newLayerRow;
import 'cut_buses.dart';
import 'cut_insert.dart';
import 'artwork_target.dart';
import 'cut_kinds.dart';
import 'template_place.dart' show placeTemplateInCut;
import 'retime_commands.dart' show askToFreezeClips, canRetime, canRetimeClip,
    enableClipRetime, freezeAtPlayhead, resetSpeed, setLayersSpeed, setRetime,
    writeLayerRetimeCurve, previewRetimeCurve;
import 'clip_curve_clock.dart' show clipCurveClock;
import '../shell/menu_layer_frb.dart' show blendModeNames;
import '../shell/number_dialog_frb.dart' show askNumberFrb;
import '../shell/stretch_dialog_frb.dart';
import '../state/comp_model.dart';
import '../state/comp_time.dart';
import '../state/copies.dart';
import '../state/dock.dart';
import '../state/drag_payloads.dart';
import '../state/keymap.dart';
import '../state/settings.dart';
import '../state/microphone.dart';
import '../state/timecode.dart';
import '../state/timeline_columns.dart';
import '../state/tools.dart';
import '../theme/motion.dart';
import '../theme/theme.dart';
import '../icons/icon_style.dart';
import '../widgets/controls.dart';
import '../widgets/edge_fade.dart';
import '../widgets/drag_escape.dart';
import '../widgets/escape_ladder.dart';
import '../widgets/marquee.dart' show MarqueeBox;
import '../widgets/name_direction.dart';
import '../widgets/smooth_zoom.dart';
import '../widgets/time_readout.dart';
import '../widgets/zoom_anchored_scroll.dart';
import 'audio_routes_frb.dart'
    show
        audioEffectFlyout,
        audioLayerRows,
        audioMenuTargets,
        soundClipRows,
        soundHeadRows;
import 'audio_streams_menu_frb.dart';
import 'microphone_status.dart';
import 'audio_timeline_clips_frb.dart' show audioClipGainY, audioClipHeader, clipGainTopDb;
import 'clip_fade_popover.dart' show fadeShapeLabel, showClipFadePopover;
import 'clip_fades.dart';
import 'cut_timeline_lane.dart';
import 'timeline_panel_frb.dart' show TimelineCutRows, TimelinePanelFrb;
import 'cut_timeline_tracks.dart';
import 'cut_track_panes.dart';
import 'cut_pan_crop.dart' show showCutPanCrop;
import 'cut_track_mix.dart';
import 'audio_master_track.dart';
import 'automation_lane.dart';
import 'audio_meters_feed.dart';
import 'automation_pass_line.dart' show AutomationPassFeed;
import 'mix_waveform.dart';
import 'spectral_lane_frb.dart' show SpectralLane;
import 'sound_mix_row_frb.dart' show MasterWaveformLane, masterWaveformRows;
import 'waveform_frb.dart' show WaveformReads, WaveformRequest, WaveformStyle, waveMixRetry;
import 'source_waveform.dart';
import 'timeline_source_wave.dart';
import 'cut_color_strip.dart';
import 'waveform_reveal.dart';
import 'keyframe_controls_frb.dart' show scalarWithValueAt;
import 'graph_maths.dart'
    show envelopeStretchedOnto, keysOf, rationalSeconds;
import 'layer_fold_frb.dart' show asOneUndoStep, clipFoldPrefix, foldRowPath,
    retimePath, timeOfSubframe, laneKeyFrame;
import 'normalise_commands.dart';
import 'placeholder.dart';
import 'speed_envelope.dart';
import 'timeline_bar_frb.dart'
    show Bar, BarBounds, BarDragPreview, BarGrab, TimelineTrimSnapMark, summaryInk;
import 'timeline_extras_frb.dart';
import 'timeline_lane_bottom_bar_frb.dart';
import 'timeline_metrics_frb.dart';
import 'timeline_navigator.dart';
import 'timeline_outline_frb.dart' show GutterScrollbar;
import 'timeline_outline_row_frb.dart' show RowRenameField;
import 'timeline_disclosure.dart';
import 'timeline_razor.dart' show RazorOverlay, RazorSnap, razorCut, razorTargets;
import 'timeline_snap.dart';
import 'timeline_time_selection.dart';
import 'timeline_toolbar_frb.dart' show Toolbar, timelineChromeControl;
import 'volume_band_frb.dart'
    show BandKind, EnvelopesShown, VolumeBand, VolumeBandState, volumeBandFloorDb;

part 'cut_clip_menu.dart';
part 'cut_microphone.dart';
part 'audio_nle_master.dart';
part 'audio_nle_spectrum.dart';
part 'cut_multicam.dart';

const double cutTimelineOutlineWidth = 180;
const double _propertyOutlineWidth = 360;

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
  bool isolated,
  CutTool tool,
  bool stretch,
});

class CutTimelinePanelFrb extends StatefulWidget {
  const CutTimelinePanelFrb({Key? key, this.audio = false})
      : super(key: key ?? (audio
          ? const ValueKey(Panel.audioTimeline)
          : const ValueKey(Panel.cutTimeline)));
  final bool audio;

  @override
  State<CutTimelinePanelFrb> createState() => _CutTimelinePanelFrbState();
}

class _CutTimelinePanelFrbState extends State<CutTimelinePanelFrb>
    with TickerProviderStateMixin, CutClipMenu<CutTimelinePanelFrb> {
  Panel get _host => widget.audio ? Panel.audioTimeline : Panel.cutTimeline;
  String get _title => widget.audio ? l10n.panelAudioTimeline : l10n.panelNleTimeline;

  late final _master = _AudioNleMaster(this, _ui!);

  MicrophoneRecording get _microphone => _ui!.microphone;
  TimelineCutRows? _propertyRows;
  @override
  TimelineCutRows? get cutRows => _propertyRows;
  TimelineCutRows? get _focusedRows => _propertyRows?.ownsKeys == true ? _propertyRows : null;

  @override
  bool get _linked => !widget.audio && super._linked;

  @override
  LumitUiState? get cutUi => _ui;
  @override
  List<CutTrack> get cutTracks => _tracks;
  @override
  Map<String, int> get cutTrackOf => _trackOfClip;
  @override
  Iterable<String> cutMatesOf(String id) =>
      _mates.contains(id) ? _mates.expand([id]) : const <String>[];
  @override
  Set<String> _withAllMates(Iterable<String> ids) =>
      _linked ? _mates.expand(ids) : ids.toSet();
  @override
  Set<String> get cutPicked => _selected;
  @override
  set cutPicked(Set<String> picked) => setState(() => _selected = picked);
  @override
  bool get cutPicksMany => true;
  @override
  bool cutHeard(CutTrack track, BridgeClip clip) => _heard(track, clip);
  @override
  Map<String, bool>? get cutSpeedShown => _speedShown;
  @override
  LayerReference? cutPasteTarget(LumitUiState ui) => _selectedTrackLayer(ui);

  /// The two halves' vertical scrolls, kept in step: they are one table.
  final _vOutline = ZoomAnchoredScrollController();
  final _vLane = ZoomAnchoredScrollController();
  final _audioOutline = ZoomAnchoredScrollController();
  final _audioLane = ZoomAnchoredScrollController();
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
  ({String layer, String? path, double y, double extent})? _foldAnchor;
  double _pictureFoldLeading = 0;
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


  double get _zoom => _zoomMotion.value;
  double get _maxZoom => max(1.0, _laneFrames / _framesAtFullZoom.toDouble());

  /// The tracks the last model gave, rebuilt once per document revision, and
  /// which track each clip stands on so a selection across tracks resolves
  /// without a walk.
  List<CutTrack> _tracks = const [];
  Set<UuidValue> _focusRows = const {};
  late CutMoveRows _moveRows = CutMoveRows(_tracks);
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
  final _spectralTracks = <String>{};
  final _spectralReads = WaveformReads();
  final Map<String, int> _soundAskedAt = {};

  /// The clips that share a link, by clip id: a picture clip and the clip
  /// carrying its sound, which select and travel together while the strip's
  /// Linked switch is on.
  CutClipLinks _mates = CutClipLinks(const []);

  /// Stream presence belongs to the footage. Splits and duplicate placements
  /// of that footage share the same pending or completed probe.
  Map<UuidValue, bool> _pictured = {};
  (UuidValue, int)? _pictureRevision;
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

  /// The frame at the viewport's left edge survives a resize while fitted.
  ({double zoom, double leftFrame})? _viewBeforeFit;

  /// The picked clips by id. The panel's own: nothing about a picked clip is
  /// in the document. Delete takes them while this panel holds the keys.
  Set<String> _selected = {};

  /// The gesture in flight, the drag the painters read off it, what the
  /// drag has snapped to, the readout beside the pointer, the edges under
  /// the pointer at rest, and the box a marquee is sweeping. The notifiers
  /// repaint the lanes without a rebuild.
  _Press? _press;
  final _layerPreview = ValueNotifier<BarDragPreview?>(null);
  final ValueNotifier<CutDrag?> _drag = ValueNotifier<CutDrag?>(null);
  final ValueNotifier<SnapTarget?> _caught = ValueNotifier<SnapTarget?>(null);
  final ValueNotifier<SnapTarget?> _playheadCaught = ValueNotifier(null);

  /// Where something dragged from the Project panel would land, drawn as a
  /// clip that is not there yet. The drop puts it down exactly there.
  final ValueNotifier<CutLanding?> _landing = ValueNotifier<CutLanding?>(null);
  final ValueNotifier<({Offset at, int row, String text})?> _hint =
      ValueNotifier<({Offset at, int row, String text})?>(null);
  final ValueNotifier<CutHover?> _hover = ValueNotifier<CutHover?>(null);

  final ValueNotifier<String?> _overClip = ValueNotifier<String?>(null);
  final _rowFeedback = <String, ValueNotifier<int>>{};
  Set<String> _feedbackRows = const {};

  /// Redraw both ends of a pointer move, including linked edges on other
  /// tracks. Unrelated rows keep their recorded waveforms and clip pictures.
  void _feedbackChanged() {
    final rows = {
      if (_dropOn.value case final id? when !_trackOfClip.containsKey(id)) id,
      for (final id in [
        _overClip.value, _dropOn.value, _gainLive.value?.clip,
        ...?_hover.value?.clips,
      ])
        if (_trackOfClip[id] case final at?) _tracks[at].id,
    };
    for (final row in {..._feedbackRows, ...rows}) {
      final signal = _rowFeedback[row];
      if (signal != null) signal.value++;
    }
    _feedbackRows = rows;
  }

  final ValueNotifier<({String clip, double db})?> _gainLive =
      ValueNotifier(null);

  final ValueNotifier<bool> _overGain = ValueNotifier(false);

  final ValueNotifier<bool> _overBadge = ValueNotifier(false);

  ({CutTrack track, BridgeClip clip, double travelled, double height})?
      _gainHeld;
  final ValueNotifier<Rect?> _marquee = ValueNotifier<Rect?>(null);
  final DragEscape _escape = DragEscape();

  /// The strip's Snap. Ctrl held suspends it for the length of a gesture.
  bool get _snap => _propertyRows?.magnet ?? true;
  set _snap(bool value) => _propertyRows?.magnet = value;

  late final CutColorStrips _strips = CutColorStrips(
      CutColorStore.of(_ui!), _stripSourceReady, () => _pictures.value++, this);
  late final _timelineWaves = TimelineSourceWaves(_ui!, this);
  SourceWaveViews get _sourceWaves => _timelineWaves.views;

  bool _waveMotion = false;
  final ValueNotifier<int> _pictures = ValueNotifier<int>(0);
  bool _refreshQueued = false;

  final Map<String, TextPainter> _names = {};
  TextStyle? _nameStyle;

  /// The composition glyph in the name colour, for the clips that play a
  /// composition, made once per colour and shared by every painter.
  CutGlyph? _compGlyph;
  CutGlyph? _linkGlyph;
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

  final ValueNotifier<({int start, int end})?> _rangePreview =
      ValueNotifier(null);

  List<SnapTarget> _snapTargets = const [];
  List<SnapTarget> _baseSnapTargets = const [];
  (List<CutTrack>, List<BridgeMarker>, double, ValueNotifier<int>)? _snapInputs;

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
    _audioOutline.addListener(() => _followScroll(_audioOutline, _audioLane));
    _audioLane.addListener(() => _followScroll(_audioLane, _audioOutline));
    _audioLane.addListener(_queueRefresh);
    for (final input in [_overClip, _hover, _gainLive, _dropOn]) {
      input.addListener(_feedbackChanged);
    }
    _ui = Provider.of<LumitUiState>(context, listen: false);
    if (widget.audio) _master.attach();
    _ui!.playing.addListener(_syncWaveMotion);
    _cacheRevision = Listenable.merge([_ui!.frameArrived, _ui!.cacheChanged]);
    _ui!.cutLinked.addListener(_onToolChanged);
    _ui!.workspace.addListener(_onToolChanged);
    _ui!.selectedLayer.addListener(_onLayerPicked);
    _ui!.selectAllRequest.addListener(_onSelectAll);
    _ui!.cutPickRequest.addListener(_onPickRequest);
    _ui!.timelineClipIds.addListener(_followTimelineSelection);
    _lastPressed = _ui!.cutClip.value?.clip.toString();
    _ui!.multicam.divided.addListener(_onAngleCut);
    // The playhead stays on screen while the transport runs, as it does in
    // the Timeline.
    _ui!.playheadFrame.addListener(_onPlayheadChanged);
    _claimKeys();
    HardwareKeyboard.instance.addHandler(_onKey);
  }

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    _waveMotion = waveRevealEnabled(context);
    _syncWaveMotion();
  }

  void _syncWaveMotion() {
    final playing = _ui?.playing.value ?? false;
    _sourceWaves.paused = playing;
    _sourceWaves.animate = _waveMotion && !playing;
    _strips.animate = _waveMotion && !playing;
    _strips.paused = playing;
  }

  @override
  void dispose() {
    HardwareKeyboard.instance.removeHandler(_onKey);
    _escapeRelease?.call();
    _escape.dispose();
    _boundTools?.removeListener(_onToolChanged);
    _ui?.cutLinked.removeListener(_onToolChanged);
    _ui?.workspace.removeListener(_onToolChanged);
    _ui?.selectedLayer.removeListener(_onLayerPicked);
    _ui?.selectAllRequest.removeListener(_onSelectAll);
    _ui?.cutPickRequest.removeListener(_onPickRequest);
    _ui?.timelineClipIds.removeListener(_followTimelineSelection);
    _ui?.multicam.divided.removeListener(_onAngleCut);
    _ui?.playheadFrame.removeListener(_onPlayheadChanged);
    _ui?.playing.removeListener(_syncWaveMotion);
    _releaseKeys();
    _settle.dispose();
    _strips.dispose();
    if (widget.audio) _master.dispose();
    _spectralReads.clear();
    _sourceWaves.dispose();
    _rename?.dispose();
    _edge.dispose();
    _dropOn.dispose();
    _reorderTo.dispose();
    _zoomMotion.dispose();
    _vOutline.dispose();
    _vLane.dispose();
    _audioOutline.dispose();
    _audioLane.dispose();
    _hLane.dispose();
    _drag.dispose();
    _layerPreview.dispose();
    _caught.dispose();
    _playheadCaught.dispose();
    _landing.dispose();
    _hint.dispose();
    _hover.dispose();
    _overClip.dispose();
    _gainLive.dispose();
    _overGain.dispose();
    _overBadge.dispose();
    _marquee.dispose();
    _pictures.dispose();
    for (final signal in _rowFeedback.values) {
      signal.dispose();
    }
    _rangePreview.dispose();
    for (final text in _names.values) {
      text.dispose();
    }
    _compGlyph?.picture.dispose();
    _linkGlyph?.picture.dispose();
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
    if (!mounted || !(_ui?.selectAllRequestIsFor(_host) ?? false)) {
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
    setState(() => _selected = _withAllMates(asked));
  }

  void _followTimelineSelection() {
    final ui = _ui!;
    final visible =
        ui.timelineClipIds.value.where(_trackOfClip.containsKey).toSet();
    if (setEquals(_selected, visible)) return;
    super.setState(() {
      _selected = visible;
      _lastPressed = ui.cutClip.value?.clip.toString();
    });
  }

  /// Every change of the selection goes through a `setState`, so this is
  /// where the one picked clip is told to the rest of the app.
  @override
  void setState(VoidCallback fn) {
    final before = _selected;
    super.setState(fn);
    if (!identical(before, _selected)) _publishPick();
  }

  // A click changes the painted selection and the panels observing cutClip.
  // Leave row layout, the ruler and media scheduling out of the pointer path.
  void _changePick(VoidCallback update) {
    final previous = _selected;
    update();
    if (!identical(previous, _selected)) {
      final rows = <int>{
        for (final id in previous)
          if (!_selected.contains(id))
            if (_trackOfClip[id] case final at?) at,
        for (final id in _selected)
          if (!previous.contains(id))
            if (_trackOfClip[id] case final at?) at,
      };
      for (final row in rows) {
        final signal = _rowFeedback[_tracks[row].id];
        if (signal != null) signal.value++;
      }
    }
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
    if (ui.selectedComp != _tracksComp) return;
    if (pick != null && ui.selectedLayer.value != pick.layer) {
      final ids = _selected;
      ui.setSelection([pick.layer]);
      _selected = ids;
    }
    _publishPicked(ui, first);
    if (!setEquals(ui.timelineClipIds.value, _selected)) {
      ui.timelineClipIds.value = _selected;
    }
    if (ui.cutClip.value?.clip == pick?.clip) return;
    ui.clipGraph.value = null;
    ui.cutClip.value = pick;
    // Effect controls goes with the clip, so an overlap's rows go with it too.
    ui.cutOverlap.value = null;
  }

  /// Every picked picture clip, the pressed one first, for the Retime panel.
  void _publishPicked(LumitUiState ui, String? first) {
    final picked = [
      for (final id in cutPicked)
        if (cutTrackOf[id] case final at? when cutTracks[at].kind == CutTrackKind.picture)
          if (cutTracks[at].clip(id) case final clip?)
            (layer: cutTracks[at].entry.layer, clip: clip.id),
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

  double get _heightScale => _tracks.isEmpty || _trackHeight == 0
      ? 1
      : _tracks.map(_heightOf).reduce(max) / _trackHeight;

  void _zoomTracks(double scale) {
    final heights = _heightsHere;
    if (heights == null || _tracks.isEmpty) return;
    final delta = _trackHeight *
        (scale.clamp(cutTrackMinScale, cutTrackMaxScale) - _heightScale);
    _settle.stop();
    _settling = null;
    setState(() {
      for (final t in _tracks) {
        heights[t.id] = (_heightOf(t) + delta).clamp(
            _trackHeight * cutTrackMinScale, _trackHeight * cutTrackMaxScale);
      }
    });
    _ui!.rememberSession();
    _queueRefresh();
  }

  bool get _heightWheel {
    final kb = HardwareKeyboard.instance;
    return kb.isShiftPressed &&
        !kb.isControlPressed &&
        !kb.isAltPressed &&
        !kb.isMetaPressed;
  }

  Map<String, double>? get _heightsHere {
    final ui = _ui;
    final comp = ui?.selectedComp?.internalid.toString();
    return comp == null ? null : ui!.cutTrackHeights.putIfAbsent(comp, () => {});
  }

  /// The height a track opens at. A plain bar that isn't footage, a title, a
  /// solid, an adjustment or a composition, opens at the least height, so the
  /// compact compositing layers take less room among the picture tracks.
  double _usualOf(CutTrack track) => !track.below &&
          track.kind == CutTrackKind.plain &&
          track.entry.info.kind != BridgeLayerKind.footage
      ? _trackHeight * cutTrackMinScale
      : _trackHeight;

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
      isolated: held.isolated,
      tool: tool,
      stretch: held.stretch,
    );
    if (held.moved) _showDrag(_press!);
  }

  /// Escape with clips picked lets them go, and nothing else.
  bool _escapeClaim() {
    if (_focusedRows case final editor?) {
      if (editor.inGraph) return false;
      editor.leaveProperties();
      return true;
    }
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
    if (lumitModalOpen || ui.activePanel != _host) return false;
    final focused = FocusManager.instance.primaryFocus?.context;
    if (focused != null &&
        (focused.widget is EditableText ||
            focused.findAncestorWidgetOfExactType<EditableText>() != null)) {
      return false;
    }
    if (_focusedRows != null) return false;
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
        action != 'timeline.zoom.in' &&
        action != 'timeline.zoom.out' &&
        !action.startsWith('edit.point.')) {
      return true;
    }
    final comp = ui.selectedComp;
    switch (action) {
      case 'cut.playhead.cursor':
        if (_press != null) return true;
        _scrubKey = event.physicalKey;
        _laneSnap.begin(ui.playheadFrame.value.toDouble());
        _scrubAtCursor(ui);
      case 'cut.region.ripple_cut':
        if (comp != null && ui.activeCutTimeSelection != null) {
          if (widget.audio) {
            _removeTimeSelection(ui, comp, ripple: true);
          } else {
            _rippleCutRegion(ui, comp);
          }
        } else if (ui.keymap.actionFor(BridgeKeyContext.global, event) == 'edit.cut') {
          return cutSelectionFrb(context.read<LumitState>(), ui);
        } else {
          return false;
        }
      case 'cut.paste.ripple':
        if (widget.audio) return false;
        if (comp != null) {
          _pasteAt(ui, comp, ui.playheadFrame.value, onto: cutPasteTarget(ui), ripple: true);
        }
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
        if (widget.audio) return false;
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
            clips: pickedClipIds(), back: action == 'cut.take.prev')));
      case 'cut.paste.attributes':
        if (comp == null || _selected.isEmpty) return true;
        _afterCut(_cut(() => comp.cutPasteAttributes(clips: pickedClipIds())));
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
        if (ui.activeCutTimeSelection == null) {
          _deleteSelected(ripple: true);
        } else {
          _removeTimeSelection(ui, comp, ripple: true);
        }
      case 'cut.lift':
        _removeTimeSelection(ui, comp, ripple: false);
      case 'cut.extract':
        _removeTimeSelection(ui, comp, ripple: true);
      case 'cut.match.frame':
        _matchFrame(ui, comp);
      case 'cut.transition.default':
        _defaultTransition(ui, comp);
      case 'cut.duplicate':
        if (comp != null && cutPicked.isNotEmpty) _duplicatePicked(comp);
      case 'cut.insert.title':
        if (widget.audio) return false;
        if (comp != null) {
          insertCutGraphic(context.read<LumitState>(), ui, comp, ui.playheadFrame.value,
              newLayerRow(ui, comp), BridgeGraphic.title);
          _afterWrite();
        }
      // The zoom keys, as the Timeline answers them: `=` in and `-` out
      // about the playhead, `\` between the whole composition and wherever
      // the view was before. They land at once, as the Timeline's do.
      case 'timeline.zoom.in' || 'timeline.zoom.out':
        _viewBeforeFit = null;
        _setZoom(
            zoomNudged(_zoomMotion.target,
                inward: action == 'timeline.zoom.in', maxZoom: _maxZoom),
            fly: false);
      case 'timeline.zoom.fit':
        final was = _viewBeforeFit;
        if (_zoom > 1 || _zoomMotion.target > 1) {
          final left = _hLane.hasClients ? _hLane.offset : 0.0;
          _viewBeforeFit = (
            zoom: _zoom > 1 ? _zoom : _zoomMotion.target,
            leftFrame: _laneAxis.frameAtExact(left),
          );
          _setZoom(1, fly: false);
        } else if (was != null) {
          _viewBeforeFit = null;
          _zoomAnchorFrame = was.leftFrame;
          _zoomAnchorViewportX = 0;
          _zoomMotion.goTo(was.zoom, motion: MotionSpec.still);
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

  PhysicalKeyboardKey? _scrubKey;
  double? _cursorX;
  final _laneSnap = PlayheadSnap();
  final _razorSnap = RazorSnap();
  final _clipDragSnap = TimelineDragSnap();

  int _latchedFrameAt(double x, int lastFrame, {bool includePlayhead = false}) {
    final axis = _laneAxis;
    final frame = axis.frameAtExact(x);
    final caught = _laneSnap.update(
      frame: frame,
      perFrame: axis.perFrame,
      targets: _snapTargets,
      enabled: _magnet,
      lastFrame: lastFrame,
      includePlayhead: includePlayhead,
    );
    _playheadCaught.value = caught;
    return (caught?.frame ?? frame).round().clamp(0, lastFrame);
  }

  void _endCursorScrub() {
    if (_scrubKey == null) return;
    _scrubKey = null;
    _playheadCaught.value = null;
  }

  void _scrubAtCursor(LumitUiState ui) {
    final x = _cursorX;
    if (_scrubKey == null || x == null ||
        ui.activePanel != _host || lumitModalOpen) {
      return;
    }
    final frame = _latchedFrameAt(x, max(0, ui.model.durationFrames - 1));
    if (frame != ui.playheadFrame.value) ui.scrubTo(frame);
  }

  bool _onKeyUp(KeyUpEvent event, LumitUiState ui) {
    if (event.physicalKey == _scrubKey) {
      _endCursorScrub();
      return true;
    }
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
  final Map<String, bool> _speedShown = {};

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
    if (_selected.isNotEmpty) return _candidateTracks().firstOrNull?.entry.layer;
    for (final track in _tracks) {
      if (track.id == _lastTrack) return track.entry.layer;
    }
    return null;
  }

  String? _lastTrack;

  void _rippleCutRegion(LumitUiState ui, CompositionReference comp) {
    final range = ui.activeCutTimeSelection;
    if (range == null) return;
    if (widget.audio) return;
    final project = context.read<LumitState>().project;
    var result = BridgeCutResult.nothing;
    asOneUndoStep(project, () {
      result = _cut(() =>
          comp.cutRippleRegion(startFrame: range.start, endFrame: range.end));
    }, name: 'Ripple cut region');
    if (result == BridgeCutResult.done) {
      cutClipsCopiedIn = project;
      ui.cutTimeSelection.value = null;
      ui.seekAfterEdit(range.start);
    }
    _afterCut(result);
  }

  /// Lift or extract the selected time on the picked clips' tracks, or on
  /// all unlocked tracks if no clips are picked.
  void _removeTimeSelection(LumitUiState ui, CompositionReference? comp,
      {required bool ripple}) {
    final range = ui.activeCutTimeSelection;
    if (comp == null || range == null) return;
    final tracks = _candidateTracks().where((track) => !track.bus);
    if (widget.audio && tracks.isEmpty) return;
    var result = BridgeCutResult.nothing;
    asOneUndoStep(Provider.of<LumitState>(context, listen: false).project, () {
      result = _cut(() => comp.cutRemoveSpan(
            startFrame: range.start,
            endFrame: range.end,
            layers: _selected.isEmpty && !widget.audio
                ? const []
                : [for (final track in tracks) track.entry.layer],
            ripple: ripple,
          ));
    }, name: ripple ? 'Extract time selection' : 'Lift time selection');
    if (ripple && result == BridgeCutResult.done) ui.seekAfterEdit(range.start);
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
        final clip = _trackOfClip[id] == null
            ? null
            : _tracks[_trackOfClip[id]!].clip(id);
        if (clip == null) continue;
        offer(clip.startFrame.toInt());
        offer(clip.endFrame.toInt());
      }
    } else {
      for (final track in tracks) {
        if (cutClipUnder(track, at) case final under?) {
          offer(under.startFrame.toInt());
          offer(under.endFrame.toInt());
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
    for (final track in tracks) {
      BridgeClip? clip;
      var endEdge = true;
      final (lo, hi) = track.window(point, point);
      for (var i = lo; i < hi; i++) {
        final each = track.clips[i];
        if (each.endFrame.toInt() == point) {
          clip = each;
          endEdge = true;
          break;
        }
        if (each.startFrame.toInt() == point) {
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
    final ids = pickedClipIds();
    if (ids.isEmpty) return;
    final rows = _candidateTracks();
    final row = tracks > 0 ? rows.last : rows.first;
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
    if (ui.pasteClaim != _pasteClaim) _heldPaste = ui.pasteClaim;
    ui.deleteClaim = _deleteClaim;
    ui.copyClaim = _copyClaim;
    ui.cutClaim = _cutClaim;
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
    if (ui.pasteClaim == _pasteClaim) ui.pasteClaim = _heldPaste;
  }

  bool get _keysAreOurs => mounted && _ui?.activePanel == _host;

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
    if (_focusedRows case final editor?) { editor.delete(); return true; }
    final ui = _ui;
    if (!_headPicked && ui != null && ui.activeCutTimeSelection != null) {
      _removeTimeSelection(ui, ui.selectedComp, ripple: _autoRipple);
      return true;
    }
    if (_selected.isEmpty) return !_headPicked;
    return _deleteSelected(ripple: _autoRipple);
  }

  /// Copy: the picked clips, and their links while Linked is on, are held
  /// by the engine for a paste. Says whether it took any.
  bool _copyClaim() {
    if (!_keysAreOurs) return _pass(_heldCopy);
    if (_focusedRows case final editor?) { editor.copy(); return true; }
    final ui = _ui;
    final comp = ui?.selectedComp;
    if (!_keysAreOurs || ui == null || comp == null || _selected.isEmpty) {
      return false;
    }
    return _copyPicked(ui, comp);
  }

  /// Cut: a copy, then the picked clips go and leave their room.
  bool _cutClaim() {
    // Passed on before the copy, so another panel's answer deletes no clips.
    if (!_keysAreOurs) return _pass(_heldCut);
    if (_focusedRows case final editor?) { editor.cut(); return true; }
    if (!_copyClaim()) return false;
    _deleteSelected(ripple: false);
    return true;
  }

  /// Paste: the held clips land at the playhead, on the track in hand when
  /// there is one, and the playhead moves to their end. Nothing held leaves
  /// the chord to the layer clipboard.
  bool _pasteClaim() {
    if (!_keysAreOurs) return _pass(_heldPaste);
    if (_focusedRows case final editor?) { editor.paste(); return true; }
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
    final pictureRevision =
        (comp.internalproject, context.read<LumitState>().itemsRevision);
    // The revision is the document's, so fronting another composition
    // without an edit between keeps it: the composition is part of the key.
    final focus = _ui!.focusedTimelineLayers.value;
    if (revision != null && identical(focus, _focusRows) &&
        revision == _tracksRevision &&
        comp == _tracksComp && _pictureRevision == pictureRevision &&
        anyOrder == _anyOrder) {
      return;
    }
    // The document changed under a gesture, an undo mid-drag say: the
    // gesture is let go, since the rows and clips it holds may be gone. The
    // painters are told now; the readouts after the frame.
    if (_tracksRevision != null &&
        (revision != _tracksRevision || comp != _tracksComp) &&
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
      for (final id in _selected)
        if (_trackOfClip[id] case final at?)
          if (_tracks[at].clip(id) case final clip?)
            id: (
              _tracks[at].id,
              clip.startFrame.toInt(),
              clip.endFrame.toInt()
            ),
    };
    final known = _trackOfClip;
    _tracksRevision = revision;
    _tracksComp = comp;
    _anyOrder = anyOrder;
    _focusRows = focus;
    final layers = widget.audio
        ? model.cutLayers.where((entry) =>
            entry.info.kind == BridgeLayerKind.audio ||
            entry.info.kind == BridgeLayerKind.bus).toList()
        : model.cutLayers;
    final all = cutTimelineTracks(layers, hasAudio: _hasAudio, anyOrder: anyOrder);
    _tracks = [
      for (final track in all)
        if ((widget.audio || !track.bus) &&
            (focus.isEmpty || focus.contains(track.entry.layer.internallayerId)))
          track,
    ];
    _moveRows = CutMoveRows(_tracks, allTracks: _tracks.length == all.length ? null : all);
    final of = <String, int>{};
    final byLink = <String, Set<String>>{};
    for (var i = 0; i < _tracks.length; i++) {
      for (final clip in _tracks[i].clips) {
        final id = clip.id.toString();
        of[id] = i;
        if (clip.link case final link?) {
          byLink.putIfAbsent(link.toString(), () => {}).add(id);
        }
        if (clip.group case final group?) {
          byLink.putIfAbsent('group $group', () => {}).add(id);
        }
      }
    }
    _trackOfClip = of;
    if (_pictureRevision != pictureRevision) {
      _pictureRevision = pictureRevision;
      _pictured = {};
    }
    final pictured = _pictured;
    final sounding = <String>{};
    for (final track in _tracks) {
      if (track.kind != CutTrackKind.picture) continue;
      for (final clip in track.clips) {
        if (!clip.audible || clip.sourceIsComp || clip.sourceIsSolid ||
            clip.sourceIsAdjustment) {
          continue;
        }
        final source = clip.source;
        switch (pictured[source]) {
          case false:
            sounding.add(clip.id.toString());
          case null:
            pictured[source] = true;
            track.entry.layer.clipHasPicture(clip: clip.id).then((has) {
              if (!mounted || has || !identical(pictured, _pictured)) return;
              setState(() {
                pictured[source] = false;
                _tracksRevision = null;
              });
            }, onError: (Object _) {
              // The representative clip can be deleted while the probe runs.
              // Another placement can retry on the next model refresh.
              pictured.remove(source);
            });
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
      for (final track in all) ...[track.id, '${track.id}-sound'],
    };
    _heightsHere?.removeWhere((id, _) => !rows.contains(id));
    _rowFeedback.removeWhere((id, signal) {
      if (rows.contains(id)) return false;
      signal.dispose();
      return true;
    });
    // A clip's link and its group, and the links of the clips in its group,
    // so a grouped picture clip brings its sound along.
    _mates = CutClipLinks(byLink.values);
    final kept = _ui!.timelineClipIds.value.where(of.containsKey).toSet();
    var selectedNewPiece = false;
    final byRow = {for (final track in _tracks) track.id: track};
    for (final MapEntry(key: id, value: (row, from, to)) in picked.entries) {
      if (of.containsKey(id)) continue;
      final track = byRow[row];
      if (track == null) continue;
      final (lo, hi) = track.window(from, to);
      for (var i = lo; i < hi; i++) {
        final clip = track.clips[i];
        final piece = clip.id.toString();
        if (!known.containsKey(piece) &&
            clip.startFrame.toInt() < to && clip.endFrame.toInt() > from) {
          if (kept.add(piece)) selectedNewPiece = true;
        }
      }
    }
    if (!setEquals(kept, _selected)) {
      _selected = kept;
      if (!selectedNewPiece) return;
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (mounted && identical(_selected, kept)) _publishPick();
      });
    }
  }

  /// A laid-out name, kept across paints. The cache empties when the style
  /// changes, which is a theme change.
  TextPainter _nameOf(String name) => _names.putIfAbsent(
        name,
        () => TextPainter(
          text: TextSpan(text: name, style: _nameStyle),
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
    Future.wait([
      _readGlyph(LumitIcons.composition, colour, t),
      _readGlyph(LumitIcons.link, colour, t),
    ]).then((next) {
      if (!mounted || _glyphColour != colour) {
        for (final glyph in next) {
          glyph.picture.dispose();
        }
        return;
      }
      final old = [_compGlyph, _linkGlyph];
      setState(() {
        _compGlyph = next[0];
        _linkGlyph = next[1];
      });
      WidgetsBinding.instance.addPostFrameCallback((_) {
        for (final glyph in old) {
          glyph?.picture.dispose();
        }
      });
    });
  }

  Future<CutGlyph> _readGlyph(String icon, Color colour, LumitTheme t) async {
    final svg = IconStyle.resolve(icon, t);
    final own = IconStyle.keepsColours(svg);
    final info = await vg.loadPicture(
        SvgStringLoader(own ? IconStyle.themed(svg, t) : svg,
            theme: SvgTheme(currentColor: colour)),
        null);
    return (
      picture: info.picture,
      size: info.size,
      tint: own || svg.contains('currentColor') ? null : colour,
    );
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
      if (widget.audio) _master.refresh();
    });
    SchedulerBinding.instance.ensureVisualUpdate();
  }

  /// Ask whether each uncut footage layer's file carries sound, once per
  /// layer. The answer opens the file, so it is asked after the frame and
  /// never from a build; a yes makes the rows again, with the layer's sound
  /// row among them.
  void _probeSound() {
    final items =
        Provider.of<LumitState?>(context, listen: false)?.itemsRevision ?? 0;
    for (final track in _tracks) {
      if (track.kind != CutTrackKind.plain ||
          track.entry.info.kind != BridgeLayerKind.footage ||
          _soundAskedAt[track.id] == items) {
        continue;
      }
      // Claimed first, so a rebuild mid-probe does not ask twice.
      _soundAskedAt[track.id] = items;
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

  Object? _lastPictureWindow;

  void _stripSourceReady() {
    _lastPictureWindow = null;
    _queueRefresh();
  }

  (int, int) _visibleRows(CutTrackPane pane) {
    final scroll = pane.audio ? _audioLane : _vLane;
    final top = pane.contentTop(positionOf(scroll)?.pixels ?? 0);
    final (first, last) = cutTracksBetween(_tops, top, top + pane.viewport);
    return (first.clamp(pane.first, pane.end), last.clamp(pane.first, pane.end));
  }

  void _refreshPictures() {
    final ui = _ui;
    if (ui == null || _trackHeight <= 0 || _laneViewport <= 0) return;
    final axis = _laneAxis;
    final fps = ui.model.heldFps;
    if (axis.perFrame <= 0 || fps <= 0) return;
    final viewLeft = _hLane.hasClients ? _hLane.offset : 0.0;
    final viewRight = viewLeft + _laneViewport;
    if (_tops.length != _tracks.length + 1 || _laneHeight <= 0) return;
    final windows = _panes(_laneHeight).map(_visibleRows).toList();
    final from = axis.frameAtExact(viewLeft).floor();
    final to = axis.frameAtExact(viewRight).ceil();
    final secondsPerPixel = 1 / (axis.perFrame * fps);
    final mediaRevision = context.read<LumitState>().itemsRevision;
    // A pick, focus change or toolbar rebuild does not move source samples.
    // Async strip discovery explicitly reopens this window when it has data.
    final window = (_tracks, mediaRevision, ui.model.heldRevision, viewLeft,
        viewRight, axis.perFrame, fps, windows.first, windows.last, _drag.value);
    if (_lastPictureWindow == window) return;
    _lastPictureWindow = window;
    final clipsInView = <String>{};
    _strips.begin();
    final visibleTracks = [
      for (final (first, last) in windows) ..._tracks.getRange(first, last),
    ];
    for (final track in visibleTracks) {
      if (track.layerWave || track.bus) {
        final comp = ui.selectedComp;
        if (comp == null) continue;
        final info = track.entry.info;
        final start = track.bus ? 0.0 : info.inFrame.toDouble() / fps;
        final end = track.bus
            ? comp.durationFrames() / fps
            : info.outFrame.toDouble() / fps;
        final a = max(0.0, axis.frameAtExact(viewLeft) / fps - start);
        final b = min(end - start, axis.frameAtExact(viewRight) / fps - start);
        if (b <= a) continue;
        clipsInView.add(track.id);
        final offset =
            track.bus ? 0.0 : start - rationalSeconds(info.span.startOffset);
        if (info.source case ItemReference_Footage(:final field0)
            when !kIsWeb && !track.bus && info.retime == null) {
          final streams = info.waveformStreams ?? const <int>[];
          _timelineWaves.footage(
              track.id,
              track.id,
              field0,
              streams,
              (t) => offset + t,
              a,
              b,
              secondsPerPixel,
              revision: mediaRevision,
              bounds: (offset, offset + end - start));
          continue;
        }
        _sourceWaves.want(
            track.id,
            track.id,
            (comp.internalid, track.id, ui.model.heldRevision, offset),
            (t) => t,
            a,
            b,
            secondsPerPixel,
            (page, samples) => mappedWavePage(
                page,
                samples,
                end - start,
                (lo, hi, n) => track.bus
                    ? busMixPeaks(comp, track.entry.layer.internallayerId,
                        startSeconds: lo, endSeconds: hi, buckets: n)
                    : track.entry.layer.audioPeaks(
                        startSeconds: offset + lo,
                        endSeconds: offset + hi,
                        buckets: n,
                        multiwave: false)),
            retryEmpty: track.bus);
        continue;
      }
      if (!track.sound && track.allSolid) continue;
      // The painter clips both media displays one pixel inside each edge.
      // A row of narrower cuts has no source pixels to request at this zoom.
      // Audio can begin between frames, so allow for both rounded endpoints.
      final slack = track.sound || _soundOnPicture.isNotEmpty ? 1 : 0;
      if (_drag.value == null &&
          (track.longestClip + slack) * axis.perFrame <= 2) {
        continue;
      }
      final (lo, hi) = track.window(from, to);
      final rippleHeld = track.holdsRipple(_drag.value);
      for (var k = lo; k < hi; k++) {
        final clip = track.clips[k];
        if (clip.sourceIsAdjustment || !track.sound && clip.sourceIsSolid) continue;
        final id = clip.id.toString();
        final sound = track.sound || _soundOnPicture.contains(id);
        final drag = _drag.value;
        final span = cutDraggedSpan(clip, drag,
            locked: rippleHeld);
        final (left, width) =
            cutPreviewBox(axis, clip, span, drag, sound: sound);
        if (width <= 2) continue;
        final slip = cutSourceShift(clip, drag) / fps;
        final a = max(left, viewLeft);
        final b = min(left + width, viewRight);
        if (b - a < 1) continue;
        if (!sound) {
          _strips.want(track.entry.layer, clip, mediaRevision, ui.model.heldRevision ?? 0,
              (a - left) * secondsPerPixel + slip,
              (b - left) * secondsPerPixel + slip, b - a);
          // A picture clip that is heard brings its sound as well, for the
          // band along the foot of its box.
          final heard = track.entry.info.switches.audible &&
              clip.audible &&
              (!clip.sourceIsComp || clip.angle != null) &&
              !clip.sourceIsSolid;
          if (!heard) continue;
        }
        final duration = rationalSeconds(clip.placeDuration);
        if (duration <= 0) continue;
        clipsInView.add(id);
        final origin = rationalSeconds(clip.placeStart);
        if (TimelineSourceWaves.canDrawClip(clip)) {
          _timelineWaves.clip(
              id,
              track.id,
              track.entry.layer,
              clip,
              (a - left) * secondsPerPixel + slip,
              (b - left) * secondsPerPixel + slip,
              secondsPerPixel,
              revision: mediaRevision);
          continue;
        }
        _sourceWaves.want(
            id,
            track.id,
            (
              compId: ui.selectedComp?.internalid,
              source: clip.source,
              id: id,
              map: clip.retime,
              duration: duration,
              trim: clip.sourceIn,
              angle: clip.angle,
              streams: clip.waveformStreams?.join(','),
              revision: mediaRevision
            ),
            (t) => t,
            (a - left) * secondsPerPixel + slip,
            (b - left) * secondsPerPixel + slip,
            secondsPerPixel,
            (p, s) => mappedWavePage(
                p,
                s,
                duration,
                (lo, hi, n) => track.entry.layer.clipAudioPeaks(
                    clip: clip.id,
                    startSeconds: origin + lo,
                    endSeconds: origin + hi,
                    buckets: n,
                    multiwave: false,
                    stereo: true)));
      }
    }
    _sourceWaves.keep(clipsInView);
    _strips.finish();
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
    _queueRefresh();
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

  void _zoomDragEnd() {
    _zoomAnchorHeld = false;
    _queueRefresh();
  }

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
  void _onPlayheadChanged() {
    final ui = _ui;
    if (ui == null || !mounted) return;
    if (!ui.playing.value) _strips.deferForSeek();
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

  void _wheel(PointerScrollEvent event, double contentX, TimelineAxis axis) {
    final keymap = Provider.of<LumitUiState>(context, listen: false).keymap;
    if (_heightWheel) {
      _zoomTracks(_heightScale * exp(-wheelDelta(event).clamp(-240.0, 240.0) / 560));
      return;
    }
    if (keymap.wheelHeld(BridgeWheelAction.zoomTime)) {
      _zoomAnchorViewportX = contentX - (_hLane.hasClients ? _hLane.offset : 0);
      _zoomAnchorFrame = axis.frameAtExact(contentX);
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

  void _timelineWheel(PointerSignalEvent event, TimelineAxis axis,
      {bool outline = false}) {
    if (event is! PointerScrollEvent) return;
    final keymap = _ui!.keymap;
    if (!_heightWheel &&
        !keymap.wheelHeld(BridgeWheelAction.zoomTime) &&
        !keymap.wheelHeld(BridgeWheelAction.scrollSideways)) {
      return;
    }
    GestureBinding.instance.pointerSignalResolver.register(event, (resolved) {
      if (resolved is! PointerScrollEvent) return;
      final x = outline && _hLane.hasClients
          ? _hLane.offset + _hLane.position.viewportDimension / 2
          : resolved.localPosition.dx;
      _wheel(resolved, x, axis);
    });
  }

  /// The axis the lanes were last drawn with: what a drag and a drop are
  /// measured against.
  TimelineAxis get _laneAxis =>
      TimelineAxis(frames: _laneFrames, width: _laneViewport * _zoom);

  /// Shift suspends snapping during a Cut edit. Ctrl drags a copy.
  bool get _magnet {
    final keys = HardwareKeyboard.instance;
    return _snap &&
        !snapSuspended(
            controlPressed: keys.isShiftPressed);
  }

  /// A clip Ctrl was pressed on that was picked already. With Vegas's drags
  /// a drag copies the selection, so the clip leaves it only if the press
  /// turns out to be a click.
  String? _toggleOnUp;

  /// Where a razor cut at lane x lands: the one answer the blade's line and
  /// the cut both read.
  double _razorFrameAt(double x) =>
      _razorSnap.frameAt(x, _laneAxis, _snapTargets, _magnet);

  /// The pointer went down on the lanes. A raw listener, never a drag
  /// recogniser: the lanes sit inside two scroll views, which would win the
  /// arena from one.
  void _down(PointerDownEvent event, LumitUiState ui) {
    if (event.buttons == kMiddleMouseButton) return;
    _propertyRows?.leaveProperties();
    if (_press != null) return;
    _endCursorScrub();
    if (VolumeBandState.claimed == event.pointer) return;
    // Pressing a clip puts Effect controls back on it, off an overlap's rows.
    if (event.buttons != kSecondaryMouseButton) ui.cutOverlap.value = null;
    _headPicked = false;
    final at = _pointOnLanes(event.position) ?? event.localPosition;
    final index = cutTrackAt(_tracks, at.dy, _tops);
    final track = index == null ? null : _tracks[index];
    var hit = track == null ? null : cutClipGrabAt(track, _laneAxis, at.dx);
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
        if (kind == CutBadge.properties) {
          _propertyRows!.toggleClip(track.id, hit.clip.id);
          return;
        }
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
        _onGainLine(track, index, hit.clip, at)) {
      final id = hit.clip.id.toString();
      _lastPressed = id;
      setState(() => _selected = _withMates(id));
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
        height: _heightOf(track),
      );
      _gainLive.value = (clip: id, db: _levelOf(track, hit.clip));
      _escape.begin(() {
        _gainHeld = null;
        _gainLive.value = null;
        _hint.value = null;
      });
      return;
    }
    // Ctrl on an edge with Select or Ripple stretches the clip.
    final stretch = keys.isControlPressed &&
        fade == null &&
        hit != null &&
        hit.grab != BarGrab.move &&
        (tool == CutTool.select || tool == CutTool.ripple);
    final additive =
        !stretch && (keys.isShiftPressed || keys.isControlPressed);
    final isolated = keys.isAltPressed && !additive;
    if (hit != null && tool != CutTool.razor) {
      final id = hit.clip.id.toString();
      // A press picks the clip and, while Linked is on, the clips linked to
      // it. Shift extends the selection and Ctrl toggles it. A plain
      // press on a clip not yet picked makes it and its mates the
      // selection, and one on a picked clip keeps the set so the whole of
      // it can be dragged.
      _lastPressed = id;
      final these = isolated ? {id} : _withMates(id);
      final range = keys.isShiftPressed && !keys.isControlPressed
          ? _rangeTo(id)
          : null;
      if (!keys.isShiftPressed) _rangeAnchor = id;
      _changePick(() {
        if (isolated) {
          _selected = these;
        } else if (range != null) {
          _selected = range;
        } else if (additive &&
            keys.isControlPressed &&
            _selected.contains(id)) {
          _toggleOnUp = id;
        } else if (additive) {
          _selected = {..._selected};
          if (!_selected.remove(id)) _selected.addAll(these);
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
    // With Select, Ctrl copies the clip, Alt slips it, and both slide it.
    final body = hit != null && grab == BarGrab.move && tool == CutTool.select;
    _duplicating = body &&
        keys.isControlPressed && !keys.isAltPressed;
    if (body && keys.isAltPressed) {
      tool = keys.isControlPressed ? CutTool.slide : CutTool.slip;
    }
    final usable = switch (tool) {
      CutTool.roll => grab != BarGrab.move,
      CutTool.slip || CutTool.slide => grab == BarGrab.move,
      _ => true,
    };
    if (hit == null &&
        tool == CutTool.select &&
        !keys.isControlPressed &&
        !keys.isShiftPressed) {
      final start = _laneAxis.frameAtExact(at.dx);
      _rangeStart = start.round().clamp(0, ui.model.durationFrames);
      _laneSnap.begin(start);
    }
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
      isolated: isolated,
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
    final tall = _heightOf(track);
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
    final (left, width) = cutClipBox(
        _laneAxis, clip.startFrame.toInt(), clip.endFrame.toInt());
    final box = Rect.fromLTWH(left, _tops[index] + cutClipInset, width,
        _heightOf(track) - cutClipInset * 2);
    if (cutClipChevron(box)?.contains(at) == true) return CutBadge.properties;
    final picture =
        !(track.sound || _soundOnPicture.contains(clip.id.toString()));
    for (final (kind, rect)
        in cutBadgesOf(track, clip, box, _laneAxis, picture: picture && !clip.sourceIsAdjustment)) {
      if (rect.inflate(1).contains(at)) return kind;
    }
    return null;
  }

  /// Nothing in flight: what Escape, the release and a cancel all leave.
  /// The edge or handle lit under the pointer stays lit through the drag
  /// and goes out here.
  void _clearDrag() {
    _clipDragSnap.reset();
    _boundsKey = null;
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
      _rangeStart = null;
      _rangePreview.value = null;
      _playheadCaught.value = null;
    }
  }

  /// A drag on empty track space with Vegas's mouse draws a time selection
  /// rather than a box. Ctrl held keeps the box.
  int? _rangeStart;
  bool get _ranging => _rangeStart != null;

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
    final fade = cutFadeGrabAt(
        track, _laneAxis, at.dx, at.dy - _tops[index], ui.model.heldFps);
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
  /// The Viewer samples the latest drag once per animation frame, so mouse
  /// polling faster than the display does not queue more render requests.
  bool _edgeDue = false;
  bool _edgeShown = false;

  void _showEdge() {
    if (_edgeDue) return;
    _edgeDue = true;
    WidgetsBinding.instance.scheduleFrameCallback((_) {
      _edgeDue = false;
      final held = _press;
      final drag = _drag.value;
      final ui = _ui;
      final comp = ui?.selectedComp;
      final clip = held?.clip;
      final row = held?.track;
      if (held == null ||
          drag == null ||
          ui == null ||
          comp == null ||
          clip == null ||
          (ui.playing.value || ui.viewerSuspended.value)) {
        return;
      }
      if (row == null || row >= _tracks.length) return;
      if (held.grab == BarGrab.move) {
        if (drag.shift == 0 && drag.trackShift == 0 && drag.sub == 0) {
          if (_edgeShown) ui.requestFrame();
          _edgeShown = false;
          return;
        }
        final start = max(0, clip.startFrame + drag.shift);
        final end = clip.endFrame + drag.shift;
        final playhead = ui.playheadFrame.value;
        final frame = playhead >= start && playhead < end ? playhead : start;
        try {
          comp.cutPreviewMove(
            frame: frame,
            scale: ui.viewerScale,
            clips: _moveClipIds(drag),
            grabbed: clip.id,
            byFrames: drag.shift,
            target: _moveTarget(clip, drag.trackShift),
            linked: _linked,
            copy: drag.copy,
            how: _how(sub: drag.sub, copy: drag.copy),
          );
          _edgeShown = true;
        } catch (_) {}
        return;
      }
      final head = held.grab == BarGrab.trimIn;
      final start = clip.startFrame.toInt() + (head ? drag.shift : 0);
      final end = clip.endFrame.toInt() + (head ? 0 : drag.shift);
      if (end <= start) return;
      try {
        comp.renderFrameWithClipSpan(
          frame: max(0, head ? start : end - 1),
          scale: 1.0,
          layer: _tracks[row].entry.layer,
          clip: clip.id,
          startFrame: start,
          endFrame: end,
        );
        _edgeShown = true;
      } catch (_) {}
    });
  }

  void _showDrag(_Press held) {
    final drag = _dragOf(held);
    final was = _drag.value;
    if (was == null || !_sameDrag(was, drag)) {
      _drag.value = drag;
      if (held.fade == null) _queueRefresh();
      if (held.fade == null &&
          !held.stretch &&
          held.clip != null &&
          (held.tool == CutTool.select || held.tool == CutTool.ripple)) {
        _showEdge();
      }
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
    final track = row == null ? null : _tracks[row];
    final tool = _toolOf(ui);
    final under = track == null ? null : cutClipGrabAt(track, _laneAxis, at.dx);
    final fade = _press == null ? _fadeAt(ui, track, row, at, tool) : null;
    final canPick = _press == null && tool == CutTool.select;
    _overGain.value = canPick && under != null &&
        _onGainLine(track!, row!, under.clip, at);
    _overBadge.value = canPick && under != null && fade == null &&
        _badgeAt(track!, row!, under.clip, at) != null;
    _overClip.value = _press == null ? under?.clip.id.toString() : null;
    CutHover? next;
    if (_press == null && !HardwareKeyboard.instance.isAltPressed) {
      // The handle before the edge, the order a press takes them in.
      if (fade != null) {
        next = (
          clips: _withMates(fade.clip.id.toString()),
          grab: fade.grab,
          fade: fade.into,
        );
      } else if (under != null && under.grab != BarGrab.move &&
          (tool == CutTool.select || tool == CutTool.ripple || tool == CutTool.roll)) {
        next = (
          clips: _withMates(under.clip.id.toString()),
          grab: under.grab,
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
      _gainMove(_pointOnLanes(event.position) ?? event.localPosition, event.delta.dy);
      return;
    }
    final held = _press;
    if (held == null || !_escape.running) return;
    final at = _pointOnLanes(event.position) ?? event.localPosition;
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
      isolated: held.isolated,
      tool: held.tool,
      stretch: held.stretch,
    );
    if (!moved) return;
    if (held.marquee && _ranging) {
      final end = max(0, _ui?.model.durationFrames ?? 0);
      final a = _rangeStart!.clamp(0, end);
      final b = _latchedFrameAt(at.dx, end, includePlayhead: true);
      _rangePreview.value = (start: min(a, b), end: max(a, b));
    } else if (held.marquee) {
      _marquee.value = Rect.fromPoints(held.from, at);
    } else if (held.clip != null) {
      _showDrag(_press!);
    }
  }

  void _up(PointerUpEvent event, LumitUiState ui) {
    if (_gainHeld != null) {
      _gainUp();
      return;
    }
    final held = _press;
    if (held == null) return;
    final ranging = _ranging;
    final range = _rangePreview.value;
    final drag = _drag.value;
    final commit = _escape.end();
    _clearDrag();
    if (!commit) return;
    if (ranging && held.moved) {
      final comp = ui.selectedComp;
      if (comp != null && range != null && range.end > range.start) {
        ui.cutTimeSelection.value =
            (comp: comp.internalid, start: range.start, end: range.end);
        ui.scrubTo(range.start);
      }
      return;
    }
    if (held.tool == CutTool.razor) {
      if (held.moved || held.track == null) return;
      _razorCut(
          _tracks[held.track!].entry, _razorFrameAt(held.from.dx).round());
      return;
    }
    if (!held.moved &&
        held.track != null &&
        _lastPressed != null &&
        _doubleTap.tap(at: held.from, slop: _clickSlop * 2)) {
      final track = _tracks[held.track!];
      final comp = ui.selectedComp;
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
      _changePick(() => _selected = {..._selected}..removeAll(_withMates(id)));
    }
    // A plain click on a clip already in a larger selection: the press kept
    // the selection so it could be dragged, and letting go without a drag
    // narrows it to the clip, as every editor does.
    if (held.clip case final clip?
        when !held.moved && !held.additive && _toggleOnUp == null) {
      final id = clip.id.toString();
      final alone = held.isolated ? {id} : _withMates(id);
      if (!setEquals(_selected, alone)) _changePick(() => _selected = alone);
    }
    // A track click seeks directly to the frame under the pointer.
    if (!held.moved && held.tool == CutTool.select) {
      if (ranging) ui.cutTimeSelection.value = null;
      final last = max(0, ui.model.durationFrames - 1);
      ui.scrubTo(_laneAxis.frameAt(held.from.dx).clamp(0, last));
    }
    if (held.marquee) {
      if (!held.moved) {
        if (_selected.isNotEmpty) setState(() => _selected = {});
        return;
      }
      _selectIn(Rect.fromPoints(held.from, held.at), held.additive);
      return;
    }
    if (drag != null) {
      _commit(drag, stretch: held.stretch);
    }
  }

  void _cancel() {
    _gainHeld = null;
    _gainLive.value = null;
    _escape.end();
    _clearDrag();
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
    final from = min(first.startFrame.toInt(), last.startFrame.toInt());
    final to = max(first.endFrame.toInt(), last.endFrame.toInt());
    // Clips that only touch the span at an end are not in it.
    final ids = <String>[];
    for (var row = min(a, b); row <= max(a, b); row++) {
      final track = _tracks[row];
      final (lo, hi) = track.window(from, to);
      for (var i = lo; i < hi; i++) {
        final clip = track.clips[i];
        if (clip.endFrame.toInt() > from && clip.startFrame.toInt() < to) {
          ids.add(clip.id.toString());
        }
      }
    }
    return _withAllMates(ids);
  }

  /// The clip a Shift-click range runs from: the last one clicked without
  /// Shift, so further Shift-clicks all run from it.
  String? _rangeAnchor;

  void _selectIn(Rect box, bool additive) {
    final axis = _laneAxis;
    final from = axis.frameAtExact(box.left).floor();
    final to = axis.frameAtExact(box.right).ceil();
    if (_tracks.isEmpty || box.top >= _tops[_tracks.length]) {
      setState(() => _selected = additive ? _selected : {});
      return;
    }
    final first = cutTrackAt(_tracks, max(0.0, box.top), _tops) ?? 0;
    final last = cutTrackAt(_tracks, box.bottom, _tops) ?? _tracks.length - 1;
    final hits = _withAllMates([
      for (var i = first; i <= last && i < _tracks.length; i++)
        ...cutClipsBetween(_tracks[i], from, to),
    ]);
    setState(() => _selected = additive ? {..._selected, ...hits} : hits);
  }

  Object? _boundsKey;
  late ({double earliest, Set<int> rows}) _bounds;

  void _readDragBounds(Object key, Set<String> ids) {
    if (_boundsKey == key) return;
    final rows = <int>{};
    var earliest = double.infinity;
    for (final id in ids) {
      final row = _trackOfClip[id];
      if (row == null) continue;
      final track = _tracks[row], clip = track.clip(id);
      if (clip == null) continue;
      rows.add(row);
      // startExact already includes the sequence layer's compositing offset.
      earliest = min(earliest, clip.startExact);
    }
    _bounds = (earliest: earliest.isFinite ? earliest : 0, rows: rows);
    _boundsKey = key;
  }

  /// What the drag has done so far: the travel in whole frames with the
  /// magnet applied, taken afresh from the raw pixels every time so an edge
  /// caught on a target can still be pulled off it, the tracks crossed, and
  /// what else the engine will move. What the drag snapped to is published
  /// on the way, for the line the lanes draw through it.
  CutDrag _dragOf(_Press held) {
    final clip = held.clip!;
    final id = clip.id.toString();
    final axis = _laneAxis;
    final from = clip.startFrame.toInt();
    final to = clip.endFrame.toInt();
    final tool = held.tool;
    final move = held.grab == BarGrab.move && tool != CutTool.slip;
    final track = held.track == null ? null : _tracks[held.track!];
    final next = track == null || tool != CutTool.roll
        ? null
        : held.grab == BarGrab.trimOut
            ? cutClipAfter(track, clip)
            : _clipBefore(track, clip);
    // The clips that travel: the selection for a move; the pressed clip
    // and, while Linked is on, its links for an edge, a slip or a slide; a
    // roll takes the clips either side of the edit point and their links.
    final Set<String> clips;
    final linked = linkedForClip(id);
    if (tool == CutTool.roll) {
      clips = {
        id,
        if (linked) ...cutMatesOf(id),
        if (next != null) next.id.toString(),
        if (next != null && linked) ...cutMatesOf(next.id.toString()),
      };
    } else if (move && tool != CutTool.slide && _selected.contains(id)) {
      clips = _selected;
    } else {
      clips = {id, if (linked) ...cutMatesOf(id)};
    }
    // Exclude the dragged clips by identity so the stationary side of a
    // shared edit point remains a snap target.
    final rawFrames = axis.framesOfPx(held.at.dx - held.from.dx);
    // A fade handle moves the ramp's inner end, held inside the clip, and
    // no box at all.
    if (held.fade case final into?) {
      final fps = _ui?.model.heldFps ?? 0;
      final now = cutFadeFrames(clip, fps, into: into);
      final snapped = snappedDelta(
        rawFrames: rawFrames,
        perFrame: axis.perFrame,
        sources: [(into ? from + now : to - now).toDouble()],
        targets: _snapTargets,
        magnet: _magnet,
        movingClipIds: clips,
        drag: _clipDragSnap,
      );
      final length = cutFadeFrames(clip, fps, into: into, shift: snapped.delta);
      final shift = into ? length - now : now - length;
      _caught.value = shift == snapped.delta ? snapped.caught : null;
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
      targets: _snapTargets,
      magnet: _magnet && tool != CutTool.slip,
      movingClipIds: clips,
      drag: _clipDragSnap,
    );
    // A stretch isn't held to the media, only to a frame of length.
    final shift = !held.stretch
        ? cutClampShift(
            clip: clip,
            grab: held.grab,
            tool: tool,
            shift: snapped.delta,
            next: next)
        : held.grab == BarGrab.trimIn
            ? min(snapped.delta, to - from - 1)
            : max(snapped.delta, -(to - from - 1));
    // A target the clamp pulled the drag off is no longer where it landed.
    _caught.value = shift == snapped.delta ? snapped.caught : null;
    // A move of sound alone, with Select. Frames off, it goes where the
    // pointer is, to the part of a frame, unless it has caught on something.
    // Frames on, a clip that sat between two frames lands on one.
    var whole = shift;
    var sub = 0.0;
    final plainMove = move && tool == CutTool.select;
    var freeAudio = false;
    if (plainMove && track != null && track.sound && _soundAlone(clips)) {
      freeAudio = !_quantise;
      if (freeAudio && snapped.caught == null) {
        whole = rawFrames.floor();
        sub = rawFrames - whole;
      } else if (_quantise) {
        sub = -(clip.startExact - clip.startFrame.toInt());
      }
    }
    if (held.track != null && tool != CutTool.slip) {
      _readDragBounds((_tracks, _selected, id, tool, held.grab, linked),
          clips);
      if (move || (held.grab == BarGrab.trimIn && tool == CutTool.select)) {
        (whole, sub) = cutBoundMove(whole, sub, _bounds.earliest,
            _ui!.model.heldFps, fractional: freeAudio);
        if (whole != snapped.delta || (sub != 0 && snapped.caught != null)) {
          _caught.value = null;
        }
      }
    }
    int? moveRipple;
    if (plainMove && _autoRipple && !_duplicating) {
      for (final id in clips) {
        final at = _trackOfClip[id];
        final c = at == null ? null : _tracks[at].clip(id);
        if (c == null) continue;
        final start = c.startFrame.toInt();
        if (moveRipple == null || start < moveRipple) moveRipple = start;
      }
    }
    var trackShift = 0;
    if (move && tool != CutTool.slide && held.track != null) {
      final over = cutTrackAt(_tracks, held.at.dy, _tops);
      // The preview and commit both use the nearest valid destination.
      final from = held.track!;
      final target = over ?? from;
      trackShift = _moveRows.target(from, target, _bounds.rows) - from;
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
          others[before.id.toString()] = (0, whole);
        }
        if (cutClipAfter(_tracks[at], c) case final after?) {
          others[after.id.toString()] = (whole, 0);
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
      a.copy == b.copy &&
      a.overlap == b.overlap &&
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
    final comp = _ui?.selectedComp;
    if (comp == null) return;
    if (drag.shift == 0 && drag.trackShift == 0 && drag.sub == 0) return;
    final pressed = _pressedClip(drag);
    if (pressed == null) return;
    // A fade handle let go: the fade at that end is the length the handle
    // was dragged to, and none at all back at the corner.
    if (drag.fade case final into?) {
      final ui = _ui!;
      final fps = ui.model.fps;
      final frames = cutFadeFrames(pressed, fps, into: into, shift: drag.shift);
      if (frames == cutFadeFrames(pressed, fps, into: into)) return;
      _transition(ui, comp, pressed, endEdge: !into, frames: frames);
      return;
    }
    final linked = linkedForClip(pressed.id.toString());
    // Shift on an edge: the clip plays faster or slower to fill its new
    // length.
    if (stretch && drag.grab != BarGrab.move) {
      final into = drag.grab == BarGrab.trimIn;
      _afterCut(_cut(() => comp.cutStretch(
            clip: pressed.id,
            startFrame: pressed.startFrame + (into ? drag.shift : 0),
            endFrame: pressed.endFrame + (into ? 0 : drag.shift),
            ripple: drag.tool == CutTool.ripple,
            linked: linked,
          )));
      return;
    }
    final result = _cut(() => switch ((drag.tool, drag.grab)) {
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
              clips: _moveClipIds(drag),
              grabbed: pressed.id,
              byFrames: drag.shift,
              target: _moveTarget(pressed, drag.trackShift),
              linked: linked,
              how: _how(sub: drag.sub, copy: _duplicating),
            ),
        });
    _afterCut(result);
  }

  List<UuidValue> _moveClipIds(CutDrag drag) => [
        for (final id in drag.clips)
          if (_trackOfClip[id] case final at?)
            if (_tracks[at].clip(id) case final clip?) clip.id,
      ];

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

  List<Widget> _regionRows(LumitUiState ui, CompositionReference comp,
      BridgeMarker region, VoidCallback close) {
    final start = comp.frameAtTime(time: region.time);
    final end = min(start + (region.durationFrames ?? 0), comp.durationFrames());
    if (start < 0 || end <= start) return const [];
    void select() {
      ui.cutTimeSelection.value =
          (comp: comp.internalid, start: start, end: end);
      ui.scrubTo(start);
    }

    return [
      _row((_) => close(), 'ctl-region-select', l10n.cutSelectRegion, select),
      if (!widget.audio) _row((_) => close(), 'ctl-region-ripple-cut', l10n.cutRippleRegion, () {
        ui.cutTimeSelection.value = (comp: comp.internalid, start: start, end: end);
        _rippleCutRegion(ui, comp);
      }, action: 'cut.region.ripple_cut'),
      _row((_) => close(), 'ctl-region-clips', l10n.selectClipsInRegion, () {
        setState(() => _selected = {
          for (final track in _tracks)
            for (final clip in track.clips)
              if (clip.startExact < end && clip.endExact > start) clip.id.toString(),
        });
      }),
      _row((_) => close(), 'ctl-region-zoom', l10n.zoomToRegion, () {
        _navigateTo(start.toDouble(), (end - start).toDouble(), pan: false);
        _zoomAnchorHeld = false;
      }),
      _row((_) => close(), 'ctl-region-loop', l10n.cutLoopRegion, () {
        select();
        ui.play(loopMode: LoopMode.workArea);
      }, enabled: end - start > 1),
      _row((_) => close(), 'ctl-region-export', l10n.cutExportRegion, () {
        select();
        exportFrb(context);
      }),
    ];
  }

  List<Widget> _rulerRows(
      LumitUiState ui, CompositionReference comp, VoidCallback close) {
    final hasRange = ui.activeCutTimeSelection != null;
    final at = ui.playheadFrame.value;
    final splits = _tracks.any((track) => track.clips.any(
        (c) => c.startFrame.toInt() < at && at < c.endFrame.toInt()));
    return [
      if (!widget.audio) _row((_) => close(), 'ctl-ruler-ripple-cut', l10n.cutRippleRegion,
          () => _rippleCutRegion(ui, comp), action: 'cut.region.ripple_cut', enabled: hasRange),
      _row((_) => close(), 'ctl-ruler-lift', l10n.cutLiftSelection,
          () => _removeTimeSelection(ui, comp, ripple: false),
          action: 'cut.lift', enabled: hasRange),
      _row((_) => close(), 'ctl-ruler-extract', l10n.cutExtractSelection,
          () => _removeTimeSelection(ui, comp, ripple: true),
          action: 'cut.extract', enabled: hasRange),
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
        if (!widget.audio) _row(close, 'ctl-ground-ripple-paste', l10n.cutRipplePaste,
            () => _pasteAt(ui, comp, frame ?? ui.playheadFrame.value,ripple:true),
            action: 'cut.paste.ripple', enabled: _clipsHeld),
        const MenuDivider(),
        if (!widget.audio) ...cutInsertRows(context, ui, comp,
            close: () => close(null),
            frame: frame ?? ui.playheadFrame.value,
            row: newLayerRow(ui, comp)),
        for (final (action, label) in [
          if (!widget.audio) ('layer.new.sequence', l10n.cutInsertVideoTrack),
          ('layer.new.audio', l10n.cutInsertAudioTrack),
          if (widget.audio) ('layer.new.bus', l10n.insertBus),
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
          _markerRow(close, comp, frame),
        ],
      ],
    );
  }

  Widget _markerRow(void Function(void) close, CompositionReference comp,
          int frame) =>
      _row(close, 'ctl-menu-marker', l10n.menuAddMarkerHere, () {
        addMarkerFrb(comp, frame: frame);
        _afterWrite();
      });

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
            if (info.sends.isNotEmpty)
              _row(close, 'ctl-head-send-automation', l10n.audioSends,
                  () => _propertyRows!.showSends(track.id)),
            if (track.sound)
              _row(close, 'ctl-head-spectrogram', l10n.laneModeSpectral,
                  () => setState(() {
                    if (!_spectralTracks.add(track.id)) {
                      _spectralTracks.remove(track.id);
                    }
                  }), ticked: _spectralTracks.contains(track.id)),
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
        if (ui != null && comp != null && _micTarget(track))
          _row(close, 'ctl-head-record', _microphone.recording && _microphone.layer == layer
              ? l10n.cutMicStop : l10n.cutMicRecord,
              () => _toggleMicrophone(ui, comp, track), ticked: false,
              enabled: !_microphone.busy && (_microphone.recording
                  ? _microphone.layer == layer : !s.locked)),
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
        if (track.pictureCarriesAudio || track.below)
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
        if (own && !track.bus)
          _row(close, 'ctl-head-ripple', l10n.cutIncludeInRipple,
              () => flip(BridgeLayerSwitch.excludeFromRipple, !s.excludeFromRipple),
              ticked: !s.excludeFromRipple),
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
                  value: scalarWithValueAt(opacity, 100, comp, frame));
            } catch (_) {
              // A locked layer refuses, and quietly.
            }
            _afterWrite();
          }, enabled: level != 100, ticked: false),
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
    final frame = _laneAxis.frameAtExact(at.dx);
    if (clipFadeSideAt(track.clips, clip, frame, ui.model.fps) case final into?) {
      await _fadeMenu(ui, comp, track, clip, into, global);
      return;
    }
    await openCutClipMenu(ui, comp, track, clip, frame, global,
        extra: (close) => [
          _row(close, 'ctl-mark-selected', l10n.cutMarkSelectedClips, () => _selectedSpan(ui, comp, zoom: false)),
          _row(close, 'ctl-zoom-selected', l10n.cutZoomSelectedClips, () => _selectedSpan(ui, comp, zoom: true)),
        ]);
  }

  void _selectedSpan(LumitUiState ui, CompositionReference comp, {required bool zoom}) {
    final selected = [for (final id in _selected)
      if (_trackOfClip[id] case final at?) if (_tracks[at].clip(id) case final c?) c];
    if (selected.isEmpty) return;
    final start = selected.map((c) => c.startFrame).reduce(min).clamp(0, ui.model.durationFrames);
    final end = selected.map((c) => c.endFrame).reduce(max).clamp(0, ui.model.durationFrames);
    if (end <= start) return;
    if (zoom) {
      _navigateTo(start.toDouble(), (end-start).toDouble(), pan: false);
      _zoomAnchorHeld = false;
    } else {
      ui.cutTimeSelection.value = (comp: comp.internalid, start: start, end: end);
    }
  }

  Future<void> _gapMenu(LumitUiState ui, CompositionReference comp,
      CutTrack track, int frame, Offset global) {
    final isGap = track.clips.any((clip) => clip.startFrame.toInt() > frame);
    return showMenuAt<void>(
      context: context,
      position: global,
      width: 220,
      rows: (close) => [
        _row(close, 'ctl-menu-paste-here', l10n.menuPaste, () {
          _lastTrack = track.id;
          _pasteAt(ui, comp, frame, onto: track.entry.layer);
        }, action: 'edit.paste', enabled: _clipsHeld),
        if (!widget.audio) _row(close, 'ctl-gap-ripple-paste', l10n.cutRipplePaste,
            () => _pasteAt(ui,comp,frame,onto:track.entry.layer,ripple:true),
            action:'cut.paste.ripple',enabled:_clipsHeld),
        _row(
            close,
            'ctl-menu-close-gap',
            l10n.cutCloseGap,
            () => _afterCut(_cut(() =>
                comp.cutCloseGap(layer: track.entry.layer, atFrame: frame))),
            enabled: isGap),
        const MenuDivider(),
        if (!widget.audio) ...cutInsertRows(context, ui, comp,
            close: () => close(null),
            frame: frame,
            row: ui.model.layers.indexWhere((l) =>
                l.layer.internallayerId == track.entry.layer.internallayerId)),
        const MenuDivider(),
        _row(close, 'ctl-menu-select-track', l10n.cutSelectTrack,
            () => _selectTrack(track),
            enabled: track.clips.isNotEmpty),
        _row(close, 'ctl-menu-select-all', l10n.menuSelectAll, _selectEvery,
            action: 'edit.select.all'),
        const MenuDivider(),
        _markerRow(close, comp, frame),
      ],
    );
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
            child: fadeShapeLabel(preset,
                falling: !into, ticked: current == preset.shape),
          ),
        if (track.sound)
          MenuRow(
            key: const ValueKey('ctl-fade-custom'),
            onPressed: () => close('custom'),
            child: MenuLabel(l10n.clipFadeCustom, ticked: false),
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
    if (picked == 'custom') {
      await showClipFadePopover(
        context: context,
        position: global,
        outgoing: (into ? partner : clip)?.fadeOut.shape,
        incoming: incoming?.fadeIn.shape,
        onApply: (outgoing, incoming) {
          if (mounted && ui.selectedComp == comp) {
            _applyFade(clip, into, outgoing, incoming);
          }
        },
      );
    } else if (picked is BridgeClipFadeShape) {
      _applyFade(clip, into, picked, picked);
    } else {
      _transition(ui, comp, clip, endEdge: !into, frames: 0);
    }
  }

  void _applyFade(BridgeClip clip, bool into,
      BridgeClipFadeShape? outgoing, BridgeClipFadeShape? incoming) {
    // Each fade keeps its own length: an overlap takes its length from the
    // clips, and a stored 0 stays 0 when they are pulled apart.
    void write(CutTrack on, BridgeClip c, {required bool rising}) {
      final shape = rising ? incoming : outgoing;
      if (shape == null) return;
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
    if (box is! RenderBox || !box.hasSize) return null;
    final at = box.globalToLocal(global);
    final panes = _panes(box.size.height);
    final pane = at.dy < panes.last.top ? panes.first : panes.last;
    return _pointInTrackPane(at, pane);
  }

  Offset _pointInTrackPane(Offset at, CutTrackPane pane) {
    final controller = pane.audio ? _audioLane : _vLane;
    final top = pane.contentTop(positionOf(controller)?.pixels ?? 0);
    return Offset(at.dx, at.dy - pane.top + top);
  }

  /// Where [data] held at [global] would land: on the track under the
  /// pointer when it can go there and on a new one below the rest when it
  /// cannot, at the frame under the pointer, its start or its end caught by
  /// what a clip move catches. Null for anything else.
  final _landingSnap = TimelineDragSnap()..reset(from: null);

  CutLanding? _landingOf(Object? data, Offset global) {
    final ui = _ui;
    final at = _pointOnLanes(global);
    if (ui == null || at == null) return null;
    final row = cutTrackAt(_tracks, at.dy, _tops);
    if (row != null && at.dy >= _tops[row] + _heightOf(_tracks[row])) return null;
    final fps = ui.model.fps;
    // A still or a file not yet probed has no length of its own, so it is
    // drawn as long as a still lands.
    final still = (5 * fps).round();
    int footageFrames(FootageReference f) {
      final facts = ui.itemFacts(f);
      final frames = facts == null ? 0 : LumitUiState.framesOf(facts);
      return frames > 1 ? frames : still;
    }

    final (length, label, picture) = switch (data) {
      FootageDragData(:final footage, :final label) => (
          footage.fold<int>(0, (n, f) => n + footageFrames(f)),
          label,
          false,
        ),
      CompDragData(:final comp, :final label) => (
          comp.durationFrames().toInt(),
          label,
          true,
        ),
      SolidDragData(:final label) => (still, label, true),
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
    final snapped = snappedDelta(
      rawFrames: axis.frameAtExact(at.dx),
      perFrame: axis.perFrame,
      sources: [0, length.toDouble()],
      targets: _snapTargets,
      magnet: _magnet,
      drag: _landingSnap,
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
    Iterable<FootageReference> footage() => [
          for (final item in project.getItems())
            if (item case ItemReference_Footage(:final field0)) field0,
        ];
    final known = {for (final f in footage()) f.internalid};
    final imported = await importDroppedPaths(
        state, paths.where((path) => !isScriptFile(path)).toList());
    if (!imported || !mounted) return;
    final fresh = [
      for (final f in footage())
        if (!known.contains(f.internalid)) f,
    ];
    if (fresh.isNotEmpty) {
      await _dropFootage(comp, fresh, global, atFrame: atFrame);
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
          _landingSnap.reset(from: null);
          _landing.value = null;
          _caught.value = null;
        },
        onDragDone: (details) {
          final frame =
              _landingOf(const _Files(), details.globalPosition)?.frame;
          setState(() => _filesOver = false);
          _landingSnap.reset(from: null);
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
      List<FootageReference> footage, Offset global, {int? atFrame}) async {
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
    final under = track == null || at == null
        ? null
        : cutClipGrabAt(track, _laneAxis, at.dx)?.clip;
    if (under != null && HardwareKeyboard.instance.isAltPressed) {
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
    final across = HardwareKeyboard.instance.isShiftPressed;
    final drops = <(FootageReference, BridgeMediaInfo)>[];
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
      if (facts != null && (!widget.audio || facts.audioCodec != null)) {
        drops.add((f, facts));
      }
    }
    if (!mounted) return;
    var frame = atFrame ??
        (at == null ? ui.playheadFrame.value : _laneAxis.frameAt(at.dx));
    var onto = across ? null : target;
    var result = BridgeCutResult.nothing;
    var placed = false;
    asOneUndoStep(Provider.of<LumitState>(context, listen: false).project,
        () {
      for (final (f, facts) in drops) {
        // A still has no length of its own, so it takes five seconds.
        final length = facts.duration.num > 0 && facts.duration.den > 0
            ? facts.duration
            : const BridgeRational(num: 5, den: 1);
        BridgeFootageTrim? trim;
        if (LumitUiState.framesOf(facts) > 1) {
          try {
            trim = f.trim();
          } catch (_) {}
        }
        final start = trim?.trimIn ?? const BridgeRational(num: 0, den: 1);
        final end = trim?.trimOut ?? length;
        final destination = widget.audio
            ? onto ?? comp.addEmptyAudioLayer()
            : onto;
        result = _cut(() => comp.cutPlace(
              target: destination,
              footage: f,
              sourceIn: start,
              sourceOut: end,
              atFrame: frame,
              insert: false,
              linked: !widget.audio && _linked,
              arrival: ui.streamsArrival,
            ));
        if (result != BridgeCutResult.done) break;
        placed = true;
        if (across) continue;
        // The rest follow on the track the first made, one after another in
        // the order they were picked.
        onto ??= widget.audio ? destination
            : facts.videoCodec == null ? null : comp.getLayers().firstOrNull;
        frame += ((end.num / end.den - start.num / start.den) * ui.model.fps)
            .round();
      }
    });
    _afterCut(result);
    // A refusal part way leaves the files before it down.
    if (placed && result != BridgeCutResult.done) {
      _afterCut(BridgeCutResult.done);
    }
  }

  void _dropComp(
      CompositionReference comp, CompositionReference dropped, Offset global,
      {int? atFrame}) {
    final ui = _ui;
    if (ui == null) return;
    final at = _pointOnLanes(global);
    final index = at == null ? null : cutTrackAt(_tracks, at.dy, _tops);
    final track = index == null ? null : _tracks[index];
    final target =
        track?.takesClips == true ? track!.entry.layer : null;
    final frame = atFrame ??
        (at == null ? ui.playheadFrame.value : _laneAxis.frameAt(at.dx));
    _afterCut(_cut(() =>
        comp.cutPlaceComp(target: target, comp: dropped, atFrame: frame)));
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

  void _dropSolid(
      CompositionReference comp, SolidReference solid, Offset global,
      {int? atFrame}) {
    final ui = _ui;
    if (ui == null) return;
    final at = _pointOnLanes(global);
    final index = at == null ? null : cutTrackAt(_tracks, at.dy, _tops);
    final track = index == null ? null : _tracks[index];
    final target =
        track?.kind == CutTrackKind.picture ? track!.entry.layer : null;
    final frame = atFrame ??
        (at == null ? ui.playheadFrame.value : _laneAxis.frameAt(at.dx));
    _afterCut(_cut(() =>
        comp.cutPlaceSolid(target: target, solid: solid, atFrame: frame)));
  }

  Widget _landingBox(LumitTheme t, TimelineAxis axis, CutLanding landing, double shift) {
    final track = landing.track;
    final top = (track == null ? _tops.last : _tops[track]) + shift;
    final height = track == null
        ? _trackHeight
        : _heightOf(_tracks[track]);
    if (landing.length == 0) {
      return Positioned(
        key: const ValueKey<String>('ctl-landing'),
        left: axis.xOf(landing.frame.toDouble()) - 1,
        top: top + 1,
        width: 2,
        height: max(2.0, height - 2),
        child: IgnorePointer(child: ColoredBox(color: t.accent)),
      );
    }
    return Positioned(
      key: const ValueKey<String>('ctl-landing'),
      left: axis.xOf(landing.frame.toDouble()),
      top: top + 1,
      width: max(2.0, landing.length * axis.perFrame),
      height: max(2.0, height - 2),
      child: IgnorePointer(
        child: Container(
          padding: const EdgeInsets.symmetric(horizontal: 6),
          alignment: Alignment.centerLeft,
          decoration: BoxDecoration(
            color: t.accent.withValues(alpha: 0.16),
            border: Border.all(color: t.accent, width: 1.5),
            borderRadius: BorderRadius.circular(clipRadius(t)),
          ),
          child: Text(landing.label,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: t.small.copyWith(color: t.textPrimary)),
        ),
      ),
    );
  }

  ({CutTrack track, BridgeClip? clip})? _effectTargetAt(
      EffectDragData data, Offset global) {
    final box = _laneContent.currentContext?.findRenderObject();
    if (box is! RenderBox || !box.hasSize) return null;
    final point = box.globalToLocal(global);
    final x = point.dx - (positionOf(_hLane)?.pixels ?? 0);
    if (x < -_outlineWidth || x >= _laneViewport) return null;
    final panes = _panes(box.size.height);
    final pane = point.dy < panes.last.top ? panes.first : panes.last;
    if (point.dy < pane.top || point.dy >= pane.top + pane.viewport) {
      return null;
    }
    final at = _pointInTrackPane(point, pane);
    final index = cutTrackAt(_tracks, at.dy, _tops);
    if (index == null || index < pane.first || index >= pane.end) return null;
    final track = _tracks[index];
    if (track.entry.info.switches.locked ||
        at.dy >= _tops[index] + _heightOf(track)) {
      return null;
    }
    final hit = x >= 0 ? cutClipGrabAt(track, _laneAxis, at.dx) : null;
    if (hit != null) {
      return (track: track, clip: hit.clip);
    }
    return data.audio && track.below ? (track: track, clip: null) : null;
  }

  Future<void> _dropEffect(EffectDragData data, Offset global) async {
    final hit = _effectTargetAt(data, global);
    final ui = _ui;
    final comp = _tracksComp;
    _dropOn.value = null;
    if (hit == null || ui == null) return;
    final layer = hit.track.entry.layer;
    final clip = hit.clip?.id;
    await data.landOn(layer, clip: clip, atFrame: ui.playheadFrame.value);
    if (!mounted || ui.selectedComp != comp) return;
    Provider.of<LumitState>(context, listen: false).notifyDocumentChanged();
    if (data.audio) {
      _afterSound();
    } else {
      _afterWrite();
    }
    _headPicked = clip == null;
    _lastPressed = clip?.toString();
    _changePick(() => _selected = {if (clip != null) clip.toString()});
    if (clip == null) ui.setSelection([layer]);
  }

  @override
  Widget build(BuildContext context) {
    final ui = Provider.of<LumitUiState>(context);
    final comp = ui.selectedComp;
    if (comp == null) {
      _propertyRows = null;
      return PlaceholderPanel(
        icon: LumitIcon.razor,
        title: _title,
        hint: l10n.selectACompositionFirst,
      );
    }
    // Everything drawn comes from the read model: zero bridge calls per
    // rebuild.
    return TimelinePanelFrb(host: _host, cutLanes: (rows) {
      _propertyRows = rows;
      rows.holdHeader = _holdFoldHeader;
      rows.cutScroll = _hLane;
      rows.showCutLayer = _showLayer;
      rows.showCutWindow = (start, span) {
        _navigateTo(start, span, pan: false);
        _zoomDragEnd();
      };
      return _body(context, ui, comp);
    });
  }

  Widget _body(
      BuildContext context, LumitUiState ui, CompositionReference comp) {
    final scope = ThemeScope.of(context);
    final t = scope.theme;
    _motion = scope.motion;
    final frames = ui.model.durationFrames;
    final fps = ui.model.fps;
    _bindTools(ui);
    if (_tracksComp != comp) {
      _foldAnchor = null;
      _pictureFoldLeading = 0;
    }
    _refreshTracks(ui.model, comp,
        anyOrder: ui.workspace.interface.cutTracksAnyOrder);
    _setNameStyle(t.small.copyWith(color: t.textSecondary));
    _trackHeight = t.density.laneRow * 2;
    final rows = _propertyRows!;
    rows.update(_tracks.where((r) => r.kind != CutTrackKind.layerSound).map((r) => r.entry),
        t.density.laneRow, {for (final track in _tracks) if (track.below) track.entry.layer.internallayerId.toString(): true});
    final heights = [for (final track in _tracks)
      _heightOf(track) + rows.propertyHeight(track.id)];
    _tops = cutTrackTops(heights);
    _restoreFoldHeader();

    final markers = markersOf(comp);
    final inputs = (_tracks, markers, fps, ui.playheadFrame);
    if (_snapInputs != inputs) {
      _snapInputs = inputs;
      _baseSnapTargets = snapTargetsOf(
        cutTargets: true,
        layers: [for (final track in _tracks) track.entry],
        compMarkers: markers,
        keyRows: const [],
        playheadFrame: ui.playheadFrame.value,
        playhead: ui.playheadFrame,
        fps: fps,
      );
    }
    _snapTargets = rows.keyTargets(_baseSnapTargets, _tracks,
        masterFrames: widget.audio
            ? _master.track.lane(t.density.laneRow, const {}).keys
                .map((key) => laneKeyFrame(key, fps))
            : const []);
    _queueRefresh();

    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        CompTabsFrb(
          state: Provider.of<LumitState>(context, listen: false),
          uiState: ui,
          onExport: () => exportFrb(context),
          title: _title,
          showLayerFocus: true,
          mode: TimelineMode.layers, onMode: rows.setMode,
        ),
        if (t.shape == ThemeShape.lantern) _strip(t, ui)
        else Row(children: [Expanded(child: _strip(t, ui)), Toolbar.modeTabs(context, TimelineMode.layers, rows.setMode)]),
        Expanded(
          child: _filesTarget(comp, DragTarget<Object>(
            onWillAcceptWithDetails: (details) =>
                details.data is FootageDragData ||
                !widget.audio &&
                    (details.data is CompDragData ||
                     details.data is SolidDragData ||
                     details.data is TemplateDragData) ||
                details.data is EffectDragData,
            onMove: (details) {
              if (details.data case final EffectDragData effect) {
                final target = _effectTargetAt(effect, details.offset);
                _dropOn.value = target?.clip?.id.toString() ?? target?.track.id;
              } else {
                final landing = _landingOf(details.data, details.offset);
                _landing.value = landing;
                _caught.value = landing?.caught;
              }
            },
            onLeave: (_) {
              _landingSnap.reset(from: null);
              _dropOn.value = null;
              _landing.value = null;
              _caught.value = null;
            },
            onAcceptWithDetails: (details) async {
              final frame = _landingOf(details.data, details.offset)?.frame;
              _landingSnap.reset(from: null);
              _landing.value = null;
              _caught.value = null;
              if (details.data is! EffectDragData &&
                  _busRefuses(details.offset)) {
                return;
              }
              switch (details.data) {
                case FootageDragData(:final footage):
                  await _dropFootage(comp, footage, details.offset,
                      atFrame: frame);
                case CompDragData(comp: final dropped):
                  _dropComp(comp, dropped, details.offset, atFrame: frame);
                case SolidDragData(:final solid):
                  _dropSolid(comp, solid, details.offset, atFrame: frame);
                case TemplateDragData(:final path):
                  await _dropTemplate(comp, path, details.offset,
                      atFrame: frame);
                case final EffectDragData effect:
                  await _dropEffect(effect, details.offset);
              }
            },
            builder: (context, candidate, _) => Container(
              // Always a decoration, clear until something is over it:
              // adding one only then rebuilt the lanes from nothing, which
              // lost their scroll and had two scroll views on one controller
              // for a frame.
              // Footage or a comp lands anywhere on the table, so the table
              // is ringed.
              foregroundDecoration: BoxDecoration(
                  border: Border.all(
                      color: _filesOver ||
                              candidate.any((data) =>
                                  data is FootageDragData ||
                                  data is CompDragData ||
                                  data is SolidDragData ||
                                  data is TemplateDragData)
                          ? t.accent
                          : t.accent.withValues(alpha: 0),
                      width: 2)),
              child: LayoutBuilder(
                builder: (context, box) {
                  final outlineWidth = min(
                    rows.expanded && _settings.cutHeadWidth == cutTimelineOutlineWidth
                        ? _propertyOutlineWidth : _settings.cutHeadWidth,
                    // Room for the colour bar and three switches at the least.
                    max(100.0, box.maxWidth - scrollGutterWidth - _laneFloor),
                  );
                  _outlineWidth = outlineWidth;
                  final laneViewport =
                      (box.maxWidth - outlineWidth - scrollGutterWidth)
                          .clamp(1.0, 1e6);
                  _laneFrames = frames;
                  _zoomMotion.max = _maxZoom;
                  _pullZoomBackToCeiling();
                  _laneViewport = laneViewport;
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
                          child: Column(
                            crossAxisAlignment: CrossAxisAlignment.stretch,
                            children: [
                              TimelineNavigator(
                                trailing: scrollGutterWidth,
                                frames: frames,
                                zoom: _zoomMotion,
                                hScroll: _hLane,
                                playhead: ui.playheadFrame,
                                onWindow: _navigateTo,
                                onWindowEnd: _zoomDragEnd,
                              ),
                              Expanded(
                                // Only this half rebuilds when the zoom
                                // moves.
                                child: ListenableBuilder(
                                  listenable: _zoomMotion,
                                  builder: (context, _) => _laneHalf(
                                    t,
                                    ui,
                                    comp,
                                    axis: TimelineAxis(
                                        frames: frames,
                                        width: laneViewport * _zoom),
                                    heights: heights,
                                    frames: frames,
                                    fps: fps,
                                  ),
                                ),
                              ),
                            ],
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
        if (!widget.audio) (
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
        if (!widget.audio) (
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
              child: MenuLabel(row.label, action: row.action.isEmpty ? null : row.action, ticked: row.on),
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
      final face = !row.on
          ? t.textSecondary
          : t.shape == ThemeShape.lantern
              ? accentInk(t)
              : t.textPrimary;
      final pressable = LumitTooltip(
        message: row.label,
        action: row.action.isEmpty ? null : row.action,
        child: SizedBox(
          width: _stripCell,
          height: cell,
          child: HouseButton(
            key: ValueKey<String>(row.key),
            frameless: !row.on,
            active: row.on,
            padding: EdgeInsets.zero,
            onPressed: row.press,
            child: Center(child: glyph.LumitIcon(row.mark, colour: face)),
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
        child: LayoutBuilder(builder: (context, bounds) {
          final leading = Row(mainAxisSize: MainAxisSize.min, children: [
            ValueListenableBuilder<int>(
              valueListenable: ui.playheadFrame,
              builder: (context, frame, _) => timelineChromeControl(
                  t,
                  TimeReadout(
                    key: const ValueKey('ctl-timecode'),
                    frame: frame,
                    format: (f) => timecodeOfRate(f, fpsNum, fpsDen),
                    widthChars: timecodeChars(fpsNum, fpsDen),
                    style: clockFace,
                    parse: (text) => framesOfTimecode(text, fpsNum, fpsDen),
                    onCommit: ui.scrubTo,
                    minFrame: 0,
                    maxFrame: lastFrame,
                    tooltip: l10n.tipPlayheadTime,
                    well: true,
                  )),
            ),
            const SizedBox(width: outlineGap),
            LumitTooltip(
              message: l10n.cutTrackHeightWheel,
              child: HouseSlider(key: const ValueKey('ctl-track-height'),
                width: 62, showValue: false, value: _heightScale,
                min: cutTrackMinScale, max: cutTrackMaxScale, onChanged: _zoomTracks),
            ),
            const SizedBox(width: outlineGap),
            if (!kIsWeb) _micStatus(t),
          ]);
          return Row(children: [
            ConstrainedBox(
              constraints: BoxConstraints(
                  maxWidth: max(0.0, bounds.maxWidth - _stripCell)),
              child: EdgeFade(
                child: SingleChildScrollView(
                  scrollDirection: Axis.horizontal,
                  reverse: true,
                  child: leading,
                ),
              ),
            ),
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
                    for (final each in switches.skip(1))
                      item(each, seam: each.key == 'ctl-ripple'),
                  ],
                ),
              ),
            ),
          ]);
        }),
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
    return SizedBox(
      width: width,
      child: Stack(children: [
        Positioned.fill(child: _outlineColumn(t, ui, comp, heights)),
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
                    width: 2, color: t.accent.withValues(alpha: lit)),
              ),
            ),
          ),
        ),
      ]),
    );
  }

  Widget _outlineColumn(LumitTheme t, LumitUiState ui,
      CompositionReference comp, List<double> heights) {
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
        Expanded(child: _trackPanes(t, 'outline', (pane) {
          final controller = pane.audio ? _audioOutline : _vOutline;
          return SingleChildScrollView(
            controller: controller, reverse: pane.fromBottom,
            child: ConstrainedBox(
              constraints: BoxConstraints(minHeight: pane.height),
              child: Listener(
                behavior: HitTestBehavior.translucent,
                onPointerSignal: (e) => _timelineWheel(e, _laneAxis, outline: true),
                onPointerDown: (e) {
                  if (e.buttons != kSecondaryMouseButton ||
                      e.pointer == cutMixMenuPointer) {
                    return;
                  }
                  final row = cutTrackAt(_tracks, e.localPosition.dy - pane.shift, _tops);
                  if (row == null || row < pane.first || row >= pane.end) {
                    _insertMenu(ui, e.position);
                  } else {
                    _headMenu(t, _tracks[row], e.position);
                  }
                },
                child: Stack(children: [
                  Padding(padding: EdgeInsets.only(top: pane.leading),
                    child: LazyBlocks(
                      key: ValueKey(pane.audio ? 'ctl-audio-outline-blocks' : 'ctl-outline-blocks'),
                      controller: controller,
                      heights: heights.sublist(pane.first, pane.end),
                      viewport: pane.viewport,
                      bottomExtent: pane.fromBottom ? pane.extent : null,
                      leadingInset: pane.leading,
                      builder: (context, local) {
                        final i = pane.first + local;
                        final track = _tracks[i];
                        final properties = _propertyRows!.properties(track.id);
                        final head = _trackHead(t, ui, comp, track, _heightOf(track));
                        if (properties.isEmpty) return head;
                        return Column(children: [
                          head,
                          SingleChildScrollView(scrollDirection: Axis.horizontal, child: SizedBox(
                            width: max(_propertyOutlineWidth, _outlineWidth),
                            child: Column(
                              crossAxisAlignment: CrossAxisAlignment.stretch,
                              children: [
                                for (final row in properties) ...[
                                  SizedBox(
                                    key: ValueKey(foldRowPath(track.id, row)),
                                    height: _propertyRows!.rowHeight(track.id, row),
                                    child: _propertyRows!.outline(track.id, row),
                                  ),
                                  if (_propertyRows!.artworkBelow(track.id, row)
                                      case final artwork?)
                                    artwork,
                                ],
                              ],
                            ),
                          )),
                        ]);
                      },
                    ),
                  ),
                  Positioned.fill(child: IgnorePointer(child: CustomPaint(
                    painter: _SeamsPainter(tops: _tops.sublist(pane.first, pane.end + 1),
                        colour: rowSeamColour(t), scrolled: -pane.shift),
                  ))),
                  ValueListenableBuilder<int?>(
                    valueListenable: _reorderTo,
                    builder: (context, to, _) {
                      final from = _reorderFrom;
                      if (to == null || from == null || to == from ||
                          to < pane.first || to >= pane.end) {
                        return const SizedBox.shrink();
                      }
                      final y = to > from ? _tops[to + 1] : _tops[to];
                      return Positioned(left: 0, right: 0, top: y + pane.shift - 1,
                          height: 2, child: IgnorePointer(child: ColoredBox(color: t.accent)));
                    },
                  ),
                ]),
              ),
            ),
          );
        })),
        if (widget.audio) _master.outline(t, ui, comp),
        SizedBox(height: t.density.secondaryRow),
      ],
    );
  }

  (double, double)? _dividerStart;

  void _finishDivider() {
    _dividerStart = null;
    _ui?.workspace.settingsChanged();
  }

  List<CutTrackPane> _panes(double height) => cutTrackPanes(
      _tops, _anyOrder ? 0 : cutPictureCount(_tracks), height,
      _settings.cutVideoFraction, pictureLeading: _pictureFoldLeading);

  void _showLayer(UuidValue layer) {
    final id = layer.toString();
    final row = _tracks.indexWhere((track) => track.id == id);
    if (row < 0 || _laneHeight <= 0 || row + 1 >= _tops.length) return;
    final pane = _panes(_laneHeight).firstWhere((p) => p.first <= row && row < p.end);
    final scroll = pane.audio ? _audioLane : _vLane;
    final position = positionOf(scroll);
    if (position == null || !position.hasContentDimensions) return;
    final top = pane.contentTop(position.pixels);
    final start = _tops[row];
    final end = start + min(_heightOf(_tracks[row]), pane.viewport);
    final next = min(start, max(top, end - pane.viewport));
    if (next == top) return;
    final pixels = pane.pixelsForTop(next)
        .clamp(position.minScrollExtent, position.maxScrollExtent);
    scroll.jumpTo(pixels);
  }

  double _foldHeaderTop(int index, String? path) {
    final track = _tracks[index];
    final top = path == null ? null : _propertyRows!.propertyTop(track.id, path);
    if (top == null) return _tops[index];
    return _tops[index] + _heightOf(track) + top;
  }

  void _holdFoldHeader(String id, String? path) {
    final index = _tracks.indexWhere((track) => track.id == id);
    if (index < 0 || _laneHeight <= 0) return;
    final pane = _panes(_laneHeight).firstWhere((p) => p.first <= index && index < p.end);
    final controller = pane.audio ? _audioLane : _vLane;
    final pixels = positionOf(controller)?.pixels;
    if (pixels == null) return;
    _foldAnchor = (layer: id, path: path, extent: pane.extent,
        y: _foldHeaderTop(index, path) - pane.contentTop(pixels));
  }

  void _restoreFoldHeader() {
    final anchor = _foldAnchor;
    if (anchor == null) return;
    _foldAnchor = null;
    final index = _tracks.indexWhere((track) => track.id == anchor.layer);
    if (index < 0) return;
    bool contains(CutTrackPane p) => p.first <= index && index < p.end;
    var pane = _panes(_laneHeight).firstWhere(contains);
    final top = _foldHeaderTop(index, anchor.path) - anchor.y;
    if (pane.fromBottom) {
      final leading = pane.extent > anchor.extent
          ? max(0.0, pane.origin - top)
          : 0.0;
      if (leading != _pictureFoldLeading) {
        _pictureFoldLeading = leading;
        pane = _panes(_laneHeight).firstWhere(contains);
      }
    }
    final pixels = pane.pixelsForTop(top).clamp(0.0, pane.scrollExtent);
    for (final controller in pane.audio ? [_audioLane, _audioOutline] : [_vLane, _vOutline]) {
      controller.holdPixels(pixels);
    }
  }

  Widget _trackPanes(LumitTheme t, String part, Widget Function(CutTrackPane) build) =>
      LayoutBuilder(
        key: part == 'lanes' ? _laneContent : null,
        builder: (context, box) {
          final height = box.maxHeight;
          final panes = _panes(height);
          if (part == 'lanes' && _laneHeight != height) {
            _laneHeight = height;
            _queueRefresh();
          }
          Widget content(CutTrackPane pane) {
            final child = build(pane);
            if (part == 'gutter') return child;
            return Listener(
              behavior: HitTestBehavior.translucent,
              onPointerMove: (event) {
                if (event.buttons != kMiddleMouseButton) return;
                _scrollBy(_hLane, -event.delta.dx);
                _scrollBy(pane.audio ? _audioLane : _vLane,
                    pane.fromBottom ? event.delta.dy : -event.delta.dy);
              },
              child: child,
            );
          }
          if (panes.length == 1) return content(panes.first);
          final video = panes.first, audio = panes.last;
          final handle = audio.top - video.viewport;
          return Column(crossAxisAlignment: CrossAxisAlignment.stretch, children: [
            SizedBox(height: video.viewport, child: content(video)),
            SizedBox(height: handle, child: MouseRegion(
              cursor: SystemMouseCursors.resizeUpDown,
              child: GestureDetector(
                key: ValueKey('ctl-divider-$part'),
                behavior: HitTestBehavior.opaque,
                dragStartBehavior: DragStartBehavior.down,
                onVerticalDragStart: (d) => _dividerStart = (d.globalPosition.dy, video.viewport),
                onVerticalDragUpdate: (d) {
                  final start = _dividerStart;
                  if (start == null || height == handle) return;
                  final free = height - handle, margin = min(24.0, free / 2);
                  final pixels = (start.$2 + d.globalPosition.dy - start.$1)
                      .clamp(margin, free - margin);
                  setState(() => _settings.cutVideoFraction = pixels / free);
                  _queueRefresh();
                },
                onVerticalDragCancel: _finishDivider,
                onVerticalDragEnd: (_) => _finishDivider(),
                child: ColoredBox(color: t.surface1, child: Stack(alignment: Alignment.center, children: [
                  Container(height: 1, color: t.hairlineStrong),
                  if (part == 'outline') Container(width: 24, height: 3,
                      decoration: BoxDecoration(color: t.textSecondary,
                          borderRadius: BorderRadius.circular(2))),
                ])),
              ),
            )),
            Expanded(child: content(audio)),
          ]);
        },
      );

  void _reorderStart(CutTrack track) {
    _reorderFrom = _tracks.indexOf(track);
    _reorderTravel = 0;
    _reorderTo.value = _reorderFrom;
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
    _reorderFrom = null;
    _reorderTo.value = null;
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
        child: HoverMark(
          builder: (context, lit) => GestureDetector(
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
          child: SizedBox(
            width: switchCellWidth,
            height: height,
            child: Center(
              // A switch as it usually stands recedes, so the one that isn't
              // reads at a glance down the column.
              child: glyph.LumitIcon(on ? mark : offMark,
                  size: iconSize,
                  colour: on == _usuallyOn(which)
                      ? Color.lerp(t.textMuted, t.textSecondary, lit)!
                      : t.textPrimary),
            ),
          ),
          ),
        ),
      );

  /// A track's head: its name, and the switches its kind can use. A press on
  /// the name picks the layer, so the Effect controls panel follows it.
  Widget _trackHead(LumitTheme t, LumitUiState ui, CompositionReference comp,
      CutTrack track, double height) {
    final head = SizedBox(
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
                    child: Container(height: 2, color: t.accent),
                  ),
                ),
              ),
            ),
          ),
        ),
      ]),
    );
    if (!track.below) return head;
    return ValueListenableBuilder<String?>(
      valueListenable: _dropOn,
      child: head,
      builder: (context, target, child) => DecoratedBox(
        position: DecorationPosition.foreground,
        decoration: target == track.id
            ? BoxDecoration(border: Border.all(color: t.accent))
            : const BoxDecoration(),
        child: child,
      ),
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
            comp: comp,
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
          onVerticalDragStart: track.kind == CutTrackKind.layerSound
              ? null
              : (_) => _reorderStart(track),
          onVerticalDragUpdate: track.kind == CutTrackKind.layerSound
              ? null
              : (d) => _reorderBy(d.delta.dy),
          onVerticalDragEnd: track.kind == CutTrackKind.layerSound
              ? null
              : (_) => _reorderEnd(),
          onVerticalDragCancel: () => _reorderTo.value = null,
          child: Listener(
            behavior: HitTestBehavior.opaque,
            // The track itself: its clips are let go, so Effect controls
            // shows the track's own stack.
            onPointerDown: (event) {
              if (event.buttons == kMiddleMouseButton) return;
              _propertyRows?.leaveProperties();
              if (_selected.isNotEmpty) setState(() => _selected = {});
              _headPicked = true;
              ui.setSelection([track.entry.layer]);
            },
            child: child,
          ),
        );
    final row = Row(children: [
          if (track.kind != CutTrackKind.layerSound)
            timelineLayerTwirl(t, track.id, _propertyRows!.isOpen(track.id), () => _propertyRows!.toggleLayer(track.id)),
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
          if (track.pictureCarriesAudio)
            _switch(t, comp, track, 'audible', s.audible,
                BridgeLayerSwitch.audible,
                mark: LumitIcons.audio,
                offMark: LumitIcons.muted,
                height: top,
                tip: s.audible ? l10n.switchAudible : l10n.switchMuted),
          if (track.kind == CutTrackKind.picture &&
              (_outlineWidth >= 150 || s.solo))
            _switch(t, comp, track, 'solo', s.solo, BridgeLayerSwitch.solo,
                mark: LumitIcons.solo,
                offMark: LumitIcons.solo,
                height: top,
                tip: s.solo ? l10n.switchSoloed : l10n.switchSolo),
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
        builder: (context, picked, child) => DecoratedBox(
          decoration: BoxDecoration(
            color: picked.any((l) =>
                    l.internallayerId == track.entry.layer.internallayerId)
                ? rowSelectionFill(t)
                : null,
          ),
          child: child,
        ),
        child: Padding(
          padding: const EdgeInsets.only(right: 4),
          child: Row(children: [
            Container(
              key: ValueKey<String>('ctl-label-${track.id}'),
              width: 4,
              color: track.below ? timelineAudioTint(t, info.label) : t.labelColour(info.label),
            ),
            const SizedBox(width: outlineGap),
            Expanded(
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  SizedBox(height: top, child: row),
                  if (mix != null)
                    Expanded(child: Row(children: [
                      Expanded(child: grip(Align(
                        alignment: Alignment.topCenter,
                        child: Padding(
                            padding: const EdgeInsets.only(right: 2), child: mix),
                      ))),
                      if (_micTarget(track)) _micButton(t, ui, comp, track),
                    ])),
                ],
              ),
            ),
          ]),
        ),
      ),
    );
  }

  double _headTop(LumitTheme t) => t.density.laneRow + 2;

  /// A level or a pan written: the sound is made again, as the Mixer does.
  void _toggleMasterAutomation() => setState(() => _master.track.open = !_master.track.open);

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
    required TimelineAxis axis,
    required List<double> heights,
    required int frames,
    required double fps,
  }) =>
      Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Expanded(
            child: Row(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                Expanded(
                  child: SingleChildScrollView(
                    scrollDirection: Axis.horizontal,
                    controller: _hLane,
                    child: SizedBox(
                      width: axis.width,
                      child: _laneArea(t, ui, comp,
                          axis: axis,
                          heights: heights,
                          frames: frames,
                          fps: fps),
                    ),
                  ),
                ),
                SizedBox(
                  width: scrollGutterWidth,
                  child: Column(
                    children: [
                      Container(
                          height: t.density.ruler, color: t.timelineOutOfRange),
                      Expanded(child: _trackPanes(t, 'gutter', (pane) =>
                          GutterScrollbar(controller: pane.audio ? _audioLane : _vLane))),
                    ],
                  ),
                ),
              ],
            ),
          ),
          if (widget.audio) ..._master.lanes(t, ui, comp, axis),
          LaneBottomBar(
            zoom: _zoomMotion.target,
            maxZoom: _maxZoom,
            hScroll: _hLane,
            onZoom: _setZoom,
            onZoomLive: (z) => _setZoom(z, fly: false),
            onZoomDragStart: _zoomDragStart,
            onZoomDragEnd: _zoomDragEnd,
            perFrame: axis.perFrame,
            fps: fps,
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
    final native = ui.model.heldLayers.where((entry) =>
        entry.layer == track.entry.layer && canRetime(entry)).firstOrNull;
    return SpeedEnvelope(
      snapTargets: _snapTargets,
      magnet: _snap,
      entry: track.entry,
      comp: comp,
      axis: axis,
      hScroll: _hLane,
      fps: fps,
      fpsNum: fpsNum,
      fpsDen: fpsDen,
      onClip: true,
      shows: (clip) =>
          canRetimeClip(clip) &&
          (lines || (_speedShown[clip.id.toString()] ?? clip.retimed)),
      // A clip's fx and Pan/Crop buttons keep their clicks; the line is
      // three pixels down the track.
      blocked: (local) {
        final at = Offset(local.dx, local.dy + _tops[index] + 3);
        final hit = cutClipGrabAt(track, axis, at.dx);
        return hit != null && _badgeAt(track, index, hit.clip, at) != null;
      },
      onTapped: _speedTaps.tap,
      onPreview: (clip, keys) => previewRetimeCurve(comp, track.entry.layer,
          clipCurveClock(BridgeScalar.keyframed(keys), native ?? track.entry, clip),
          frame: ui.playheadFrame.value, scale: ui.viewerScale,
          placement: native == null ? (entry: track.entry, clip: clip) : null),
      onWrite: native == null ? null : (clip, keys) => writeLayerRetimeCurve(
          context, native, clipCurveClock(BridgeScalar.keyframed(keys), native, clip)),
      onChanged: () => _afterCut(BridgeCutResult.done),
    );
  }

  Widget _layerBar(LumitUiState ui, CompositionReference comp, CutTrack row,
      TimelineAxis axis, double fps, bool razor) {
    final entry = row.entry;
    final keys = _propertyRows!.isOpen(row.id)
        ? const <BridgeKeyframe>[] : _propertyRows!.summary(entry).keys;
    return ValueListenableBuilder<List<LayerReference>>(
      valueListenable: ui.selectedLayers,
      builder: (context, selected, _) => Bar(
        key: ValueKey('ctl-layer-bar-${row.id}'),
        comp: comp, entry: entry, axis: axis, fps: fps,
        summaryKeys: keys,
        razor: razor, razorFrameAt: _razorFrameAt,
        selected: selected.contains(entry.layer),
        playheadFrame: () => ui.playheadFrame.value,
        onSelect: () => ui.setSelection([entry.layer]),
        onRazor: (frame) {
          final targets = razorTargets([entry], frame, clicked: entry, allLayers: false);
          final result = razorCut(targets, frame);
          if (!result.cut) return;
          ui.setSelection(result.halves);
          _afterCut(BridgeCutResult.done);
        },
        onChanged: () => _afterCut(BridgeCutResult.done),
        dragPreview: _layerPreview,
        earliestFrame: 0, bounds: BarBounds.free,
        snapTargets: _snapTargets, magnet: _magnet, showName: true,
      ),
    );
  }

  Widget _laneArea(
    LumitTheme t,
    LumitUiState ui,
    CompositionReference comp, {
    required TimelineAxis axis,
    required List<double> heights,
    required int frames,
    required double fps,
  }) {
    final razor = _toolOf(ui) == CutTool.razor;
    final colours = (
      edge: t.surface0,
      picked: t.shape == ThemeShape.desk ? t.accent : t.textPrimary,
      cross: t.textSecondary,
      lift: t.textPrimary,
      // A fade's ramp in the curve colours the Audio timeline draws it in,
      // and its handle in the Audio timeline's own.
      rising: t.curve.first,
      falling: t.curve.length > 1 ? t.curve[1] : t.curve.first,
      handle: t.textSecondary,
      handleFill: t.surface1,
      drop: t.accent,
      full: t.error,
    );
    final repaint = Listenable.merge([_drag, _hLane, _pictures]);
    final blendNames = _blendLabels;
    final layerBars = razor || _toolOf(ui) == CutTool.select;
    final explicitSpeedRows = {
      for (final item in _speedShown.entries)
        if (item.value) _trackOfClip[item.key],
    };

    final lanes = RazorOverlay(
      active: razor,
      snapX: (x) => axis.xOf(_razorFrameAt(x)),
      resetSnap: _razorSnap.reset,
      mark: t.textPrimary,
      outline: t.surface0,
      child: Stack(
        children: [
          Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              ValueListenableBuilder<SnapTarget?>(
                valueListenable: _playheadCaught,
                child: TimelineCacheBar(
                    comp: comp, axis: axis, revision: _cacheRevision!),
                builder: (context, caught, cache) => TimelineRuler(
                  comp: comp,
                  axis: axis,
                  fps: fps,
                  height: t.density.ruler,
                  onSeek: (f) =>
                      ui.scrubTo(f.clamp(0, frames == 0 ? 0 : frames - 1)),
                  onMarkersChanged: _afterWrite,
                  groundRows: (close) => _rulerRows(ui, comp, close),
                  regionRows: (region, close) =>
                      _regionRows(ui, comp, region, close),
                  snapTargets: _snapTargets,
                  laneSnap: caught,
                  onPlayheadSnap: (target) => _playheadCaught.value = target,
                  magnet: _snap,
                  cache: cache,
                ),
              ),
              Expanded(
                child: _trackPanes(t, 'lanes', (pane) {
                    final controller = pane.audio ? _audioLane : _vLane;
                    return SingleChildScrollView(
                      controller: controller, reverse: pane.fromBottom,
                      child: ConstrainedBox(
                        constraints: BoxConstraints(minHeight: pane.height),
                        child: Listener(
                          onPointerSignal: (event) => _timelineWheel(event, axis),
                          child: Stack(
                            children: [
                              Positioned.fill(
                                child: ColoredBox(color: t.surface1),
                              ),
                              if (_tracks.isEmpty)
                                Positioned.fill(
                                  child: Center(
                                    child: Text(l10n.cutNoTracks,
                                        key: const ValueKey('ctl-empty'),
                                        style: t.small),
                                  ),
                                ),
                              Padding(padding: EdgeInsets.only(top: pane.leading),
                                child: LazyBlocks(
                                key: ValueKey(pane.audio ? 'ctl-audio-lane-blocks' : 'ctl-lane-blocks'),
                                controller: controller,
                                heights: heights.sublist(pane.first, pane.end),
                                viewport: pane.viewport,
                                bottomExtent: pane.fromBottom ? pane.extent : null,
                                leadingInset: pane.leading,
                                builder: (context, local) {
                                  final i = pane.first + local;
                                  if (layerBars && _tracks[i].kind == CutTrackKind.plain) {
                                    return SizedBox(height: heights[i]);
                                  }
                                  final track = _tracks[i];
                                  final spectral = _spectralTracks.contains(track.id) &&
                                      _heightOf(track) >= audioClipHeader * 2 + cutClipInset * 2;
                                  return SizedBox(height: heights[i], child: Align(alignment: Alignment.topLeft, child: RepaintBoundary(
                                  child: CustomPaint(
                                    key: ValueKey<String>(
                                        'ctl-lane-${_tracks[i].id}'),
                                    size: Size(axis.width, _heightOf(_tracks[i])),
                                    painter: CutTrackPainter(
                                      track: track,
                                      spectral: spectral,
                                      openClips: _propertyRows!.openClipPaths,
                                      layerKeyFrames: _propertyRows!.isOpen(_tracks[i].id) ||
                                          _tracks[i].kind == CutTrackKind.layerSound
                                          ? const [] : _propertyRows!.summary(_tracks[i].entry).frames,
                                      keyInk: summaryInk(t),
                                      index: i,
                                      tracks: _tracks,
                                      moveRows: _moveRows,
                                      axis: axis,
                                      fps: fps,
                                      hScroll: _hLane,
                                      selected: _selected,
                                      currentSelection: () => _selected,
                                      drag: _drag,
                                      hover: _hover,
                                      overClip: _overClip,
                                      strips: _strips,
                                      sourceWaves: _sourceWaves,
                                      soundOnPicture: _soundOnPicture,
                                      compGlyph: _compGlyph,
                                      linkGlyph: _linkGlyph,
                                      nameOf: _nameOf,
                                      transitionNames: _transitionNames,
                                      handles: _toolOf(ui) == CutTool.select,
                                      dropOn: _dropOn,
                                      gain: _gainLive,
                                      blendNames: blendNames,
                                      colours: (
                                        label: t.labelColour(
                                            _tracks[i].entry.info.label),
                                        soundLabel: timelineAudioTint(
                                            t, _tracks[i].entry.info.label),
                                        labels: t.labels,
                                        edge: colours.edge,
                                        picked: colours.picked,
                                        cross: colours.cross,
                                        lift: colours.lift,
                                        rising: colours.rising,
                                        falling: colours.falling,
                                        handle: colours.handle,
                                        handleFill: colours.handleFill,
                                        drop: colours.drop,
                                        full: colours.full,
                                      ),
                                      radius: clipRadius(t),
                                      repaint: Listenable.merge([
                                        repaint,
                                        _rowFeedback.putIfAbsent(_tracks[i].id, () => ValueNotifier(0)),
                                        _sourceWaves.animationFor(_tracks[i].id),
                                      ]),
                                    ),
                                    child: spectral
                                        ? _spectrum(track, axis, fps, _heightOf(track))
                                        : null,
                                  ),
                                )));
                                },
                              )),
                              Positioned.fill(
                                child: IgnorePointer(
                                  child: CustomPaint(
                                    painter: _SeamsPainter(
                                      tops: _tops.sublist(pane.first, pane.end + 1),
                                      scrolled: -pane.shift,
                                      colour: rowSeamColour(t),
                                    ),
                                  ),
                                ),
                              ),
                              ValueListenableBuilder<Rect?>(
                                valueListenable: _marquee,
                                builder: (context, rect, _) => rect == null
                                    ? const SizedBox.shrink()
                                    : Positioned.fromRect(
                                        rect: rect.shift(Offset(0, pane.shift)), child: const MarqueeBox()),
                              ),
                              TimelineTimeSelection(axis: axis, ui: ui, preview: _rangePreview),
                              ValueListenableBuilder<CutLanding?>(
                                valueListenable: _landing,
                                builder: (context, landing, _) =>
                                    landing == null ||
                                        (landing.track ?? _tracks.length) < pane.first ||
                                        (landing.track != null && landing.track! >= pane.end) ||
                                        (landing.track == null && pane.end != _tracks.length)
                                        ? const SizedBox.shrink()
                                        : _landingBox(t, axis, landing, pane.shift),
                              ),
                              ValueListenableBuilder<SnapTarget?>(
                                valueListenable: _playheadCaught,
                                builder: (context, target, _) {
                                  if (target == null || target.layerId == null) {
                                    return const SizedBox.shrink();
                                  }
                                  final row = _tracks.indexWhere((track) => track.id == target.layerId);
                                  if (row < pane.first || row >= pane.end) return const SizedBox.shrink();
                                  final clip = target.clipId == null ? null : _tracks[row].clip(target.clipId!);
                                  final atEnd = target.kind == SnapKind.layerOut ||
                                      (clip != null && target.frame == clip.endFrame.toDouble());
                                  return Positioned(
                                    key: const ValueKey('ctl-latched-edge'),
                                    left: axis.xOf(target.frame) + (atEnd ? -5 : 1),
                                    top: _tops[row] + pane.shift + cutClipInset,
                                    height: max(1.0, heights[row] - 2 * cutClipInset),
                                    width: 4,
                                    child: IgnorePointer(child: ColoredBox(
                                      color: t.textPrimary.withValues(alpha: 0.48),
                                    )),
                                  );
                                },
                              ),
                              ValueListenableBuilder<SnapTarget?>(
                                valueListenable: _caught,
                                builder: (context, caught, _) {
                                  if (caught == null) return const SizedBox.shrink();
                                  final press = _press;
                                  final row = press?.track;
                                  final trimming = row != null &&
                                      row >= pane.first &&
                                      row < pane.end &&
                                      press!.grab != BarGrab.move &&
                                      press.fade == null;
                                  return Positioned(
                                    key: const ValueKey<String>('ctl-snap-caught'),
                                    left: axis.xOf(caught.frame) - 2.5,
                                    top: 0,
                                    bottom: 0,
                                    width: 5,
                                    child: IgnorePointer(
                                      child: Stack(
                                        children: [
                                          Positioned(
                                            left: 2,
                                            width: 1,
                                            top: 0,
                                            bottom: 0,
                                            child: ColoredBox(color: t.accent),
                                          ),
                                          if (trimming)
                                            Positioned(
                                              left: 0,
                                              right: 0,
                                              top: _tops[row] + pane.shift + cutClipInset,
                                              height: max(1.0, heights[row] - 2 * cutClipInset),
                                              child: TimelineTrimSnapMark(theme: t),
                                            ),
                                        ],
                                      ),
                                    ),
                                  );
                                },
                              ),
                              ValueListenableBuilder<
                                  ({Offset at, int row, String text})?>(
                                valueListenable: _hint,
                                builder: (context, hint, _) {
                                  if (hint == null || hint.row < pane.first || hint.row >= pane.end) {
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
                                            _tops.length - 1)] + pane.shift +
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
                                        _hoverAt(e.localPosition - Offset(0, pane.shift), ui),
                                    onExit: (_) {
                                      _hover.value = null;
                                      _overClip.value = null;
                                    },
                                    child: child,
                                  ),
                                  child: Listener(
                                    key: ValueKey(pane.audio ? 'ctl-audio-lane-pointer' : 'ctl-lane-pointer'),
                                    behavior: HitTestBehavior.opaque,
                                    onPointerDown: (e) => _down(e, ui),
                                    onPointerMove: _move,
                                    onPointerUp: (e) => _up(e, ui),
                                    onPointerCancel: (_) => _cancel(),
                                  ),
                                ),
                              ),
                              if (layerBars && _tracks.skip(pane.first).take(pane.end - pane.first).any((row) => row.kind == CutTrackKind.plain))
                                Padding(
                                  padding: EdgeInsets.only(top: pane.leading),
                                  child: LazyBlocks(
                                    controller: controller,
                                    heights: heights.sublist(pane.first, pane.end),
                                    viewport: pane.viewport,
                                    bottomExtent: pane.fromBottom ? pane.extent : null,
                                    leadingInset: pane.leading,
                                    builder: (context, local) {
                                      final i = pane.first + local;
                                      final row = _tracks[i];
                                      if (row.kind != CutTrackKind.plain) return SizedBox(height: heights[i]);
                                      return SizedBox(
                                        height: heights[i], width: axis.width,
                                        child: Align(alignment: Alignment.topLeft, child: SizedBox(width: axis.width, height: _heightOf(row),
                                          child: _layerBar(ui, comp, row, axis, fps, razor))),
                                      );
                                    },
                                  ),
                                ),
                              // Each picture clip's speed, drawn across it and
                              // taken hold of there, as Vegas draws velocity.
                              // Above the lanes' pointer, but only a line or a
                              // point takes a press: the rest falls through.
                              for (var i = pane.first; i < pane.end; i++)
                                if (_tracks[i].kind == CutTrackKind.picture &&
                                    _tracks[i].clips.isNotEmpty &&
                                    (_speedLines || _tracks[i].hasRetime || explicitSpeedRows.contains(i)) &&
                                    _toolOf(ui) == CutTool.select)
                                  Positioned(
                                    key: ValueKey<String>(
                                        'ctl-speed-${_tracks[i].id}'),
                                    left: 0,
                                    width: axis.width,
                                    top: _tops[i] + pane.shift + 3,
                                    height: max(0, _heightOf(_tracks[i]) - 6),
                                    // Its own layer, so a readout or a box
                                    // moving over the lanes repaints none of
                                    // the lines.
                                    child: RepaintBoundary(
                                      child: _speedLine(ui, comp, _tracks[i],
                                          axis: axis, fps: fps),
                                    ),
                                  ),
                              // A sound row's volume and pan, as Vegas's track
                              // envelopes: lines across the whole row, over
                              // the clips, taking only presses on themselves.
                              for (var i = pane.first; i < pane.end; i++)
                                if (_tracks[i].below &&
                                    _heightOf(_tracks[i]) > 36 &&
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
                                        top: _tops[i] + pane.shift + cutFadeHandleHeight,
                                        height: _heightOf(_tracks[i]) -
                                            cutFadeHandleHeight -
                                            2,
                                        child: RepaintBoundary(
                                          child: VolumeBand(
                                            entry: _tracks[i].entry,
                                            axis: axis,
                                            fps: fps,
                                            fpsNum: ui.model.fpsExact.$1,
                                            fpsDen: ui.model.fpsExact.$2,
                                            barShift: 0,
                                            rowHeight: _heightOf(_tracks[i]) - cutFadeHandleHeight - 2,
                                            onChanged: _afterSound,
                                            kind: kind,
                                            snapTargets: _snapTargets,
                                            magnet: _snap,
                                            onHide: () => _toggleEnvelope(kind,
                                                on: [_tracks[i]]),
                                          ),
                                        ),
                                      ),
                              if (_propertyRows!.expanded)
                                Padding(padding: EdgeInsets.only(top: pane.leading), child: LazyBlocks(
                                  controller: controller, heights: heights.sublist(pane.first, pane.end),
                                  viewport: pane.viewport,
                                  bottomExtent: pane.fromBottom ? pane.extent : null,
                                  leadingInset: pane.leading,
                                  builder: (context, local) {
                                    final track = _tracks[pane.first + local];
                                    return Column(children: [
                                      SizedBox(height: _heightOf(track)),
                                      if (_propertyRows!.properties(track.id).isNotEmpty)
                                        _propertyRows!.lanes(track.id, axis, _snap, _snapTargets),
                                    ]);
                                  },
                                )),
                            ],
                          ),
                        ),
                      ),
                    );
                  }),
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
                              color: t.accent.withValues(alpha: 0.14)),
                        ),
                      ]),
              ),
            ),
          ),
          PlayheadOverlay(playhead: ui.playheadFrame, xOf: axis.xOf),
        ],
      ),
    );
    return MouseRegion(
      onHover: (event) {
        _cursorX = event.localPosition.dx;
        if (!HardwareKeyboard.instance.physicalKeysPressed.contains(_scrubKey)) {
          _endCursorScrub();
        }
        _scrubAtCursor(ui);
      },
      onExit: (_) {
        _cursorX = null;
        if (_scrubKey != null) {
          _laneSnap.begin(null);
          _playheadCaught.value = null;
        }
      },
      child: lanes,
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
