// The Dart-side read model: the fronted comp as the panels draw it.
//
// In plain terms: every question a panel used to ask the engine while drawing
// — layer names, switches, bar positions, effect values — is answered from
// this one held copy instead. The copy is refreshed by ONE bridge call
// (`readTimeline`), and only when the engine says the document changed. So a
// rebuild costs no bridge calls at all, and pure-interface changes (selecting
// a layer, moving the playhead) never touch the engine to redraw.
//
// The model is plain data. Edits still go through the reference handles —
// this holds what to *show*, never what to *do*.

import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter/scheduler.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/composition/timeline_model.dart';
import 'timeline_update.dart';
import 'clip_key_times.dart';
import 'timecode.dart' show timecodeOfRateSigned;
import 'timeline_media.dart';
import 'comp_time.dart' show rememberRuler;
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/model.dart' show modelReads;
import 'package:lumit_flutter/src/rust/lib.dart';
import 'package:uuid/uuid.dart';

class CompModel extends ChangeNotifier {
  CompositionReference? _comp;
  BridgeCompModel? _model;
  final media = TimelineMedia();
  List<BridgeLayerEntry>? _cutLayers;

  /// The engine revision [_model] was read at, or null before the first read.
  /// Comparing it per read is what makes every rebuild honest: a widget that
  /// rebuilds for any reason sees the current document, exactly as when every
  /// widget re-read the engine itself — for one call instead of dozens.
  int? _revision;
  (int, int)? _workArea;
  bool _isTemplate = false;

  int get heldDurationFrames => _model?.durationFrames.toInt() ?? 0;
  bool get heldIsTemplate => _model != null && _isTemplate;
  ({int start, int end, bool whole}) get heldWorkArea {
    final duration = heldDurationFrames;
    if (_model != null && _workArea != null) {
      final (start, end) = _workArea!;
      if (start < duration && end > start && end > 0) {
        return (start: start.clamp(0, duration - 1), end: end.clamp(1, duration),
            whole: start <= 0 && end >= duration);
      }
    }
    return (start: 0, end: duration < 1 ? 1 : duration, whole: true);
  }

  /// The revision listeners were last told about. A getter re-reads without
  /// telling anyone, so after an undo the new revision may already be read
  /// by the time the change event lands. The graph canvases keep their own
  /// copy and still need telling.
  int? _told;

  /// The frame [_freshen] last asked the engine for its revision in.
  ///
  /// Asking is itself a bridge call, and a rebuild reads several getters —
  /// layers, duration, rate — each of which used to ask for itself. Twirling
  /// one layer open cost a dozen. The document cannot move part-way through a
  /// frame we are drawing, so one question per frame answers all of them; an
  /// edit made between frames calls [refresh] anyway, which forces a re-read.
  Duration? _checkedIn;

  /// The layers of the fronted comp, top of the stack first. Empty when no
  /// comp is fronted (panels then show their placeholder anyway).
  List<BridgeLayerEntry> get layers {
    _freshen();
    return heldLayers;
  }

  List<BridgeLayerEntry> layersFor(CompositionReference comp) =>
      comp == _comp ? layers : comp.layerOverview();

  List<BridgeLayerEntry> get cutLayers {
    _freshen();
    return heldCutLayers;
  }

  /// The comp's **layer groups**, already resolved by the engine to the
  /// run each one draws over, with its combined span and its switch faces.
  /// Empty for a comp nobody has grouped, which is every comp until Ctrl+G.
  List<BridgeLayerGroup> get groups {
    _freshen();
    return _model?.groups ?? const [];
  }

  int get durationFrames {
    _freshen();
    return heldDurationFrames;
  }

  /// The comp's rate as a plain number — what maps seconds onto the time
  /// axis (the waveform lane) without a bridge call per paint. 60 before any
  /// model has loaded, so nothing divides by zero.
  double get fps {
    _freshen();
    final fps = _model?.fps ?? 60.0;
    return fps > 0 ? fps : 60.0;
  }

  /// The comp's exact rate, for the timecode readout: 29.97 must count 30
  /// frames a second, which the plain [fps] double cannot say (docs/14 §2).
  (int, int) get fpsExact {
    _freshen();
    final m = _model;
    return m == null ? (60, 1) : (m.fpsNum, m.fpsDen);
  }

  /// The frame the comp's clock reads at its first frame: its Start
  /// timecode. Every clock face adds it to the frame it shows.
  int get startFrame {
    _freshen();
    return _model?.startFrame.toInt() ?? 0;
  }

  /// Whether the comp's master motion-blur shutter is on — what the
  /// Timeline's master button draws. Writes go through
  /// `CompositionReference.setMotionBlurEnabled`.
  bool get motionBlurEnabled {
    _freshen();
    return _model?.motionBlurEnabled ?? false;
  }

  /// The engine revision the held model was read at, or null before the first
  /// read. What a panel caching something *derived* from the model compares
  /// against: the cache is good for as long as this number is, and an edit
  /// moves it. Reading it freshens the model first, so it never reports a
  /// revision older than what the caller is about to draw.
  int? get revision {
    _freshen();
    return _revision;
  }

  /// The comp's background colour off the held copy, scene-linear RGBA, or
  /// null before the first read. For the Viewer bar's swatch, which rebuilds
  /// on every arriving frame: the colour rides in the model rather than being
  /// asked for per rebuild. Writes go through
  /// `CompositionReference.setBackground`; the change refreshes this model.
  F32Array4? get heldBackground => _model?.background;

  /// The copy in hand, and the revision it was read at, **without asking the
  /// engine anything**.
  ///
  /// For the paint path, and only for it. Every getter above checks with the
  /// engine that the document has not moved — once per frame while a frame is
  /// being built, and *every time* outside one, which is where pointer handlers
  /// run. That check is a bridge call, so a tool that redraws as the mouse
  /// moves was asking whether the document had changed at the rate the mouse
  /// reports, and the answer was always no: moving a mouse changes no document.
  ///
  /// Drawing never needs the check. A change refreshes this model and notifies,
  /// and everything that draws from it is listening — so a paint that used the
  /// held copy is repainted from the new one the moment there is one. Code that
  /// has just *committed* an edit and wants to read it back keeps the checking
  /// getters above.
  List<BridgeLayerEntry> get heldLayers => _model?.layers ?? const [];
  List<BridgeLayerEntry> get heldCutLayers => _cutLayers ?? heldLayers;
  int? get heldRevision => _revision;

  String heldTimecode(int frame) {
    final m = _model;
    return timecodeOfRateSigned(frame + (m?.startFrame.toInt() ?? 0),
        m?.fpsNum ?? 60, m?.fpsDen ?? 1);
  }
  List<BridgeLayerGroup> get heldGroups => _model?.groups ?? const [];

  /// The comp's rate from the copy in hand, on the same terms — what turns a
  /// playhead frame into seconds while a paint is running, which is where a
  /// keyed shape modifier has to be read.
  double get heldFps {
    final fps = _model?.fps ?? 60.0;
    return fps > 0 ? fps : 60.0;
  }

  /// Whether the fronted comp is a **node graph**: boxes and wires in place of
  /// a layer stack (docs/impl/node-graph-comp.md §4.1).
  ///
  /// It rides the model rather than being asked for, so the Timeline, the
  /// Graph panel and the project row read the one fact off an answer they
  /// already hold. False for a layer comp and for no comp at all.
  bool get isNodeGraph {
    _freshen();
    return _model?.isNodeGraph ?? false;
  }

  /// The same from the copy in hand, for a build that runs as the pointer
  /// moves.
  bool get heldIsNodeGraph => _model?.isNodeGraph ?? false;

  /// The comp this model is bound to has gone — deleted, or undone out of
  /// existence — rather than merely being empty. A comp that is *there* always
  /// reads as a model, even with no layers in it, so the pair below says
  /// exactly one thing: something is fronted, and the engine has never heard
  /// of it. Whoever fronted it is the one that has to move on ([_freshen]
  /// already refuses to throw), and this is how they find out for free.
  bool get compGone => _comp != null && _model == null;

  bool holds(CompositionReference comp, int revision) =>
      _comp == comp && _revision == revision;

  void animationReady(CompositionReference comp, int revision) {
    if (holds(comp, revision)) notifyListeners();
  }

  int? _firstFrame;

  void bind(CompositionReference? comp) {
    if (_comp != comp) {
      media.clear();
      _controls.clear();
      _model = null;
      _placements = null;
      _cutLayers = null;
      _revision = null;
      _told = null;
      _reading?.cancel();
      _reading = null;
    }
    _comp = comp;
    refresh();
    if (comp != null) {
      _firstFrame ??= SchedulerBinding.instance.scheduleFrameCallback((_) {
        _firstFrame = null;
        refreshIfMoved();
      });
    }
  }

  /// Re-read the whole model — one bridge call — and repaint whoever listens.
  ///
  /// Called by panels right after they commit an op, so their own edit is on
  /// screen without waiting for the change stream's round trip.
  void refresh() {
    _checkedIn = null;
    _freshen(explicit: true);
    _told = _revision;
    notifyListeners();
  }

  /// Re-read **only if the document is actually somewhere this model has not
  /// been**, and say nothing when it is not.
  ///
  /// What the engine's change stream calls. A panel that commits its own op
  /// calls [refresh] the moment it commits — that is the wave that puts the
  /// edit on screen — and the stream's event for the *same* revision then
  /// arrived a turn later and set the whole thing off again: every panel
  /// rebuilt twice for one click, and the second wave found nothing new to
  /// draw. One refresh per revision is the rule
  /// (docs/impl/ui-performance.md §4.5); a change nobody in Dart caused — an
  /// undo, a recovery, the engine's own edit — still moves the number, so it
  /// still refreshes and still notifies.
  void refreshIfMoved({bool sourcesChanged = false}) {
    _checkedIn = null;
    _freshen(explicit: true, sourcesChanged: sourcesChanged);
    if (_revision == _told) return;
    _told = _revision;
    notifyListeners();
  }

  final _controls = <Object, Set<UuidValue>>{};
  bool _readScheduled = false;
  Set<UuidValue> get _visibleControls =>
      {for (final ids in _controls.values) ...ids};

  void showControls(Object owner, Set<UuidValue> ids) {
    if (ids.isEmpty) {
      _controls.remove(owner);
      return;
    }
    if (setEquals(_controls[owner], ids)) return;
    _controls[owner] = ids;
    if (_model == null || !ids.any(_missing)) return;
    final binding = SchedulerBinding.instance;
    if (binding.schedulerPhase != SchedulerPhase.persistentCallbacks) {
      _loadControls();
      return;
    }
    if (_readScheduled) return;
    _readScheduled = true;
    binding.addPostFrameCallback((_) {
      _readScheduled = false;
      if (_controls.isNotEmpty) _loadControls();
    });
  }

  bool _missing(UuidValue id) =>
      placement(id.toString())?.clip.controlsLoaded == false;

  void _loadControls() {
    final needed = _visibleControls.where(_missing).toList();
    if (needed.isEmpty) return;
    _checkedIn = null;
    _freshen(explicit: true, reveal: needed);
    _told = _revision;
    notifyListeners();
  }

  void _freshen(
      {bool explicit = false,
      bool sourcesChanged = false,
      List<UuidValue> reveal = const []}) {
    final comp = _comp;
    if (comp == null) {
      _model = null;
      _placements = null;
      _cutLayers = null;
      return;
    }
    // Between frames there is no timestamp to group by — and a read there is
    // usually code checking its own edit landed — so those always ask.
    final binding = SchedulerBinding.instance;
    if (!explicit &&
        binding.schedulerPhase == SchedulerPhase.persistentCallbacks) {
      return;
    }
    final frame = binding.schedulerPhase == SchedulerPhase.idle
        ? null
        : binding.currentFrameTimeStamp;
    if (frame != null && frame == _checkedIn && _model != null) return;
    _checkedIn = frame;
    try {
      if (_model != null &&
          reveal.isEmpty &&
          comp.documentRevision() == _revision) {
        if (sourcesChanged) {
          media.read(comp, heldLayers, notifyListeners, sourcesChanged: true);
        }
        return;
      }
      // Asked before the model is, so a read landing between the two is seen.
      final update = comp.readTimeline(
          since: _revision,
          controls: BridgeTimelineControls(
              visible: _visibleControls.toList(), reveal: reveal));
      final next = mergeTimelineRead(_model, update);
      final changes = update.changes;
      if (changes == null) {
        _placements = null;
        _cutLayers = next.layers.any((entry) => entry.cutInfo != null)
            ? next.layers.map(timelineLayer).toList()
            : null;
      } else if (changes.isNotEmpty &&
          (_cutLayers != null ||
              update.model.layers.any((entry) => entry.cutInfo != null))) {
        final cut = List.of(heldCutLayers);
        for (final change in changes) {
          cut[change.index] = timelineLayer(next.layers[change.index]);
        }
        _cutLayers = cut;
      }
      final previous = _model;
      if (previous == null || changes == null || changes.any((change) {
        final was = previous.layers[change.index];
        final now = next.layers[change.index];
        return was.layer.internallayerId != now.layer.internallayerId ||
            was.info.name != now.info.name || was.info.label != now.info.label;
      })) {
        stackStamp++;
      }
      _model = next;
      if (changes != null && previous != null) {
        _placements?.update(heldCutLayers, changes,
            projected: (i) =>
                previous.layers[i].cutInfo != null ||
                next.layers[i].cutInfo != null);
      }
      rememberRuler(comp, update.markers, update.beatGrid);
      _workArea = update.workArea;
      _isTemplate = update.isTemplate;
      _revision = update.revision;
      for (final entry in update.model.layers) {
        for (final clip in (entry.cutInfo ?? entry.info).clips) {
          if (clip.sourceMap?.pendingKeys != null) {
            scheduleMicrotask(() => _projectStripKeys(comp, clip));
          }
        }
      }
      media.readRates(update);
      media.read(comp, next.layers, notifyListeners,
          sourcesChanged: sourcesChanged);
      _whileReading(update.modelReads);
    } catch (_) {
      // The comp has gone (deleted, or the project closed): an empty model,
      // not a crash — the panels show their placeholders. The revision goes
      // too, so `refreshIfMoved` tells its listeners and the shell can front
      // a comp that is still there.
      _model = null;
      _placements = null;
      _cutLayers = null;
      _revision = null;
      media.clear();
    }
  }


  int stripRevision = 0;

  Future<void> _projectStripKeys(CompositionReference comp, BridgeClip clip) async {
    bool live() => _comp == comp && identical(placement(clip.id.toString())?.clip, clip);
    if (await clip.resolveStripKeys(live) && live()) {
      stripRevision++;
      notifyListeners();
    }
  }

  int stackStamp = 0;

  /// Held while a Model layer's file is still being read, so the rows that
  /// come with the file are read again once a read lands.
  Timer? _reading;

  void _whileReading(int reads) {
    final waiting = _model?.layers.any((e) =>
            e.info.kind == BridgeLayerKind.model && e.info.modelRows == null) ??
        false;
    if (!waiting || _reading != null) return;
    _reading = Timer.periodic(const Duration(milliseconds: 300), (tick) {
      if (modelReads() == reads) return;
      tick.cancel();
      _reading = null;
      _revision = null;
      refresh();
    });
  }

  @override
  void dispose() {
    _comp = null;
    _revision = null;
    _controls.clear();
    media.clear();
    _reading?.cancel();
    if (_firstFrame case final id?) {
      SchedulerBinding.instance.cancelFrameCallbackWithId(id);
    }
    super.dispose();
  }

  TimelinePlacements? _placements;
  TimelinePlacements get placements =>
      _placements ??= TimelinePlacements(heldCutLayers);
  TimelinePlacement? placement(String id) => placements[id];

  BridgeLayerEntry? byId(UuidValue id, {bool placement = false}) {
    for (final entry in placement ? cutLayers : layers) {
      if (entry.layer.internallayerId == id) return entry;
    }
    return null;
  }
}
