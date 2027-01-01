// Everything the session holds that is not the document itself: panel focus,
// selection, playback, the Viewer's look, and the saved session. Lifted out of
// main.dart unchanged.
//
// LumitUiState is left whole. It is one ChangeNotifier with one job, and its
// parts share private fields — a class body cannot be split across part files,
// and turning its methods into extensions would change how they dispatch.

import 'dart:async';
import '../panels/media_placement.dart' show libraryPath, importLibraryFiles;
import '../src/rust/api/export.dart' show exportQueueFlush, BridgeExportSpec;
import 'export_plan.dart' show cutTo;
import 'dart:convert';
import 'dart:io' show exit;
import 'dart:math' show max;
import 'dart:ui' show AppExitResponse;

import 'package:flutter/foundation.dart'
    show ValueListenable, kIsWeb, listEquals, mapEquals, setEquals;
import 'package:flutter/material.dart';
import 'package:flutter/scheduler.dart' show Ticker;
import 'package:flutter/services.dart';
import 'package:flutter_rust_bridge/flutter_rust_bridge_for_generated.dart';
import '../panels/artwork_edit_target.dart';
import '../src/rust/api/layer/property_edit.dart';
import 'property_changes.dart';
import 'package:lumit_flutter/panels/drive_chain.dart' show addDriver;
import 'package:lumit_flutter/panels/easing_curve.dart'
    show ApplyEasing, EasingCurve;
import 'package:lumit_flutter/panels/effect_commands.dart' show isAudioPlugin;
import 'package:lumit_flutter/panels/effect_param_row_frb.dart'
    show effectLabelOf;
import 'package:lumit_flutter/panels/fx_section.dart' show FxSelection;
import 'package:lumit_flutter/panels/grade_actions.dart'
    show compShots, pickShots;
import 'package:lumit_flutter/panels/gradient_stops_popover.dart'
    show RampInHand;
import 'package:lumit_flutter/panels/graph_maths.dart' show easyEase, newKeySide;
import 'package:lumit_flutter/panels/key_ease_fields.dart' show KeyEaseClaim;
import 'package:lumit_flutter/panels/layer_fold_frb.dart'
    show RevealFilter, asOneUndoStep, effectPath;
import 'package:lumit_flutter/panels/shader_editor.dart' show InstanceHome;
import 'package:lumit_flutter/l10n/strings.dart';
import 'package:lumit_flutter/panels/viewer_camera.dart'
    show orthographic, perspective, poseOfView, viewOfPose;
import 'package:lumit_flutter/panels/viewer_picture.dart'
    if (dart.library.js_interop) 'package:lumit_flutter/panels/viewer_picture_web.dart';
import 'package:lumit_flutter/panels/viewer_texture_controller.dart';
import 'package:lumit_flutter/shell/about_window_frb.dart';
import 'usage_data.dart';
import 'timeline_selection.dart';
import 'animation_targets.dart';
import 'camera_rows.dart';
import 'media_library.dart' show MediaLibrary;
import 'drag_payloads.dart' show EffectDragData;
import 'playhead_drag.dart' show PlayheadScrub, playheadHeld;
import 'point_tracking.dart';
import 'ripple_playhead.dart';
import 'audio_plugin_editors.dart';
import 'package:lumit_flutter/shell/live_endpoint_frb.dart';
import 'package:lumit_flutter/shell/pop_out.dart'
    show NativeDisplay, NativeWindows, displaySetupOf, windowsQuitting;
import 'package:lumit_flutter/shell/welcome_frb.dart' show projectDisplayName;
import 'package:lumit_flutter/src/rust/api/assets.dart'
    show BridgeTextDocument;
import 'package:lumit_flutter/src/rust/api/audio.dart'
    show audioClock, audioPause, audioSetMuted, audioSetOffsetMs, setAudioDevice;
import 'package:lumit_flutter/src/rust/api/blender.dart';
import 'package:lumit_flutter/src/rust/api/cache.dart';
import 'package:lumit_flutter/src/rust/api/colour.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/cut.dart' show BridgeCutResult;
import 'package:lumit_flutter/src/rust/api/cut/selection.dart';
import 'package:lumit_flutter/src/rust/api/cut/fold.dart' show BridgeCompositionEdit, BridgeFoldIssue;
import 'package:lumit_flutter/src/rust/api/effect.dart'
    show BridgeRational, BridgeSideInterp, listDrivers;
import 'package:lumit_flutter/src/rust/api/extensions.dart'
    show stopPlugins;
import 'package:lumit_flutter/src/rust/api/footage.dart'
    show BridgeSourceDrag, BridgeSourceStreams, BridgeFootageTrim, BridgeMediaInfo, FootageReference;
import 'package:lumit_flutter/src/rust/api/multicam.dart'
    show BridgeFootageMarker, BridgeMulticam, BridgeMulticamAt;
import 'package:lumit_flutter/src/rust/api/graph.dart'
    show BridgeNodeRef, BridgeNodeRef_Driver, BridgeNodeRef_Source;
import 'package:lumit_flutter/src/rust/api/layer.dart';
import 'package:lumit_flutter/src/rust/api/mixer.dart' show setTouchReturnMs;
import 'package:lumit_flutter/src/rust/api/model.dart'
    show BridgeModelDisplay, BridgeModelLook;
import 'package:lumit_flutter/src/rust/api/new_keys.dart';
import 'package:lumit_flutter/src/rust/api/project.dart';
import 'package:lumit_flutter/src/rust/api/project_item.dart';
import 'package:lumit_flutter/src/rust/api.dart' show BridgeError;
import 'package:lumit_flutter/src/rust/api/system.dart'
    show gpuKind, setWindowInFront, systemMemoryBytes, videoMemoryBytes;
import 'package:lumit_flutter/src/rust/api/shell.dart'
    show
        setAutosave,
        setDiscordStatus,
        setDragResolutionLimit,
        setFullResDragPreviews,
        setVideoDecoder,
        setLargestPicture,
        setWireframeDrags;
import 'package:lumit_flutter/src/rust/api/shell.dart' as shell
    show setDecodeAtShownSize, setLiveUpdate;
import 'package:lumit_flutter/src/rust/api/state.dart';
import 'package:lumit_flutter/src/rust/api/state/prefix.dart';
import 'package:lumit_flutter/state/group_clock.dart';
import 'package:lumit_flutter/state/multicam.dart';
import 'package:lumit_flutter/src/rust/lib.dart' show F64Array2, F64Array4;
import 'package:lumit_flutter/src/rust/api/streams.dart'
    show BridgeStreamsArrival;
import 'package:lumit_flutter/src/rust/api/share.dart' as bridge_share
    show shareOnlineDoor, shareSetLimits, shareSetFootage;
import 'package:lumit_flutter/src/rust/api/share.dart'
    show BridgeSharePerson;
import 'package:lumit_flutter/state/account.dart';
import 'package:lumit_flutter/state/app_icon.dart';
import 'package:lumit_flutter/state/audio_notices.dart';
import 'package:lumit_flutter/state/microphone.dart';
import 'package:lumit_flutter/state/backup.dart';
import 'package:lumit_flutter/state/background.dart';
import 'package:lumit_flutter/state/caption_selection.dart';
import 'package:lumit_flutter/state/caption_tracks.dart';
import 'package:lumit_flutter/state/addons.dart';
import 'package:lumit_flutter/state/extensions.dart';
import 'package:lumit_flutter/state/addons_engine.dart';
import 'package:lumit_flutter/state/comp_model.dart';
import 'package:lumit_flutter/state/model_watch.dart';
import 'package:lumit_flutter/state/control_surfaces.dart';
import 'package:lumit_flutter/state/grade_target.dart';
import 'package:lumit_flutter/state/clipboard.dart';
import 'package:lumit_flutter/state/comp_time.dart';
import 'package:lumit_flutter/state/dock.dart';
import 'package:lumit_flutter/state/export_session.dart';
import 'package:lumit_flutter/state/dropper.dart';
import 'package:lumit_flutter/state/film_draw.dart';
import 'package:lumit_flutter/state/viewer_views.dart';
import 'package:lumit_flutter/state/key_layout.dart';
import 'package:lumit_flutter/state/keymap.dart';
import 'package:lumit_flutter/state/library.dart';
import 'package:lumit_flutter/state/animated_mask_paths.dart';
import 'package:lumit_flutter/state/motion_paths.dart';
import 'package:lumit_flutter/state/view_projection.dart';
import 'package:lumit_flutter/state/online_door.dart';
import 'package:lumit_flutter/state/online_footage.dart';
import 'package:lumit_flutter/state/layer_bounds.dart';
import 'package:lumit_flutter/state/panel_folds.dart';
import 'package:lumit_flutter/state/friend_invites.dart';
import 'package:lumit_flutter/state/remote_exports_frb.dart';
import 'package:lumit_flutter/state/phone_line_frb.dart';
import 'package:lumit_flutter/state/playback_loop.dart';
import 'package:lumit_flutter/state/portfolio.dart';
import 'package:lumit_flutter/state/preview_progress.dart';
import 'package:lumit_flutter/state/profiles.dart';
import 'package:lumit_flutter/state/relay_door.dart';
import 'package:lumit_flutter/state/render_timings.dart';
import 'package:lumit_flutter/state/reviews.dart';
import 'package:lumit_flutter/state/script_files.dart';
import 'package:lumit_flutter/state/settings.dart';
import 'package:lumit_flutter/state/stabilise_progress.dart';
import 'package:lumit_flutter/state/template_controls.dart';
import 'package:lumit_flutter/state/tools.dart';
import 'package:lumit_flutter/state/updates.dart';
import 'package:lumit_flutter/state/viewer_view.dart';
import 'package:lumit_flutter/state/workspace.dart';
import 'package:lumit_flutter/state/app_state.dart';
import 'package:lumit_flutter/theme/theme.dart';
import 'package:lumit_flutter/widgets/controls.dart';
import 'package:lumit_flutter/widgets/share_marks.dart'
    show valuesHeld, valuesInHand;
import 'package:uuid/uuid.dart';
import 'effect_target.dart';
import 'package:lumit_flutter/state/platform.dart'
    if (dart.library.js_interop) 'package:lumit_flutter/state/platform_web.dart';

/// What [LumitUiState.colourSummary] reads before anything has been asked, and
/// whenever the project names no OCIO config: the built-in colour family, which
/// is what every project written before OCIO support uses.
const BridgeColourSummary noColourConfig = BridgeColourSummary(
  path: '',
  loaded: false,
  problem: '',
  problemArgs: [],
  problemEnglish: '',
  spaces: [],
  displays: [],
  looks: [],
  name: '',
  workingFromConfig: false,
  workingSpace: '',
  problems: [],
);

String _colourKey(BridgeColourSummary s) {
  List<String> args(List<BridgeColourArg> a) =>
      [for (final x in a) '${x.name}=${x.value}'];
  return [
    s.path,
    s.loaded,
    s.problem,
    args(s.problemArgs),
    s.problemEnglish,
    s.spaces,
    for (final d in s.displays) [d.name, d.views],
    s.looks,
    s.name,
    s.workingFromConfig,
    s.workingSpace,
    for (final p in s.problems)
      [p.item, p.name, p.display, p.problem, args(p.problemArgs),
        p.problemEnglish],
  ].toString();
}

/// One entered inner shader graph (custom-shader.md §4.2): where the shader
/// sits, which the canvas reads and commits through, and the words the
/// breadcrumb reads, captured on the double-click so drawing them costs no
/// call. [layerName] is null for a shader in a node graph, which has no layer.
/// [layer] or [comp] says where the Viewer finds the shader for View here.
typedef ShaderGraphEntry = ({
  InstanceHome home,
  UuidValue effect,
  String compName,
  String? layerName,
  String effectName,
  LayerReference? layer,
  CompositionReference? comp,
});

/// A project the account keeps online, as Lumit's server lists it: what the
/// server knows it by, its file's name where this machine remembers keeping
/// it, when it was put online and last opened, and how much is held for it.
typedef OnlineKept = ({
  String id,
  String? name,
  DateTime created,
  DateTime opened,
  int bytes,
});

class LumitUiState extends ChangeNotifier {
  late final exportSession = ExportSession(this, _app);
  late final pointTracking = PointTracking(this, _app);
  final exportSource = ValueNotifier<ExportSource?>(null);
  final Workspace workspace;
  final microphone = MicrophoneRecording();

  late final KeymapState keymap;

  /// The account the profile in use is signed in to, if it is. Lumit needs
  /// none. Lumit Pro hangs off one.
  final AccountState account = AccountState();

  late final ProfilesState profiles =
      ProfilesState(workspace, account, afterApply: _afterProfile)
        ..beforeSwitch = (() => library.pause())
        ..afterSwitch = (() {
          library.resume();
          notifyListeners();
        });

  late final LibraryState library = LibraryState(
    account: account,
    profiles: profiles,
    workspace: workspace,
    keymap: () => keymap,
    presetsChanged: presetsChanged,
  );

  late final RelayDoor relayDoor = RelayDoor(account);

  /// The way to Lumit's server, for a shared project that is kept online.
  /// Open from the first project that needs it until Lumit closes.
  late final OnlineDoor onlineDoor = OnlineDoor(
      account, (port) => bridge_share.shareOnlineDoor(port: port));

  late final OnlineFootage onlineFootage;

  String _doorsFor = '';

  bool _taking = false;

  /// Open the doors the open project's sharing goes through. The engine
  /// dials a door by itself, the moment there is one, and cannot open one.
  /// So this is done when sharing begins, which a saved copy opened again
  /// does with nobody at the Shared project window, and again each time the
  /// other end is lost.
  void _mindDoors() {
    final share = _app.share;
    // The server takes edits to a project this machine hosts for as long as
    // its account has Pro. Taking them again means Pro is back, so the
    // account is read again for everything else that was waiting on it.
    final taking = (share.online?.host ?? false) && share.writable;
    if (taking && !_taking && !account.pro) unawaited(account.refreshAccount());
    _taking = taking;
    tools.lookOnly = share.online?.look ?? false;
    final held = share.active ? share.changing : null;
    if (!mapEquals(held, valuesHeld.value)) valuesHeld.value = held;
    final project = share.active ? _app.project : null;
    final now = '${project?.internalid}|${share.away}';
    if (now == _doorsFor) return;
    _doorsFor = now;
    _keepWatched();
    if (project == null) {
      _watchedFor = null;
      return;
    }
    try {
      final doors = project.shareDoors();
      if (doors.relay) unawaited(relayDoor.open());
      if (!doors.online) return;
      unawaited(onlineDoor.open());
      // What this copy had watched when it was last open, before anything
      // of the list is read.
      final copy = project.shareId();
      if (_watchedFor != copy) {
        _watchedFor = copy;
        _app.shareWatched
          ..clear()
          ..addAll(workspace.shareWatched[copy] ?? const {});
      }
      // A new invite the server took and the engine never heard of, because
      // Lumit went down between the two. The project is found by it now.
      final id = project.shareId();
      if (workspace.shareMoved[id] case final link?) {
        project.shareOnlineMoved(link: link);
        workspace.setShareMoved(id, null);
      }
      _noteHosted();
    } catch (_) {
    }
  }

  String? _watchedFor;

  /// Write down how much of each recent sitting this copy has watched, for
  /// the next time it is opened. Asked whenever sharing changes, when the
  /// person steps away from the window, and when Lumit closes.
  void _keepWatched() {
    final copy = _watchedFor;
    if (copy == null) return;
    final recent = _app.shareWatchedRecent;
    if (!mapEquals(workspace.shareWatched[copy] ?? const {}, recent)) {
      workspace.setShareWatched(copy, recent);
    }
  }

  /// Remember that this machine keeps the open project online, what the
  /// server knows it by and which file it is. A copy opened again has not
  /// found the server yet and is still known for its host's, and the list
  /// of what the account keeps online can call it by its file's name.
  void _noteHosted() {
    final project = _app.project;
    final online = _app.share.online;
    if (project == null || online == null || !online.host) return;
    final kept = 'online/${online.id}/${project.path() ?? ''}';
    final id = project.shareId();
    if (workspace.shareHosted[id] != kept) workspace.setShareHosted(id, kept);
  }

  /// Every project this account keeps online, as Lumit's server lists them,
  /// newest first. Each is named by its file where this machine remembers
  /// keeping it. Throws a [CloudError].
  Future<List<OnlineKept>> keptOnline() async {
    try {
      _noteHosted();
    } catch (_) {
    }
    final listed = await account.call('GET', '/v1/online');
    DateTime at(Object? seconds) => DateTime.fromMillisecondsSinceEpoch(
        (seconds is int ? seconds : 0) * 1000);
    String? named(String id) {
      for (final kept in workspace.shareHosted.values) {
        if (!kept.startsWith('online/$id/')) continue;
        final path = kept.substring('online/$id/'.length);
        return path.isEmpty ? null : projectDisplayName(path);
      }
      return null;
    }

    return [
      if (listed['projects'] case final List<dynamic> projects)
        for (final project in projects)
          if (project is Map && project['id'] is String)
            (
              id: project['id'] as String,
              name: named(project['id'] as String),
              created: at(project['created']),
              opened: at(project['updated']),
              bytes: project['bytes'] is int ? project['bytes'] as int : 0,
            ),
    ];
  }

  /// Stop keeping the project the server knows as [id]. The server lets go
  /// of everything it held for it and tells whoever is in it that it is
  /// over. When it is the open project, this machine stops sharing too.
  /// Throws a [CloudError].
  Future<void> stopKeeping(String id) async {
    if (_app.share.online?.id == id) {
      await stopOnline();
    } else {
      try {
        await account.call('DELETE', '/v1/online/$id');
      } on CloudError catch (e) {
        // Gone already, which is what was asked for.
        if (e.code != 'not_found') rethrow;
      }
    }
    for (final MapEntry(:key, :value) in workspace.shareHosted.entries.toList()) {
      if (!value.startsWith('online/$id/')) continue;
      workspace.setShareHosted(key, null);
      workspace.setShareOriginals(key, false);
    }
  }

  /// The person this machine is following, by the number the people list
  /// gives them, or null. Its open composition and playhead go where theirs
  /// go. Nothing here is selected or edited by it, and nothing is said to
  /// them.
  final ValueNotifier<int?> following = ValueNotifier(null);

  /// The composition and frame following last put this machine on. Anything
  /// else found there is the person's own doing, which ends it.
  (UuidValue?, int) _followedTo = (null, 0);
  bool _followMoving = false;

  BridgeSharePerson? get followed {
    final id = following.value;
    if (id == null) return null;
    for (final person in _app.share.people) {
      if (person.id == id && !person.me) return person;
    }
    return null;
  }

  void follow(int? id) {
    if (following.value == id) return;
    following.value = id;
    if (id == null) return;
    _followedTo = (_selectedComp?.internalid, playheadFrame.value);
    _followAlong();
  }

  /// Go where the person being followed is. They have gone when they are
  /// no longer on the list, and so has following them.
  void _followAlong() {
    if (following.value == null) return;
    final them = followed;
    if (them == null) return follow(null);
    final comp = them.comp;
    final frame = them.playhead;
    _followMoving = true;
    try {
      if (comp != null && comp.internalid != _selectedComp?.internalid) {
        setSelectedComp(comp, atFrame: frame);
      } else if (frame != null && frame != playheadFrame.value) {
        playheadFrame.value = frame;
      }
    } finally {
      _followMoving = false;
    }
    _followedTo = (_selectedComp?.internalid, playheadFrame.value);
  }

  /// The playhead or the open composition moved. When that was not
  /// following's doing it was the person's, and they have stopped following.
  void _followCheck() {
    if (following.value == null || _followMoving) return;
    if (_selectedComp?.internalid != _followedTo.$1 ||
        playheadFrame.value != _followedTo.$2) {
      follow(null);
    }
  }

  /// For the host of the project kept online: take [person] out and move
  /// the project to a new invite, which is answered. The one handed out
  /// before then finds nothing. Everyone still here is sent the new one by
  /// the server, and anyone away needs it given. Throws a [CloudError].
  Future<String> removeOnline(int person) async {
    final project = _app.project;
    final online = _app.share.online;
    final move = project?.shareOnlineMove(person: person);
    if (project == null || online == null || move == null) {
      throw const CloudError('offline');
    }
    _app.quietReturn();
    await account.call('PUT', '/v1/online/${online.id}/access',
        body: jsonDecode(move.body),
        headers: {'X-Lumit-Online': online.access});
    // The server has moved it, and until the engine has the new invite this
    // is the only copy of it. So it is written down first.
    final id = project.shareId();
    workspace.setShareMoved(id, move.link);
    project.shareOnlineMoved(link: move.link);
    workspace.setShareMoved(id, null);
    return move.link;
  }

  /// For the host of the project kept online: turn the invite that can only
  /// look on or off. Off puts out everyone looking. The server tells every
  /// machine which it now is, this one too. Throws a [CloudError].
  Future<void> setOnlineLook(bool on) async {
    final online = _app.share.online;
    final body = _app.project?.shareOnlineLook(lookOn: on);
    if (online == null || body == null) throw const CloudError('offline');
    await account.call('PUT', '/v1/online/${online.id}/look',
        body: jsonDecode(body), headers: {'X-Lumit-Online': online.access});
  }

  /// For the host of the project kept online: stop keeping it. The server
  /// lets go of everything it held and tells everyone else it is over, and
  /// then this machine leaves too. Throws a [CloudError].
  Future<void> stopOnline() async {
    final online = _app.share.online;
    if (online == null) return;
    try {
      await account.call('DELETE', '/v1/online/${online.id}');
    } on CloudError catch (e) {
      // Gone already, which is what was asked for.
      if (e.code != 'not_found') rethrow;
    }
    String? id;
    try {
      id = _app.project?.shareId();
    } catch (_) {
    }
    _app.stopSharing();
    if (id != null) {
      workspace.setShareHosted(id, null);
      workspace.setShareOriginals(id, false);
    }
  }

  late final ReviewsState reviews = ReviewsState(account, profiles);
  late final PortfolioState portfolio = PortfolioState(account);
  late final PhoneLine phones = PhoneLine(account, _app, workspace, reviews)
    ..onLibrary = (() => unawaited(library.syncNow()))
    ..onInvite = (() => unawaited(friendInvites.check()))
    ..onLine = ((up) => friendInvites.line = up);

  late final FriendInvites friendInvites = FriendInvites(account);

  late final RemoteExports remoteExports = RemoteExports(
      account, _app, workspace, phones, friendInvites, relayDoor);
  late final BackupState backup = BackupState(_app, account, profiles,
      looking: () => (selectedComp, playheadFrame.value));

  /// Settings came in from a profile or the server. The workspace has them.
  /// This hands on the ones something else acts on.
  void _afterProfile() {
    unawaited(keymap.restore());
    try {
      setAutosave(
          minutes: workspace.autosaveMinutes, keep: workspace.autosaveKeep);
    } catch (_) {
      // No engine to tell, in a test that has none.
    }
    pushDiscordStatus();
    notifyListeners();
  }

  void applyLiveEndpoint() =>
      applyLiveEndpointFrb(workspace.liveEndpoint, _app, this);

  void pushDiscordStatus() {
    // Never under `flutter test`, or a test run turns up in the status of
    // whoever started it.
    if (Platform.environment.containsKey('FLUTTER_TEST')) return;
    final status = workspace.discordStatus;
    final names = status == DiscordStatus.names;
    try {
      setDiscordStatus(
        show_: status != DiscordStatus.off,
        project: names ? projectNameFor(_app.project?.path()) : null,
        comp: names ? _selectedComp?.getSettings().name : null,
      );
    } catch (_) {
    }
  }

  /// Whether there is a newer Lumit, and fetching it.
  ///
  /// One for the session, here, because the Help menu and Settings ▸ General
  /// are two views of the same check and neither owns it. The version is passed
  /// as a function, not a string: it comes over the bridge, and a widget test
  /// that builds this state must not call the engine merely by existing.
  late final UpdateService updates = UpdateService(
      currentVersion: () => versionFromBootLine(lumitVersion()),
      nightly: () => workspace.nightlyUpdates,
      quit: () => unawaited(_leave().whenComplete(() => exit(0))));

  Future<void> _leave() async {
    // A quit is a clean way out, so the next open doesn't read what is
    // left in the journal as a crash.
    try {
      if (!_app.recoveryPending && !_app.awaitingRecovery) {
        _app.project?.noteCleanExit();
      }
    } catch (_) {
    }
    // The endpoint's file goes with it, so nothing names a Lumit that
    // has gone.
    if (workspace.liveEndpoint) await stopLiveEndpointFrb();
    stopBlenders();
    stopPlugins();
    if (!kIsWeb) await exportQueueFlush();
    // The floating windows go with Lumit and stay in the arrangement,
    // so they open where they were next time rather than being put back.
    windowsQuitting = true;
    rememberSession();
    await workspace.save(tries: 200);
  }

  late final UsageData usage = UsageData(
      workspace: workspace,
      version: () => versionFromBootLine(lumitVersion()),
      machine: () {
        final gpu = gpuKind();
        return (
          ram: systemMemoryBytes(),
          vram: videoMemoryBytes(),
          vendor: gpu.vendor,
          gpu: gpu.kind,
        );
      })
    ..listenTo(activePane);

  /// The catalogue of addons, what is installed, and one install at a time.
  ///
  /// Here for the same reason the updater is: Settings draws it and anything
  /// that sends the user to that page reads the same answer. Built lazily, so a
  /// widget test that never opens the page never asks the engine anything.
  late final AddonService addons = createAddonService()
    ..addListener(_addonsMoved);

  /// What was installed when the layers were last read for it, and whether
  /// this state has been put away: the service outlives it by a download.
  String _addonsTold = '';
  bool _addonsDone = false;

  /// An install or a removal changes which effects can run their model, and
  /// nothing in the document moves to say so. Read the layers again, so a
  /// missing-addon badge comes or goes, and draw the frame again with the
  /// model in it. The service also notifies for every step of a download, so
  /// only a change in what is installed counts.
  void _addonsMoved() {
    if (_addonsDone) return;
    final now = [
      addons.runtime.state.name,
      for (final a in addons.installed) '${a.id}@${a.version}:${a.devices.join(',')}',
    ].join(' ');
    if (now == _addonsTold) return;
    final converts = _addonsTold.isNotEmpty &&
        !_addonsTold.contains(blendAddonId) &&
        now.contains(blendAddonId);
    _addonsTold = now;
    // After this turn, not within it: the service's first reading can come
    // from a dialogue's initState, and telling every listener then would be
    // asking for a rebuild in the middle of a build.
    scheduleMicrotask(() {
      if (_addonsDone) return;
      model.reread();
      solveLanded.value++;
      requestFrame();
      // The sound too: a mix already loaded was made without the model, and
      // nothing in its jobs moved to say it should be made again.
      _soundAgain();
      if (converts) unawaited(_app.offerConnections());
    });
  }

  void _soundAgain() {
    try {
      selectedComp?.audioPrepare();
    } catch (_) {}
  }

  /// The extensions installed, and which pane each is shown in. Not lazy:
  /// the dock asks it what to call an extension's tab from the first frame.
  /// So it is made in the constructor: given its value here it would wait
  /// for its first use.
  late final ExtensionService extensions;

  late final ControlSurfaces surfaces = ControlSurfaces(this, _app);
  late final ScriptFiles scripts = ScriptFiles(workspace);

  bool extensionShown(String id) =>
      panesIn(split).contains(extensions.pane(id));

  void toggleExtension(String id) {
    final pane = extensions.pane(id);
    if (panesIn(split).contains(pane)) {
      closePane(split, pane);
    } else {
      showPane(split, pane);
      activePane.value = pane;
    }
    panelsChanged();
  }

  /// How big each layer's content is, for the Viewer's boxes and hit-testing.
  /// Held here because the answer is the document's, not a panel's, and
  /// probing a clip is disk work that must happen once rather than per Viewer
  /// rebuild.
  final LayerBoundsCache layerBounds = LayerBoundsCache();

  /// Where a keyed mask's shape actually is at the frame on screen, so
  /// the Viewer's wireframe follows an animated path instead of the still one
  /// the mask still carries. Held against the document and the playhead, so a
  /// hover asks the engine nothing.
  final AnimatedMaskPaths animatedMaskPaths = AnimatedMaskPaths();

  /// The motion path of every outlined layer whose Position is keyed, as the
  /// engine samples it. Held against the document revision, so a hover asks
  /// the engine nothing and a still layer is never asked about twice.
  final MotionPaths motionPaths = MotionPaths();

  /// How each Viewer's picture sees the comp's 3D space, so a 3D layer's
  /// box is drawn through the same camera. Held against the frame, the
  /// document and the view, so a hover asks the engine nothing.
  final ViewProjections viewProjections = ViewProjections();

  final CameraPoses cameraPoses = CameraPoses();
  final OrientTurns orientTurns = OrientTurns();

  /// Which tool the toolbar has armed (docs/07 §1.7).
  ///
  /// Session state at the shell level, like the dropper below it and for the
  /// same reason: the tool is picked in one place and read in another, and no
  /// panel should have to be mounted for either.
  final ToolsState tools = ToolsState();

  DockSplit get split => workspace.dock;

  /// Which pane the keyboard is pointed at. A pane rather than a panel, since
  /// the Viewer can be in the arrangement more than once and two Viewers are
  /// two homes (docs/impl/multi-viewer.md §3.1).
  ValueNotifier<PaneId?> activePane = ValueNotifier(null);

  Panel? get activePanel => activePane.value?.panel;

  /// Move the focus ring on by [by] panels in the arrangement's own order —
  /// `Ctrl+F6` forwards, `Ctrl+Shift+F6` back (docs/07 §15, "Panels").
  ///
  /// The arrangement's order, not the enum's: what the ring walks is what is on
  /// screen, left to right and top to bottom as the tree visits it, so a panel
  /// dropped from the workspace is simply not in the cycle. A panel sitting
  /// behind a tab is *brought to the front* as it is reached, because a focus
  /// ring on something nobody can see is a keystroke that appears to have done
  /// nothing.
  ///
  /// Answers whether it moved, so an arrangement with nothing in it leaves the
  /// chord to whatever else might want it.
  bool cyclePanelFocus(int by) {
    final panes = panesIn(split);
    if (panes.isEmpty) return false;
    final current = activePane.value;
    final at = current == null ? -1 : panes.indexOf(current);
    // Nothing focused yet: the first pane is where a cycle begins, whichever
    // way it was asked to go.
    final next = at < 0 ? panes.first : panes[(at + by) % panes.length];
    final changed = activatePanelTab(split, next.panel, pane: next);
    activePane.value = next;
    if (changed) saveLayout();
    return true;
  }

  /// Bring [panel] to the front of whatever tab group holds it (items 6.28,
  /// 6.35) — selecting a layer fronts the Effect controls, adopting a project
  /// fronts the Project panel.
  ///
  /// **The tab, not the focus.** [activePanel] is where the keyboard is
  /// pointed, and moving it here would take Delete and `Ctrl+A` away from the
  /// panel the user is actually working in the instant they clicked a layer
  /// in it. Fronting a tab shows something; it does not claim the keys.
  ///
  /// **Only when a tab actually moves.** This is asked for on every layer
  /// click, and the tab it fronts is nearly always fronted already; `touch`
  /// notifies the whole shell and saves the workspace, so the quiet case was
  /// repainting every panel and writing a file to front what was in front
  /// (docs/impl/ui-performance.md §4.4).
  void frontPanel(Panel panel) {
    if (!panelVisible(split, panel)) return;
    if (activatePanelTab(split, panel)) saveLayout();
  }

  final presetCategoryRequest = ValueNotifier<String?>(null);
  final libraryPickRequest = ValueNotifier<String?>(null);

  void revealPanel(Panel panel) {
    if (!panelVisible(split, panel)) {
      setPanelVisible(split, panel, true);
      workspace.touch();
    }
    frontPanel(panel);
    if (groupOf(split, panel.pane()) case final group? when group.stacked) {
      group.toShow = panel.pane();
      notifyListeners();
    }
  }

  /// Bumped when `Ctrl+F` asks the focused panel to put the cursor in its
  /// search box (docs/07 §15).
  ///
  /// A notifier because the field belongs to whichever panel is focused, and
  /// the shell has no business reaching into one. Each panel with a search box
  /// listens and answers only when it is the focused one, so one request can
  /// never focus two fields.
  final ValueNotifier<int> panelSearchRequest = ValueNotifier(0);

  /// Ask the focused panel for its search box, and say whether there is one to
  /// ask for. Three panels have one (docs/07 §15) and two more open a row
  /// filter on the chord; anywhere else it is left alone rather than
  /// swallowed.
  bool requestPanelSearch() {
    final panel = activePanel;
    if (panel != Panel.project &&
        panel != Panel.effectsAndPresets &&
        panel != Panel.presets &&
        panel != Panel.expressions &&
        panel != Panel.effectControls &&
        panel != Panel.captions &&
        panel != Panel.node &&
        panel != Panel.transcript) {
      return false;
    }
    panelSearchRequest.value++;
    return true;
  }

  bool searchRequestIsFor(Panel panel) => activePanel == panel;

  /// Bumped when `Ctrl+A` asks the focused panel to select everything it holds.
  ///
  /// **Select all is per panel.** `edit.select.all` used to mean one thing
  /// wherever it was pressed — every layer in the composition — so `Ctrl+A` in
  /// the Project panel selected layers you could not see instead of the items
  /// in front of you. What "everything" is depends on where you are: items in
  /// the Project panel, layers in the Timeline, effects in the Effect controls
  /// panel, nodes in the Node graph.
  ///
  /// Built like [panelSearchRequest] and for the same reason: each panel keeps
  /// its own selection, and the shell has no business reaching into one. A
  /// panel listens, and answers only when it is the focused one — which
  /// [selectAllRequestIsFor] is how it asks.
  final ValueNotifier<int> selectAllRequest = ValueNotifier(0);

  /// The panels that keep a selection of their own, and so answer `Ctrl+A`
  /// themselves rather than letting it mean "every layer".
  ///
  /// The Timeline is deliberately absent: its selection *is* the composition's
  /// layers, which the shell already holds, so the shell answers for it.
  static const Set<Panel> _selectAllPanels = {
    Panel.project,
    Panel.effectControls,
    Panel.graph,
    Panel.cutTimeline,
    Panel.captions,
    Panel.transcript,
  };

  /// Ask the focused panel to select everything, and say whether one was asked.
  /// False means the shell should fall back to selecting every layer.
  bool requestSelectAll() {
    // Over a node graph the Timeline draws the canvas, whose boxes are its own.
    final canvas = activePanel == Panel.timeline && model.isNodeGraph;
    if (!_selectAllPanels.contains(activePanel) && !canvas) return false;
    selectAllRequest.value++;
    return true;
  }

  bool selectAllRequestIsFor(Panel panel) => activePanel == panel;

  /// A finer selection's claim on Delete, set by the Timeline while it
  /// is mounted and cleared when it goes.
  ///
  /// The shell's Delete removes the selected *layers*, which is only the right
  /// answer when nothing smaller is selected: with a mask row picked, Delete
  /// means that mask, and deleting the layer it sits on instead is the opposite
  /// of what was asked. The shell asks this first and stands down when it
  /// returns true. A callback rather than a race between key handlers: every
  /// hardware-keyboard handler runs on every key, so a panel cannot claim a
  /// chord simply by handling it.
  bool Function()? deleteClaim;

  /// The graph's claim on `Ctrl+Space`, set by the Graph panel while
  /// it is mounted and — when a Custom shader's inner graph is the panel's
  /// face — by that graph over it, chained exactly as [deleteClaim] is.
  ///
  /// The console is one surface with two answers: over the work it applies an
  /// effect to the selected layers, over the graph it **adds a box to the
  /// canvas**. The shell asks this first and stands down when it returns true,
  /// so the same key opens the same popover wearing whichever list the focused
  /// surface contributes.
  bool Function()? consoleClaim;

  /// The same claim, for Copy and Paste. The Timeline sets these while
  /// it is mounted: with keyframes selected, `Mod+C` means those keyframes, and
  /// `Mod+V` puts them back — the layer clipboard is what the chord falls
  /// through to. Each returns whether it took the chord.
  bool Function()? copyClaim;
  bool Function()? pasteClaim;

  /// The same claim for Cut, asked before the layer is taken: the Cut
  /// timeline's clips go as a copy and a delete of their own, and a layer
  /// must not go with them.
  bool Function()? cutClaim;
  bool Function()? duplicateClaim;

  /// Where the Easing panel sends a shape, published by the Timeline
  /// while it can take one and null when it cannot.
  ///
  /// The same claim idea as the three above, but a notifier rather than a bare
  /// field, because this one is *read to draw with*: the panel is persistent, so
  /// it must grey its Apply the moment there is nowhere to send a shape —
  /// no Timeline on screen, or a graph showing the speed lens, where a curve
  /// drawn against value travel does not belong. A bare field would
  /// leave the panel showing a live button until something else happened to
  /// rebuild it.
  ///
  /// The keyframe selection itself stays the Timeline's and is never published:
  /// the panel sends a shape and is told nothing about what it landed on.
  final ValueNotifier<ApplyEasing?> easingApply =
      ValueNotifier(null);

  /// The one selected keyframe, as its speed and influence on each side, with
  /// the write that changes them - published by the Timeline while exactly
  /// one key is selected and null otherwise (docs/07 §5.4).
  ///
  /// This is the one thing the Easing panel learns about the selection, and
  /// it is the key's *numbers*, not the selection: the panel shows them under
  /// the editor and hands typed ones back, and still never knows what a shape
  /// it sends will land on.
  final ValueNotifier<KeyEaseClaim?> easingKey = ValueNotifier(null);

  /// The shape of the first span the keyframe selection covers, for the
  /// Easing panel's Read, published by the Timeline beside [easingKey]. Null
  /// while no two neighbouring keys are selected, or their span has no shape.
  final ValueNotifier<EasingCurve?> easingSpan = ValueNotifier(null);

  /// The appearance the shell is drawing in.
  ///
  /// Scheme and shape are held rather than the built theme, because the theme is
  /// derived from them — keeping the composed object as the source of truth
  /// would make "what did the user choose?" a question you answer by comparing
  /// colours.
  LumitColorScheme get scheme => workspace.colorScheme;
  ThemeShape get shape => workspace.themeShape;
  LumitTheme get theme => workspace.theme;

  /// Start or stop the transport, once, whichever views are on screen.
  void togglePlay() => playing.value ? stopPlayback() : play();

  final sidechainMonitorChanged = ValueNotifier<int>(0);

  /// Look for a newer Lumit on launch, if that is switched on and it has been
  /// a day since the last look.
  ///
  /// Only ever a *look*: what it finds ends up as the wording of the Help menu
  /// row, and downloading anything still waits for a click. Failure is silent —
  /// a machine with no network has not done anything wrong, and an editor that
  /// opened with a complaint about the internet would be insufferable.
  Future<void> maybeCheckForUpdates() async {
    // The browser build is the page, always the newest, and a look would ask
    // GitHub about the person using it.
    if (kIsWeb) return;
    if (!workspace.autoUpdate) return;
    // Never under `flutter test`: a suite that mounts the shell would otherwise
    // reach the network, which is slow, flaky, and none of a test's business.
    if (Platform.environment.containsKey('FLUTTER_TEST')) return;
    if (!updates.dueForCheck(workspace.lastUpdateCheckMs)) return;
    await updates.check();
    workspace.rememberUpdateCheck(DateTime.now().millisecondsSinceEpoch);
  }

  Future<void> maybeSendUsage() {
    usage.start();
    return usage.sendKept();
  }

  /// Follow nightly builds or stable releases, and look at once at what the
  /// new channel has: what the last check found belongs to the old one.
  Future<void> setNightlyUpdates(bool on) async {
    workspace.setNightlyUpdates(on);
    if (Platform.environment.containsKey('FLUTTER_TEST')) return;
    await updates.check();
  }

  /// Show the icon the user chose for a nightly build. Any other build has
  /// only its own, and is told to show that.
  Future<void> applyAppIcon() =>
      showRegularAppIcon(updates.runningNightly && !workspace.nightlyIcon);

  /// Bumped when `Ctrl+Shift+P` asks for the command palette.
  ///
  /// A notifier because the palette's list of commands is the menu bar's,
  /// declared beside the menu items so the two cannot drift into different
  /// ideas of what "New composition" does. The shortcut asks for the palette
  /// rather than building a second list of its own.
  final ValueNotifier<int> paletteRequest = ValueNotifier(0);

  void requestPalette() => paletteRequest.value++;

  /// Bumped when `Ctrl+Space` asks for the FX console. Its effects,
  /// comps and radial entries are the menu bar's, for the same reason the
  /// palette's commands are.
  final ValueNotifier<int> consoleRequest = ValueNotifier(0);

  void requestConsole() => consoleRequest.value++;

  /// Whether the Node graph panel is showing its search as a thing to look at:
  /// the console over the middle of the canvas, with the list `Tab` would
  /// bring, taking no keys and no clicks. The guided tour sets this for its
  /// step about that search and clears it on the way out
  /// (shell/tour_frb.dart). The panel listens, because the list is its own.
  final ValueNotifier<bool> nodeSearchExhibit = ValueNotifier(false);

  /// A property row the Timeline has been asked to show — the layer and one of
  /// the `reveal.*` actions (docs/07 §4.3's P/S/R/T/A family). Set by the FX
  /// console's Keyframe ring after it plants a key, so the key just
  /// made is on screen. The Timeline listens and *ensures* the row is open —
  /// no toggle, unlike the reveal keys, because asking to see a row twice
  /// should never hide it.
  final ValueNotifier<(UuidValue, String)?> revealPropertyRequest =
      ValueNotifier(null);

  void requestRevealProperty(UuidValue layer, String action) =>
      revealPropertyRequest.value = (layer, action);

  /// One row the Timeline has been asked to show and pick, from another
  /// panel: the layer, the twirls to open on the way to the row, and the
  /// row's own path. A null row brings the layer's own row into view.
  final ValueNotifier<({UuidValue layer, List<String> open, String? row})?>
      revealRowRequest = ValueNotifier(null);

  /// A reveal the Timeline has been asked to run over the selection — the
  /// Animation ▸ Reveal rows, which are the `U` machinery under the
  /// menu's own words.
  ///
  /// A **counter** beside the filter rather than the filter alone: asking for
  /// the same reveal twice running is two commands, and a notifier holding a
  /// value it already has tells nobody. The same shape [paletteRequest] uses,
  /// and for the same reason.
  final ValueNotifier<int> revealFilterRequest = ValueNotifier(0);

  RevealFilter revealFilter = RevealFilter.keyframed;

  void requestRevealFilter(RevealFilter filter) {
    revealFilter = filter;
    revealFilterRequest.value++;
  }

  final ValueNotifier<int> foldAllRequest = ValueNotifier(0);

  bool foldAllExpand = true;

  void requestFoldAll({required bool expand}) {
    foldAllExpand = expand;
    foldAllRequest.value++;
  }

  /// **Which property rows the Timeline has picked**, as their paths, published
  /// so the Viewer can answer the same question.
  ///
  /// A property belongs to a layer, so picking one is saying which layer is
  /// being worked on — and the Viewer should outline that layer and its masks
  /// exactly as it does for a layer picked on its own row. It also tells the
  /// Viewer which mask's shape is being edited: with a mask's **Path** row
  /// picked, that mask is the one whose points are offered for dragging.
  final ValueNotifier<List<String>> selectedProperties =
      ValueNotifier(const []);

  /// The other direction: something outside the Timeline asking it to pick a
  /// property row. Set by the Viewer when a mask path with keyframes is
  /// dragged, so the row whose key just moved is the row on screen.
  final ValueNotifier<String?> selectPropertyRequest = ValueNotifier(null);
  final animationTargets = AnimationTargets();
  List<String> Function()? pickedGraphRows;

  void requestSelectProperty(String path) {
    animationTargets.focus(path);
    selectPropertyRequest.value = path;
    if (selectPropertyRequest.value == path) selectedProperties.value = [path];
  }

  void pickControlProperties(List<String> paths, {bool editing = false}) {
    if (paths.isEmpty) return;
    final keys = HardwareKeyboard.instance;
    final toggle = !editing && (keys.isControlPressed || keys.isMetaPressed);
    if (selectedEffects.value.isNotEmpty) clearEffectSelection();
    final current = selectedProperties.value;
    final next = <String>{
      if (toggle || !editing && keys.isShiftPressed) ...current,
    };
    if (toggle && paths.every(next.contains)) {
      next.removeAll(paths);
    } else {
      next.addAll(paths);
      for (final path in paths) {
        animationTargets.focus(path);
      }
    }
    final picked = List<String>.unmodifiable(next);
    if (!listEquals(picked, current)) selectedProperties.value = picked;
  }

  bool selectPropertyShowsGraph = false;
  bool selectPropertyShowsSpeed = false;
  final cutCurveRequest = ValueNotifier<String?>(null);

  ({BridgeLayerEntry entry, BridgeClip? clip})? _cutCurveTarget(String path) {
    if (!isCutEditing) return null;
    final slash = path.indexOf('/');
    if (slash < 1) return null;
    final owner = path.substring(0, slash);
    if (owner.startsWith('c:')) {
      final id = owner.substring(2);
      for (final entry in model.heldCutLayers) {
        for (final clip in entry.info.clips) {
          if (clip.id.toString() == id) {
            return (entry: entry, clip: clip);
          }
        }
      }
    } else {
      for (final entry in model.heldLayers) {
        if (entry.layer.internallayerId.toString() == owner) {
          return (entry: entry, clip: null);
        }
      }
    }
    return null;
  }

  void requestRevealInGraph(String path, {bool speed = false}) {
    selectPropertyShowsSpeed = speed;
    if (_cutCurveTarget(path) case final target?) {
      final clip = target.clip;
      if (clip != null) {
        selectTimelineClip(target.entry.layer, clip.id);
      } else {
        setSelection([target.entry.layer]);
      }
      revealPanel(Panel.cutTimeline);
      cutCurveRequest.value = path;
      return;
    }
    revealPanel(Panel.timeline);
    selectPropertyShowsGraph = true;
    requestSelectProperty(path);
  }

  final ValueNotifier<String?> renameItemRequest = ValueNotifier(null);

  /// The Project panel's picked item — its selection anchor, published by the
  /// panel on every click. The full selection stays the panel's own;
  /// this is the one item the FX console acts on, so a Ctrl+Space over the
  /// Project panel offers "add this to the comp". Null with nothing picked there.
  final ValueNotifier<ItemReference?> selectedProjectItem = ValueNotifier(null);

  /// Everything selected in the Project panel, in the panel's order. What the
  /// Composition menu makes a multicam comp of.
  final ValueNotifier<List<ItemReference>> selectedProjectItems =
      ValueNotifier(const []);

  /// An item the Project panel is asked to select and show, by something
  /// outside it that has just made one: a composition brought in from another
  /// project file. Asked for like [selectPropertyRequest], since the panel's
  /// selection is its own.
  final ValueNotifier<ItemReference?> projectPickRequest = ValueNotifier(null);

  /// Bumped each time a rendered frame reaches the Viewer, on any of the three
  /// transports. Watched by anything that redraws when the picture does — the
  /// Timeline's cache bar, the Scopes panel.
  final ValueNotifier<int> frameArrived = ValueNotifier(0);

  /// Bumped when the engine banks a frame in the background (the idle cache
  /// fill). Its own notifier, not [frameArrived]: the picture did not change,
  /// so nothing that re-renders on a new picture (the Scopes) should stir —
  /// only the cache bar, which listens to both.
  final ValueNotifier<int> cacheChanged = ValueNotifier(0);

  /// Called when the engine didn't draw a frame because it needs more memory
  /// than Lumit may use. The shell shows the window.
  void Function(BridgeFrameOverBudget over)? onFrameOverBudget;

  /// Bumped when a Camera track analysis lands a solve. Its own
  /// notifier because a solve moves neither the document's revision nor the
  /// playhead — and those two are exactly what the Viewer's point cloud is
  /// keyed by, so without this it had no reason to ask again and the dots did
  /// not appear until the frame changed.
  final ValueNotifier<int> solveLanded = ValueNotifier(0);

  /// The preview tier the last frame was made at: 1 Full, 2 Half, 3 Third,
  /// 4 Quarter.
  ///
  /// Carried on the frame rather than asked for: only a new frame can change it.
  final ValueNotifier<int> previewTier = ValueNotifier(1);

  /// How far the frame the Viewer is waiting for has got, when that is worth
  /// drawing (docs/07 §2.5). Fed from the worker stream below; the Viewer's
  /// progress bar listens to it and nothing else does.
  final PreviewProgressTracker previewProgress = PreviewProgressTracker();

  StabiliseProgress get stabiliseProgress =>
      _stabiliseProgress ??= StabiliseProgress(this);
  StabiliseProgress? _stabiliseProgress;

  /// The last measured frame's per-layer and per-effect render times
  /// (docs/13 §7.1). Empty — and the engine not measuring — until a column or
  /// a panel that shows the numbers asks for them.
  ///
  /// Switching it on asks for the frame under the playhead again, because
  /// numbers only exist for a frame the engine actually composites: without
  /// this the column sat empty until something else happened to want a render,
  /// which on a comp the idle fill had already made could be for ever.
  late final RenderTimings renderTimings = RenderTimings(
    onMeasuringStarted: requestFrame,
    // An engine that refuses the switch says so in the status line rather than
    // leaving a lit stopwatch over a column that will never fill.
    onEngineError: (error) => _app.postNotice(
      l10n.couldNotMeasureRenderTimes,
      error: true,
      cause: error,
    ),
  );

  /// Whether the engine is playing.
  ///
  /// Mirrored, not decided: it goes true when [play] is called and false when
  /// the engine says playback ended or the user stops it. The transport reads it
  /// to know which button to draw.
  final ValueNotifier<bool> playing = ValueNotifier(false);
  final playbackRate = ValueNotifier((0, 1));

  /// Whether the output is muted (docs/07 §9). Mirrored from the call that
  /// set it, so the deck's mark never asks the engine. Not persisted: a
  /// launch into silence is the worse surprise.
  final ValueNotifier<bool> audioMuted = ValueNotifier(false);

  void setAudioMuted(bool muted) {
    audioSetMuted(muted: muted);
    audioMuted.value = muted;
  }

  /// Start playing the fronted composition from the playhead.
  ///
  /// Everything about *how* playback runs — which frame is next, whether the
  /// clock has moved on, when to give up a tier — belongs to the engine.
  /// This says go, and [_arrived] follows the frames back.
  ///
  /// [shuttlePercent] is the signed playback rate for [shuttle], zero for ordinary playback.
  void play({int shuttlePercent = 0, LoopMode? loopMode, ({int start, int end})? range}) {
    final comp = selectedComp;
    if (comp == null) return;
    // The work area is the span being worked on, so it is the span playback
    // runs round: reaching its end goes back to its start and carries on,
    // and a comp nobody has narrowed runs round the whole of itself, because
    // that is what its work area is — unless the playhead is parked
    // past that end, where looping would mean never showing the frame the user
    // is standing on ([playbackLoop]). Read once here rather than per frame —
    // it cannot change while the transport is running, and
    // [_arrived] fires at the comp's rate.
    final set = isCutEditing ? null : comp.getWorkArea();
    final selection = activeCutTimeSelection;
    final last = comp.durationFrames() - 1;
    if (last < 0) return;
    if (playheadFrame.value > last) {
      final start = range?.start ?? selection?.start ??
          (set == null ? 0 : comp.frameAtTime(time: set.inPoint));
      playheadFrame.value = shuttlePercent < 0 ? last : (start <= last ? start : 0);
    }
    _loop = playbackLoop(
      workStart: range?.start ?? selection?.start ??
          (set == null ? null : comp.frameAtTime(time: set.inPoint)),
      workEnd: range?.end ?? selection?.end ??
          (set == null ? null : comp.frameAtTime(time: set.outPoint)),
      playhead: playheadFrame.value,
      lastFrame: last,
    );
    _loopModeOverride = loopMode;
    _shuttlePercent = shuttlePercent;
    // A shuttle is a way of getting somewhere, so it has nowhere to go back to.
    _playedFrom = shuttlePercent == 0 ? playheadFrame.value : null;
    _reverse = shuttlePercent < 0;
    _turned = false;
    // A backwards shuttle runs down to the start of the span it began inside,
    // or to the first frame when it began before that.
    final start = _loop?.start ?? 0;
    _clockEnd = !_reverse
        ? _loop?.end ?? last
        : playheadFrame.value > start
            ? start
            : 0;
    // Adaptive keeps time by skipping frames, so between pictures the
    // playhead is counted on at the comp's rate ([clockFrame]). Anchored by
    // the first picture, not by the press: the engine banks a pre-roll before
    // its own clock starts, and a playhead running through that would stand
    // frames ahead of the first picture shown.
    if (_speed > 1 || workspace.performance.playback == PlaybackMode.adaptive) {
      _clockAnchor = null;
      _clockFps = comp.fps() * _speed / _slow;
      _clockWatch
        ..reset()
        ..start();
      _clock.start();
    }
    // Whatever the scrub before this was waiting for, it is not what the user
    // is watching now: playback draws no progress bar (docs/07 §2.5), and one
    // left standing from the frame that started the run would be the only bar
    // that ever appeared during playback.
    previewProgress.stop();
    audioNotices.restart();
    stopAudioPreview?.call();
    _playFrom(comp, playheadFrame.value);
    playing.value = true;
  }

  /// Where the playhead stood when [play] was called, so stopping can put it
  /// back. Null when nothing is playing.
  ///
  /// Held here rather than read off the comp because it is a fact about *this
  /// run of the transport*, not about the document: it must survive the frames
  /// arriving and moving the playhead, and it must be forgotten the moment
  /// playback ends however it ends.
  int? _playedFrom;

  /// The span playback loops round this run — the work area, or the whole comp
  /// when none is set. Null only when the run cannot loop: the playhead was
  /// parked past the span's end, which makes the run a preview of the tail
  /// rather than a pass round the span ([playbackLoop]).
  ({int start, int end})? _loop;
  LoopMode? _loopModeOverride;

  /// Whether the leg now running plays backwards: ping-pong's every other
  /// leg. The engine plays one leg at a time and the loop mode is the
  /// frontend's, so the direction is remembered here.
  bool _reverse = false;

  int _shuttlePercent = 0;

  int get _speed => _shuttlePercent == 0
      ? 1
      : _shuttlePercent.abs() ~/ _shuttlePercent.gcd(100);

  /// How many times slower than the comp's rate playback runs: 1, 2 or 4,
  /// from the Viewer. A preview setting, never saved. Every frame is shown,
  /// and the sound is slowed with its pitch kept.
  int playbackSlow = 1;

  /// The run's own: a shuttle keeps its rung's speed.
  int get _slow => _shuttlePercent == 0
      ? playbackSlow
      : 100 ~/ _shuttlePercent.gcd(100);

  /// Play `slow` times slower. A run already going carries on from where it
  /// is at the new speed, and still goes back to where it started.
  void setPlaybackSlow(int slow) {
    if (slow == playbackSlow) return;
    playbackSlow = slow;
    notifyListeners();
    if (!playing.value || _shuttlePercent != 0) return;
    final from = _playedFrom;
    final loopMode = _loopModeOverride;
    stopPlayback(restorePlayhead: false, settle: false);
    play(loopMode: loopMode);
    _playedFrom = from;
  }

  void shuttle(int direction, {bool fine = false}) {
    final now = !playing.value
        ? 0
        : _shuttlePercent != 0
            ? _shuttlePercent
            : (_reverse ? -100 : 100);
    final next = workspace.nextShuttlePercent(now, direction, fine: fine);
    if (next == now) return;
    // Stopped in place: the next rung starts from the frame on screen.
    if (playing.value) {
      stopPlayback(restorePlayhead: false, settle: next == 0);
    }
    if (next != 0) play(shuttlePercent: next);
  }

  /// Whether a turn has been asked for and the new leg has not yet shown a
  /// frame. The worker is still on the old leg until the turn reaches it, so
  /// it may deliver a frame or two past the turn and then that leg's own end,
  /// none of which is about the leg the frontend is now running.
  bool _turned = false;

  /// The clock that moves the playhead between pictures during adaptive
  /// playback. Every-frame shows every frame, so there the pictures are the
  /// clock and this never runs. Read on the Flutter side because the engine's
  /// worker is busy rendering exactly when the pictures come slowly, and could
  /// not say where its clock stands until the render is done.
  late final Ticker _clock = Ticker(_tickClock);
  final Stopwatch _clockWatch = Stopwatch();

  /// The last picture shown and the watch reading it was shown at, or null
  /// before the first picture of a run.
  ({int frame, int micros})? _clockAnchor;
  double _clockFps = 0;
  int _clockEnd = 0;

  void _tickClock(Duration _) {
    final anchor = _clockAnchor;
    if (anchor == null) return;
    final frame = clockFrame(
      anchorFrame: anchor.frame,
      sinceAnchorMicros: _clockWatch.elapsedMicroseconds - anchor.micros,
      fps: _clockFps,
      end: _clockEnd,
      reverse: _reverse,
    );
    if (_ahead(frame)) playheadFrame.value = frame;
  }

  bool _ahead(int frame) =>
      _reverse ? frame < playheadFrame.value : frame > playheadFrame.value;

  /// One view plays and the others hold the picture they were last given
  /// (docs/impl/multi-viewer.md §2.5): the view named by "always preview this
  /// view" when there is one, otherwise the active view.
  int? get _engineLoopStart => _shuttlePercent == 0 &&
          _slow == 1 &&
          workspace.performance.playback == PlaybackMode.adaptive &&
          (_loopModeOverride ?? workspace.performance.loop) == LoopMode.workArea &&
          _loop != null &&
          _loop!.start < _loop!.end
      ? _loop!.start
      : null;

  int? _lead;
  int get playbackViewId => _lead ?? activeViewId;

  void _keepLead() {
    final comp = selectedComp;
    if (!playing.value || comp == null || _surfaceOf(_lead) != null) return;
    if (views.leading(comp.internalid.toString()) == null) return;
    _clockAnchor = null;
    _playFrom(comp, playheadFrame.value);
  }

  bool _onScreen(ViewerSurface view) {
    final open = panesIn(split);
    for (final MapEntry(key: pane, value: ids) in views.paneViews.entries) {
      if (!ids.contains(view.id)) continue;
      if (!open.contains(pane)) return false;
      final group = groupOf(split, pane);
      if (group != null &&
          !(group.stacked ? group.isOpen(pane) : group.activePane.id == pane)) {
        return false;
      }
      final full = maximisedPane.value;
      return full == null ||
          full == pane ||
          !open.contains(full) ||
          (group != null && identical(groupOf(split, full), group)) ||
          windowOf(split, full) != windowOf(split, pane);
    }
    return false;
  }

  double _playScaleOf(ViewerSurface view) =>
      _playScaleFor(view) * (views.isViewport(view) ? view.canvasShare : 1);

  void _playFrom(CompositionReference comp, int frame) {
    final lead = (playing.value ? _surfaceOf(_lead) : null) ??
        views.leading(comp.internalid.toString(), shown: _onScreen);
    if (!playing.value) {
      _besideAsked.clear();
      _besideAt = null;
    }
    _lead = lead?.engineId ?? activeViewId;
    _askedFor.remove(_lead);
    _viewportWaiting.remove(_lead);
    comp.play(
      from: frame,
      scale: lead == null ? playbackScale : _playScaleOf(lead),
      mode: workspace.performance.playback == PlaybackMode.adaptive
            ? BridgePlaybackMode.adaptive
            : BridgePlaybackMode.everyFrame,
        view: playbackViewId,
        reverse: _reverse,
        speed: _speed,
        shuttleAudio: _shuttlePercent == 0 ? null : workspace.shuttleAudio,
        slow: _slow,
        until: _clockEnd,
        loopFrom: _engineLoopStart,
      );
    playbackRate.value = (_reverse ? -_speed : _speed, _slow);
  }

  /// Stop the transport, and — unless the user is taking hold of the playhead
  /// themselves — put the playhead back where play started.
  ///
  /// Returning is the default because playback is a *preview*: you park the
  /// playhead where you are working, watch it run, and expect to still be where
  /// you were when it stops. Somebody who wants the playhead to stay where the
  /// picture stopped ticks Settings ▸ Interface ▸ Editing.
  ///
  /// `restorePlayhead: false` is for the one case where returning would fight
  /// the user: scrubbing the ruler stops playback *in order to* move the
  /// playhead, so putting it back would undo the very gesture that stopped it.
  void stopPlayback({bool restorePlayhead = true, bool settle = true}) {
    try {
      selectedComp?.stopPlayback();
    } catch (_) {}
    _finishPlayback(restore: restorePlayhead, settle:settle);
  }

  /// The half of stopping that moves the playhead — shared by the user's stop
  /// and by playback running off the end on its own, because "where am I when
  /// it stops" should not depend on *why* it stopped.
  void _finishPlayback({bool restore = true, bool settle = true}) {
    playing.value = false;
    playbackRate.value = (0, 1);
    _loop = null;
    _loopModeOverride = null;
    _reverse = false;
    _turned = false;
    _clock.stop();
    _clockWatch.stop();
    final from = _playedFrom;
    _playedFrom = null;
    _besideAsked.keys.forEach(_askedFor.remove);
    if (restore &&
        from != null &&
        !workspace.interface.playheadStaysOnStop) {
      // Setting the notifier is the whole of it: the Viewer listens and asks
      // the engine for the frame there, as it does for any other move.
      playheadFrame.value = from;
    }
    if (settle) _settleBeside();
    if (model.heldLayers.any((l) => l.info.effects.any(isAudioPlugin))) {
      model.reread();
    }
  }

  /// The views still showing the run's pictures are asked for again.
  void _settleBeside() {
    if (viewerSuspended.value) return;
    for (final view in views.views) {
      final id = view.engineId;
      final played = id == _lead || _besideAsked.containsKey(id);
      if (played && _playsBeside(view)) _askForView(view);
    }
  }

  bool _playsBeside(ViewerSurface view) =>
      view.mode == ViewMode.composition &&
      view.compId != null &&
      view.compId == _selectedComp?.internalid.toString();

  /// **Live Update** (the Viewer's menu), as After Effects' switch: off, a
  /// drag draws no frame until the release. On by default; for the session.
  final ValueNotifier<bool> liveUpdate = ValueNotifier(true);

  void setLiveUpdate(bool on) {
    liveUpdate.value = on;
    shell.setLiveUpdate(on_: on);
  }

  /// **Viewer updates suspended** (the Viewer's menu, or Caps Lock where
  /// Settings → Performance says so), as After Effects' Caps Lock: the views
  /// keep the picture they have while the edits go on, and draw the frame
  /// once updates resume.
  final ValueNotifier<bool> viewerSuspended = ValueNotifier(false);

  /// **Adaptive resolution limit**, from Settings → Performance or the deck:
  /// 0 is Auto, otherwise the coarsest divisor a slow drag may reach.
  void setAdaptiveResolutionLimit(int divisor) {
    workspace.performance.dragResolutionLimit = divisor;
    setDragResolutionLimit(divisor: divisor);
    workspace.settingsChanged();
  }

  void setWireframeWhileDragging(bool on) {
    workspace.performance.wireframeDrags = on;
    setWireframeDrags(on_: on);
    workspace.settingsChanged();
  }


  /// **Decode footage at shown size**, from Settings → Performance or the
  /// deck. The frame under the playhead is drawn again at the new size.
  void setDecodeAtShownSize(bool on) {
    workspace.performance.decodeAtShownSize = on;
    shell.setDecodeAtShownSize(on_: on);
    workspace.settingsChanged();
    requestFrame();
  }

  void setViewerSuspended(bool on) {
    if (viewerSuspended.value == on) return;
    viewerSuspended.value = on;
    if (!on) requestFrame();
  }

  void setPreviewCache(bool enabled) {
    setPreviewCacheEnabled(enabled: enabled);
    workspace.performance.previewCacheEnabled = enabled;
    workspace.settingsChanged();
    requestFrame();
  }

  /// Follows Caps Lock into [viewerSuspended] while the setting asks for it.
  ///
  /// Every key event looks at the lock, and only a *change* of the lock moves
  /// the Viewer. Windows reports Caps Lock as a key down at each press, macOS
  /// as a down when it locks and an up when it unlocks, and Linux can bring
  /// the lock along with any other key; comparing the lock with the last one
  /// seen works the same on all three. And a key typed after the deck's eye was
  /// pressed leaves the eye's choice alone, since the lock did not change.
  /// Never takes the key.
  bool _capsLockWatch(KeyEvent _) {
    if (workspace.performance.capsLockSuspends) _followLock();
    return false;
  }

  bool? _capsLocked;

  void _followLock({bool force = false}) {
    final locked = HardwareKeyboard.instance.lockModesEnabled
        .contains(KeyboardLockMode.capsLock);
    if (!force && locked == _capsLocked) return;
    _capsLocked = locked;
    setViewerSuspended(locked);
  }

  bool _capsLockWatching = false;

  void followCapsLock() {
    final want = workspace.performance.capsLockSuspends;
    if (want && !_capsLockWatching) {
      HardwareKeyboard.instance.addHandler(_capsLockWatch);
      _capsLockWatching = true;
      _followLock(force: true);
    } else if (!want && _capsLockWatching) {
      HardwareKeyboard.instance.removeHandler(_capsLockWatch);
      _capsLockWatching = false;
      setViewerSuspended(false);
    }
  }

  bool _followingExport = false;

  void followExportFrame(CompositionReference source, int frame) {
    if (playing.value || selectedComp != source) return;
    _followingExport = true;
    try {
      playheadFrame.value = frame;
    } finally {
      _followingExport = false;
    }
  }

  bool get _frameBlocked =>
      _followingExport || playing.value || viewerSuspended.value;

  void requestViewerFrame(ViewerSurface view, {bool force = false}) {
    if (_frameBlocked || !identical(_surfaceOf(view.engineId), view)) return;
    _releaseClosedViews();
    _askForView(view, force: force);
  }

  void requestFrame({int? changed}) {
    _askedFor.remove(changed);
    if (_frameBlocked) return;
    _releaseClosedViews();
    // **The view being worked in is asked whatever it last asked for.** This
    // is the explicit ask: something moved, or a caller wants the frame made
    // again for a reason the stamp below cannot see — the render-time column
    // being switched on is the one that bites, since a frame served from the
    // cache reports no numbers and the column never fills in.
    final active = views.active;
    if (active != null) _askForView(active, force: true);
    // **Every other view asks only when its own inputs have moved**
    // (docs/impl/multi-viewer.md §2.4 rule 1). Renders are serial on the one
    // worker thread, so four views re-rendering on every edit would be four
    // renders in front of the picture the pointer is in. A locked view on an
    // untouched composition costs one render for its whole life.
    for (final view in views.views) {
      if (view.id != active?.id) _askForView(view);
    }
  }

  /// What each view last asked for, so a view with nothing new to show asks
  /// for nothing. Keyed by the engine's own view id.
  final Map<int, String> _askedFor = {};

  /// Ask for one view's picture, when what that view is showing has actually
  /// moved (docs/impl/multi-viewer.md §2.4 rule 1).
  ///
  /// **Every view, the active one included.** Renders are serial on the one
  /// worker thread, so a view with nothing new to show is a render in front of
  /// the picture somebody is working in. The stamp is everything a picture is
  /// made of: the composition, the frame, the scale, the document revision,
  /// the way the view is looking and where it is cutting the stack short.
  /// Anything outside it that changes a picture must be said with [force].
  void _askForView(ViewerSurface view,
      {bool force = false, ({int frame, int tier})? along}) {
    if (view.mode == ViewMode.footage) {
      _askForItem(view, force: force);
      return;
    }
    final comp = compFor(view);
    if (comp == null) return;
    if (view.mode != ViewMode.composition) return;
    view.compId ??= comp.internalid.toString();
    // A 3D viewport opens on its free view of whichever comp it is shown,
    // and that asks for the picture itself.
    final viewport = views.isViewport(view);
    if (viewport && !view.cameraViews.containsKey(view.compId)) {
      view.frameOnOpen = !view.cameraPoses
          .containsKey('${view.compId}/${ViewerView.free.name}');
      setViewerView(ViewerView.free, viewId: view.engineId);
      return;
    }
    if (linesOnly(view.engineId)) return;
    // One picture in flight at a time beside the view being worked in, and in
    // a view being moved: a newer picture stops the one being made, so moves
    // that come faster than a picture is drawn would land almost none.
    final leads = playing.value
        ? view.engineId == _lead
        : view.id == views.activeId;
    final beside = (!leads && _followsPlayhead(view)) ||
        cameraDragging ||
        cameraFlying;
    if (beside) {
      final asked = _viewportAsked[view.engineId];
      if (asked != null &&
          DateTime.now().difference(asked) < const Duration(seconds: 1)) {
        _viewportWaiting.add(view.engineId);
        return;
      }
    }
    final frame = along?.frame ?? frameFor(view);
    // A viewport draws at its own tier, every other view at the comp's, and
    // half that while a slow one is being moved.
    final playScale = _playScaleOf(view) *
        (_drafting(view) ? 0.5 : 1) /
        (viewport ? 1 : along?.tier ?? 1);
    final sharper = _fullAtRest(view) &&
        !playing.value &&
        !cameraDragging &&
        !cameraFlying;
    final scale = sharper ? 1.0 : playScale;
    final stamp = '${comp.internalid}/$frame/$scale/$playScale/${model.heldRevision}/'
        '${view.look.stops}/${view.look.toneMap}/${view.region}/'
        '${view.colourView}/${view.id == views.activeId ? viewerPrefixStamp : ''}';
    if (!force && _askedFor[view.engineId] == stamp) return;
    _askedFor[view.engineId] = stamp;
    // Its 3D view first, should it have moved to a comp it looks at another
    // way: the render reads whatever the engine holds for this view.
    _pushCameraView(view, comp);
    _tellLook(view.engineId, comp);
    try {
      comp.renderFrame(
        frame: frame,
        scale: scale,
        mode: workspace.performance.playback == PlaybackMode.adaptive
            ? BridgePlaybackMode.adaptive
            : BridgePlaybackMode.everyFrame,
        // The "at effect" chip. The engine latches it, so the drags,
        // the playback and the idle fill that follow show the same picture.
        // Only the active view carries it: the chip belongs to the selection,
        // and the selection is in one view.
        prefix: view.id == views.activeId ? viewerPrefix : null,
        view: view.engineId,
        active: leads && view.id == views.activeId,
        playScale: playScale,
      );
      if (beside) _viewportAsked[view.engineId] = DateTime.now();
      if (cameraDragging || cameraFlying) {
        _askedAt[view.engineId] = DateTime.now();
      }
    } catch (_) {
      _askedFor.remove(view.engineId);
    }
  }

  /// A footage view's picture (docs/impl/multi-viewer.md §3.6): the item drawn
  /// on its own, through the scratch composition the engine builds around it.
  ///
  /// Same rule as the composition path — nothing is asked for twice — and the
  /// stamp carries the document revision, because relinking a clip or changing
  /// how it is read is exactly what makes the picture different.
  void _askForItem(ViewerSurface view, {bool force = false}) {
    if (view.angles) {
      _askForAngles(view, force: force);
      return;
    }
    if (view.sourceWaveform) return;
    final draw = view.library?.source.renderView ?? footageOf(view)?.renderView;
    if (draw == null) return;
    final facts = factsOfSource(view);
    // Still being probed, or a file with nothing in it to draw. The view shows
    // its empty state, and the probe's own answer asks again.
    if (facts == null || facts.width == 0 || facts.height == 0) return;
    final frames = framesOf(facts);
    final frame = view.sourceFrame.clamp(0, frames - 1);
    final scale = _scaleFor(view);
    final stamp = '${view.sourceKey}/$frame/$scale/${model.heldRevision}/'
        '${facts.width}/${facts.height}/'
        '${view.look.stops}/${view.look.toneMap}/${view.colourView}';
    if (!force && _askedFor[view.engineId] == stamp) return;
    _askedFor[view.engineId] = stamp;
    try {
      draw(
        frame: frame,
        scale: scale,
        width: facts.width,
        height: facts.height,
        rateNum: facts.fpsNum,
        rateDen: facts.fpsDen,
        frames: frames,
        view: view.engineId,
      );
    } catch (_) {
      _askedFor.remove(view.engineId);
    }
  }

  /// What the "at effect" chip is cutting, as one short string, so a view's
  /// stamp moves when the chip does. Empty when the picture is the whole
  /// composition, which is nearly always.
  String get viewerPrefixStamp {
    final prefix = viewerPrefix;
    if (prefix == null) return '';
    final layer = prefix.layer;
    if (layer != null) return '${layer.internallayerId}/${prefix.effect}';
    final graph = prefix.graph;
    return '${graph?.comp}/${graph?.node}';
  }

  /// The composition a view is bound to.
  ///
  /// **A view bound to nothing shows what is fronted** (docs/impl/multi-viewer
  /// §1.2): a view id the project has never heard of — a fresh workspace, a
  /// workspace someone sent you, the first view of a new project — opens on
  /// the active composition rather than on nothing. Only the active view gets
  /// that, because a background view with no binding has no claim on the
  /// fronted comp.
  CompositionReference? compFor(ViewerSurface view) {
    final id = view.compId;
    final project = _app.project;
    if (id == null) {
      return _followsPlayhead(view) || views.views.length <= 1
          ? _selectedComp
          : null;
    }
    if (project == null) return null;
    final uuid = UuidValue.withFormatValidation(id);
    if (uuid == _selectedComp?.internalid) return _selectedComp;
    return CompositionReference(
      internalproject: project.internalid,
      internalid: uuid,
    );
  }

  void _forgetClosedViewers() {
    final open = panesIn(split);
    final gone = {...views.paneViews.keys, ...views.viewportPanes}
        .where((pane) => !open.contains(pane))
        .toList();
    if (gone.isEmpty) return;
    gone.forEach(views.forgetPane);
    if (!_restoring) requestFrame();
  }

  /// The first Viewer pane in the arrangement, which is where a view that has
  /// to be invented goes. Null when no Viewer is on screen at all, in which
  /// case there is nowhere to put a picture and nothing is opened into one.
  PaneId? _firstViewerPane() {
    for (final pane in panesIn(workspace.dock)) {
      if (pane.panel == Panel.viewer) return pane;
    }
    return null;
  }

  /// Front a view: the Timeline, Effect controls, the Graph and Node panels,
  /// the Mixer, the Audio panel and the composition-scoped menu rows all
  /// follow it (docs/impl/multi-viewer.md §1.4).
  ///
  /// A view showing footage or a layer's source leaves those panels on the
  /// composition they had. Double-clicking a piece of footage must not empty
  /// the Timeline under it.
  void frontView(String id) {
    if (!views.front(id)) return;
    final view = views.byId(id);
    if (view != null && view.mode == ViewMode.composition) {
      final comp = compFor(view);
      if (comp != null && comp.internalid != _selectedComp?.internalid) {
        setSelectedComp(comp);
        return;
      }
    }
    pushViewerLook();
    // The engine's fill, cache bar and drags follow the active view, and a
    // render is how it hears which one that is.
    requestFrame();
    notifyListeners();
    rememberSession();
  }

  /// The Viewer pane the keyboard is pointed at, or the first one in the
  /// arrangement when the focus is somewhere else. Null when the workspace has
  /// no Viewer at all.
  PaneId? get currentViewerPane {
    final active = activePane.value;
    if (active != null && active.panel == Panel.viewer) return active;
    return _firstViewerPane();
  }

  /// Window ▸ New Viewer, and `Ctrl+Alt+V`. The new pane goes beside the one
  /// the keyboard is in, sharing its share of the window.
  void addViewerPanel() {
    final made = addPane(split, Panel.viewer, beside: currentViewerPane);
    activePane.value = made;
    panelsChanged();
    // Its first view opens on whatever the active view was showing, which is
    // what makes a second Viewer immediately useful.
    views.forPane(made);
    requestFrame();
  }

  /// Window ▸ 3D viewport, and the 3D view menu's own row: a Viewer panel
  /// beside the one being worked in, whose view looks at the same comp
  /// through a free camera of its own and frames every layer as it opens.
  void addViewportPanel() {
    final made = addPane(split, Panel.viewer, beside: currentViewerPane);
    views.viewportPanes.add(made);
    activePane.value = made;
    panelsChanged();
    final view = views.forPane(made).first;
    view.frameOnOpen = true;
    frontView(view.id);
    setViewerView(ViewerView.free, viewId: view.engineId);
    requestFrame();
  }

  /// The layout and the compare of the Viewer pane the keyboard is in, for
  /// the menu's ticks. One view and no compare where there is no Viewer at
  /// all, which is what the rows would show anyway.
  ViewLayout get currentViewerLayout {
    final pane = currentViewerPane;
    return pane == null ? ViewLayout.one : views.layoutOf(pane);
  }

  CompareMode get currentCompare {
    final pane = currentViewerPane;
    return pane == null ? CompareMode.none : views.compareOf(pane);
  }

  bool setViewerLayout(ViewLayout layout) {
    final pane = currentViewerPane;
    if (pane == null) return false;
    final had = views.forPane(pane).length;
    views.setLayout(pane, layout);
    _seedCameraViews(pane, had);
    saveLayout();
    requestFrame();
    return true;
  }

  /// New views of a 3D comp start the way After Effects lays them out: Top
  /// beside the view you had, or Top, Front and Right in a four-up. A view
  /// one of the others already shows is skipped.
  void _seedCameraViews(PaneId pane, int had) {
    final all = views.forPane(pane);
    if (all.length <= had) return;
    final scene = model.heldLayers.any((e) =>
        e.info.switches.threeD ||
        e.info.kind == BridgeLayerKind.camera ||
        e.info.kind == BridgeLayerKind.light);
    if (!scene) return;
    final shown = {for (final v in all.take(had)) viewOf(v.engineId)};
    final seeds = [
      ViewerView.top,
      if (all.length == 4) ...[ViewerView.front, ViewerView.right],
    ].where((v) => !shown.contains(v)).iterator;
    for (final view in all.skip(had)) {
      if (compFor(view)?.internalid != _selectedComp?.internalid) continue;
      if (!seeds.moveNext()) break;
      setViewerView(seeds.current, viewId: view.engineId);
    }
  }

  /// Swap a two-view layout between across and down. Nothing to turn in the
  /// one-view and four-view layouts, which say so rather than doing something
  /// arbitrary.
  bool turnViewerLayout() {
    final pane = currentViewerPane;
    if (pane == null) return false;
    final layout = views.layoutOf(pane);
    if (layout == ViewLayout.twoAcross) return setViewerLayout(ViewLayout.twoDown);
    if (layout == ViewLayout.twoDown) return setViewerLayout(ViewLayout.twoAcross);
    return false;
  }

  /// Put two views together as a wipe, or take the compare away. Split is the
  /// menu's other row; the chord toggles the wipe, which is the one a grade
  /// reaches for.
  bool toggleCompare() {
    final pane = currentViewerPane;
    if (pane == null) return false;
    final now = views.compareOf(pane);
    setCompareMode(
        now == CompareMode.none ? CompareMode.wipe : CompareMode.none);
    return true;
  }

  void setCompareMode(CompareMode mode) {
    final pane = currentViewerPane;
    if (pane == null) return;
    views.setCompare(pane, mode);
    if (mode == CompareMode.none) {
      final lead = views.byId(views.paneViews[pane]?.firstOrNull);
      if (lead != null) {
        frontView(lead.id);
        final comp = lead.mode == ViewMode.composition ? compFor(lead) : null;
        if (comp != null && comp.internalid != _selectedComp?.internalid) {
          setSelectedComp(comp);
        }
      }
    }
    saveLayout();
    requestFrame();
  }

  List<(CompositionReference, String)> get compareChoices {
    final pane = currentViewerPane;
    final ids = pane == null ? null : views.paneViews[pane];
    final first = ids == null || ids.isEmpty ? null : views.byId(ids.first);
    return [
      for (final c in _app.comps())
        if (c.$1.internalid.toString() != first?.compId) c,
    ];
  }

  String? get compareSideB {
    final pane = currentViewerPane;
    if (pane == null || !views.compareOf(pane).pairsViews) return null;
    final ids = views.paneViews[pane];
    return ids == null || ids.length < 2 ? null : views.byId(ids[1])?.compId;
  }

  /// Put [comp] on the compare's second side, wiping against it unless a
  /// split is up. Locked, so opening another composition leaves it there.
  void compareWith(CompositionReference comp) {
    final pane = currentViewerPane;
    if (pane == null) return;
    if (!views.compareOf(pane).pairsViews) {
      views.setCompare(pane, CompareMode.wipe);
    }
    final side = views.forPane(pane).elementAtOrNull(1);
    if (side == null) return;
    side
      ..mode = ViewMode.composition
      ..compId = comp.internalid.toString()
      ..itemId = null
      ..locked = true;
    views.touch();
    saveLayout();
    requestFrame();
  }

  void swapCompare() {
    final pane = currentViewerPane;
    if (pane == null) return;
    views.swapCompare(pane);
    saveLayout();
    requestFrame();
  }

  /// Which view the transport plays (docs/07 §2, "always preview this view").
  /// Pressing it on the view already named takes the naming away, so the
  /// transport goes back to following whichever view is active.
  void toggleAlwaysPreview() {
    final view = views.active;
    if (view == null) return;
    views.alwaysPreviewId = views.alwaysPreviewId == view.id ? null : view.id;
    views.touch();
    saveLayout();
  }

  /// Share the way of looking across every view, as After Effects has it. Not
  /// a second copy of the state: with it on, every view simply reads the
  /// active view's, and turning it off leaves each holding what it was
  /// showing.
  void setShareViewOptions(bool share) {
    if (views.shareViewOptions == share) return;
    views.shareViewOptions = share;
    views.touch();
    saveLayout();
    requestFrame();
  }

  /// The pane filling the window, or null when the arrangement is showing
  /// normally (docs/07 §1.1's backtick).
  final ValueNotifier<PaneId?> maximisedPane = ValueNotifier(null);

  /// Fill the window with the pane the keyboard is in, or put the arrangement
  /// back. **Not part of the arrangement**: it is a way of looking at one for
  /// a moment, so it is not written down and a restart opens as it was.
  void toggleMaximisedPane([PaneId? pane]) {
    final want = pane != null && panesIn(workspace.dock).contains(pane)
        ? pane
        : activePane.value;
    if (want == null) return;
    maximisedPane.value =
        shownMaximised(workspace.dock, maximisedPane.value, want) ? null : want;
  }

  /// Cinema: the active view alone, filling the window. The same mechanism as
  /// the panel maximise above, one level down, so Escape leaves both by the
  /// same road (docs/07 §14.1).
  void toggleCinema() {
    final pane = currentViewerPane;
    if (pane == null) return;
    toggleMaximisedPane(pane);
  }

  /// Lock or unlock a view (docs/07 §2.6). Project state: a lock is a
  /// reference to project content, so it rides in the project rather than the
  /// workspace and Ctrl+Z never undoes one.
  void setViewLocked(String id, bool locked) {
    final view = views.byId(id);
    if (view == null || view.locked == locked) return;
    view.locked = locked;
    views.touch();
    notifyListeners();
    rememberSession();
  }

  /// Which frame a view is standing on: the live playhead for the view the
  /// user is working in and any other view of its comp, and the frame its own
  /// composition was left at for every other.
  int frameFor(ViewerSurface view) {
    if (_followsPlayhead(view)) return playheadFrame.value;
    return compViews[view.compId]?.frame ?? 0;
  }

  /// Whether a view shows the live playhead: the active view, and the view the
  /// transport would play into when the active one is a footage view. A source
  /// side beside the composition, loading or marking a clip makes the source
  /// the active view, and the composition beside it must go on following the
  /// playhead.
  bool _followsPlayhead(ViewerSurface view) =>
      view.id == views.activeId ||
      view.id ==
          views.leading(_selectedComp?.internalid.toString())?.id ||
      (view.compId != null &&
          view.compId == _selectedComp?.internalid.toString());

  /// A frame arrived. While playing, the picture leads and the playhead follows
  /// it — that is what makes the transport show the frame actually on screen
  /// rather than the one the engine was asked for. Adaptive playback counts
  /// the playhead on between pictures ([_clock]), and each picture re-anchors
  /// the count. Paused, the playhead is the user's and is left alone.
  void _arrived(int frame) {
    frameArrived.value++;
    if (!playing.value) return;
    audioNotices.read(audioClock(), _app);
    // After a turn, a frame outside the work area is the old leg running on,
    // and the first frame inside it is the new leg arriving.
    final loop = _loop;
    if (_turned && loop != null) {
      if (frame < loop.start || frame > loop.end) return;
      _turned = false;
    }
    // A backwards shuttle stops at the start of its span rather than turning.
    if (_shuttlePercent < 0 && frame <= _clockEnd) {
      playheadFrame.value = _clockEnd;
      stopPlayback(restorePlayhead: false);
      return;
    }
    final engineLoop = _engineLoopStart != null;
    final wrapped = engineLoop && (_clockAnchor?.frame ?? frame) > frame;
    _clockAnchor = (frame: frame, micros: _clockWatch.elapsedMicroseconds);
    // The adaptive clock may already stand a frame past this picture, and pulling
    // the playhead back would make it twitch at every present.
    if (wrapped || _ahead(frame) || !_clock.isActive) {
      playheadFrame.value = frame;
    }
    // The end of the work area: the frame there is shown, then the loop mode
    // says what comes next (docs/07 §9). A new leg is started through `play`
    // rather than by moving the playhead, because the sound and the
    // scheduler's clock both take their baseline from the frame play was
    // asked for.
    final comp = selectedComp;
    if (engineLoop || loop == null || comp == null || _shuttlePercent < 0) return;
    switch (_loopModeOverride ?? workspace.performance.loop) {
      case LoopMode.workArea:
        if (frame >= loop.end) {
          _turn(comp, loop.start, reverse: false);
        }
      case LoopMode.once:
        break;
      case LoopMode.pingPong:
        // The turn frame has just been shown, so the next leg starts one
        // frame past it rather than showing it twice.
        if (!_reverse && frame >= loop.end) {
          _turn(comp, loop.end - 1, reverse: true);
        } else if (_reverse && frame <= loop.start) {
          _turn(comp, loop.start + 1, reverse: false);
        }
    }
  }

  void _turn(CompositionReference comp, int frame, {required bool reverse}) {
    final loop = _loop;
    if (loop == null) return;
    _reverse = reverse;
    _turned = true;
    playheadFrame.value = frame;
    _clockAnchor = null;
    _clockEnd = reverse ? loop.start : loop.end;
    _playFrom(comp, frame);
  }

  /// Keep transport position with the edit that just moved it, for undo and redo.
  void seekAfterEdit(int frame) {
    final comp = selectedComp;
    final before = playheadFrame.value;
    _seekWithEdit(frame);
    if (comp != null && before != playheadFrame.value) {
      _app.project?.rememberEditPlayhead(
          comp: comp.internalid, before: before, after: playheadFrame.value);
    }
  }

  /// Move the playhead because the user is taking hold of it — a drag on the
  /// time ruler, a click in the lane area.
  ///
  /// Different from setting [playheadFrame] directly in one way that matters:
  /// it **stops the transport first**. Scrubbing against running playback was
  /// unwinnable — the engine hands back a frame every tick and each one moved
  /// the playhead straight back off the pointer — so taking hold of it means
  /// taking it off the transport. The playhead does *not* return to where play
  /// started here: the point of the gesture is to end up somewhere else.
  void scrubTo(int frame) {
    if (frame != playheadFrame.value) _app.sendHeldTyping();
    final played = playing.value;
    if (played) stopPlayback(restorePlayhead: false, settle: false);
    playheadFrame.value = frame;
    if (played) _settleBeside();
  }

  /// Move the playhead by `delta` frames, clamped to the fronted composition.
  void stepFrame(int delta) {
    final comp = selectedComp;
    if (comp == null) return;
    final before = playheadFrame.value;
    scrubTo((before + delta).clamp(0, 0x7fffffff));
    if (delta.abs() == 1 && playheadFrame.value != before) {
      PlayheadScrub.step(this, comp, playheadFrame.value);
    }
  }

  /// The locale the interface is currently drawn in — the saved choice, or the
  /// machine's own language when nothing has been chosen.
  Locale get locale {
    final saved = workspace.interface.language;
    return saved == null ? systemLocale() : localeFromTag(saved);
  }

  /// Point `t` at the current language. Cheap and idempotent, which is why it
  /// can hang off every workspace change rather than needing to know which
  /// setting moved.
  void _applyLanguage() => useLocale(locale);

  /// Settings → Interface → Language. Null means follow the machine.
  void setLanguage(String? tag) {
    workspace.interface.language = tag;
    workspace.settingsChanged();
  }

  void resetLayout() => workspace.resetWorkspaceLayout();

  /// Remember a layout the user changed by dragging a panel — app-wide, and
  /// against the open project, which is what makes two projects able to be
  /// arranged differently.
  void saveLayout() {
    _forgetClosedViewers();
    // A workspace of the user's own keeps the arrangement they drag it into
    // (docs/07 §1.4); a preset's factory layout is not theirs to overwrite.
    workspace.rememberActiveWorkspaceLayout();
    _rememberSetupDock();
    rememberSession();
    workspace.save();
  }

  void panelsChanged() {
    _forgetClosedViewers();
    _rememberSetupDock();
    rememberSession();
    workspace.touch();
  }

  /// The displays there are, the primary one first, as the runner last said.
  /// Empty until it has, and where no runner answers.
  final ValueNotifier<List<NativeDisplay>> displays = ValueNotifier(const []);

  /// The display the video monitor fills, in the system's units, or null
  /// when it is off (lib/shell/video_monitor.dart).
  final ValueNotifier<Rect?> videoMonitor = ValueNotifier(null);

  /// Put the video monitor on [display], or take it down with null. Kept for
  /// the displays in use, so it comes back with them.
  void setVideoMonitor(Rect? display) {
    if (videoMonitor.value == display) return;
    videoMonitor.value = display;
    final setup = displaySetup;
    if (setup.isEmpty) return;
    if (display == null) {
      final was = workspace.videoMonitors[setup];
      if (was != null) workspace.videoMonitors[setup] = [...was.take(4), 0];
    } else {
      workspace.videoMonitors[setup] = [
        display.left,
        display.top,
        display.width,
        display.height,
      ];
    }
    workspace.save();
  }

  /// The video monitor on or off, for its key: on, it goes on the display it
  /// was last on with these displays, else the first one the main window is
  /// not on, else the main window's own.
  Future<void> toggleVideoMonitor() async {
    if (videoMonitor.value != null) {
      setVideoMonitor(null);
      return;
    }
    final all = displays.value;
    if (all.isEmpty) return;
    final main = await NativeWindows.frame();
    final remembered = workspace.videoMonitors[displaySetup];
    final last = remembered == null
        ? null
        : Rect.fromLTWH(
            remembered[0], remembered[1], remembered[2], remembered[3]);
    final other = [
      for (final d in all)
        if (d.bounds != main?.display) d.bounds,
    ];
    setVideoMonitor(all.any((d) => d.bounds == last)
        ? last
        : other.isNotEmpty
            ? other.first
            : all.first.bounds);
  }

  /// Which displays there are, as the string an arrangement is remembered
  /// against. Empty while none are known.
  String get displaySetup => displaySetupOf(displays.value);

  void _rememberSetupDock() {
    final setup = displaySetup;
    if (setup.isEmpty) return;
    workspace.setupDocks =
        rememberSetupDock(workspace.setupDocks, setup, workspace.ownSetupDock);
    workspace.dockSetup = setup;
  }

  /// Ask the runner which displays there are, and bring back the arrangement
  /// last used with them when they are not the ones the arrangement in use
  /// was last used with: Lumit starting on a laptop that was last closed at a
  /// desk, or a second screen plugged in or taken away while it runs. Only
  /// when one side or the other has a floating window: panels docked in the
  /// main window stay where they were put. With none remembered for them, the
  /// arrangement stays, and the dock brings any window whose display has gone
  /// back into view.
  Future<void> refreshDisplays() async {
    final now = await NativeWindows.displays();
    if (now.isEmpty) return;
    displays.value = now;
    final setup = displaySetup;
    NativeWindows.setupInUse = setup;
    // The video monitor comes back on the display it was on with these
    // displays, and goes when its display has.
    final monitor = workspace.videoMonitors[setup];
    final on = monitor == null || monitor.length > 4
        ? null
        : Rect.fromLTWH(monitor[0], monitor[1], monitor[2], monitor[3]);
    videoMonitor.value =
        on != null && now.any((d) => d.bounds == on) ? on : null;
    final was = workspace.dockSetup;
    if (was == setup) return;
    if (was != null) {
      workspace.setupDocks =
          rememberSetupDock(workspace.setupDocks, was, workspace.ownSetupDock);
    }
    final mine = workspace.setupDocks[setup];
    final remembered =
        _projectSetupDocks()[setup] ?? (workspace.borrowed ? null : mine);
    workspace.dockSetup = setup;
    if (workspace.borrowed &&
        (workspace.dock.windows.isNotEmpty ||
            _floats(workspace.ownDock) ||
            _floats(mine))) {
      _applyDock(mine,
          (d) => workspace.showOwnDock(d,
              user: mine?[setupWorkspace], saved: mine?[setupPreset]));
    }
    if (remembered != null &&
        (workspace.dock.windows.isNotEmpty || _floats(remembered))) {
      _applyDock(remembered,
          (d) => workspace.showDock(d,
              user: remembered[setupWorkspace],
              saved: remembered[setupPreset]));
    } else {
      // The one on screen stays, so it is the one for these displays now.
      // Not with nothing remembered for them: a window's place on a display
      // that has gone is not kept against the ones left.
      if (remembered != null) {
        _rememberSetupDock();
        rememberSession();
      }
      workspace.save();
    }
  }

  static bool _floats(Map<String, dynamic>? json) {
    if (json == null) return false;
    try {
      final parsed = DockNode.fromJson(json);
      return parsed is DockSplit && parsed.windows.isNotEmpty;
    } catch (_) {
      return false;
    }
  }

  void setShape(ThemeShape next) => workspace.setShape(next);

  CompositionReference? _selectedComp;

  /// The composition the panels that follow the active view are showing: the
  /// Timeline, Effect controls, the Graph and Node panels, the Mixer, the
  /// Audio panel and the composition-scoped menu rows
  /// (docs/impl/multi-viewer.md §1.4).
  ///
  /// A reading of the active view rather than a global of its own, which is
  /// what makes fronting a view move all of them at once. A view showing
  /// footage or a layer's source leaves this where it was: double-clicking a
  /// piece of footage must not empty the Timeline under it.
  CompositionReference? get selectedComp => _selectedComp;

  int get activeViewId => views.active?.engineId ?? 0;

  /// The fronted comp as the panels draw it — refreshed by one bridge
  /// call when the engine reports a change, read by everything else for free.
  final CompModel model = CompModel();
  final _cameraRows = <(UuidValue, UuidValue, UuidValue), CameraRows>{};

  CameraRows cameraRows(LayerReference layer) => _cameraRows.putIfAbsent(
      (layer.internalprojectId, layer.internalcompId, layer.internallayerId),
      () => CameraRows(layer,
          model: model, frame: playheadFrame, playing: playing));

  late final artworkTargets = ArtworkEditTargets(
    (revision) => PropertyScope(_app, model, revision, _stageClipCurves),
    playheadFrame,
    model.showsControls,
  );

  ArtworkEditTarget? heldArtwork(String clipId) {
    final pick = cutClip.value;
    return pick == null || pick.clip.toString() != clipId
        ? null
        : artworkTargets.held(selectedComp, model, pick);
  }

  final TemplateControls templateControls = TemplateControls();

  final ViewerViews views = ViewerViews();

  /// One texture controller per view, made when a view is first given a
  /// picture: a view that has never drawn has nothing to register.
  final Map<int, ViewerTextureController> _controllers = {};

  ViewerTextureController controllerFor(int engineId) =>
      _controllers.putIfAbsent(engineId, () => ViewerTextureController());

  int presentedFramesFor(int engineId) =>
      _controllers[engineId]?.presentedFrames ?? 0;

  /// The active view's controller, which is what the one-Viewer code paths
  /// and the tests mean by "the" controller.
  ViewerTextureController get controller =>
      controllerFor(views.active?.engineId ?? 0);

  /// Hand back the textures of views that have closed, on both sides: the
  /// engine drops their pooled shared targets, and the runner unregisters.
  void _releaseClosedViews() {
    for (final engineId in views.takeClosed()) {
      _askedFor.remove(engineId);
      _controllers.remove(engineId)?.dispose();
      _pushedCamera.remove(engineId);
      _pushedLooks.remove(engineId);
      _viewportAsked.remove(engineId);
      _viewportWaiting.remove(engineId);
      _besideAsked.remove(engineId);
      _besideTook.remove(engineId);
      _askedAt.remove(engineId);
      _pictureTook.remove(engineId);
      _slowMove.remove(engineId);
      viewProjections.forget(engineId);
      try {
        _app.project?.closeViewerView(view: engineId);
      } catch (_) {
      }
    }
  }

  /// The platform texture the Viewer draws — the only frame transport:
  /// every frame arrives as a GPU handle, never as pixels. Null before the
  /// first registration.
  ValueNotifier<int?> viewerFrameid = ValueNotifier(null);

  /// The layer everything single-layer works on: Effect controls, the keyboard
  /// commands, the Timeline's fold-out. The *primary* of the selection below.
  ValueNotifier<LayerReference?> selectedLayer = ValueNotifier(null);

  final CaptionSelection captionSelection = CaptionSelection();

  CaptionTracks get captionTracks =>
      _captionTracks ??= CaptionTracks(this, _app.onChange);
  CaptionTracks? _captionTracks;

  /// Which box the Graph panel has picked, or null for none.
  ///
  /// Session state at the shell level for the same reason the armed tool is:
  /// it is set in one panel and read in another — the Node panel draws the
  /// picked box's parameter rows — and neither should have to be mounted for
  /// the other to work. An *effect* box also fronts itself in the ordinary
  /// effect selection; this notifier is what carries the boxes that
  /// selection cannot name, the drivers among them.
  final ValueNotifier<BridgeNodeRef?> graphNode = ValueNotifier(null);

  /// Which box the **node graph composition's** canvas has picked, or null for
  /// none (docs/impl/node-graph-comp.md §4.2).
  ///
  /// Its own notifier rather than [graphNode] because a node graph's boxes are
  /// plain ids and a layer graph's are a union: one field carrying either would
  /// be two meanings in one place. The label rides along so the Node panel's
  /// header and the Viewer's chip can name the box without a call, and
  /// `picture` says whether the box makes one: a driver, a value Input and the
  /// Output make none, so those offer no chip (§4.5).
  ///
  /// Cleared when the fronted composition changes, since a box names a box in
  /// one graph and nothing at all in the next.
  final ValueNotifier<({UuidValue id, String label, bool picture})?>
      compGraphNode = ValueNotifier(null);

  /// A pick asked for from the Node panel's index on a node graph
  /// composition: the box to pick, or none to clear the pick. Its own
  /// notifier rather than [compGraphNode], which every canvas publishes to:
  /// the Graph panel's canvas answers an ask, and the Timeline's canvas keeps
  /// its own pick. Cleared once answered.
  final ValueNotifier<({UuidValue? id})?> compGraphPickAsk =
      ValueNotifier(null);

  /// A box's menu asked for from the Node panel's heading: the box's key on
  /// its canvas and the point to open at. The canvas owns every row of that
  /// menu, so it is opened there and cleared once answered.
  final ValueNotifier<({String key, Offset at})?> graphBoxMenuAsk =
      ValueNotifier(null);

  final ValueNotifier<UuidValue?> revealEffect = ValueNotifier(null);

  void revealEffectCard(LayerReference layer, UuidValue effect) {
    if (!panelVisible(split, Panel.effectControls)) {
      setPanelVisible(split, Panel.effectControls, true);
      panelsChanged();
    }
    frontPanel(Panel.effectControls);
    setEffectSelection(layer, [effect]);
    revealEffect.value = effect;
  }

  final ValueNotifier<BridgeNodeRef?> frameBoxRequest = ValueNotifier(null);

  void revealBox(LayerReference layer, BridgeNodeRef node) {
    showNodeIn(Panel.graph, layer, node);
    frameBoxRequest.value = null;
    frameBoxRequest.value = node;
  }

  void showNodeIn(Panel panel, LayerReference layer, BridgeNodeRef node) {
    if (!panelVisible(split, panel)) {
      setPanelVisible(split, panel, true);
      panelsChanged();
    }
    frontPanel(panel);
    if (selectedLayer.value?.internallayerId != layer.internallayerId) {
      setSelection([layer]);
    }
    // Set twice so a listener hears it even when the same box is asked for.
    graphNode.value = null;
    graphNode.value = node;
  }

  /// The Custom shader whose **inner graph** the Graph panel is showing
  /// (docs/impl/custom-shader.md §4.2), or null when it shows the
  /// layer's own graph.
  ///
  /// Shell-level for the reason [graphNode] is: it is set by a double-click in
  /// one panel (the Graph panel's box, or the Effect controls heading — one
  /// selection) and read by the Graph panel, and neither should have to
  /// be mounted for the other to work. The names ride along so the breadcrumb
  /// costs no call in a rebuild.
  final ValueNotifier<ShaderGraphEntry?> shaderGraphEntry = ValueNotifier(null);

  bool get inShaderGraph =>
      activePanel == Panel.graph && shaderGraphEntry.value != null;

  final ValueNotifier<int?> shaderGraphNode = ValueNotifier(null);

  Map<int, String> shaderGraphWords = const {};

  final Map<String, ({Offset pan, double zoom})> shaderGraphViews = {};

  /// Enter one Custom shader's inner graph: entering a shader node works like
  /// entering a precomp. The one funnel both surfaces call, so the names in
  /// the breadcrumb are captured the same way whichever double-click it was.
  void enterShaderGraph(LayerReference layer, UuidValue effect,
      {required String effectName}) {
    var compName = '';
    var layerName = '';
    try {
      compName = _selectedComp?.getSettings().name ?? '';
      layerName = graphSourceName(layer);
    } catch (_) {
    }
    shaderGraphNode.value = null;
    shaderGraphEntry.value = (
      home: InstanceHome.layer(layer),
      effect: effect,
      compName: compName,
      layerName: layerName,
      effectName: effectName,
      layer: layer,
      comp: null,
    );
  }

  void enterShaderGraphInComp(CompositionReference comp, UuidValue effect,
      {required String effectName}) {
    var compName = '';
    try {
      compName = comp.getSettings().name;
    } catch (_) {
    }
    shaderGraphNode.value = null;
    shaderGraphEntry.value = (
      home: InstanceHome.graph(comp),
      effect: effect,
      compName: compName,
      layerName: null,
      effectName: effectName,
      layer: null,
      comp: comp,
    );
  }

  void exitShaderGraph() {
    shaderGraphNode.value = null;
    shaderGraphEntry.value = null;
  }

  /// What Copy put down, for Paste to pick up. One tray for the
  /// session, shared by the Edit menu and the panels.
  ///
  /// Read directly; **written through the two methods below**, because Paste is
  /// greyed out while it is empty and a menu that never hears about the copy
  /// stays greyed until something else happens to repaint it.
  final LumitClipboard clipboard = LumitClipboard();

  /// Copy a layer, and tell the interface so Paste ungreys.
  ///
  /// **Mirrored to the system clipboard**: a copy that leaves no trace
  /// anywhere the machine can see reads exactly like a copy that did nothing —
  /// paste into a text editor and nothing arrives. The document is the text.
  void copyLayerToClipboard(String text) {
    clipboard.putLayer(text);
    Clipboard.setData(ClipboardData(text: text));
    notifyListeners();
  }

  void copyEffectsToClipboard(String text) {
    clipboard.putEffects(text);
    Clipboard.setData(ClipboardData(text: text));
    notifyListeners();
  }

  void copyTransitionToClipboard(String text) {
    clipboard.putTransition(text);
    Clipboard.setData(ClipboardData(text: text));
    notifyListeners();
  }

  void copyMasksToClipboard(String text) {
    clipboard.putMasks(text);
    Clipboard.setData(ClipboardData(text: text));
    notifyListeners();
  }

  /// Take a Lumit document off the **system** clipboard into the tray, if
  /// there is one there and the tray has nothing of its own.
  ///
  /// This is how a copy made in another Lumit window arrives, and how a paste
  /// still works after something else was copied in between. Ordinary text is
  /// left alone ([lumitDocumentKind]), and so is a clipboard a browser refuses.
  Future<bool> adoptSystemClipboard() async {
    final text = await Clipboard.getData(Clipboard.kTextPlain)
        .then((data) => data?.text, onError: (Object _) => null);
    if (text == null) return false;
    if (text == clipboard.text) return !clipboard.isEmpty;
    switch (lumitDocumentKind(text)) {
      case ClipboardKind.layer:
        clipboard.putLayer(text);
      case ClipboardKind.effects:
        clipboard.putEffects(text);
      case ClipboardKind.transition:
        clipboard.putTransition(text);
      case ClipboardKind.masks:
        clipboard.putMasks(text);
      case null:
        return false;
    }
    notifyListeners();
    return true;
  }

  /// Whether something else has been copied since the tray was filled: the
  /// text it mirrored to the system clipboard is no longer there. Ordinary
  /// text, a picture and files all count.
  Future<bool> systemClipboardMovedOn() async {
    final text = await Clipboard.getData(Clipboard.kTextPlain)
        .then((data) => data?.text, onError: (Object _) => null);
    return text != clipboard.text;
  }

  final ValueNotifier<({UuidValue layer, String part})?> pickedPart =
      ValueNotifier(null);

  /// The whole selection, primary first.
  ///
  /// Kept beside [selectedLayer] rather than replacing it, because almost
  /// everything in the application acts on one layer and reads it directly —
  /// and a second notifier is cheaper than teaching forty call sites to take
  /// the first element of a list. The two are held in step by [_syncSelection]:
  /// setting [selectedLayer] on its own (which the Timeline and the tests do)
  /// makes that layer the entire selection, which is exactly what clicking one
  /// row means.
  final ValueNotifier<List<LayerReference>> selectedLayers =
      ValueNotifier(const []);

  /// The selection as ids, for a "is this one selected?" test that does not
  /// walk the list per layer per paint.
  Set<UuidValue> get selectedLayerIds =>
      {for (final layer in selectedLayers.value) layer.internallayerId};

  /// **Every layer the Viewer may draw an outline or an editable point on** —
  /// the selection, plus any layer a *property* of which is picked in the
  /// Timeline (picking a mask's Path row offers that mask's points without the
  /// layer itself ever being clicked).
  ///
  /// One definition rather than two, because two things now depend on it and
  /// they must not drift: the gizmo draws these layers' mask outlines, and the
  /// stage asks the engine for those masks' *interpolated* shapes. A
  /// layer that fell out of this set while its outline was still drawn would
  /// silently go back to drawing the shape the drawing tools last wrote rather
  /// than the one the picture shows, which is the old bug back again.
  ///
  /// Ids as strings, because half of it arrives as the head of a property path
  /// and parsing it back would be a throw waiting for a path shape nobody
  /// promised.
  Set<String> get outlinedLayerIds => {
        for (final layer in selectedLayers.value)
          layer.internallayerId.toString(),
        for (final path in selectedProperties.value)
          if (path.indexOf('/') > 0) path.substring(0, path.indexOf('/')),
      };

  /// The selected layers in the order they joined the selection, which is
  /// what a stagger set to *Order clicked* follows.
  List<UuidValue> get selectionInClickOrder => _clickOrder;
  List<UuidValue> _clickOrder = const [];

  /// Keeps the layers still selected where they were and adds the new ones
  /// at the end, whichever way the selection was changed.
  void _noteClickOrder() {
    final now = [for (final l in selectedLayers.value) l.internallayerId];
    final held = now.toSet();
    final kept = [
      for (final id in _clickOrder)
        if (held.contains(id)) id
    ];
    final seen = kept.toSet();
    _clickOrder = List.unmodifiable([
      ...kept,
      for (final id in now)
        if (seen.add(id)) id
    ]);
  }

  void setSelection(List<LayerReference> layers) {
    clearTimelineClips();
    _selectLayers(layers);
  }

  void _selectLayers(List<LayerReference> layers) {
    selectedLayers.value = List.unmodifiable(layers);
    selectedLayer.value = layers.isEmpty ? null : layers.first;
    if (!layers.any((l) => l.internallayerId == pickedPart.value?.layer)) {
      pickedPart.value = null;
    }
    // An effect belongs to a layer, so picking a different layer cannot leave
    // the old layer's effects picked — Copy would then act on something
    // no longer on screen.
    clearEffectSelection();
    // And choosing layers is choosing a layer subject: the group header the
    // panel was showing stands down. The Timeline's group click sets
    // it back after routing through here, which is what keeps the order
    // honest — see its onSelect.
    selectedGroupHeader.value = null;
  }

  /// The **layer group** whose header the Effect controls panel is showing
  /// (docs/impl/group-effects.md §6), or null while the subject is a
  /// layer. Set by the Timeline's header click after it selects the members;
  /// cleared by any layer selection.
  final ValueNotifier<UuidValue?> selectedGroupHeader = ValueNotifier(null);

  /// The effects picked out of one layer's stack, as instance ids in
  /// **stack order** — what Copy and Cut act on when it is not empty.
  ///
  /// Held here rather than in either panel because an effect is picked in two
  /// places — the Effect controls panel's heading and the Timeline fold-out's
  /// row — and one selection shown in both is what makes those two places one
  /// interface rather than two. [selectedEffectsLayer] is the layer they are
  /// on: the effect ids alone name nothing the engine can find.
  final ValueNotifier<List<UuidValue>> selectedEffects =
      ValueNotifier(const []);
  EffectTarget? selectedEffectTarget;
  LayerReference? get selectedEffectsLayer =>
      selectedEffectTarget?.clip == null ? selectedEffectTarget?.layer : null;

  /// The same two answers as one value, published for the section headings to
  /// listen to ([FxSelection]). Kept beside the fields rather than replacing
  /// them because the rules here read and edit them directly; this is the
  /// snapshot a heading watches, and it is what makes picking an effect
  /// recolour the headings whose answer changed instead of redrawing the panel
  /// they sit in.
  final ValueNotifier<FxSelection> pickedEffects =
      ValueNotifier(const FxSelection());

  /// Hand the headings the effect selection as it now stands. Silent when it
  /// says the same thing, so a publish that changes nothing costs no repaint.
  void _publishPickedEffects() {
    final layer = selectedEffectTarget?.path;
    final held = pickedEffects.value;
    if (held.layer == layer &&
        listEquals(held.effects, selectedEffects.value)) {
      return;
    }
    pickedEffects.value =
        FxSelection(layer: layer, effects: selectedEffects.value);
  }

  /// Whether the Viewer is showing the picture **at** the selected effect —
  /// that layer's stack stopping there — rather than the finished composition.
  /// The "at effect" chip over the picture is what turns it on.
  ///
  /// Session state at the shell level, like the armed tool and the picked
  /// graph box: it is set on the Viewer and read where the render is asked
  /// for, and the two need not be mounted together.
  final ValueNotifier<bool> atSelectedEffect = ValueNotifier(false);

  /// The points the chip has been left engaged at, by node, for the session
  /// (N4).
  ///
  /// **The chip is per box, and it stays as it was left.** Walking back onto a
  /// box you were looking *at* shows it at that box again, without asking
  /// twice; walking back onto one you turned off shows the finished picture.
  /// A box that has never been answered takes the answer the walk arrived
  /// with — which is what makes stepping down a stack with the chip on keep
  /// working — and keeps it from then on.
  ///
  /// Session state, not document state: this is a way of *looking*, so it has
  /// no business in the file, on the undo stack, or in what "unsaved changes"
  /// means. It goes when the application does.
  final Map<String, bool> _atNodes = {};

  /// The point on the chain the chip is about: the layer, and the effect the
  /// stack stops **after** — null for the layer's own picture, which is the
  /// Source box (N4). Null altogether when nothing names a single point.
  ///
  /// One picked effect names one, in either panel that picks effects. The
  /// Source box carries no effect id and so cannot ride that selection at all;
  /// the Graph panel's own pick is what names it.
  (LayerReference, UuidValue?)? get viewerPrefixPoint {
    final target = selectedEffectTarget;
    final layer = target?.layer.forGraph(target.clip);
    final picked = selectedEffects.value;
    if (layer != null && picked.length == 1) return (layer, picked.single);
    final onSource = graphLayer;
    if (graphNode.value is BridgeNodeRef_Source && onSource != null) {
      return (onSource, null);
    }
    return null;
  }

  /// The **node graph's** point: the comp, and the box the picture is read at
  /// (docs/impl/node-graph-comp.md §4.5). Null unless a box that makes a
  /// picture is picked. A driver, a value Input and the Output offer none.
  ///
  /// Derived from the canvas's own pick, so it costs no call: the box says
  /// whether it makes a picture when it publishes itself.
  BridgeGraphPoint? get viewerGraphPoint {
    final comp = nodeSubject;
    final box = compGraphNode.value;
    if (comp == null || box == null || !box.picture) return null;
    return BridgeGraphPoint(comp: comp.internalid, node: box.id);
  }

  /// The box inside the open Custom shader the picture is read at, with the
  /// shader it is in. Null unless a box that makes a value is picked there;
  /// the Result is the shader's own picture.
  ({ShaderGraphEntry entry, int node})? get viewerShaderPoint {
    final entry = shaderGraphEntry.value;
    final node = shaderGraphNode.value;
    if (entry == null || node == null) return null;
    if (!shaderGraphWords.containsKey(node)) return null;
    return (entry: entry, node: node);
  }

  String? get _chipNodeKey {
    if (viewerShaderPoint case final shader?) {
      return 'shader:${shader.entry.effect}/${shader.node}';
    }
    if (viewerGraphPoint case final graph?) {
      return 'graph:${graph.comp}/${graph.node}';
    }
    final point = viewerPrefixPoint;
    if (point == null) return null;
    return '${point.$1.graphClip ?? point.$1.internallayerId}/${point.$2 ?? 'source'}';
  }

  /// Where the Viewer is cutting the stack, or null for the picture as the
  /// document has it — read by [requestFrame] and by nothing else.
  ///
  /// **Derived, never stored.** The picked point and the chip engaged is the
  /// whole of it, so the cut cannot drift from the selection it names: there is
  /// no second copy to keep in step. A run of effects picked names no single
  /// point and so cuts nothing.
  BridgePrefixPoint? get viewerPrefix {
    if (!atSelectedEffect.value) return null;
    if (viewerShaderPoint case (:final entry, :final node)) {
      if (entry.comp case final comp?) {
        return BridgePrefixPoint(
            graph: BridgeGraphPoint(comp: comp.internalid, node: entry.effect),
            shaderNode: node);
      }
      if (entry.layer case final layer?) {
        return BridgePrefixPoint(
            layer: layer, effect: entry.effect, shaderNode: node);
      }
    }
    if (viewerGraphPoint case final graph?) {
      return BridgePrefixPoint(graph: graph);
    }
    final point = viewerPrefixPoint;
    if (point == null) return null;
    return BridgePrefixPoint(layer: point.$1, effect: point.$2);
  }

  /// Turn the chip on or off, and show what it asks for.
  ///
  /// The render is the point: nothing else tells the engine, and the frame the
  /// Viewer is already showing is of the other picture. One call, which is the
  /// same one a playhead step makes. The answer is remembered against this box,
  /// so coming back to it comes back to this.
  void setAtSelectedEffect(bool on) {
    if (_chipNodeKey case final key?) _atNodes[key] = on;
    if (atSelectedEffect.value == on) return;
    atSelectedEffect.value = on;
    requestFrame();
  }

  /// Follow the pick: the chip reads how this box was last left (N4).
  ///
  /// Picking a **different** box moves the point and shows that box's own
  /// answer — walking down a stack watching each effect land is what it is for.
  /// Picking a run, or nothing, leaves no single point to stop at, so the chip
  /// goes off: one that outlived its selection would leave the Viewer quietly
  /// showing a truncated composition with nothing on screen saying why.
  ///
  /// Silent unless the answer actually changes, because a box is picked on
  /// every click in three panels and a render apiece would be a render nobody
  /// asked for.
  void _followSelectionWithChip() {
    final key = _chipNodeKey;
    final on = key == null ? false : _atNodes[key] ?? atSelectedEffect.value;
    if (key != null) _atNodes[key] = on;
    if (atSelectedEffect.value == on) return;
    atSelectedEffect.value = on;
    requestFrame();
  }

  /// Replace the effect selection outright — what the Timeline hands over,
  /// having already applied the click rules to its own rows.
  void setEffectSelection(LayerReference layer, List<UuidValue> effects, {UuidValue? clip}) {
    if (effects.isEmpty) {
      clearEffectSelection();
      return;
    }
    selectedEffectTarget = (layer: layer.forGraph(null), clip: clip ?? layer.graphClip);
    selectedEffects.value = List.unmodifiable(effects);
    _publishPickedEffects();
    _followSelectionWithChip();
  }

  /// Pick [id] by click: plain replaces, Ctrl toggles, Shift extends the run
  /// along [order] (the layer's stack, top to bottom) — the same three rules a
  /// layer row and a property row follow, because a selection that behaved one
  /// way here and another there would be two selections to learn.
  void pickEffect(
    LayerReference layer,
    UuidValue id, {
    required List<UuidValue> order,
    UuidValue? clip,
  }) {
    final keys = HardwareKeyboard.instance;
    final held = selectedEffectTarget == layer.forGraph(clip ?? layer.graphClip).graphTarget
        ? [...selectedEffects.value]
        : <UuidValue>[];
    if (keys.isControlPressed || keys.isMetaPressed) {
      if (!held.remove(id)) held.add(id);
    } else if (keys.isShiftPressed && held.isNotEmpty) {
      final a = order.indexOf(held.last);
      final b = order.indexOf(id);
      if (a < 0 || b < 0) {
        if (!held.contains(id)) held.add(id);
      } else {
        for (var i = a < b ? a : b; i <= (a < b ? b : a); i++) {
          if (!held.contains(order[i])) held.add(order[i]);
        }
      }
    } else {
      held
        ..clear()
        ..add(id);
    }
    if (held.isNotEmpty && selectedProperties.value.isNotEmpty) {
      selectedProperties.value = const [];
    }
    if (pickedDriver != null) graphNode.value = null;
    setEffectSelection(layer, held, clip: clip);
  }

  /// What **Copy effect** on [id]'s heading takes: the whole picked run when
  /// this effect is part of it, else just this one. Right-clicking a
  /// heading outside the selection copies what was right-clicked, which is what
  /// every list in the application does.
  List<UuidValue> effectsToCopy(LayerReference layer, UuidValue id) =>
      selectedEffectTarget?.layer == layer.forGraph(null) &&
              (layer.graphClip == null || selectedEffectTarget?.clip == layer.graphClip) &&
              selectedEffects.value.contains(id)
          ? selectedEffects.value
          : [id];

  UuidValue? get pickedDriver => switch (graphNode.value) {
        BridgeNodeRef_Driver(:final field0) when selectedEffects.value.isEmpty =>
          field0,
        _ => null,
      };

  void pickDriver(UuidValue? id) {
    clearEffectSelection();
    if (id != null) {
      graphNode.value = BridgeNodeRef.driver(id);
    } else if (graphNode.value is BridgeNodeRef_Driver) {
      graphNode.value = null;
    }
  }

  void focusPictureProperty(String path) {
    clearEffectSelection();
    selectedProperties.value = [path];
    touchProperty(path);
  }

  void clearEffectSelection() {
    selectedEffectTarget = null;
    if (selectedEffects.value.isNotEmpty) {
      selectedEffects.value = const [];
      _followSelectionWithChip();
    }
    _publishPickedEffects();
  }

  void _followEffectSubject() {
    final target = selectedEffectTarget;
    if (target != null && target.clip != cutClip.value?.clip) clearEffectSelection();
  }

  /// Put [name] on [layer]'s stack and pick it, as After Effects does, so its
  /// points are on the picture to drag straight away. The one road every
  /// add from a menu takes. False when the engine refused it. [clip]
  /// identifies a placement on [layer].
  bool addEffect(LayerReference layer, String name, {UuidValue? clip}) =>
      addEffects([(layer: layer, clip: clip)], name);

  bool addEffects(List<EffectTarget> targets, String name) {
    Iterable<UuidValue> idsOf(LayerReference layer, UuidValue? clip) {
      final effects = clip == null
          ? model.byId(layer.internallayerId)?.info.effects
          : model.placement(clip.toString())?.clip.effects;
      return effects?.map((e) => e.id) ?? const [];
    }

    final owners = [
      for (final (:layer, :clip) in targets)
        (layer: layer, clip: clip, owner: clip ?? layer.graphClip),
    ];
    final before = {for (final t in owners) ...idsOf(t.layer, t.owner)};
    final driver = listDrivers().any((d) => d.name == name);
    final landed = <({LayerReference layer, UuidValue? clip, UuidValue? owner})>[];
    for (final target in owners) {
      final (:layer, clip: _, :owner) = target;
      try {
        asOneUndoStep(
            _app.project,
            () => switch (owner) {
                  null => layer.addEffect(name: name),
                  _ when driver => addDriver(layer.forGraph(owner), name),
                  _ => layer.addClipEffect(clip: owner, name: name),
                },
            name: l10n.histAddNamed(effectLabelOf(name)));
      } catch (_) {
        continue;
      }
      EffectDragData.last = name;
      usage.effect(name);
      landed.add(target);
    }
    if (landed.isEmpty) return false;
    model.refresh();
    if (driver) {
      final (:layer, clip: _, :owner) =
          landed.where((t) => t.layer == selectedLayer.value).firstOrNull ??
              landed.last;
      final added = layer.forGraph(owner).getGraphDrivers().lastOrNull?.id();
      pickDriver(added);
      revealEffect.value = added;
      return true;
    }
    for (final (:layer, clip: _, :owner) in landed) {
      final added = idsOf(layer, owner)
          .where((id) => !before.contains(id) && id != owner)
          .lastOrNull;
      if (added != null) setEffectSelection(layer, [added], clip: owner);
    }
    return true;
  }

  void toggleSelected(LayerReference layer) {
    final id = layer.internallayerId;
    final next = [
      for (final held in selectedLayers.value)
        if (held.internallayerId != id) held,
    ];
    if (next.length == selectedLayers.value.length) next.add(layer);
    setSelection(next);
  }

  void clearSelection() => setSelection(const []);

  /// The turn a Rotation-tool drag is part way through, by layer id.
  ///
  /// The picture is previewed at the new angle while the drag is in flight, but
  /// the document still holds the old one — so the wireframe drawn from the
  /// document lagged the picture and only caught up on release. The tool that
  /// is turning publishes here and the gizmo that draws the boxes reads it; the
  /// two are different widgets in different layers of the Viewer's stack, and
  /// this is the one value they share. Empty whenever nothing is turning.
  final ValueNotifier<Map<UuidValue, double>> liveRotations =
      ValueNotifier(const {});

  /// The text document an edit is part way through, by layer id: a line being
  /// typed, or a style being dragged in the Text panel.
  ///
  /// Published for the same reason as [liveRotations]: the edit is previewed
  /// on the picture while the layer still holds the old document, so a box
  /// measured from the layer does not grow as the words do. Empty whenever
  /// nothing is being edited.
  final ValueNotifier<Map<UuidValue, BridgeTextDocument>> liveText =
      ValueNotifier(const {});

  /// The transform a value scrub is part way through, by layer id.
  ///
  /// The third of the same family, and for the reason [liveRotations] gives:
  /// dragging Position or Scale previews the *picture* at the new value while
  /// the document still holds the old one until the drag is released. The row
  /// that is dragging publishes the provisional
  /// transform it already built for the preview, and the boxes read it.
  ///
  /// At most one layer at a time: a gesture is one property of one layer
  /// (see `previewChannelEdits`). Empty whenever nothing is being scrubbed —
  /// and it must be emptied on release, or the box would hold the last
  /// provisional value for ever.
  final ValueNotifier<Map<UuidValue, BridgeTransform>> liveTransforms =
      ValueNotifier(const {});

  final ValueNotifier<Map<UuidValue, BridgeTransform>> gizmoTransforms =
      ValueNotifier(const {});

  /// Forget layers that are no longer in the composition.
  ///
  /// **Why this is not merely tidy.** A selection is not only a highlight — it
  /// is the answer to "which layer does this tool act on?", and a tool acting
  /// on one that no longer exists does nothing, with nothing on screen to say
  /// why. Any edit that removes a layer leaves the stale name behind, which is
  /// why this is answered once, here, from the model, rather than at each of
  /// the places a layer can vanish.
  ///
  /// An empty model means nothing is loaded yet rather than everything has
  /// gone, so the selection is left alone: clearing it there would drop the
  /// selection on every rebind.
  void _dropVanishedEffects() {
    final layer = selectedEffectsLayer;
    if (layer == null || cutClip.value != null) return;
    final info = model.heldLayers
        .where((e) => e.layer.internallayerId == layer.internallayerId)
        .firstOrNull
        ?.info;
    if (info == null) return;
    final live = {
      for (final e in [...info.effects, ...info.styles]) e.id,
    };
    final kept = selectedEffects.value.where(live.contains).toList();
    if (kept.length == selectedEffects.value.length) return;
    if (kept.isEmpty) return clearEffectSelection();
    selectedEffects.value = List.unmodifiable(kept);
    _publishPickedEffects();
  }

  void _dropVanishedFromSelection() {
    final pick = cutClip.value;
    if (model.heldRevision != null) {
      final placed = pick == null ? null : model.placement(pick.clip.toString());
      if (pick != null && (placed == null || placed.entry.layer != pick.layer)) {
        _reconcileTimelineClips(pick);
      } else if (clipGraph.value case final graph?) {
        final owner = selectedLayer.value;
        final info = placed?.entry.info ??
            (owner == null ? null : model.byId(owner.internallayerId)?.info);
        final effects = placed?.clip.effects ?? info?.effects;
        if (info == null || effects == null ||
            !effects.any((e) => e.nodeGraphComp == graph.internalid)) {
          clipGraph.value = null;
          compGraphNode.value = null;
        } else {
          _nodeOffset = info.span.startOffset;
          _hostRate = model.fpsExact;
          final settings = graph.getSettings();
          _nodeRate = (settings.fpsNum, settings.fpsDen);
        }
      }
    }
    if (model.heldRevision != null && timelineClipIds.value.length > 1) {
      _reconcileTimelineClips(cutClip.value);
    }
    final held = selectedLayers.value;
    if (held.isEmpty) return;
    _dropVanishedEffects();
    final live = model.heldLayers;
    if (live.isEmpty && model.heldRevision == null) return;
    final alive = {for (final entry in live) entry.layer.internallayerId};
    final kept = [
      for (final layer in held)
        if (alive.contains(layer.internallayerId)) layer,
    ];
    if (kept.length == held.length) return;
    setSelection(kept);
  }

  void _reconcileTimelineClips(({LayerReference layer, UuidValue clip})? primary) {
    final scope = _timelineSelection.scope;
    final live = [
      for (final id in timelineClipIds.value)
        if (model.placement(id) case final placed?) placed,
    ];
    if (live.isEmpty) {
      clearTimelineClips();
      return;
    }
    final pick = live.where((p) => p.clip.id == primary?.clip).firstOrNull ??
        (live.length == 1 ? live.first : null);
    if (pick != null && cutClip.value != (layer: pick.entry.layer, clip: pick.clip.id)) {
      final graph = clipGraph.value;
      selectTimelineClips({for (final p in live) p.clip.id.toString()},
          primary: pick.clip.id.toString(), scope: scope);
      if (graph != null && pick.clip.effects.any((e) => e.nodeGraphComp == graph.internalid)) {
        _focusClipGraph(pick.entry.layer, graph);
      }
      return;
    } else if (primary != null && pick == null) {
      clipGraph.value = null;
  }
    _timelineSelection.replace(live, pick == null ? null : (layer: pick.entry.layer, clip: pick.clip.id), scope: scope);
  }

  void _syncSelection() {
    final primary = selectedLayer.value;
    rememberSession();
    // **A selected layer fronts its controls** (item 6.28): what you asked for
    // by clicking the layer is what the panel behind the tab is showing, and
    // having to go and find that tab is a step nobody wants to take twice.
    // Not while a project is being restored — the session's own selection is
    // put back there, and the Project panel is what an opened project fronts
    // (item 6.35).
    // Except over the Mixer: picking a track there is mixing, and taking the
    // faders away for its effects is the one thing nobody asked for. The
    // Grade panel and the Grade nodes panel are the same: they are the
    // layer's controls in the Colour workspace, and Effect controls sit one
    // tab behind them on purpose. So is
    // the Transcript panel: picking words picks their clips, and the words
    // have to stay in sight.
    if (primary != null &&
        !_restoring &&
        !frontedOver(split, Panel.properties, Panel.effectControls) &&
        !frontedOver(split, Panel.mixer, Panel.effectControls) &&
        !frontedOver(split, Panel.grade, Panel.effectControls) &&
        !frontedOver(split, Panel.gradeNodes, Panel.effectControls) &&
        !frontedOver(split, Panel.captions, Panel.effectControls) &&
        !frontedOver(split, Panel.transcript, Panel.effectControls)) {
      frontPanel(Panel.effectControls);
    }
    if (primary == null) {
      if (selectedLayers.value.isNotEmpty) selectedLayers.value = const [];
      return;
    }
    if (selectedLayerIds.contains(primary.internallayerId)) return;
    selectedLayers.value = List.unmodifiable([primary]);
  }

  /// The frame every panel renders and previews at.
  ///
  /// Held here rather than inside the Timeline because it is not the Timeline's
  /// alone: the Effect controls panel previews a drag at the playhead, and its
  /// preview landing on a different frame from the one on screen would show the
  /// wrong picture. A notifier so a scrub redraws only what watches it.
  ValueNotifier<int> playheadFrame = ValueNotifier(0);

  int frameOn(LayerReference layer, [int? at]) {
    final frame = at ?? playheadFrame.value;
    return clockOf(layer)?.ownAt(frame.toDouble()).floorNear ?? frame;
  }

  BridgeRational timeOn(LayerReference layer, CompositionReference comp,
          [int? at]) =>
      timeOfFrame(onClock(comp, layer), at ?? playheadFrame.value);

  bool covers(BridgeLayerEntry entry, [int? at]) {
    final frame = at ?? playheadFrame.value;
    final clock = clockOf(entry.layer);
    if (clock == null) {
      return frame >= entry.info.inFrame && frame < entry.info.outFrame;
    }
    final own = clock.ownAt(frame.toDouble()) + 1e-4;
    double on(BridgeRational at) => at.num / at.den * model.heldFps;
    return own >= on(entry.info.span.inPoint) &&
        own < on(entry.info.span.outPoint);
  }

  /// What fraction of comp resolution the Viewer is actually showing, which is
  /// the `scale` every render request carries. 1.0 until the Viewer has been laid
  /// out and can measure itself.
  ///
  /// Under Auto this is why a Viewer in a small panel is cheap: the engine
  /// decodes and composites at the size being displayed rather than always at
  /// comp resolution.
  ///
  /// A getter, not a field, because two separate things decide it: the panel
  /// measures itself ([reportViewerScale]) and the user chooses a preview
  /// resolution ([previewResolution]). Resolving them here means a change to
  /// either is in force on the very next render request, with nothing to keep
  /// in step.
  double get viewerScale => _scaleFor(views.active);

  double get playbackScale => _playScaleFor(views.active);

  double _scaleFor(ViewerSurface? view) =>
      _fullAtRest(view) && !_moving ? 1 : _playScaleFor(view);

  double _playScaleFor(ViewerSurface? view) =>
      _resolutionFor(view).scaleFor(view?.panelScale ?? 1);

  bool _fullAtRest(ViewerSurface? view) =>
      workspace.performance.fullWhenPaused &&
      (view == null || !views.isViewport(view));

  bool get _moving =>
      playing.value ||
      sourcePlaying.value ||
      playheadHeld.value ||
      cameraDragging ||
      cameraFlying;

  void setFullWhenPaused(bool on) {
    workspace.performance.fullWhenPaused = on;
    workspace.settingsChanged();
    requestFrame();
  }

  void _rested() {
    if (_moving || _frameBlocked || !workspace.performance.fullWhenPaused) {
      return;
    }
    views.views.forEach(_askForView);
  }

  /// Called by the Viewer as it lays out. Clamped to (0, 1]: rendering *above*
  /// comp resolution would cost more for no visible gain, and a zero or negative
  /// scale is meaningless.
  ///
  /// **A panel that has changed size asks for the frame again**. On
  /// Auto the scale is whatever the panel could show at the moment it laid
  /// itself out, and the first layout of a session happens at whatever size the
  /// window opened at — so the first frame stayed at that scale until something
  /// else moved, because growing a panel is neither an edit nor a move of the
  /// playhead and nothing else asks.
  ///
  /// A fixed tier is left alone: it is a raster reduction the user chose, and
  /// the panel's size has no say in it.
  bool reportViewerScale(double scale, {ViewerSurface? view}) {
    if (!scale.isFinite || scale <= 0) return false;
    final target = view ?? views.active;
    if (target == null) return false;
    final was = target.panelScale ?? 1.0;
    final next = scale > 1.0 ? 1.0 : scale;
    target.panelScale = next;
    return next != was && _resolutionFor(target) == PreviewResolution.auto;
  }

  /// The preview resolution of each composition, by id (docs/07 §2.2
  /// item 2). Per comp because it is a way of *working on* one — a heavy shot
  /// wants Quarter while the title card beside it does not — and it rides the
  /// session blob beside [viewerLooks] rather than the document, because
  /// choosing it is not an edit and must never reach an export (glossary §5).
  final Map<String, PreviewResolution> previewResolutions = {};

  /// How many pixels the engine is asked for, for the fronted comp.
  ///
  /// **Full until something says otherwise**. Auto renders only what
  /// the panel can show, which is cheap, but it means a picture whose sharpness
  /// depends on how wide the panel happens to be.
  ///
  /// A 3D viewport in front has a tier of its own, Half until it is given
  /// another, so it never slows the Viewer beside it.
  PreviewResolution get previewResolution => _resolutionFor(views.active);

  /// The tier Viewer view [viewId] draws at: a 3D viewport's own, and the
  /// comp's for every other view.
  PreviewResolution previewResolutionOf(int viewId) =>
      _resolutionFor(_surfaceOf(viewId));

  PreviewResolution _resolutionFor(ViewerSurface? view) {
    if (view != null && views.isViewport(view)) return view.resolution;
    return _compResolution;
  }

  PreviewResolution get _compResolution =>
      previewResolutions[_selectedComp?.internalid.toString()] ??
      PreviewResolution.full;

  /// Choose the preview resolution for the fronted comp, and ask for the frame
  /// again — the setting changes what the *next* frame is made of, so without
  /// the ask the picture would not change until something else moved. With
  /// [viewId], or with a 3D viewport in front, the viewport's own.
  void setPreviewResolution(PreviewResolution resolution, {int? viewId}) {
    final id = _selectedComp?.internalid.toString();
    final at = viewId ?? activeViewId;
    if (id == null || previewResolutionOf(at) == resolution) return;
    final view = _surfaceOf(at);
    if (view != null && views.isViewport(view)) {
      view.resolution = resolution;
      notifyListeners();
      rememberSession();
      requestFrame();
      return;
    }
    // Every tier is stored, Auto included: with Full the default, an absent
    // entry means "never chosen" and Auto is a choice like any other.
    previewResolutions[id] = resolution;
    notifyListeners();
    rememberSession();
    requestFrame();
  }

  /// A named magnification the Viewer has been asked to take (docs/07 §2.2).
  ///
  /// A notifier because the magnification belongs to the Viewer panel — "fit"
  /// cannot be worked out without the panel's size — and the shell must not
  /// have to reach into a panel that may not be mounted. The serial makes two
  /// identical requests in a row two events rather than one, so pressing Zoom
  /// in twice zooms twice.
  final ValueNotifier<(int, ViewerZoomCommand)?> viewerZoomRequest =
      ValueNotifier(null);

  int _viewerZoomRequests = 0;

  void requestViewerZoom(ViewerZoomCommand command) =>
      viewerZoomRequest.value = (++_viewerZoomRequests, command);

  /// A dot pressed on the Align panel. The Viewer answers it, since the boxes
  /// it lines up are the ones the Viewer draws. [at] is a point of each box,
  /// 0 to 1 across and down: the anchor goes there, or that point meets the
  /// same point of the composition.
  final ValueNotifier<(int, {bool anchor, Offset at})?> alignRequest =
      ValueNotifier(null);

  int _alignRequests = 0;

  void requestAlign(Offset at, {required bool anchor}) =>
      alignRequest.value = (++_alignRequests, anchor: anchor, at: at);

  /// Ctrl+Shift+T in the Viewer: put a box round the picked path points to
  /// turn them, or take it away. The Viewer answers, since the points are
  /// its own.
  final ValueNotifier<int> pointsTurnRequest = ValueNotifier(0);

  void requestPointsTurn() => pointsTurnRequest.value++;

  /// The selection lined up with itself or spaced out, for the Align panel.
  /// [x] and [y] are the point of each box to bring together, 0 to 1, null for
  /// an axis left alone; [distribute] the axis to space them along, by the
  /// point [by] of each box, or with equal [gaps] between them.
  final ValueNotifier<
      (
        int, {
        double? x,
        double? y,
        Axis? distribute,
        double by,
        bool gaps,
      })?> arrangeRequest = ValueNotifier(null);

  void requestArrange(
          {double? x,
          double? y,
          Axis? distribute,
          double by = 0.5,
          bool gaps = false}) =>
      arrangeRequest.value = (
        ++_alignRequests,
        x: x,
        y: y,
        distribute: distribute,
        by: by,
        gaps: gaps,
      );

  /// The armed dropper, or null when the tool is not armed (docs/07 §7).
  ///
  /// One at a time, and held at the session level rather than inside the Viewer:
  /// the tool is armed from a parameter row in another panel entirely, and the
  /// Viewer must not have to be mounted for that click to be harmless.
  final ValueNotifier<DropperArm?> dropper = ValueNotifier(null);

  /// The window of pixels the last [requestDropperSample] read back, or null
  /// before the first reply. Cleared when the tool disarms, so a fresh arm
  /// never opens on the previous pick's pixels.
  ///
  /// A window, not a pixel: the magnifier cuts its own nine-by-nine out of this
  /// as the pointer moves, and only asks again when the pointer nears its edge
  /// (see `windowCovers`). That is what keeps a sweep across the picture to a
  /// handful of reads instead of one per mouse move.
  final ValueNotifier<BridgeSampledPixels?> dropperPatch = ValueNotifier(null);

  bool dropperPicking = false;

  final filmDraw = ValueNotifier<FilmDraw?>(null);

  int? dropperRevision;

  /// Arm the dropper. Replaces whatever was armed: two pending picks would
  /// leave the next click ambiguous.
  void armDropper(DropperArm arm) {
    if (dropper.value?.id != arm.id) dropperPatch.value = null;
    dropper.value = arm;
  }

  void disarmDropper() {
    dropperPicking = false;
    dropper.value = null;
    dropperPatch.value = null;
  }

  /// Ask the engine for a window of pixels around the point `(u, v)` of the
  /// picture, each a fraction from 0 to 1. The answer arrives on the worker
  /// stream and lands in [dropperPatch]; nothing here waits for it.
  ///
  /// A fraction rather than a pixel because the frontend cannot know which
  /// raster will be read — a reduced-resolution preview has its own grid, and
  /// the reply is what says which one it used.
  ///
  /// Called only when the window in hand cannot answer — the caller checks
  /// first — so this is a handful of calls per pick, not one per mouse move.
  void requestDropperSample(DropperArm arm, double u, double v,
      {required CompositionReference comp, required int view}) {
    if (comp != selectedComp) return;
    dropperRevision = model.heldRevision;
    try {
      comp.samplePixels(
        frame: playheadFrame.value,
        u: u,
        v: v,
        window: dropperWindow,
        scale: _scaleFor(_surfaceOf(view)),
        layer: arm.sampleLayer,
        partIds: arm.reads == DropperReads.part,
        view: view,
      );
    } catch (_) {
    }
  }

  StreamSubscription? sub;
  StreamSubscription? _changes;

  /// The session's engine-facing state. Held because the comp list it caches
  /// is what says which comps still exist.
  final LumitState _app;
  late final audioPluginEditors = AudioPluginEditors(
      _app, (comp) => selectedComp == comp ? playheadFrame.value : null);

  NewKeyframes? _sentNewKeys;

  void _applyNewKeys() {
    final chosen = workspace.interface.newKeyframes;
    if (chosen == _sentNewKeys) return;
    _sentNewKeys = chosen;
    try {
      setNewKeySide(side: newKeySide() ?? const BridgeSideInterp.linear());
    } catch (_) {
    }
  }

  void _applyShareFootage() {
    try {
      bridge_share.shareSetLimits(
          upKilobytes: workspace.shareUpLimit,
          downKilobytes: workspace.shareDownLimit);
      bridge_share.shareSetFootage(
          give: workspace.shareGive,
          take: workspace.shareTake,
          size: workspace.shareSize,
          every: workspace.shareEvery);
    } catch (_) {
    }
  }

  bool _detached = false;

  LumitUiState.preset(this._app, CompositionReference scene, int frame)
      : workspace = Workspace() {
    _detached = true;
    _selectedComp = scene;
    playheadFrame.value = frame;
    model.bind(scene);
  }

  LumitUiState(LumitState state, {Workspace? workspace})
      : _app = state,
        workspace = workspace ?? Workspace.open() {
    // The language, before anything is built: `t` is a plain global
    // (l10n/strings.dart), so it has to hold the right strings by the time the
    // first widget asks for one. Registered ahead of `notifyListeners` below so
    // that a language change has already landed when the rebuild it triggers
    // runs — listeners fire in the order they were added.
    _applyLanguage();
    if (this.workspace.interface.modelDevice.isNotEmpty) {
      selectModelDevice(this.workspace.interface.modelDevice);
    }
    this.workspace.addListener(_applyLanguage);
    this.workspace.addListener(notifyListeners);
    this.workspace.addListener(_recolourGrounds);
    this.workspace.onShareFootage = _applyShareFootage;
    _applyShareFootage();
    newKeySide = () => switch (this.workspace.interface.newKeyframes) {
          NewKeyframes.neighbours => null,
          NewKeyframes.linear => const BridgeSideInterp.linear(),
          NewKeyframes.bezier => easyEase,
          NewKeyframes.hold => const BridgeSideInterp.hold(),
        };
    this.workspace.addListener(_applyNewKeys);
    views.addListener(_keepLead);
    playheadHeld.addListener(_rested);
    sourcePlaying.addListener(_rested);
    _applyNewKeys();
    try {
      chooseBlender(path: this.workspace.blenderPath);
    } catch (_) {
    }
    // Floating windows read and write where they were left through this;
    // the controls file has no other way to reach the store.
    modalPlacementStore = this.workspace;
    templateControls.follow(model, () => _selectedComp,
        edited: _app.notifyDocumentChanged,
        full: () => _app.postNotice(l10n.controlsFull));
    selectedLayer.addListener(_syncSelection);
    cutClip.addListener(() {
      final focused = cutClip.value?.clip;
      model.showControls(_timelineSelection, {if (focused != null) focused});
    });
    cutClip.addListener(_followEffectSubject);
    selectedLayers.addListener(_noteClickOrder);
    this.workspace.presetApplied.addListener(_onPresetApplied);
    this.workspace.addListener(exportSession.syncPage);
    exportSession.syncPage();
    _app.addListener(_sourceNames.clear);
    _app.addListener(_followTrims);
    _app.historyMoved.addListener(_onHistory);
    _app.addListener(_sourceMarkers.clear);
    _app.addListener(_followMulticam);
    playheadFrame.addListener(artworkTargets.followPlayhead);
    playheadFrame.addListener(_followMulticam);
    // A layer that has gone must leave the selection with it. The
    // model is the one place that knows which layers exist, so the pruning
    // hangs off its refresh rather than off each of the several ways a layer
    // can disappear.
    model.addListener(_dropVanishedFromSelection);
    // The Source box is picked on the canvas and nowhere else, so the effect
    // selection cannot be what tells the chip about it (N4).
    graphNode.addListener(_followSelectionWithChip);
    compGraphNode.addListener(_followSelectionWithChip);
    shaderGraphNode.addListener(_followSelectionWithChip);
    // And the same for the comp the model itself is bound to: it can be undone
    // out of existence while it is the one being looked at.
    model.addListener(_frontLiveCompIfFrontedOneHasGone);
    model.addListener(_carryTimeSelection);
    // A project being adopted — opened, or made new — is where the saved
    // session is put back. The engine state is the only thing that knows a
    // document has been swapped underneath us. The document loaded *now* is
    // the one this shell starts on, so it does not count as a swap: without
    // this the first edit of the session would read as a new project and
    // clear the fronted comp and the selection.
    _sessionProject = _app.project;
    _app.addListener(_adoptProjectSession);
    _app.leavingProject = _writeSession;
    // The colour config is a document property, so it can only change when the
    // document does — which is exactly when this fires. Held from here on, so
    // no rebuild path ever asks (docs/impl/ocio.md §6.1).
    _app.addListener(refreshColourSummary);
    refreshColourSummary();
    _app.addListener(model.refreshIfMoved);
    selectedLayers.addListener(_lookAfterPick);
    selectedProperties.addListener(_lookAfterPick);
    selectedEffects.addListener(_lookAfterPick);
    playheadFrame.addListener(_look);
    clockPlayhead = playheadFrame;
    // Sharing starting is the one time what is selected has to be sent
    // without having changed.
    _app.share.roster.addListener(_look);
    valuesInHand.addListener(_look);
    _app.share.roster.addListener(_mindDoors);
    _app.share.addListener(_followAlong);
    playheadFrame.addListener(_followCheck);
    addListener(_followCheck);
    onlineFootage = OnlineFootage(_app, account, this.workspace);
    // Where the playhead was left is worth keeping, and it moves far too often
    // to write down each time. So it is captured when the user steps away from
    // the window and when they close it, alongside the deliberate acts below.
    // Which displays there are decides which arrangement is in use, and a
    // display plugged in or taken away while Lumit runs changes it.
    NativeWindows.displaysChanged = () => unawaited(refreshDisplays());
    unawaited(refreshDisplays());
    _lifecycle = AppLifecycleListener(
      // In front or not, for the engine's power throttling: behind other
      // windows with nothing playing or exporting, Windows may run Lumit
      // slowly to save power (crates/lumit-bridge/src/turns.rs).
      onStateChange: (state) {
        try {
          setWindowInFront(front: state == AppLifecycleState.resumed);
        } catch (_) {
        }
      },
      onInactive: () {
        _writeSession();
        _keepWatched();
      },
      // Pro may have come back while the window was away: bought on the
      // website, or a late payment gone through. So someone signed in and
      // believed to have none is asked after on coming back to it, at most
      // once in five minutes. What was waiting on Pro follows the account.
      onResume: () {
        scripts.refresh();
        unawaited(keyLayout.refresh());
        final now = DateTime.now();
        if (!account.signedIn ||
            account.pro ||
            now.difference(_proAsked) < const Duration(minutes: 5)) {
          return;
        }
        _proAsked = now;
        unawaited(account.refreshAccount());
      },
      onExitRequested: () => answerQuit(() async {
        rememberSession();
        if (_app.busyCancel.value != null) {
          unawaited(showWindow());
          return AppExitResponse.cancel;
        }
        if (!await _app.askBeforeQuitting()) {
          return AppExitResponse.cancel;
        }
        // The window stays open while the question is up. The platform waits
        // for this answer, and closes only when it is told to exit. Quit in
        // the tray can come with no window up, so it is shown first.
        if (_app.unsavedNeedsAsking) {
          unawaited(showWindow());
          if (!await _app.askBeforeLeaving()) return AppExitResponse.cancel;
        }
        await _app.stopExporting?.call();
        await _leave();
        return AppExitResponse.exit;
      }),
    );
    unawaited(listenForQuit());
    // The keymap: restored from the workspace if the user has changed one,
    // otherwise the engine's shipped defaults. Held here because
    // every keypress goes through it and the settings page edits it, so it
    // wants the same lifetime as the rest of the session's UI state.
    keymap = KeymapState(workspace: this.workspace)
      ..playing = () => playing.value || sourcePlaying.value;
    extensions = ExtensionService(this.workspace);
    extensions.onPluginsFound = () {
      model.reread();
      notifyListeners();
      requestFrame();
      _soundAgain();
    };
    extensions.onPluginsSilent = () => _app.postNotice(
        l10n.pluginsNotAnswering(extensions.silentPlugins),
        action: l10n.pluginsScanAgain,
        onTap: () => unawaited(extensions.scanPluginsAgain()));
    // The cache budgets: live engine state with no store behind it, so the
    // settings file carries the user's choice and hands it back here (the
    // engine's own sizing only picks the *default*). Null means untouched —
    // leave the engine on its own default rather than writing today's default
    // into the file forever.
    final perf = this.workspace.performance;
    setPreviewCacheEnabled(enabled: perf.previewCacheEnabled);
    final ramBudget = perf.cacheBudgetBytes;
    if (ramBudget != null) setCacheBudget(bytes: ramBudget);
    final vramBudget = perf.vramBudgetBytes;
    if (vramBudget != null) setVramCacheBudget(bytes: vramBudget);
    final diskBudget = perf.diskBudgetBytes;
    if (diskBudget != null) setDiskCacheBudget(bytes: diskBudget);
    // Whether a drag renders at full resolution. Handed over
    // unconditionally rather than only when on: it is the engine's live state
    // with no store behind it, so "off" has to be said as plainly as "on".
    setFullResDragPreviews(fullRes: perf.fullResDragPreviews);
    setDragResolutionLimit(divisor: perf.dragResolutionLimit);
    setWireframeDrags(on_: perf.wireframeDrags);
    shell.setDecodeAtShownSize(on_: perf.decodeAtShownSize);
    followCapsLock();
    setVideoDecoder(mode: perf.videoDecoder);
    final largest = perf.largestPicture;
    if (largest != null) setLargestPicture(side: largest);
    pushDiscordStatus();
    if (this.workspace.liveEndpoint) applyLiveEndpoint();
    scripts.start();
    surfaces.start();
    // Which output Lumit is heard through. Same arrangement as the budgets: the
    // engine holds the live choice with no store behind it, so the settings
    // file carries it and hands it back here. Null means the system default,
    // which is what the engine is already following — the call is skipped
    // rather than made with an empty id, so nothing happens on a fresh install.
    final device = this.workspace.audioDevice;
    if (device != null) setAudioDevice(id: device);
    audioSetOffsetMs(ms: this.workspace.audioOffsetMs);
    setTouchReturnMs(ms: this.workspace.touchReturnMs);
    // How often a spare copy of the work is written, and how many are kept.
    // Always handed over rather than skipped when it matches the default: this
    // is what starts the engine's timer, so a fresh install with no settings
    // file still autosaves.
    setAutosave(
      minutes: this.workspace.autosaveMinutes,
      keep: this.workspace.autosaveKeep,
    );
    // Where the parked frames go. Restored the same way, and by name rather
    // than by index so a reordered enum cannot silently move a user's cache.
    final where = perf.diskCacheLocation;
    if (where != null) {
      setDiskCacheLocation(
        location: cacheLocationFromName(where),
        folder: perf.diskCacheFolder ?? '',
      );
    }
    // The read model re-reads on every committed change — one bridge call —
    // and every panel that draws layers repaints from it. **Once per
    // revision**: the panel that committed the op has usually
    // refreshed already, and a second wave for the same document is a rebuild
    // of every panel that finds nothing new to draw.
    _changes = state.onChange.listen((event) {
      if (event.project != state.project) return;
      clearCompTimeCache(rate: event.items, keepRuler: selectedComp);
      model.refreshIfMoved(sourcesChanged: event.items);
      if (event.items) {
        layerBounds.askAgain();
        _askFactsAgain();
      }
      final changed = event.item;
      if (_timelinePath.isNotEmpty && (event.items ||
          changed is! ItemReference_Composition || changed.field0 != selectedComp)) {
        _refreshTimelinePath(event.items);
      }
      _primeFirstAudio();
      _restoreHistoryPlayhead();
      for (final view in views.views) {
        if (view.mode == ViewMode.footage) requestViewerFrame(view);
      }
    });
    sub = state.onWorkerResponse.listen((msg) {
      // The opening card waits for the first frame and its bar follows that
      // frame. Every frame asked for ends with a finished report, so a first
      // render that faults doesn't leave the shell covered. The cache bar's
      // nudge says nothing about a frame that has been asked for. With no
      // Viewer on screen to ask for one, it is the sign that the worker is
      // up, and the card goes on it.
      if (msg case WorkerResponse_RenderProgress(:final field0)
          when field0.done) {
        final asked = _askedAt.remove(field0.view);
        if (asked != null) {
          _pictureTook[field0.view] = DateTime.now().difference(asked);
        }
        _viewportLanded(field0.view);
      }
      if (msg case WorkerResponse_RenderProgress(:final field0)
          when !field0.done) {
        state.previewProgress(field0.fraction);
      } else if (msg is! WorkerResponse_CacheFilled || _askedFor.isEmpty) {
        state.previewReady();
      }
      switch (msg) {
        case WorkerResponse_RenderedDMABuf frame:
          if (!isViewport(frame.field0.view) &&
              (!playing.value || frame.field0.view == _lead)) {
            previewTier.value = frame.field0.tier;
          }
          _showReach(frame.field0.view, frame.field0.reach,
              frame.field0.reachAtLimit, frame.field0.cut);
          standInOf(frame.field0.view).value = (
            nearest: frame.field0.standIn,
            preparing: frame.field0.preparing,
          );
          _showDmabuf(frame.field0);
        case WorkerResponse_RenderedSharedTexture frame:
          if (!isViewport(frame.field0.view) &&
              (!playing.value || frame.field0.view == _lead)) {
            previewTier.value = frame.field0.tier;
          }
          _showReach(frame.field0.view, frame.field0.reach,
              frame.field0.reachAtLimit, frame.field0.cut);
          standInOf(frame.field0.view).value = (
            nearest: frame.field0.standIn,
            preparing: frame.field0.preparing,
          );
          _showSharedTexture(frame.field0);
        // Scope traces ride the same stream; the Scopes panel subscribes to it
        // directly, so there is nothing for the Viewer to do with one.
        case WorkerResponse_Scope():
          break;
        // Playback ran off the end on its own. Stopping because the *user* asked
        // needs no message — `stopPlayback` already set the flag.
        case WorkerResponse_PlaybackEnded():
          // The old leg reaching its own end after a turn was asked for: the
          // new leg is already on its way, so this is not a stop.
          if (_turned) {
            _turned = false;
            break;
          }
          if (playing.value) {
          audioPause();
          _finishPlayback();
        }
      case WorkerResponse_CacheFilled():
          cacheChanged.value++;
        // The pixels under the dropper. Held rather than acted on: the
        // magnifier draws whatever the last read said, and the click that
        // picks reads it from here.
        case WorkerResponse_Sampled(:final field0):
          dropperPatch.value = field0;
        // How far the frame being waited on has got. The engine sends these
        // only for a frame somebody is waiting on — never during playback —
        // and the tracker decides whether it is slow enough to draw.
        case WorkerResponse_RenderProgress(:final field0):
          // The bar belongs to the view that is waiting; a background view
          // filling in must not draw one over the picture being worked in.
          if (field0.view == activeViewId && !playing.value) {
            previewProgress.report(field0);
          }
        // What the frame just made cost. Only sent while something is showing
        // the numbers (`RenderTimings.setMeasuring`).
        case WorkerResponse_FrameProfile(:final field0):
          renderTimings.report(field0);
        // The graphics device went and the engine has already built another.
        // Everything that had to happen has happened by the time this
        // arrives — the frame behind it is being made on the new device — so
        // the only thing left is to say why the picture blinked.
        case WorkerResponse_DeviceReset():
          state.postNotice(l10n.graphicsDeviceReset);
        case WorkerResponse_NoGraphics():
          state.postNotice(l10n.graphicsUnavailable,
              error: true, sticky: true);
        case WorkerResponse_PlainStart(:final untilDriverChanges):
          state.postNotice(untilDriverChanges
              ? l10n.graphicsPlainUntilDriverChanges
              : l10n.graphicsPlainOnce);
        // The engine says this once per edit, so it is shown as it comes.
        case WorkerResponse_FrameOverBudget(:final field0):
          onFrameOverBudget?.call(field0);
      }
    });
  }

  /// Linux zero-copy: register the DMA-BUF and show its texture. The first
  /// positional argument is the controller's identity key, and on this path the
  /// fd serves as that key — a non-null `fd` is also what tells the controller to
  /// send the DMA-BUF argument set.
  void _showDmabuf(BridgeSharedFrameInfoLinux f) {
    controllerFor(f.view)
        .ensureRegistered(f.fd, f.width, f.height,
            fd: f.fd,
            stride: f.stride,
            offset: f.offset,
            fourcc: f.drmFourcc,
            modifier: f.modifier.toInt(),
            // Which card the buffer is on, for the runner to compare with the
            // card Flutter is drawing with.
            renderMajor: f.renderNode?.major,
            renderMinor: f.renderNode?.minor,
            primaryMajor: f.primaryNode?.major,
            primaryMinor: f.primaryNode?.minor)
        .then((id) => _adoptTexture(id, f.view));
    _followFrame(f.frame.toInt(), f.view, f.tier);
  }

  /// Register the Vulkan mailbox or Metal IOSurface ID with its native viewer.
  void _showSharedTexture(BridgeSharedFrameInfo f) {
    if (kIsWeb) {
      takeViewerPicture(f.view).then((_) => _adoptTexture(f.view, f.view));
      _followFrame(f.frame.toInt(), f.view, f.tier);
      return;
    }
    controllerFor(f.view)
        .ensureRegistered(f.handle.toInt(), f.width, f.height)
        .then((id) => _adoptTexture(id, f.view));
    _followFrame(f.frame.toInt(), f.view, f.tier);
  }

  /// Which texture each view is drawing, by the engine's view id. A view with
  /// no entry has not been given a picture yet and draws its empty state.
  final Map<int, ValueNotifier<int?>> _viewTextures = {};

  ValueNotifier<int?> textureOf(int engineId) =>
      _viewTextures.putIfAbsent(engineId, () => ValueNotifier<int?>(null));

  /// How far each view's node graph picture reaches past the frame, in comp
  /// pixels, and whether it got as far as a box may keep. Null while the
  /// picture stays inside the frame. Every frame says, so it follows the
  /// playhead.
  final Map<int, ValueNotifier<ViewerReach?>> _viewReach = {};

  ValueNotifier<ViewerReach?> reachOf(int engineId) =>
      _viewReach.putIfAbsent(engineId, () => ValueNotifier<ViewerReach?>(null));

  final Map<int, ValueNotifier<bool>> _viewCut = {};

  ValueNotifier<bool> cutOf(int engineId) =>
      _viewCut.putIfAbsent(engineId, () => ValueNotifier<bool>(false));

  final Map<int, ValueNotifier<({bool nearest, bool preparing})>>
      _viewStandIn = {};

  ValueNotifier<({bool nearest, bool preparing})> standInOf(int engineId) =>
      _viewStandIn.putIfAbsent(engineId,
          () => ValueNotifier((nearest: false, preparing: false)));

  void _showReach(int engineId, F64Array4? rect, bool atLimit, bool cut) {
    cutOf(engineId).value = cut;
    reachOf(engineId).value = rect == null
        ? null
        : (
            rect: Rect.fromLTRB(rect[0], rect[1], rect[2], rect[3]),
            atLimit: atLimit,
          );
  }

  /// A frame has come from the engine: the playhead follows it.
  ///
  /// As the message arrives, and not once its texture is registered. A
  /// registration is a round trip to the runner, and the playhead, the loop's
  /// turn and everything listening for a frame waited behind it.
  ///
  /// **Only one view moves the playhead**: the active view, or while playing
  /// the view the engine was told to play into, whichever is active since.
  /// A frame arriving for any other view says nothing about where the user is
  /// standing, and letting one drive the transport would make a locked view's
  /// first frame drag the playhead somewhere nobody asked for.
  void _followFrame(int frame, int engineId, int tier) {
    if (engineId != (playing.value ? _lead : activeViewId)) return;
    _arrived(frame);
    _playAlong(frame, tier);
  }

  /// When each view beside the one being worked in last asked for a picture
  /// of the comp, while it is on its way, and the views asked again meanwhile.
  /// Each has one picture in flight at a time, so it never holds the view
  /// being worked in up for long.
  final Map<int, DateTime> _viewportAsked = {};
  final Set<int> _viewportWaiting = {};
  int _playedAlong = 0;

  /// When each view last played along, and how long its picture took.
  final Map<int, DateTime> _besideAsked = {};
  final Map<int, Duration> _besideTook = {};
  int? _besideLast;
  DateTime? _besideAt;

  /// A view's render beside the one being worked in has ended, with a picture
  /// or without one, as a failed or dropped one ends too: the picture asked
  /// for meanwhile goes.
  void _viewportLanded(int engineId) {
    final asked = _viewportAsked.remove(engineId);
    if (asked == null) return;
    if (playing.value) _besideTook[engineId] = DateTime.now().difference(asked);
    if (_viewportWaiting.remove(engineId)) {
      final view = _surfaceOf(engineId);
      if (view != null) _askForView(view);
    }
  }

  /// The Viewer's last frame while playing, its best tier this time round,
  /// and how many frames in a row have come on time at that tier.
  DateTime? _lastPlayed;
  int _playTier = 0;
  int _onTime = 0;

  /// While playing, the other views of the playing comp on screen play along,
  /// one picture at a time. With time to spare (the last ten frames came on
  /// time at the best tier so far) one that fits between two frames goes with
  /// every third, or every one. Else each gets two a second at most, and a
  /// fifth of the time together. A view made active since gets half of it.
  void _playAlong(int frame, int tier) {
    if (!playing.value) {
      _lastPlayed = null;
      _playTier = 0;
      _onTime = 0;
      return;
    }
    if (viewerSuspended.value || _turned) return;
    final now = DateTime.now();
    final last = _lastPlayed;
    _lastPlayed = now;
    if (_playTier == 0 || tier < _playTier) _playTier = tier;
    final period = Duration.microsecondsPerSecond * _slow / model.fps;
    final onTime = last != null &&
        now.difference(last).inMicroseconds <= period * 1.15 &&
        tier <= _playTier;
    _onTime = onTime ? _onTime + 1 : 0;
    if (_viewportAsked.values
        .any((at) => now.difference(at) < const Duration(seconds: 1))) {
      return;
    }
    final spare = _onTime >= 10;
    final third = spare && ++_playedAlong % 3 == 0;
    int since(DateTime at) => now.difference(at).inMicroseconds;
    int took(int? id) => _besideTook[id]?.inMicroseconds ?? 0;
    bool worked(ViewerSurface view) =>
        view.id == views.activeId && views.alwaysPreviewId == null;
    bool due(ViewerSurface view) {
      final id = view.engineId;
      final was = _besideAsked[id];
      final fits = took(id) < period / 2 || third && took(id) < period;
      if (was != null && spare && fits) return true;
      if (worked(view)) return was == null || since(was) >= took(id) * 2;
      final shared = _besideAt;
      return (was == null || since(was) >= 500000) &&
          (shared == null || since(shared) >= took(_besideLast) * 5);
    }

    ViewerSurface? next;
    DateTime? asked;
    for (final view in views.views) {
      final id = view.engineId;
      if (id == _lead ||
          !_playsBeside(view) ||
          linesOnly(id) ||
          !_onScreen(view) ||
          !due(view)) {
        continue;
      }
      final was = _besideAsked[id];
      if (next == null ||
          (asked != null && (was == null || was.isBefore(asked)))) {
        next = view;
        asked = was;
      }
    }
    if (next == null) return;
    _besideAsked[next.engineId] = now;
    if (!worked(next)) {
      _besideLast = next.engineId;
      _besideAt = now;
    }
    _askForView(next, along: (frame: frame, tier: tier));
  }

  void _adoptTexture(int? id, int engineId) {
    if (id == null) return;
    if (!kIsWeb) {
      controllerFor(engineId).frameReady(shown: () {
        final view = _surfaceOf(engineId);
        return view == null || _onScreen(view);
      });
    }
    final slot = textureOf(engineId);
    if (slot.value != id) slot.value = id;
    // The one-Viewer notifier still names the active view's texture, so
    // everything that reads it (the snapshot, the tests) is unchanged.
    if (engineId == activeViewId && viewerFrameid.value != id) {
      viewerFrameid.value = id;
    }
  }

  (CompositionReference?, int)? _noted;

  /// Tell the others in a shared project what this person has open. The share
  /// state keeps it and sends it once the project is shared.
  void _look() {
    final now = (_selectedComp, playheadFrame.value);
    if (now != _noted) {
      _noted = now;
      if (now.$1 case final comp?) {
        _app.project?.notePlayhead(comp: comp.internalid, frame: now.$2);
      }
    }
    final share = _app.share;
    share.look(
        comp: _selectedComp,
        layers: selectedLayers.value,
        playhead: playheadFrame.value,
        properties: share.active ? _inHand() : const [],
        changing: valuesInHand.value);
  }

  /// A selection made anywhere lets go of the parameter last edited in the
  /// Effect controls panel.
  void _lookAfterPick() {
    _touched = null;
    _look();
  }

  /// The parameter last edited in the Effect controls panel, by the path its
  /// row has in the Timeline.
  String? _touched;

  void touchProperty(String path) {
    if (!_app.share.active || _touched == path) return;
    _touched = path;
    _look();
  }

  /// The items selected in the Project panel, each as `item:` and its id.
  /// Held only while the project is shared.
  List<String> _projectPicks = const [];

  void setProjectPicks(Iterable<String> ids) {
    if (!_app.share.active) {
      _projectPicks = const [];
      return;
    }
    _projectPicks = [for (final id in ids) 'item:$id'];
    _look();
  }

  /// Every row this person has in hand, for the others to mark: the property
  /// rows selected in the Timeline, the effects picked in any panel, the row
  /// last pressed in a panel with no selection of its own, and the items
  /// selected in the Project panel.
  List<String> _inHand() {
    final owner = selectedEffectTarget?.path;
    final picked = owner == null ? const <UuidValue>[] : selectedEffects.value;
    final touched = _touched;
    if (picked.isEmpty && touched == null && _projectPicks.isEmpty) {
      return selectedProperties.value;
    }
    return {
      ...selectedProperties.value,
      for (final id in picked) effectPath(owner!, '$id'),
      if (touched != null) touched,
      ..._projectPicks,
    }.toList();
  }

  @override
  void dispose() {
    animationTargets.dispose();
    if (_detached) {
      model.dispose();
      account.dispose();
      microphone.dispose();
      workspace.dispose();
      playheadFrame.dispose();
      selectedProperties.dispose();
      super.dispose();
      return;
    }
    audioPluginEditors.dispose();
    sidechainMonitorChanged.dispose();
    microphone.dispose();
    _addonsDone = true;
    _app.removeListener(_adoptProjectSession);
    if (_app.leavingProject == _writeSession) _app.leavingProject = null;
    workspace.flushSession();
    _app.removeListener(refreshColourSummary);
    _app.removeListener(model.refreshIfMoved);
    _forgetSources();
    _app.removeListener(_sourceNames.clear);
    _app.removeListener(_followTrims);
    _library?.markChanges.removeListener(_libraryMarks);
    _app.historyMoved.removeListener(_onHistory);
    _app.removeListener(_sourceMarkers.clear);
    _app.removeListener(_followMulticam);
    playheadFrame.removeListener(artworkTargets.followPlayhead);
    playheadFrame.removeListener(_followMulticam);
    workspace.presetApplied.removeListener(_onPresetApplied);
    playheadHeld.removeListener(_rested);
    sourcePlaying.dispose();
    playbackRate.dispose();
    clipGraph.dispose();
    focusedTimelineLayers.dispose();
    _timelineSelection.dispose();
    cutPickRequest.dispose();
    cutCurveRequest.dispose();
    cutLinked.dispose();
    audioLinked.dispose();
    _grade?.dispose();
    cutOverlap.dispose();
    workspace.removeListener(exportSession.syncPage);
    exportSession.dispose();
    exportSource.dispose();
    cutTimeSelection.dispose();
    presetsChanged.dispose();
    captionSelection.dispose();
    _captionTracks?.dispose();
    _lifecycle.dispose();
    scripts.dispose();
    _clock.dispose();
    reviews.dispose();
    portfolio.dispose();
    remoteExports.dispose();
    phones.dispose();
    backup.dispose();
    library.dispose();
    profiles.dispose();
    _app.share.roster.removeListener(_mindDoors);
    valuesInHand.removeListener(_look);
    _app.share.removeListener(_followAlong);
    _keepWatched();
    onlineFootage.dispose();
    unawaited(relayDoor.close());
    unawaited(onlineDoor.dispose());
    account.dispose();
    sub?.cancel();
    _changes?.cancel();
    tools.dispose();
    layerBounds.dispose();
    // The progress tracker owns a timer. Cancelling the subscription above
    // stops new reports, but a report that arrived a moment earlier has already
    // started one, and an uncancelled timer outlives the thing that set it.
    previewProgress.dispose();
    _stabiliseProgress?.dispose();
    pointTracking.dispose();
    model.dispose();
    cacheChanged.dispose();
    solveLanded.dispose();
    models.dispose();
    previewTier.dispose();
    viewerFrameid.dispose();
    selectedLayer.removeListener(_syncSelection);
    selectedLayers.removeListener(_noteClickOrder);
    selectedLayer.dispose();
    selectedLayers.dispose();
    graphNode.dispose();
    shaderGraphEntry.dispose();
    shaderGraphNode.dispose();
    atSelectedEffect.dispose();
    activePane.dispose();
    maximisedPane.dispose();
    paletteRequest.dispose();
    consoleRequest.dispose();
    viewerZoomRequest.dispose();
    alignRequest.dispose();
    viewerCameraRequest.dispose();
    panelSearchRequest.dispose();
    presetCategoryRequest.dispose();
    libraryPickRequest.dispose();
    selectAllRequest.dispose();
    super.dispose();
  }

  /// The comps open as Timeline tabs (docs/07 §4: one tab per open comp), in
  /// the order first fronted. Fronting a comp opens its tab; closing a tab
  /// only closes the tab — the comp stays in the project.
  final List<UuidValue> openComps = [];

  /// The comp fronted before this one, so a comp that vanishes under the user
  /// can put them back where they came from rather than somewhere arbitrary.
  UuidValue? _previousComp;

  /// Where the user was in each composition, by id: the playhead, and
  /// the Timeline's magnification and scroll. Not in the document — standing
  /// somewhere in a comp is not an edit to it — so this rides in the session
  /// blob (see [session]) beside the looks, and never in an op.
  ///
  /// Written by two owners, each saying only what it knows: this class holds
  /// the playhead, the Timeline panel holds its own view. See
  /// [rememberCompView].
  final Map<String, CompView> compViews = {};

  /// What is twirled open or shut in the Timeline and Effect Controls. Saved
  /// like [compViews], so a project reopens folded as it was.
  final PanelFolds folds = PanelFolds();

  /// Write down part of where the user is in a comp. Fields left null keep
  /// whatever was already recorded, so neither owner can wipe the other's half.
  void rememberCompView(String id,
      {int? frame, int? extent, double? zoom, double? scroll, double? scrollY}) {
    final was = compViews[id] ?? newCompView;
    compViews[id] = (
      frame: frame ?? was.frame,
      extent: extent ?? was.extent,
      zoom: zoom ?? was.zoom,
      scroll: scroll ?? was.scroll,
      scrollY: scrollY ?? was.scrollY,
    );
  }

  /// Set by the Timeline while it is mounted. Writes the view it is showing
  /// into [compViews], since the fronted comp's is otherwise only written
  /// when the comp is left.
  VoidCallback? noteTimelineView;

  bool _audioPrimed = false;

  void _primeFirstAudio() {
    final comp = selectedComp;
    if (_audioPrimed || comp == null || model.fps <= 0 || !model.layers.any((l) =>
        l.info.switches.audible && (l.info.source != null || l.info.clips.any((c) => c.audible)))) {
      return;
    }
    _audioPrimed = true;
    comp.audioPrime(seconds: playheadFrame.value / model.fps);
  }

  /// Front a composition, landing the playhead where the user left it.
  ///
  /// [atFrame] overrides that: opening a **Precomp layer** enters the nested
  /// comp at the moment that layer is showing, which the engine works out
  /// (`LayerReference.nestedEntryFrame`) because it runs through the layer's
  /// start offset and Retime map. Coming in any other way — the tab strip, the
  /// Project panel, the palette — is a return, and a return goes back to where
  /// you were.
  void setSelectedComp(CompositionReference? reference, {int? atFrame, bool nested = false}) {
    if (playing.value && reference?.internalid != _selectedComp?.internalid) {
      stopPlayback();
    }
    if (reference != null && !openComps.contains(reference.internalid)) {
      openComps.add(reference.internalid);
    }
    // **A locked view is not stolen** (docs/07 §2.6). The composition lands in
    // the active view when it is unlocked, in the most recently active
    // unlocked view otherwise, and in a new view when every one of them is
    // locked — which is the only answer that still shows what was opened.
    // Nothing moves when the active view is already showing it, which is
    // what fronting a view does: a locked one must not pull another along.
    final shown = views.active;
    if (reference != null &&
        !_restoring &&
        !(shown?.mode == ViewMode.composition &&
            shown?.compId == reference.internalid.toString())) {
      final into = _viewForOpening(prefer: ViewMode.composition);
      if (into != null) {
        into.mode = ViewMode.composition;
        into.compId = reference.internalid.toString();
        into.itemId = null;
        views.front(into.id);
      }
    }
    final leaving = _selectedComp?.internalid;
    final arriving = reference?.internalid;
    final moved = arriving != leaving;
    if (moved) exportSession.leaveComp();
    if (moved && !nested) _timelinePath.clear();
    if (moved) {
      _app.sendHeldTyping();
      _previousComp = leaving;
      // The comp being left keeps its place. Only the playhead is written
      // here; the Timeline writes its own half when it notices the change.
      if (leaving != null) {
        rememberCompView(leaving.toString(), frame: playheadFrame.value);
      }
    }
    if (moved) {
      final old = _selectedComp;
      artworkTargets.leaveComposition(reference);
      old?.audioStopSidechainMonitor();
      if (old != null && reference?.internalproject == old.internalproject) {
        _timelineVisits[old] = (ids: timelineClipIds.value, primary: cutClip.value, scope: _timelineSelection.scope);
        if (focusedTimelineLayers.value.isNotEmpty) _timelineFocusVisits[old] = focusedTimelineLayers.value;
      } else {
        _timelinePath.clear();
        _timelineFocusVisits.clear();
        _timelineVisits.clear();
      }
      focusedTimelineLayers.value = _timelineFocusVisits.remove(reference) ?? const {};
      clearTimelineClips();
      cutPickRequest.value = null;
    }
    if (_selectedComp != reference) {
      animationTargets.clear();
      captionSelection.timelineLayer = null;
    }
    _selectedComp = reference;
    if (moved) compGraphNode.value = null;
    if (moved) shaderGraphEntry.value = null;
    if (moved) disarmDropper();
    if (moved && grade.reference.value?.shot != null) grade.compareWith(null);
    model.bind(reference);
    if (moved && arriving != null) {
      final visit = _timelineVisits.remove(reference);
      if (visit != null && visit.ids.isNotEmpty) {
        selectTimelineClips(visit.ids, primary: visit.primary?.clip.toString(), scope: visit.scope);
      }
      final want = atFrame ?? compViews[arriving.toString()]?.frame ?? 0;
      playheadFrame.value = want.clamp(0, 0x7fffffff);
      _audioPrimed = false;
      _primeFirstAudio();
    }
    // Each comp is looked at its own way, so fronting one is what puts
    // its exposure and tone map back on the engine's renderer — which holds
    // exactly one view, for whatever the Viewer is showing.
    pushViewerLook();
    rememberSession();
    pushDiscordStatus();
    _look();
    notifyListeners();
  }

  /// **Where an opened item lands** (docs/impl/multi-viewer.md §1.5): the
  /// active view when it is unlocked, the most recently active unlocked one
  /// when it is not, and a view that did not exist yet when every one of them
  /// is locked — a new pane in the Viewer the keyboard is in, or a new Viewer
  /// panel when that layout is full.
  ///
  /// Null only when the workspace has no Viewer at all, in which case there is
  /// nowhere for a picture to go and nothing is opened.
  ViewerSurface? _viewForOpening({ViewMode? prefer}) {
    final into = views.viewForOpening(currentViewerPane, prefer: prefer);
    if (into != null) return into;
    if (_firstViewerPane() == null) return null;
    addViewerPanel();
    return views.viewForOpening(currentViewerPane, prefer: prefer);
  }

  /// **Open a piece of footage on its own** — the footage view
  /// (docs/impl/multi-viewer.md §3.6), which is what double-clicking a clip in
  /// the Project panel does.
  ///
  /// The picture is the item at its own size with nothing composited over it,
  /// so the panels that follow the active view stay where they were: looking
  /// at a clip is not leaving the shot you are working on.
  void openFootageView(FootageReference footage) {
    final into = _beginSource(footage.internalid.toString());
    if (into == null) return;
    _focusSource(into);
    _withSourceFacts(footage, (facts) {
      if (into.itemId != footage.internalid.toString()) return;
      _readTrim(into, footage, facts);
      _askForView(into, force: true);
      views.touch();
    });
    notifyListeners();
    rememberSession();
  }

  int _sourceRequest = 0;

  void _focusSource(ViewerSurface view) {
    views.front(view.id);
    for (final entry in views.paneViews.entries) {
      if (!entry.value.contains(view.id)) continue;
      final pane = entry.key;
      if (activatePanelTab(split, pane.panel, pane: pane)) saveLayout();
      activePane.value = pane;
      return;
    }
  }

  ViewerSurface? _beginSource(String? item) {
    stopAudioPreview?.call();
    _sourceRequest++;
    if (sourcePlaying.value) sourcePlayToggle?.call();
    showSourceView();
    final view = _viewForOpening(prefer: ViewMode.footage);
    if (view == null) return null;
    view.mode = ViewMode.footage;
    view.angles = false;
    view.itemId = item;
    view.compId = null;
    view.sourceFrame = 0;
    view.sourceIn = null;
    view.sourceOut = null;
    return view;
  }

  Future<void> previewLibraryAsset(String name, String path, {required bool package}) async {
    final project = _app.project;
    if (project == null) return;
    final request = ++_sourceRequest;
    try {
      final result = await project.previewLibraryAsset(path: path, package: package);
      if (request != _sourceRequest || project != _app.project) return;
      final view = _beginSource(null);
      if (view == null) return;
      view.library = (name: name, path: path, package: package,
          source: result.source, facts: sourceClock(result.facts));
      final library = _library ??= MediaLibrary.current..markChanges.addListener(_libraryMarks);
      _restoreMarks(view, view.library!.facts, library.marks[path]);
      _focusSource(view);
      _askForView(view, force: true);
      views.touch();
      notifyListeners();
    } catch (_) {
      if (request == _sourceRequest) _app.postNotice(l10n.assetsUnavailable, error: true);
    }
  }

  /// **Open a piece of footage at a moment of it** in the source view: what
  /// match frame and a double-click on a clip in the Cut timeline do. [at] is
  /// in seconds of source time, and [markIn] and [markOut] put the In and Out
  /// marks on the same clock when given, Out being the moment the clip stops
  /// before. Nothing without a source view on screen.
  void openFootageViewAt(FootageReference footage, BridgeRational at,
      {BridgeRational? markIn, BridgeRational? markOut}) {
    stopAudioPreview?.call();
    _sourceRequest++;
    if (sourcePlaying.value) sourcePlayToggle?.call();
    showSourceView();
    final view = sourceView;
    if (view == null) return;
    final id = footage.internalid.toString();
    view.angles = false;
    view.itemId = id;
    view.compId = null;
    view.sourceFrame = 0;
    view.sourceIn = null;
    view.sourceOut = null;
    // The clip's own stretch is shown, not the item's marks, which an edit
    // must not then put back.
    try {
      _seenTrims[view.id] = footage.trim();
    } catch (_) {}
    void stand(BridgeMediaInfo? facts) {
      if (facts == null || view.itemId != id || facts.fpsNum <= 0) return;
      final last = framesOf(facts) - 1;
      int frameOf(BridgeRational t) => t.den <= 0
          ? 0
          : (t.num * facts.fpsNum) ~/ (t.den * facts.fpsDen);
      view.sourceFrame = frameOf(at).clamp(0, last);
      if (markIn != null) view.sourceIn = frameOf(markIn).clamp(0, last);
      if (markOut != null) {
        view.sourceOut =
            (frameOf(markOut) - 1).clamp(view.sourceIn ?? 0, last);
      }
      _askForView(view, force: true);
      views.touch();
    }

    _withSourceFacts(footage, stand);
    notifyListeners();
    rememberSession();
  }

  /// What a footage view has to know about its item to ask for a picture: the
  /// size to draw it at, the rate its frames are counted in, and how many of
  /// them there are.
  ///
  /// Probed once per item and held until the item list changes, and null
  /// while the probe is out, which is the empty state for the one frame it
  /// takes. The frontend is the side that has probed the file, which is why
  /// these cross with the request rather than being read engine-side.
  final Map<String, BridgeMediaInfo?> _itemFacts = {};

  final _probes = <String, Future<BridgeMediaInfo?>>{};
  final _soundPaths = <String,String>{};
  final _audioClocks = <String,BridgeMediaInfo>{};
  int _factsGeneration=0;
  void _forgetSources(){
    _sourceRequest++;
    _factsGeneration++;
    _itemFacts.clear();
    _probes.clear();
    _soundPaths.clear();
    _audioClocks.clear();
  }

  BridgeMediaInfo? sourceFacts(FootageReference footage) =>
      _audioClocks[footage.internalid.toString()]??itemFacts(footage);
  BridgeMediaInfo? factsOfSource(ViewerSurface view) {
    if (view.library case final source?) return source.facts;
    final footage = footageOf(view);
    return footage == null ? null : sourceFacts(footage);
  }

  static BridgeMediaInfo sourceClock(BridgeMediaInfo info) {
    if (info.audioCodec == null || info.videoCodec != null) return info;
    return BridgeMediaInfo(width: 0, height: 0, fpsNum: 30, fpsDen: 1,
        duration: info.duration, audioCodec: info.audioCodec, channels: info.channels,
        sampleRate: info.sampleRate, audioStreams: info.audioStreams,
        isStill: false, startFrame: 0, startDropFrame: false);
  }

  String? soundPath(ViewerSurface view) =>
      view.previewingPackage ? null : view.library?.path ?? _soundPaths[view.itemId];
  bool probingSource(ViewerSurface view) => _probes.containsKey(view.itemId);

  void _withSourceFacts(FootageReference footage, ValueChanged<BridgeMediaInfo> ready) {
    final facts = sourceFacts(footage);
    if (facts != null) {
      ready(facts);
    } else {
      _probes[footage.internalid.toString()]?.then((value) {
        if (value != null) ready(_audioClocks[footage.internalid.toString()]??value);
      });
    }
  }

  BridgeMediaInfo? itemFacts(FootageReference footage) {
    final id = footage.internalid.toString();
    if (_itemFacts.containsKey(id)) return _itemFacts[id];
    final generation=_factsGeneration;
    _probes.putIfAbsent(id, () async {
      final appProject = _app.project;
      BridgeMediaInfo? info;
      try {
        info = await footage.mediaInfo();
        if (generation!=_factsGeneration || appProject == null || appProject != _app.project) return null;
        if (info != null && info.audioCodec != null) {
          _soundPaths[id] = libraryPath(appProject, footage);
          if (info.videoCodec == null) _audioClocks[id] = sourceClock(info);
        }
      } catch (_) {
        info = null;
      } finally {
        if(generation==_factsGeneration)_probes.remove(id);
      }
      if(generation!=_factsGeneration)return null;
      _itemFacts[id] = info;
      notifyListeners();
      requestFrame();
      return info;
    });
    return null;
  }

  void _askFactsAgain() {
    final shown = {for (final view in views.views) view.itemId};
    _itemFacts.removeWhere((id, _) => !shown.contains(id));
    for (final view in views.views) {
      final footage = footageOf(view);
      final id = view.itemId;
      if (footage == null || !_itemFacts.containsKey(id)) continue;
      footage.mediaInfo().then((info) {
        if (_itemFacts[id] == info) return;
        _itemFacts[id!] = info;
        notifyListeners();
        requestFrame();
      }).catchError((Object _) {});
    }
  }

  /// The name of the item a footage view shows, for the source side's header.
  /// Read once per item and dropped when the document changes, since a rename
  /// is an edit like any other.
  final Map<String, String> _sourceNames = {};

  String sourceNameOf(ViewerSurface view) {
    if (view.library case final source?) return source.name;
    final footage = footageOf(view);
    if (footage == null) return '';
    return _sourceNames[view.itemId!] ??= () {
      try {
        return ItemReference.footage(footage).name();
      } catch (_) {
        return '';
      }
    }();
  }

  FootageReference? footageOf(ViewerSurface view) {
    final project = _app.project;
    final id = view.itemId;
    // An angle viewer's item is a comp, which is nobody's footage.
    if (project == null || id == null || view.angles) return null;
    return FootageReference(
      internalproject: project.internalid,
      internalid: UuidValue.withFormatValidation(id),
    );
  }

  /// How many frames the item has: its length, which comes rounded to a
  /// millisecond, at its own rate, and one for a still.
  static int framesOf(BridgeMediaInfo facts) {
    final den = facts.duration.den.toInt();
    final num = facts.duration.num.toInt();
    if (den <= 0 || num <= 0 || facts.fpsDen <= 0) return 1;
    final frames =
        ((num / den + 0.0005) * facts.fpsNum / facts.fpsDen + 1e-6).floor();
    return frames < 1 ? 1 : frames;
  }

  int? footageFramesHere(FootageReference footage, {BridgeSourceDrag? sourceDrag}) {
    final facts = itemFacts(footage);
    if (facts?.isStill == true) return null;
    BridgeFootageTrim? trim = sourceDrag?.trim;
    try {
      trim ??= footage.trim();
    } catch (_) {}
    final seconds = markedSeconds(trim, facts);
    return seconds <= 0 ? null : max(1, (seconds * model.fps).round());
  }

  static double markedSeconds(BridgeFootageTrim? trim, BridgeMediaInfo? facts) {
    double seconds(BridgeRational? t) => t == null || t.den <= 0 ? 0 : t.num / t.den;
    return seconds(trim?.trimOut ?? facts?.duration) - seconds(trim?.trimIn);
  }

  int framesHere(CompositionReference comp) {
    final settings = comp.getSettings();
    final frames = comp.durationFrames().toInt();
    return settings.fpsNum == 0
        ? frames
        : (frames * settings.fpsDen / settings.fpsNum * model.fps).round();
  }

  /// Stand a footage view on another frame of its item, which is what its
  /// source strip does. Its own time: the transport belongs to the composition
  /// and is not touched.
  void seekFootageView(ViewerSurface view, int frame) {
    if (view.sourceFrame == frame) return;
    view.sourceFrame = frame;
    _askForView(view);
    views.touch();
  }

  void showSourceWaveform(ViewerSurface view, bool waveform) {
    if (view.sourceWaveform == waveform || waveform && soundPath(view) == null) return;
    view.sourceWaveform = waveform;
    if (!waveform) _askForItem(view, force: true);
    views.touch();
  }

  VoidCallback? sourcePlayToggle;

  VoidCallback? sourceStop;
  VoidCallback? stopAudioPreview;

  final ValueNotifier<bool> sourcePlaying = ValueNotifier(false);

  /// A transport key pressed with the source side in front: it plays and
  /// steps the clip rather than the composition. False for any other key, so
  /// it carries on to the composition.
  bool driveSource(ViewerSurface view, String action) {
    if (action == 'playback.toggle') {
      sourcePlayToggle?.call();
      return sourcePlayToggle != null;
    }
    final int last;
    if (view.angles) {
      // Following a clip, its time is the program's, which the keys drive.
      if (anglesFollowing(view) != null) return false;
      final frames = _anglesFrames(view);
      if (frames == null) return false;
      last = frames - 1;
    } else {
      final facts = factsOfSource(view);
      if (facts == null) return false;
      last = framesOf(facts) - 1;
    }
    final at = view.sourceFrame;
    final to = switch (action) {
      'playback.frame.prev' => at - 1,
      'playback.frame.next' => at + 1,
      'playback.frame.prev10' => at - 10,
      'playback.frame.next10' => at + 10,
      'playback.comp.start' => 0,
      'playback.comp.end' => last,
      _ => null,
    };
    if (to == null) return false;
    seekFootageView(view, to.clamp(0, last));
    return true;
  }

  bool get hasSourceView =>
      views.views.any((view) => view.mode == ViewMode.footage);

  bool get canOpenInSource => hasSourceView || currentViewerPane != null;

  void _keepPaneOnScreen() {
    const timelines = {Panel.timeline, Panel.cutTimeline, Panel.audioTimeline};
    final pane = activePane.value, open = panesIn(split);
    if (pane == null || open.contains(pane)) return;
    activePane.value = timelines.contains(pane.panel)
        ? open.where((p) => timelines.contains(p.panel)).firstOrNull
        : null;
  }

  void _onPresetApplied() {
    _keepPaneOnScreen();
    _noteCompWorkspace();
    model.refreshIfMoved();
    if (workspace.activePreset == WorkspacePreset.nodes && clipGraph.value == null) {
      final pick = cutClip.value;
      if (pick != null && (pick == focusedPicture || timelineClipIds.value.length == 1)) {
        final row = model.byId(pick.layer.internallayerId, placement: true);
        final clip = row?.info.clips.where((c) => c.id == pick.clip).firstOrNull;
        final graphs = clip?.effects.map((e) => e.nodeGraphComp).nonNulls.toSet();
        if (graphs != null && graphs.length == 1) {
          final graph = _app.comps().where((c) => c.$1.internalid == graphs.single).firstOrNull;
          if (graph != null) _focusClipGraph(pick.layer, graph.$1);
        }
      }
    }
    _forgetClosedViewers();
    if (workspace.activePreset == WorkspacePreset.cut) {
      showSourceView();
      return;
    }
    final source = sourceView;
    if (source == null || source.sourceKey != null) return;
    for (final entry in views.paneViews.entries) {
      if (!entry.value.contains(source.id) || entry.value.length != 2) continue;
      views.setLayout(entry.key, ViewLayout.one);
      saveLayout();
      requestFrame();
      return;
    }
  }

  /// Put a source side in the Viewer the keyboard is in: two views across,
  /// the left one a footage view waiting for a clip. What applying the Cut
  /// workspace does. Nothing to do when one is already there, or when the
  /// arrangement has no Viewer.
  void showSourceView() {
    final pane = currentViewerPane;
    if (pane == null || hasSourceView) return;
    if (views.layoutOf(pane).views < 2) {
      views.setLayout(pane, ViewLayout.twoAcross);
    }
    final source = views.forPane(pane).first;
    final beside = views.forPane(pane)[1];
    if (beside.mode != ViewMode.composition) {
      beside.mode = ViewMode.composition;
      beside.compId = source.compId;
      beside.itemId = null;
    }
    source.mode = ViewMode.footage;
    source.compId = null;
    source.itemId = null;
    views.front(beside.id);
    views.touch();
    saveLayout();
    requestFrame();
  }

  bool sourceBesideComposition(ViewerSurface view) => views.paneViews.values
      .any((ids) => ids.length > 1 && ids.contains(view.id));

  /// Let a source view's clip go. An empty source takes no room, so the
  /// composition beside it has the pane again.
  void clearSourceView(ViewerSurface view) {
    _sourceRequest++;
    if (sourcePlaying.value) sourcePlayToggle?.call();
    view.itemId = null;
    view.angles = false;
    view.anglePicture = null;
    view.angleSound = null;
    view.sourceFrame = 0;
    view.sourceIn = null;
    view.sourceOut = null;
    if (views.activeId == view.id) {
      for (final other in views.views) {
        if (other.mode == ViewMode.composition) {
          views.front(other.id);
          break;
        }
      }
    }
    views.touch();
    rememberSession();
    requestFrame();
  }

  /// Set a footage view's In or Out mark to the frame it stands on. A mark
  /// that would cross the other one moves it out of the way, so In is never
  /// after Out.
  void markSource(ViewerSurface view, {required bool markIn}) {
    final at = view.sourceFrame;
    setSourceRegion(view,
        start: markIn ? at : (view.sourceIn ?? at) > at ? null : view.sourceIn,
        end: !markIn ? at + 1 : (view.sourceOut ?? -1) < at ? null : view.sourceOut! + 1);
  }

  void setSourceRegion(ViewerSurface view, {int? start, int? end}) {
    if (start != null && end != null && end <= start) return;
    final last = end == null ? null : end - 1;
    if (view.sourceIn == start && view.sourceOut == last) return;
    view.sourceIn = start;
    view.sourceOut = last;
    _writeTrim(view);
    views.touch();
  }

  void clearSourceMarks(ViewerSurface view) {
    view.sourceIn = null;
    view.sourceOut = null;
    _writeTrim(view);
    views.touch();
  }

  /// The item's marks as each footage view last read or wrote them, by view
  /// id, so an undo that changes them is told apart from marks a match frame
  /// put on the view itself.
  final Map<String, BridgeFootageTrim> _seenTrims = {};

  /// Put the item's In and Out on a footage view, in the item's own frames.
  void _readTrim(
      ViewerSurface view, FootageReference footage, BridgeMediaInfo facts) {
    final BridgeFootageTrim trim;
    try {
      trim = footage.trim();
    } catch (_) {
      return;
    }
    _seenTrims[view.id] = trim;
    _restoreMarks(view, facts, trim);
  }

  MediaLibrary? _library;

  void _libraryMarks() {
    final library = _library!;
    final path = library.markChanges.value;
    if (path == null) return;
    for (final view in views.views) {
      if (view.library?.path != path) continue;
      _restoreMarks(view, view.library!.facts, library.marks[path]);
      views.touch();
    }
  }

  static ({int? start, int? end}) sourceBounds(BridgeMediaInfo facts, BridgeFootageTrim? trim) {
    int? frame(BridgeRational? t) => t == null || t.den <= 0 || facts.fpsDen <= 0
        ? null : (t.num * facts.fpsNum / (t.den * facts.fpsDen)).round();
    return (start: frame(trim?.trimIn), end: frame(trim?.trimOut));
  }

  void _restoreMarks(ViewerSurface view, BridgeMediaInfo facts, BridgeFootageTrim? trim) {
    final last = framesOf(facts) - 1;
    final (start: markIn, end: markOut) = sourceBounds(facts, trim);
    view.sourceIn = markIn?.clamp(0, last);
    // Out on the item is where the stretch stops, on the view the last frame
    // kept.
    view.sourceOut = markOut == null
        ? null
        : (markOut - 1).clamp(view.sourceIn ?? 0, last);
  }

  static BridgeFootageTrim sourceTrim(BridgeMediaInfo facts, int? start, int? end) {
    BridgeRational? seconds(int? frame) => frame == null || facts.fpsNum <= 0
        ? null : BridgeRational(num: frame * facts.fpsDen, den: facts.fpsNum);
    return BridgeFootageTrim(
      trimIn: seconds(start),
      trimOut: end != null && facts.videoCodec == null && end == framesOf(facts)
          ? facts.duration : seconds(end),
    );
  }

  BridgeFootageTrim viewTrim(ViewerSurface view, BridgeMediaInfo facts) =>
      sourceTrim(facts, view.sourceIn, view.sourceOut == null ? null : view.sourceOut! + 1);

  BridgeSourceDrag sourcePlacement(ViewerSurface view, BridgeMediaInfo facts,
      {BridgeSourceStreams? streams}) {
    final waveform = view.sourceWaveform || facts.width <= 0 || facts.height <= 0;
    return BridgeSourceDrag(
      streams: streams ?? (waveform ? BridgeSourceStreams.audio : BridgeSourceStreams.all),
      trim: viewTrim(view, facts),
    );
  }

  void _writeTrim(ViewerSurface view) {
    final facts = factsOfSource(view);
    if (facts == null || facts.fpsNum <= 0) return;
    final trim = viewTrim(view, facts);
    if (view.library case final source?) {
      MediaLibrary.current.mark(source.path, trim);
      return;
    }
    final footage = footageOf(view);
    if (footage == null) return;
    try {
      footage.setTrim(trimIn: trim.trimIn, trimOut: trim.trimOut);
    } catch (_) {
      return;
    }
    _seenTrims[view.id] = trim;
    _app.notifyDocumentChanged();
  }

  void _onHistory() {
    clearCompTimeCache(rate: true, keepRuler: selectedComp);
    model.refreshIfMoved();
    _restoreHistoryPlayhead();
  }

  void _restoreHistoryPlayhead() {
    final (UuidValue, int)? restored;
    try {
      restored = _app.project?.takeHistoryPlayhead();
    } on BridgeError {
      return;
    }
    if (restored != null) {
      if (restored.$1 == selectedComp?.internalid) {
        _seekWithEdit(restored.$2);
      } else {
        rememberCompView(restored.$1.toString(), frame: restored.$2);
      }
    }
  }

  void _followTrims() {
    for (final view in views.views) {
      if (view.mode != ViewMode.footage) continue;
      final footage = footageOf(view);
      final facts = _audioClocks[view.itemId]??_itemFacts[view.itemId];
      if (footage == null || facts == null) continue;
      final BridgeFootageTrim now;
      try {
        now = footage.trim();
      } catch (_) {
        continue;
      }
      if (now == _seenTrims[view.id]) continue;
      _readTrim(view, footage, facts);
      views.touch();
    }
  }

  /// The clips the Transcript panel asks the Cut timeline to pick, by id. The
  /// timeline picks them and puts this back to null.
  final ValueNotifier<Set<String>?> cutPickRequest = ValueNotifier(null);

  /// Whether edits in the Cut timeline carry linked clips along: the panel's
  /// Linked switch, and what the source side's Insert and Overwrite read.
  /// Not written down.
  final ValueNotifier<bool> cutLinked = ValueNotifier(true);
  final ValueNotifier<bool> audioLinked = ValueNotifier(false);
  bool get _audioSelection => _timelineSelection.scope == ClipSelectionScope.audioTracks;
  bool get linkedForEdit => switch (_timelineSelection.scope) {
    ClipSelectionScope.individual => false,
    ClipSelectionScope.audioTracks => audioLinked.value,
    ClipSelectionScope.allTracks => cutLinked.value,
    null => activePanel == Panel.audioTimeline ? audioLinked.value : cutLinked.value,
  };

  bool carryTiming(Iterable<UuidValue> clips) {
    if (!linkedForEdit) return false;
    final selected = timelineClipIds.value;
    for (final clip in clips) {
      final id = clip.toString();
      if (!selected.contains(id)) continue;
      final link = model.placement(id)?.clip.componentLink;
      if (link == null) continue;
      for (final peer in model.placements.links.linked(link)) {
        if (selected.contains(peer)) continue;
        if (_audioSelection &&
            model.placement(peer)?.entry.info.kind == BridgeLayerKind.sequence) {
          continue;
        }
        return false;
      }
    }
    return true;
  }

  ({int revision, BridgeSelectionEdit action, Map<Object, Object> originals})? _lastEdit;

  (int?, TimelineSplice)? _splice;
  int? _foldRevision;

  void noteSplice(Iterable<(int, int)> spans) {
    _splice = (model.heldRevision, TimelineSplice(spans));
  }

  void noteFold() => _foldRevision = model.heldRevision;

  (BridgeSelectionEdit?, Map<Object, Object>, TimelineSplice?, bool) get timelineEdit {
    final revision = model.heldRevision;
    final edit = _lastEdit;
    if (edit != null && edit.revision == revision) {
      return (edit.action, edit.originals, null, false);
    }
    return (null, const <Object, Object>{}, _splice?.$1 == revision ? _splice?.$2 : null,
        revision != null && _foldRevision == revision);
  }

  (int, int, int) editSeek = (0, 0, 0);

  void _seekWithEdit(int frame) {
    editSeek = (editSeek.$1 + 1, playheadFrame.value, frame);
    scrubTo(frame);
  }

  void followEdit(int frame) {
    if (frame == playheadFrame.value) return;
    seekAfterEdit(frame.clamp(0, 0x7fffffff));
  }

  bool commitClipEdit(BridgeSelectionEdit action, {int? revision}) {
    final comp = selectedComp;
    if (comp == null) return false;
    final followHead = followRipple(action, model, playheadFrame.value);
    final response = comp.editSelection(action: action, revision: revision ?? model.heldRevision);
    final changed = _selectionResult(response);
    if (response.artwork case final copy?) {
      artworkTargets.copies.remember(comp.internalproject, copy.source, copy.copy, copy.ids);
    }
    final ids = timelineClipIds.value;
    final primary = cutClip.value?.clip.toString();
    final scope = _timelineSelection.scope;
    final paths = selectedProperties.value;
    if (changed) {
      _lastEdit = response.revision == null ? null : (
        revision: response.revision!,
        action: action,
        originals: {for (final copy in response.copies) copy.copy: copy.source},
      );
      _app.notifyDocumentChanged();
    }
    model.refresh();
    if (changed && followHead != null && selectedComp == comp) followEdit(followHead());
    if (response.copies.isNotEmpty && selectedComp == comp &&
        response.revision == model.heldRevision) {
      final follow = TimelineReplacements(response.copies, model.placements, playheadFrame.value);
      if (!follow.isEmpty) {
        animationTargets.follow(follow.path);
        for (final paths in [folds.timelineOpen, folds.lanesShut]) {
          final moved = paths.map(follow.path).toSet();
          paths..clear()..addAll(moved);
        }
        if (ids.any(follow.replaces)) {
          selectTimelineClips(ids.map(follow.clip).toSet(),
            primary: primary == null ? null : follow.clip(primary), scope: scope);
          if (paths.isNotEmpty) selectedProperties.value = paths.map(follow.path).toList();
        }
      }
    }
    return changed;
  }

  bool _selectionResult(BridgeSelectionOutcome response) {
    final id = response.lockedLayer;
    final name = id == null ? null : model.byId(id)?.info.name;
    if (name != null && name.isNotEmpty) {
      _app.postNotice(l10n.cutLockedTrack(name));
    } else {
      reportCut(response.result);
    }
    return response.result == BridgeCutResult.done;
  }

  PropertyScope get propertyScope =>
      PropertyScope(_app, model, model.heldRevision, _stageClipCurves);

  bool _stageClipCurves(PropertyEdit draft, List<BridgeClipCurve> curves) {
    final host = selectedComp;
    if (host == null || curves.isEmpty) return false;
    final result = draft.stageClipCurves(
      host: host,
      curves: curves,
      linked: carryTiming(curves.map((c) => c.clip)),
    );
    return _selectionResult(result);
  }

  bool writeClipCurves(List<BridgeClipCurve> curves) =>
      curves.isNotEmpty && commitClipEdit(BridgeSelectionEdit.curves(
        curves: curves, linked: carryTiming(curves.map((c) => c.clip))));

  final _timelineSelection = TimelineSelection();
  ValueListenable<ClipSelection?> get cutClip => _timelineSelection.focus;
  ClipSelection? get focusedPicture => _timelineSelection.picture;

  List<UuidValue> get selectedCutPlacements =>
      [for (final id in timelineClipIds.value) UuidValue.fromString(id)];

  CompositionReference? foldTimelineSelection(CompositionReference comp, List<UuidValue> clips, {required bool linked, String? name}) {
    final outcome = comp.cutFoldSelection(clips: clips, linked: linked,
        name: name ?? l10n.cutSelectionCompName(comp.getSettings().name));
    return _compositionEditResult(outcome);
  }

  CompositionReference? _compositionEditResult(BridgeCompositionEdit outcome) {
    final issue = outcome.issue;
    if (issue != null) {
      _app.postNotice(switch (issue) {
        BridgeFoldIssue.layerLink => l10n.cutFoldKeepLink,
        BridgeFoldIssue.soundRouting => l10n.cutFoldKeepRouting,
        BridgeFoldIssue.layerOrder => l10n.cutFoldKeepOrder,
        BridgeFoldIssue.group => l10n.cutFoldKeepGroup,
        BridgeFoldIssue.sharedSource => l10n.cutKeepSharedShot,
        BridgeFoldIssue.occurrenceTiming => l10n.cutKeepOccurrenceTiming,
        BridgeFoldIssue.placementEffects => l10n.cutKeepPlacementEffects,
      });
    } else if (outcome.composition == null) {
      reportCut(outcome.result);
    }
    return outcome.composition;
  }

  final clipGraph = ValueNotifier<CompositionReference?>(null);
  CompositionReference? get nodeSubject => clipGraph.value ?? selectedComp;
  bool get nodeSubjectIsGraph => clipGraph.value != null || model.isNodeGraph;

  BridgeRational? _nodeOffset;
  LayerReference? _nodeLayer;
  (int, int) _hostRate = (1, 1);
  (int, int) _nodeRate = (1, 1);

  int _nodeTime(int frame, {required bool toParent}) {
    if (clipGraph.value == null) return frame;
    final offset = _nodeOffset;
    if (offset == null || offset.num == 0 && _hostRate == _nodeRate) return frame;
    final from = toParent ? _nodeRate : _hostRate;
    final to = toParent ? _hostRate : _nodeRate;
    final origin = BigInt.from(toParent ? offset.num : -offset.num) * BigInt.from(from.$1);
    final denominator = BigInt.from(from.$1) * BigInt.from(offset.den) * BigInt.from(to.$2);
    final numerator = (BigInt.from(frame) * BigInt.from(from.$2) * BigInt.from(offset.den) + origin) * BigInt.from(to.$1);
    final remainder = numerator.remainder(denominator);
    final whole = (numerator ~/ denominator).toInt();
    return whole + (toParent && remainder > BigInt.zero ? 1 : !toParent && remainder.isNegative ? -1 : 0);
  }

  int nodeFrame(int frame) {
    final layer = clipGraph.value == null ? null : _nodeLayer;
    return _nodeTime(layer == null ? frame : frameOn(layer, frame), toParent: false);
  }

  late final ValueListenable<int> nodePlayhead = _NodePlayhead(this);

  void seekNodeFrame(int frame) {
    final end = model.durationFrames;
    final layer = clipGraph.value == null ? null : _nodeLayer;
    final own = _nodeTime(frame, toParent: true);
    final at = layer == null ? own : compFrameOf(layer, own, near: playheadFrame.value);
    scrubTo(at.clamp(0, end > 0 ? end - 1 : 0));
  }

  DockSplit? _addedGraphTo;
  PaneId? _graphReturnPane;
  Panel? _graphReturnInspector;

  bool applySavedGraph(EffectTarget target, CompositionReference graph,
      {UuidValue? before, Offset? at}) {
    final entry = model.byId(target.layer.internallayerId, placement: target.clip != null);
    if (entry == null || target.audioOnly(this)) {
      _app.postNotice(l10n.graphBoxRefused, error: true);
      return false;
    }
    if (entry.info.switches.locked) {
      reportCut(BridgeCutResult.locked);
      return false;
    }
    try {
      target.layer.insertNodeGraph(
        graph: graph,
        clip: target.clip,
        before: before,
        at: at == null ? null : (F64Array2.init()..[0] = at.dx..[1] = at.dy),
      );
    } on BridgeError catch (error) {
      _app.postNotice(l10n.graphBoxRefused, error: true, cause: error);
      return false;
    }
    _app.notifyDocumentChanged();
    model.refresh();
    return true;
  }

  void editClipGraph(LayerReference layer, UuidValue clip, CompositionReference graph) =>
      editAppliedGraph(layer.forGraph(clip), graph);

  void editAppliedGraph(LayerReference reference, CompositionReference graph) {
    final (:layer, :clip) = reference.graphTarget;
    if (clipGraph.value == null) {
      _graphReturnPane = activePanel == Panel.graph ? null : activePane.value;
      final inspector = panesIn(split)
          .where((pane) => pane.panel == Panel.effectControls)
          .firstOrNull;
      _graphReturnInspector = inspector == null
          ? null
          : groupOf(split, inspector)?.activePane.panel ?? inspector.panel;
    }
    if (clip == null) {
      setSelection([layer]);
    } else if (cutClip.value != (layer: layer, clip: clip)) {
      selectTimelineClip(layer, clip);
    }
    _focusClipGraph(layer, graph);
    if (!panelVisible(split, Panel.graph)) {
      _addedGraphTo = split;
    }
    revealPanel(Panel.graph);
  }

  void leaveClipGraph() {
    clipGraph.value = null;
    compGraphNode.value = null;
    if (identical(_addedGraphTo, split) && panelVisible(split, Panel.graph)) {
      setPanelVisible(split, Panel.graph, false);
      workspace.touch();
    }
    _addedGraphTo = null;
    final back = _graphReturnPane;
    final inspector = _graphReturnInspector;
    _graphReturnPane = null;
    _graphReturnInspector = null;
    if (back != null && panesIn(split).contains(back)) {
      activePane.value = back;
      frontPanel(back.panel);
      if (inspector != null) frontPanel(inspector);
      return;
    }
    if (inspector != null && panelVisible(split, inspector)) {
      frontPanel(inspector);
      return;
    }
    for (final panel in [Panel.effectControls, Panel.cutTimeline, Panel.timeline, Panel.audioTimeline]) {
      if (panelVisible(split, panel)) {
        frontPanel(panel);
        return;
      }
    }
  }

  void _focusClipGraph(LayerReference layer, CompositionReference graph) {
    compGraphNode.value = null;
    _nodeLayer = layer;
    _nodeOffset = model.byId(layer.internallayerId)?.info.span.startOffset;
    _hostRate = model.fpsExact;
    final settings = graph.getSettings();
    _nodeRate = (settings.fpsNum, settings.fpsDen);
    clipGraph.value = graph;
  }

  final focusedTimelineLayers = ValueNotifier<Set<UuidValue>>(const {});
  final _timelinePath = <({CompositionReference host, UuidValue clip, int frame, int uses})>[];
  bool get hasTimelineParent => _timelinePath.isNotEmpty;
  Iterable<CompositionReference> get timelineAncestors => _timelinePath.map((p) => p.host);
  int get nestedSourceUses => _timelinePath.lastOrNull?.uses ?? 0;

  void openProjectComposition(CompositionReference source) {
    _timelinePath.clear();
    setSelectedComp(source);
  }

  void _refreshTimelinePath(bool itemsChanged) {
    final source = selectedComp;
    if (source == null || _timelinePath.isEmpty) return;
    if (itemsChanged) {
      final kinds = _app.compositionKinds;
      if (!kinds.containsKey(source.internalid.toString()) ||
          _timelinePath.any((p) => !kinds.containsKey(p.host.internalid.toString()))) {
        _timelinePath.clear();
        notifyListeners();
        return;
      }
    }
    final last = _timelinePath.last;
    final int uses;
    try {
      uses = source.compositionUseCount();
    } on BridgeError {
      _timelinePath.clear();
      return;
    }
    if (last.uses == uses) return;
    _timelinePath.last = (host: last.host, clip: last.clip, frame: last.frame, uses: uses);
    notifyListeners();
  }

  void returnToTimeline(CompositionReference host) {
    final index = _timelinePath.indexWhere((p) => p.host == host);
    if (index < 0) return;
    final frame = _timelinePath[index].frame;
    _timelinePath.removeRange(index, _timelinePath.length);
    setSelectedComp(host, atFrame: frame, nested: true);
    _refreshTimelinePath(false);
  }

  void transferTimelineSelection({
    List<UuidValue> clips = const [],
    List<UuidValue> layers = const [],
    UuidValue? into,
    required bool linked,
  }) {
    final source = selectedComp;
    if (source == null) return;
    final parent = _timelinePath.lastOrNull;
    final host = into == null ? parent?.host : source;
    final occurrence = into ?? parent?.clip;
    if (host == null || occurrence == null || (clips.isEmpty && layers.isEmpty)) return;
    final BridgeCompositionEdit outcome;
    try {
      outcome = host.cutMoveAcrossComposition(occurrence: occurrence, clips: clips, layers: layers,
          into: into != null, linked: linked, frame: playheadFrame.value);
    } catch (_) {
      reportCut(BridgeCutResult.nothing);
      return;
    }
    final target = _compositionEditResult(outcome);
    if (target == null) return;
    if (into != null) {
      _timelinePath.add((host: host, clip: occurrence, frame: playheadFrame.value, uses: target.compositionUseCount()));
    } else {
      _timelinePath.removeLast();
    }
    _app.notifyDocumentChanged();
    setSelectedComp(target, atFrame: outcome.frame, nested: true);
    model.refresh();
    if (layers.isNotEmpty) {
      final moved = layers.toSet();
      setSelection([
        for (final entry in model.heldLayers)
          if (moved.contains(entry.layer.internallayerId)) entry.layer,
      ]);
      if (clips.isEmpty) return;
    }
    final selected = clips.toSet();
    final placed = [
      for (final entry in model.heldCutLayers)
        for (final c in entry.info.clips)
          if (selected.contains(c.id)) (entry.layer, c.id),
    ];
    if (placed.isEmpty) return;
    selectTimelineClips({for(final p in placed) p.$2.toString()}, primary: placed.first.$2.toString());
  }

  final _timelineFocusVisits = <CompositionReference, Set<UuidValue>>{};

  void focusTimelineLayers(Iterable<UuidValue> clips, {required LayerReference layer}) {
    final ids = clips.toSet();
    focusedTimelineLayers.value = {
      layer.internallayerId,
      for (final entry in model.heldCutLayers)
        if (entry.info.clips.any((clip) => ids.contains(clip.id))) entry.layer.internallayerId,
    };
  }

  ValueListenable<Set<String>> get timelineClipIds => _timelineSelection.ids;
  final _timelineVisits = <CompositionReference,
      ({Set<String> ids, ClipSelection? primary, ClipSelectionScope? scope})>{};

  void openTimelineSource(CompositionReference host, LayerReference layer,
      UuidValue clip, CompositionReference source) {
    final frame = host.cutNestedFrame(layer: layer.internallayerId,
        clip: clip, frame: playheadFrame.value);
    selectTimelineClip(layer, clip);
    _timelinePath.add((host: host, clip: clip, frame: playheadFrame.value, uses: source.compositionUseCount()));
    setSelectedComp(source, atFrame: frame, nested: true);
  }

  void clearTimelineClips() {
    if (timelineClipIds.value.isNotEmpty) _app.sendHeldTyping();
    clipGraph.value = null;
    cutOverlap.value = null;
    _timelineSelection.replace(const [], null);
  }

  void selectTimelineClips(Set<String> ids, {String? primary,
      bool selectLayer = true, ClipSelectionScope? scope}) {
    final previous = timelineClipIds.value;
    if (previous.isNotEmpty &&
        (cutClip.value?.clip.toString() != primary || !setEquals(previous, ids))) {
      _app.sendHeldTyping();
    }
    final origin = scope ?? (_timelineSelection.ids.value.contains(primary)
        ? _timelineSelection.scope
        : null) ?? ClipSelectionScope.allTracks;
    final placements = [
      for (final id in ids)
        if (model.placement(id) case final p?) p,
    ];
    final focus = placements.where((p) => p.clip.id.toString() == primary).firstOrNull ??
        placements.singleOrNull;
    final selected = focus == null ? null : (layer: focus.entry.layer, clip: focus.clip.id);
    if (selectLayer && selected != null && selectedLayer.value != selected.layer) {
      _selectLayers([selected.layer]);
    }
    if (cutClip.value != selected) {
      clipGraph.value = null;
      cutOverlap.value = null;
    }
    _timelineSelection.replace(placements, selected, scope: origin);
  }

  void selectPlacedLayers(List<LayerReference> layers) {
    if (layers.isEmpty) return;
    setSelection(layers);
    final placed = [
      for (final layer in layers)
        if (model.byId(layer.internallayerId, placement: true) case final entry?)
          if (entry.info.clips.singleOrNull case final clip?) (entry: entry, clip: clip),
    ];
    if (placed.length != layers.length) return;
    if (placed.length == 1) {
      selectTimelineClip(placed.first.entry.layer, placed.first.clip.id);
      return;
    }
    final first = placed.first;
    final link = first.clip.link;
    final together = link != null && placed.every((p) => p.clip.link == link);
    _timelineSelection.replace(placed,
        together ? (layer: first.entry.layer, clip: first.clip.id) : null,
        scope: ClipSelectionScope.allTracks);
  }

  void selectTimelineClip(LayerReference layer, UuidValue clip) {
    final id = clip.toString();
    if (model.placement(id)?.entry.layer != layer) return;
    final existing = timelineClipIds.value;
    selectTimelineClips(existing.contains(id) ? existing : {id}, primary: id);
  }

  GradeTarget get grade => _grade ??= GradeTarget(
      layer: selectedLayer,
      clip: cutClip,
      comp: () => _selectedComp?.internalid,
      project: () => _app.project)
    ..linkPlayhead(
        playhead: playheadFrame,
        shots: () => compShots(this),
        grading: () => const [
              Panel.grade,
              Panel.gradeNodes,
              Panel.shots,
              Panel.gallery,
            ].any((p) => panelVisible(split, p)),
        pick: (s) => pickShots(this, s));
  GradeTarget? _grade;

  /// The picked Cut clip, else the selected layer.
  ValueListenable<GradeShot?> get gradeShot => grade.shot;

  ValueListenable<UuidValue?> get gradeNode => grade.node;

  /// Every picture clip picked in the Cut timeline, the pressed one first.
  ValueListenable<List<ClipSelection>> get cutClips => _timelineSelection.pictures;

  /// The overlap Effect controls is showing the rows of, by its incoming clip.
  /// Null for any other subject.
  final ValueNotifier<({LayerReference layer, UuidValue clip, bool? edge})?> cutOverlap =
      ValueNotifier(null);

  final ValueNotifier<({UuidValue comp, int start, int end})?>
      cutTimeSelection = ValueNotifier(null);

  bool get isCutEditing =>
      workspace.activePreset == WorkspacePreset.cut ||
      workspace.activePreset == WorkspacePreset.audio ||
      activePanel == Panel.cutTimeline ||
      activePanel == Panel.audioTimeline;

  (UuidValue?, int) _trimmed = (null, 0);

  void _carryTimeSelection() {
    final was = _trimmed;
    final now = _trimmed = (selectedComp?.internalid, model.trimmed);
    final held = cutTimeSelection.value;
    if (was.$1 != now.$1 || was.$2 == now.$2 || held?.comp != now.$1) return;
    final by = was.$2 - now.$2;
    final kept = cutTo((held!.start + by, held.end + by), model.durationFrames);
    cutTimeSelection.value = kept == null
        ? null
        : (comp: held.comp, start: kept.$1, end: kept.$2);
  }

  ({UuidValue comp, int start, int end})? get activeCutTimeSelection {
    final selection = cutTimeSelection.value;
    if (selection?.comp != selectedComp?.internalid) {
      return null;
    }
    if (selection == null) return null;
    final end = selection.end.clamp(0, model.durationFrames);
    return end <= selection.start ? null : (
      comp: selection.comp,
      start: selection.start,
      end: end,
    );
  }

  late final MulticamState multicam = MulticamState(
    project: () => _app.project,
    comp: () => _selectedComp,
    playhead: () => playheadFrame.value,
    destinationEnd: (comp) {
      final region = activeCutTimeSelection;
      if (region != null || isCutEditing) return region?.end;
      try {
        final work = comp.getWorkArea();
        return work == null ? null : comp.frameAtTime(time: work.outPoint);
      } catch (_) {
        return null;
      }
    },
    linked: () => cutLinked.value,
    notice: (message, {error = false}) =>
        _app.postNotice(message, error: error),
    edited: _app.notifyDocumentChanged,
    refused: reportCut,
  );

  CompositionReference? multicamOf(ViewerSurface view) {
    final project = _app.project;
    final id = view.itemId;
    if (project == null || id == null || !view.angles) return null;
    return CompositionReference(
      internalproject: project.internalid,
      internalid: UuidValue.withFormatValidation(id),
    );
  }

  void showAngles(CompositionReference multicam) {
    showSourceView();
    final view = sourceView;
    if (view == null) return;
    _standOnAngles(view, multicam.internalid);
    views.front(view.id);
    notifyListeners();
    rememberSession();
  }

  void _standOnAngles(ViewerSurface view, UuidValue comp) {
    _sourceRequest++;
    view.angles = true;
    view.itemId = comp.toString();
    view.compId = null;
    view.sourceFrame = 0;
    view.sourceIn = null;
    view.sourceOut = null;
    view.anglePicture = null;
    view.angleSound = null;
    _askForView(view, force: true);
    views.touch();
  }

  /// The multicam clip under the playhead whose comp [view] shows, which the
  /// angle viewer then follows, or null while it stands on its own time.
  BridgeMulticamAt? anglesFollowing(ViewerSurface view) {
    final at = multicam.under.value;
    if (at == null || !view.angles || at.multicam.comp.toString() != view.itemId) {
      return null;
    }
    return at;
  }

  /// The playhead or the document moved: which multicam clip is under the
  /// playhead decides what the source side shows. An empty source side takes
  /// the clip's angles; footage someone loaded stays. While playing the
  /// engine draws the grid beside every frame itself, and only the marks and
  /// timecodes over it follow.
  void _followMulticam() {
    final source = sourceView;
    if (source == null) return;
    if (playing.value) {
      if (source.angles) multicam.follow();
      return;
    }
    multicam.follow();
    final at = multicam.under.value;
    if (at == null) return;
    final shown = source.sourceKey;
    if (shown == null || (source.angles && shown != at.multicam.comp.toString())) {
      _standOnAngles(source, at.multicam.comp);
    }
  }

  /// An angle viewer's picture: page of the comp's angles, drawn by the
  /// engine as one grid at the size the stage measured, at the frame of the
  /// clip it follows or its own. Nothing is asked for twice, as for footage.
  void _askForAngles(ViewerSurface view, {bool force = false}) {
    final comp = multicamOf(view);
    if (comp == null) return;
    final (width, height) = view.canvas;
    if (width <= 0 || height <= 0) return;
    final frame = anglesFollowing(view)?.frame ?? view.sourceFrame;
    final page = multicam.page.value;
    final scale = _playScaleFor(view);
    final stamp = 'angles/${view.itemId}/$frame/$page/$scale/$width/$height/'
        '${model.heldRevision}';
    if (!force && _askedFor[view.engineId] == stamp) return;
    _askedFor[view.engineId] = stamp;
    try {
      comp.renderAngles(
        frame: frame,
        page: page,
        scale: scale,
        width: width,
        height: height,
        view: view.engineId,
      );
    } catch (_) {
      _askedFor.remove(view.engineId);
    }
  }

  /// The angle viewer's picture area in screen pixels, as its stage measured
  /// it. A new size is a new picture to ask for.
  void reportAnglesCanvas(ViewerSurface view, int width, int height) {
    if (view.canvas == (width, height)) return;
    view.canvas = (width, height);
    _askForView(view);
  }

  /// Ask for an angle viewer's picture again: the page turned, or playback
  /// stopped and the engine's own grid stops coming.
  void askAngles(ViewerSurface view, {bool force = false}) {
    if (view.angles) _askForView(view, force: force);
  }

  int? _anglesFrames(ViewerSurface view) {
    try {
      final frames = multicamOf(view)?.multicam()?.frames;
      return frames == null ? null : (frames < 1 ? 1 : frames);
    } catch (_) {
      return null;
    }
  }

  void _placeAngles(ViewerSurface view, {required bool insert}) {
    final comp = _selectedComp;
    final mc = multicamOf(view);
    if (comp == null || mc == null) return;
    final BridgeMulticam? info;
    try {
      info = mc.multicam();
    } catch (_) {
      return;
    }
    if (info == null || info.rateNum <= 0) return;
    final frames = info.frames < 1 ? 1 : info.frames;
    final first = (view.sourceIn ?? 0).clamp(0, frames - 1);
    final last = (view.sourceOut ?? frames - 1).clamp(first, frames - 1);
    BridgeRational seconds(int frame) =>
        BridgeRational(num: frame * info!.rateDen, den: info.rateNum);
    final at = playheadFrame.value;
    final done = _sourceEdit(() => comp.cutPlaceMulticam(
          target: _sourceTarget(),
          comp: mc,
          sourceIn: seconds(first),
          sourceOut: seconds(last + 1),
          atFrame: at,
          insert: insert,
          picture: view.anglePicture,
          sound: view.angleSound,
        ));
    if (!done) return;
    final placed =
        ((last + 1 - first) * info.rateDen / info.rateNum * model.fps).round();
    seekAfterEdit(at + placed);
  }

  /// Each item's markers as its source view last read them, by item id,
  /// dropped when the document changes.
  final Map<String, List<BridgeFootageMarker>> _sourceMarkers = {};

  /// The markers on a footage view's item, in the item's own frames.
  List<({UuidValue id, int frame})> sourceMarkers(
      ViewerSurface view, BridgeMediaInfo facts) {
    final footage = footageOf(view);
    if (footage == null || facts.fpsNum <= 0) return const [];
    final markers = _sourceMarkers[view.itemId!] ??= () {
      try {
        return footage.markers();
      } catch (_) {
        return const <BridgeFootageMarker>[];
      }
    }();
    return [
      for (final m in markers)
        if (m.time.den > 0)
          (
            id: m.id,
            frame: (m.time.num * facts.fpsNum) ~/ (m.time.den * facts.fpsDen),
          ),
    ];
  }

  void addSourceMarker(ViewerSurface view) {
    final footage = footageOf(view);
    final facts = footage == null ? null : sourceFacts(footage);
    if (footage == null || facts == null || facts.fpsNum <= 0) return;
    _footageEdit(() => footage.addMarker(
        at: BridgeRational(
            num: view.sourceFrame * facts.fpsDen, den: facts.fpsNum)));
  }

  void removeSourceMarker(ViewerSurface view, UuidValue id) {
    final footage = footageOf(view);
    if (footage != null) _footageEdit(() => footage.removeMarker(id: id));
  }

  void clearSourceMarkers(ViewerSurface view) {
    final footage = footageOf(view);
    if (footage != null) _footageEdit(footage.clearMarkers);
  }

  void _footageEdit(void Function() edit) {
    try {
      edit();
    } catch (_) {
      return;
    }
    _app.notifyDocumentChanged();
  }

  /// Bumped when a preset file has been written, so the Effects & presets
  /// panel reads its folder again.
  final ValueNotifier<int> presetsChanged = ValueNotifier(0);

  final Set<String> sequenceOpen = {};
  final keyedClips = <String>{};
  final cutWindows = <UuidValue, (double, double)>{};

  /// Height of each Sequence layer's speed envelope. Absent or zero is hidden.
  final Map<String, double> sequenceGraph = {};

  /// How tall each row of the Cut timeline stands where it has been dragged
  /// off the usual height, by composition id and then row id. Kept in the
  /// session beside [viewerLooks], so a project reopens with its rows as
  /// they were left.
  final Map<String, Map<String, double>> cutTrackHeights = {};

  /// Settings ▸ Timeline ▸ Editing ▸ *Several audio streams arrive as*, as
  /// the engine's calls take it. Every door footage comes into a composition
  /// by forwards this, so they cannot disagree about what a recording with
  /// several audio streams becomes.
  BridgeStreamsArrival get streamsArrival =>
      switch (workspace.interface.streamsArrival) {
        StreamsArrival.first => BridgeStreamsArrival.first,
        StreamsArrival.mixed => BridgeStreamsArrival.mixed,
        StreamsArrival.split => BridgeStreamsArrival.split,
      };

  /// The Viewer's source side: the first footage view on screen, or null.
  ViewerSurface? get sourceView {
    for (final view in views.views) {
      if (view.mode == ViewMode.footage) return view;
    }
    return null;
  }

  void reportCut(BridgeCutResult result) {
    final why = switch (result) {
      BridgeCutResult.done => null,
      BridgeCutResult.overlap => l10n.cutRefusedOverlap,
      BridgeCutResult.beforeStart => l10n.cutRefusedBeforeStart,
      BridgeCutResult.locked => l10n.cutRefusedLocked,
      BridgeCutResult.limit => l10n.cutRefusedLimit,
      BridgeCutResult.uncuttable => l10n.cutRefusedUncuttable,
      BridgeCutResult.nothing => l10n.cutRefusedNothing,
      BridgeCutResult.wrongLayer => l10n.cutRefusedWrongLayer,
      BridgeCutResult.missingStreams => l10n.cutRefusedStreams,
      BridgeCutResult.stale => l10n.cutRefusedStale,
      BridgeCutResult.nestingLoop => l10n.cutRefusedNestingLoop,
    };
    if (why != null) _app.postNotice(why);
  }

  bool _placingLibrarySource = false;

  Future<void> _withSourceItem(ViewerSurface view, ValueChanged<FootageReference> edit) async {
    final preview = view.library;
    if (preview == null) {
      final item = footageOf(view);
      if (item != null) edit(item);
      return;
    }
    if (_placingLibrarySource || preview.package) return;
    final destination = selectedComp;
    final project = _app.project;
    _placingLibrarySource = true;
    try {
      final files = await importLibraryFiles(_app, [preview.path]);
      if (project != _app.project || destination != selectedComp || view.library != preview) return;
      if (files.isEmpty) {
        _app.postNotice(l10n.assetsUnavailable, error: true);
        return;
      }
      edit(files.first);
    } catch (error) {
      if (project == _app.project) _app.postNotice(l10n.assetsProblem, error: true, cause: error);
    } finally {
      _placingLibrarySource = false;
    }
  }

  /// Put a footage view's marked stretch into the fronted composition at the
  /// playhead: the source side's Insert and Overwrite. Unmarked ends read as
  /// the item's own.
  void placeSource(ViewerSurface view, {required bool insert}) {
    if (view.angles) {
      _placeAngles(view, insert: insert);
      return;
    }
    final comp = _selectedComp;
    final facts = factsOfSource(view);
    if (comp == null || facts == null || view.previewingPackage) return;
    final source = sourcePlacement(view, facts);
    final at = playheadFrame.value;
    final target = _sourceTarget(audio: source.streams == BridgeSourceStreams.audio);
    final seconds = facts.isStill ? 5.0 : markedSeconds(source.trim, facts);
    final placed = max(1, (seconds * model.fps).round());
    _withSourceItem(view, (footage) {
      final done = commitClipEdit(BridgeSelectionEdit.place(
        footage: [footage],
        target: target,
        atFrame: at,
        across: false,
        soundOnly: false,
        insert: insert,
        sourceDrags: [source],
        linked: cutLinked.value,
        arrival: streamsArrival,
      ), revision: comp.documentRevision());
      if (done) seekAfterEdit(at + placed);
    });
  }

  /// A placing edit made by another panel, the Transcript panel's words going
  /// into the composition: the same target layer and switches the source
  /// side's Insert and Overwrite use, so the two doors cannot disagree.
  /// [edit] is handed the target layer and the Linked and streams settings. Answers whether it
  /// went through.
  bool placeLikeSource(
    BridgeCutResult Function(LayerReference? target, bool linked, BridgeStreamsArrival arrival)
        edit, {
    String? name,
  }) =>
      _sourceEdit(
          name: name,
          () => edit(_sourceTarget(), cutLinked.value, streamsArrival));

  /// The source side's Replace: the source from its In over the clip picked
  /// in the Cut timeline, which keeps its place and its length.
  void replaceSource(ViewerSurface view) {
    final comp = _selectedComp;
    final picked = cutClip.value;
    final marked = _marked(view);
    if (comp == null || picked == null || marked == null) return;
    _withSourceItem(view, (footage) {
      commitClipEdit(BridgeSelectionEdit.replace(
        clip: picked.clip,
        footage: footage.internalid,
        sourceIn: marked.from,
        linked: carryTiming([picked.clip]),
      ));
    });
  }

  /// Fit the marked source into the active Cut selection or the compositing
  /// work area. The destination itself is never changed by the edit.
  void fitSource(ViewerSurface view) {
    final comp = _selectedComp;
    final marked = _marked(view);
    if (comp == null || marked == null) return;
    final range = activeCutTimeSelection;
    if (isCutEditing && range == null) return;
    final destination = range == null
        ? null
        : BridgeSpan(
            inPoint: comp.timeOfFrame(frame: range.start),
            outPoint: comp.timeOfFrame(frame: range.end),
            startOffset: comp.timeOfFrame(frame: 0),
          );
    final span = destination ?? comp.getWorkArea();
    if (span == null) return;
    final target = _sourceTarget();
    _withSourceItem(view, (footage) {
      final done = _sourceEdit(name: 'Fit to fill', () => comp.cutFitToFill(
            target: target,
            footage: footage,
            sourceIn: marked.from,
            sourceOut: marked.to,
            linked: cutLinked.value,
            arrival: streamsArrival,
            destination: destination,
          ));
      if (done) {
        final last = model.durationFrames - 1;
        seekAfterEdit(comp.frameAtTime(time: span.outPoint).clamp(0, last < 0 ? 0 : last));
      }
    });
  }

  /// A footage view's marked stretch as source times, unmarked ends reading
  /// as the item's own, and how many seconds it runs.
  ({BridgeRational from, BridgeRational to, double seconds})? _marked(ViewerSurface view) {
    if (view.previewingPackage) return null;
    final facts = factsOfSource(view);
    if (facts == null) return null;
    if (facts.fpsNum <= 0) {
      if (facts.sampleRate <= 0 || facts.duration.num <= 0) return null;
      return (
        from: const BridgeRational(num: 0, den: 1),
        to: facts.duration,
        seconds: facts.duration.num / facts.duration.den,
      );
    }
    final frames = framesOf(facts);
    final first = (view.sourceIn ?? 0).clamp(0, frames - 1);
    final last = (view.sourceOut ?? frames - 1).clamp(first, frames - 1);
    final trim = sourceTrim(facts, first, last + 1);
    return (from: trim.trimIn!, to: trim.trimOut!, seconds: markedSeconds(trim, facts));
  }

  LayerReference? _sourceTarget({bool audio = false}) {
    final kind = audio ? BridgeLayerKind.audio : BridgeLayerKind.sequence;
    final selected = selectedLayer.value?.internallayerId;
    LayerReference? target;
    for (final entry in model.layers) {
      if (entry.info.kind != kind) continue;
      if (entry.layer.internallayerId == selected) return entry.layer;
      if (!audio || target == null) target = entry.layer;
    }
    return target;
  }

  bool _sourceEdit(BridgeCutResult Function() edit, {String? name}) {
    final BridgeCutResult result;
    final project = name == null ? null : _app.project;
    project?.beginUndoGroup();
    if (name != null) project?.nameUndoGroup(name: name);
    try {
      result = edit();
    } catch (_) {
      return false;
    } finally {
      project?.endUndoGroup();
    }
    reportCut(result);
    if (result != BridgeCutResult.done) return false;
    _app.notifyDocumentChanged();
    return true;
  }

  /// Open the composition a Precomp layer draws, landing on the frame that
  /// layer is showing.
  ///
  /// The mapping is the engine's (`LayerReference.nestedEntryFrame`): it runs
  /// the playhead through the layer's start offset and Retime map, so a
  /// half-speed precomp opens on the frame that is on screen. Standing off the
  /// layer's span there is no such frame, and it opens at the nested comp's
  /// start or end accordingly.
  ///
  /// Only for a layer in the **fronted** comp: the Hierarchy panel can show a
  /// layer several comps down, whose ruler the playhead is not on at all, and
  /// mapping through it would answer for the wrong clock. Those open where
  /// they were last left, like any other way in.
  void openNestedComp(LayerReference layer, CompositionReference comp) {
    int? at;
    final host = _selectedComp;
    if (host != null && layer.internalcompId == host.internalid) {
      final occurrence = model.heldCutLayers
          .where((entry) => entry.layer == layer)
          .expand((entry) => entry.info.clips)
          .where((clip) => clip.sourceIsComp && clip.source == comp.internalid)
          .singleOrNull;
      if (occurrence != null) {
        openTimelineSource(host, layer, occurrence.id, comp);
        return;
      }
      try {
        at = layer.nestedEntryFrame(outerFrame: playheadFrame.value);
      } catch (_) {
      }
    }
    setSelectedComp(comp, atFrame: at);
  }

  /// Exposure and tone map per composition id. Not in the document: a way of
  /// looking is not an edit, so this rides in the session blob (see
  /// [session]) and never in an op.
  final Map<String, ViewerLook> viewerLooks = {};

  /// How the fronted comp is being looked at, neutral until something says
  /// otherwise.
  ///
  /// The one place the stored look becomes the look in use, which is why the
  /// tone map setting is honoured here and nowhere else: the Viewer bar, the
  /// engine push and the button all read this, so they cannot disagree. With
  /// the setting off the tone map is false whatever the comp stored — a
  /// session saved while it was engaged would otherwise be stranded with no
  /// button to turn it off. Only the reading is gated, not the store, so
  /// turning the setting back on finds the comp as it was — until the exposure
  /// is moved while the button is away, which writes the pair back as seen.
  ViewerLook get viewerLook => _lookOf(_selectedComp?.internalid.toString());

  ViewerLook _lookOf(String? comp) {
    final stored = viewerLooks[comp] ?? neutralLook;
    if (workspace.interface.showToneMap) return stored;
    return (stops: stored.stops, toneMap: false);
  }

  /// The whole look the engine was last told for each view — exposure, tone map, the
  /// transparency grid and the colour view — or nothing when a freshly adopted
  /// worker has been told nothing yet. One record for the four, because they
  /// travel as one message ([pushViewerLook]) and a push can be skipped only
  /// when *all* of it is already in force.
  final Map<
      int,
      ({
        double stops,
        bool toneMap,
        bool grid,
        String roi,
        String view
      })> _pushedLooks = {};

  /// The project's OCIO config as the interface reads it: its path, whether it
  /// is in force, why not when it is not, and every name it puts in a picker
  /// (docs/impl/ocio.md §6.1).
  ///
  /// **Held, never asked for in a build.** `colourSummary()` reads the config
  /// file to see whether it has changed on disk, so a widget that asked for it
  /// while rebuilding would stat a file per frame. It is fetched when the
  /// document changes — which is when it can differ — and every surface reads
  /// this field (the bridge-call budget test is the gate).
  BridgeColourSummary colourSummary = noColourConfig;

  /// The `[display, view]` the Viewer is showing through, or null for the
  /// built-in transform. Session state rather than the document's: choosing
  /// how to look at a picture is not an edit, and it must never reach an
  /// export (docs/impl/ocio.md §6.1).
  List<String>? _colourView;
  List<String>? get colourView => _colourView;

  /// Show the picture through one of the config's views, or through the
  /// built-in transform (null). The push and the re-render are
  /// [pushViewerLook]'s — the view is part of the one look message.
  void setColourView(List<String>? view) {
    if (_colourView?.join('\x00') == view?.join('\x00')) return;
    _colourView = view == null ? null : List.of(view);
    notifyListeners();
    pushViewerLook();
  }

  /// Ask the engine what the project's colour config is now.
  ///
  /// Hung off the app state's own notifications, so it happens once per
  /// document change and nowhere else. A view naming a display the new config
  /// has not got is dropped rather than pushed at a renderer that would refuse
  /// it: the names in a picker belong to the config that is loaded.
  void refreshColourSummary() {
    BridgeColourSummary next;
    try {
      next = _app.project?.colourSummary() ?? noColourConfig;
    } catch (_) {
      next = noColourConfig;
    }
    if (_colourKey(next) == _colourKey(colourSummary)) return;
    colourSummary = next;
    if (!_viewIsOffered(next)) _colourView = null;
    notifyListeners();
    pushViewerLook();
  }

  bool _viewIsOffered(BridgeColourSummary summary) {
    final view = _colourView;
    if (view == null) return true;
    if (!summary.loaded || view.length != 2) return false;
    for (final display in summary.displays) {
      if (display.name == view.first) return display.views.contains(view.last);
    }
    return false;
  }

  /// The Viewer's **region of interest** per comp: the sub-rectangle
  /// the engine composites, as comp fractions `[u0, v0, u1, v1]`. Rides the
  /// session beside [previewResolutions] rather than the document, for the
  /// same reason — choosing where to look is not an edit, and must never reach
  /// an export.
  final Map<String, List<double>> regionsOfInterest = {};

  /// Whether the next drag on the picture sweeps out a region of interest.
  /// View state rather than panel state only because two widgets need
  /// it — the bar that arms it and the layer that takes the drag — and
  /// threading a transient flag between them through the stage is more
  /// machinery than the flag is worth. Never saved: arming is a thing you are
  /// in the middle of.
  bool _armingRegion = false;
  bool get armingRegion => _armingRegion;
  set armingRegion(bool on) {
    if (_armingRegion == on) return;
    _armingRegion = on;
    notifyListeners();
  }

  List<double>? get regionOfInterest {
    final id = _selectedComp?.internalid.toString();
    return id == null ? null : regionsOfInterest[id];
  }

  /// Set (or with null, clear) the fronted comp's region and re-render. A
  /// region that is not four numbers, is inside-out, or covers everything is
  /// no region — the engine says the same, and agreeing here keeps the button's
  /// lit state honest.
  void setRegionOfInterest(List<double>? region) {
    final id = _selectedComp?.internalid.toString();
    if (id == null) return;
    final ok = region != null &&
        region.length == 4 &&
        region.every((v) => v.isFinite) &&
        region[2] - region[0] > 0.001 &&
        region[3] - region[1] > 0.001 &&
        (region[0] > 0 || region[1] > 0 || region[2] < 1 || region[3] < 1);
    if (ok) {
      regionsOfInterest[id] = [
        region[0].clamp(0.0, 1.0),
        region[1].clamp(0.0, 1.0),
        region[2].clamp(0.0, 1.0),
        region[3].clamp(0.0, 1.0),
      ];
    } else {
      regionsOfInterest.remove(id);
    }
    _armingRegion = false;
    notifyListeners();
    rememberSession();
    pushViewerLook();
  }

  /// The Viewer's **overlays** per comp (docs/07 §2.2 items 5–6): the
  /// proportional grid and the title/action safe rectangles, drawn over the
  /// picture by the display and by nothing else.
  ///
  /// Keyed by comp exactly as [regionsOfInterest] is, and for the same reason —
  /// which marks you want over a shot belong to that shot. Nothing here crosses
  /// the bridge: the engine's picture is untouched, so unlike the region there
  /// is no push and no re-render, only a repaint.
  ///
  /// **They ride the per-project session**: a comp opened tomorrow comes back
  /// with the scaffolding it was left with, and none of it is in the document,
  /// so no tick makes a project dirty and Ctrl+Z never undoes one.
  final Map<String, ViewerOverlays> viewerOverlaysByComp = {};

  final Set<String> projectStars = {};
  final Map<String, int> projectPosters = {};
  final List<String> recentProjectItems = [];
  String projectFolder = '';
  List<String> projectPins = const [];

  /// Goes up each time a project's saved session is taken on.
  int projectSession = 0;

  ViewerOverlays get viewerOverlays =>
      viewerOverlaysByComp[_selectedComp?.internalid.toString()] ??
      noViewerOverlays;

  /// Turn one overlay on or off, leaving the others as they are. Named
  /// arguments rather than a whole record, for [setViewerStops]'s reason: a
  /// caller that rebuilt the set from what it was *drawn* with would carry a
  /// stale reading for the other switches into the write.
  void setViewerOverlays(
      {bool? grid, bool? safeAreas, bool? rulers, bool? guides, bool? reach}) {
    final id = _selectedComp?.internalid.toString();
    if (id == null) return;
    final now = viewerOverlays;
    final next = (
      grid: grid ?? now.grid,
      safeAreas: safeAreas ?? now.safeAreas,
      rulers: rulers ?? now.rulers,
      guides: guides ?? now.guides,
      reach: reach ?? now.reach,
    );
    if (next != noViewerOverlays) {
      viewerOverlaysByComp[id] = next;
    } else {
      viewerOverlaysByComp.remove(id);
    }
    notifyListeners();
    rememberSession();
  }

  /// The **guides** of each comp (docs/07 §2.2 item 6), in comp pixels:
  /// the lines dragged out of the Viewer's rulers, which layers snap to while
  /// the magnet is on. Beside the overlays in the session, and for the same
  /// reason — a guide is a mark over the picture, not an edit to the work.
  final Map<String, List<ViewerGuide>> guidesByComp = {};

  /// The fronted comp's guides, oldest first.
  List<ViewerGuide> get guides =>
      guidesByComp[_selectedComp?.internalid.toString()] ?? const [];

  /// Replace the fronted comp's guides — what dragging one out of a ruler,
  /// moving one and clearing the lot all go through, so the session is written
  /// in exactly one place.
  List<ViewerGuide> get visibleGuides => viewerOverlays.guides ? guides : const [];

  void setGuides(List<ViewerGuide> lines) {
    final id = _selectedComp?.internalid.toString();
    if (id == null) return;
    if (lines.isEmpty) {
      guidesByComp.remove(id);
    } else {
      guidesByComp[id] = List.unmodifiable(lines);
      if (!viewerOverlays.guides) return setViewerOverlays(guides: true);
    }
    notifyListeners();
    rememberSession();
  }

  /// Whether the Viewer draws its **layer controls**: the
  /// wireframe round every layer, the transform handles and the hover
  /// highlight, on and off as one.
  ///
  /// Here rather than in the Viewer panel because two things reach it — the
  /// bar's own view menu and View ▸ Show wireframe — and a switch
  /// with one route is a switch that disappears the day something intercepts
  /// that route. Display only: no engine copy, no cache entry, and nothing an
  /// export can see.
  ///
  /// The full wireframe *display mode* the specification also names (docs/07
  /// §2.2 item 5, outlines only and no raster) is a separate thing and is
  /// still owed; until it lands these two rows are the one switch.
  bool viewerLayerControls = true;

  void setViewerLayerControls(bool on) {
    if (viewerLayerControls == on) return;
    viewerLayerControls = on;
    notifyListeners();
  }

  /// Whether the Viewer's transparency grid is up. While it is, the
  /// engine leaves the comp's background colour out of the composite, so
  /// pixels nothing covers arrive transparent and the grid shows through.
  ///
  /// Held here rather than in the Viewer panel because the engine has to be
  /// told: it rides [pushViewerLook]'s one look message, and project adoption
  /// clears [_pushedLooks] so a worker just born — which starts opaque — is
  /// told afresh on the first front.
  bool viewerGrid = true;

  /// Flip the transparency grid. The push and the re-render are
  /// [pushViewerLook]'s: the grid is part of the one look message, and the
  /// change of record is what makes it ask for the frame again.
  void setViewerGrid(bool on) {
    if (viewerGrid == on) return;
    viewerGrid = on;
    notifyListeners();
    pushViewerLook();
  }

  /// Set the exposure, leaving the tone map as it is; and the mirror of it.
  ///
  /// Two setters rather than one taking a whole [ViewerLook], because each
  /// control must change only its own half. A control that rebuilt the pair
  /// from the value it was *drawn* with would carry a stale reading for the
  /// other half into the write — two changes between two rebuilds, and the
  /// second undoes the first.
  void setViewerStops(double stops, {bool live = false}) =>
      setViewerLook((stops: stops, toneMap: viewerLook.toneMap), live: live);

  void toggleViewerToneMap() =>
      setViewerLook((stops: viewerLook.stops, toneMap: !viewerLook.toneMap));

  /// Set how the fronted comp is looked at, tell the engine, and write it down.
  /// A [live] change, a scrub still in hand, only tells the engine, and the
  /// last one is written down when the scrub lets go.
  void setViewerLook(ViewerLook look, {bool live = false}) {
    final id = _selectedComp?.internalid.toString();
    if (id == null) return;
    if (look == neutralLook) {
      viewerLooks.remove(id);
    } else {
      viewerLooks[id] = look;
    }
    pushViewerLook();
    if (live) return;
    rememberSession();
    notifyListeners();
  }

  /// Tell the engine what the Viewer is looking through — exposure, tone map
  /// and the transparency grid, one message carrying the whole look — and ask
  /// for the frame again, because a setting changes what the *next* frame is
  /// made of.
  ///
  /// A look the renderer already holds ([_pushedLooks]) is nothing to say and
  /// nothing to re-render, so it is skipped — which is every fronting where
  /// nothing changed, and what keeps an exposure drag to one message per
  /// actual movement. The record clears on project adoption, because a new
  /// worker is born neutral-and-opaque and must be told afresh.
  void pushViewerLook() {
    final comp = selectedComp;
    if (comp == null) return;
    final id = comp.internalid.toString();
    var told = false;
    for (final view in {
      activeViewId,
      for (final other in views.views)
        if (other.mode == ViewMode.composition && other.compId == id)
          other.engineId,
    }) {
      if (!_tellLook(view, comp)) continue;
      _askedFor.remove(view);
      told = true;
    }
    if (told) requestFrame();
  }

  bool _tellLook(int view, CompositionReference comp) {
    final id = comp.internalid.toString();
    final look = _lookOf(id);
    final roi = regionsOfInterest[id];
    final target = (
      stops: look.stops,
      toneMap: look.toneMap,
      grid: viewerGrid,
      // Compared as text: a record holding a list compares by identity, so two
      // equal regions would look different and re-push on every fronting.
      roi: roi?.join(',') ?? '',
      // And the colour view for the same reason. **It rides every call**: the
      // engine is told the look *whole*, so a message that left the view out
      // would not leave it alone — it would say "no view" and the picture
      // would quietly fall back to the built-in transform.
      view: _colourView?.join('\x00') ?? '',
    );
    if (_pushedLooks[view] == target) return false;
    try {
      comp.setViewerLook(
        stops: target.stops,
        toneMap: target.toneMap,
        transparentBackground: target.grid,
        region: roi == null ? null : Float32List.fromList(roi),
        colourView: _colourView,
        view: view,
      );
    } catch (_) {
      // No worker yet, or a comp that has gone. The next change asks again —
      // and _pushedLooks stays as it was, so the ask is not skipped.
      return false;
    }
    _pushedLooks[view] = target;
    return true;
  }

  ViewerSurface? _surfaceOf(int? viewId) {
    for (final view in views.views) {
      if (view.engineId == viewId) return view;
    }
    return null;
  }

  BridgeCameraPose? _poseIn(ViewerSurface view, String? comp) {
    final looking = view.cameraViews[comp];
    if (comp == null || looking == null) return null;
    return view.cameraPoses['$comp/${looking.name}'];
  }

  ViewerView viewOf(int viewId) {
    final view = _surfaceOf(viewId);
    if (view == null) return ViewerView.activeCamera;
    return view.cameraViews[compFor(view)?.internalid.toString()] ??
        ViewerView.activeCamera;
  }

  /// The pose Viewer view [viewId] renders through, or null for its comp's
  /// own camera. The one place the overlays read it from. A map read, so it
  /// may be asked on every rebuild.
  BridgeCameraPose? viewPoseOf(int viewId) {
    final view = _surfaceOf(viewId);
    if (view == null) return null;
    return _poseIn(view, compFor(view)?.internalid.toString());
  }

  /// The pose [look] holds in Viewer view [viewId] for its comp, whether or
  /// not it is the one in front, or null when it has none yet.
  BridgeCameraPose? heldViewPose(ViewerView look, {required int viewId}) {
    final view = _surfaceOf(viewId);
    final comp = view == null ? null : compFor(view);
    if (view == null || comp == null) return null;
    return view.cameraPoses['${comp.internalid}/${look.name}'];
  }

  /// The 3D view shortcut [slot] of the active view: 0 to 2 for F10 to F12.
  ViewerView viewSlotOf(int slot) =>
      views.active?.viewSlots[slot] ?? defaultViewSlots[slot];

  /// Whether a camera tool's drag is running, which holds the 3D view still
  /// until it ends.
  bool get cameraDragging => _cameraDragging;
  set cameraDragging(bool on) {
    _cameraDragging = on;
    _moved();
  }

  bool _cameraDragging = false;

  /// Whether a 3D viewport is flying, which keeps the keys from everything
  /// else until it lands, and whether the right button is down in one, which
  /// keeps the fly keys for it.
  bool get cameraFlying => _cameraFlying;
  set cameraFlying(bool on) {
    _cameraFlying = on;
    _moved();
  }

  bool _cameraFlying = false;
  bool flyKeysArmed = false;

  final timelineShortcuts = <Panel, ({String? action, bool handled}) Function(KeyEvent)>{};

  /// The Pen's claim on the keys while a path is under way, one per Viewer.
  /// The shell asks them first, and a key one takes goes no further, so
  /// `Ctrl+Z` takes back a point and does not also undo the document.
  final penKeys = <bool Function(KeyEvent event)>[];

  final rampInHand = ValueNotifier<RampInHand?>(null);

  /// The view drawn at half its scale while it moves, because a picture
  /// asked during this move came slower than [_slowPicture], and how long
  /// each picture asked during the move took from the ask to the engine
  /// finishing it. The Viewer draws a draft smooth at any zoom.
  final ValueNotifier<int?> draftView = ValueNotifier(null);
  final Map<int, DateTime> _askedAt = {};
  final Map<int, Duration> _pictureTook = {};
  static const _slowPicture = Duration(milliseconds: 50);

  /// What each view was showing when a picture of a move last came out slow,
  /// so moving the same thing again starts as a draft.
  final Map<int, (String?, int?, BridgeModelDisplay)> _slowMove = {};

  late final ModelWatch models = ModelWatch(requestFrame);

  void _moved() {
    final draft = draftView.value;
    if (cameraDragging || cameraFlying) {
      if (draft == null) _pictureTook.clear();
      return;
    }
    _askedAt.clear();
    if (draft == null) {
      _rested();
      return;
    }
    draftView.value = null;
    _askedFor.remove(draft);
    requestFrame();
  }

  /// Whether [view] is drawn as a draft: it is being moved, and a picture
  /// of this move was slow. Never lines, which halved go thick and soft.
  bool _drafting(ViewerSurface view) {
    if (!(cameraDragging || cameraFlying) || view.id != views.activeId) {
      return false;
    }
    final lines = switch (displayOf(view.engineId)) {
      BridgeModelDisplay.wireframe || BridgeModelDisplay.shadedWire => true,
      _ => false,
    };
    final took = _pictureTook[view.engineId] ?? Duration.zero;
    final showing = (
      compFor(view)?.internalid.toString(),
      model.heldRevision,
      displayOf(view.engineId),
    );
    if (took > _slowPicture) _slowMove[view.engineId] = showing;
    if (draftView.value == null && !lines && _slowMove[view.engineId] == showing) {
      draftView.value = view.engineId;
    }
    return draftView.value == view.engineId;
  }

  /// The 3D views view [viewId] can be switched to: a 3D viewport's free
  /// view only in a viewport.
  List<ViewerView> viewsOffered(int viewId) => [
        for (final v in ViewerView.values)
          if (v != ViewerView.free || isViewport(viewId)) v,
      ];

  /// The picture a 3D viewport fills, comp pixels round the comp's middle,
  /// which its panel measures as it lays out, and the share of its tier it
  /// is drawn at to stay within twice the comp's pixels. Kept and said to the
  /// engine after the frame it was measured in, as layout changes nothing.
  void reportViewportCanvas(int viewId, (int, int) canvas, double share) {
    final view = _surfaceOf(viewId);
    if (view == null) return;
    final due = _canvasDue[viewId];
    if (due == null && view.canvas == canvas) return;
    _canvasDue[viewId] = (canvas, share);
    if (due != null) return;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      final next = _canvasDue.remove(viewId);
      final view = _surfaceOf(viewId);
      if (next == null || view == null || view.canvas == next.$1) return;
      view.canvas = next.$1;
      view.canvasShare = next.$2;
      final comp = compFor(view);
      if (comp != null) _cameraMoved(view, comp);
    });
  }

  final Map<int, ((int, int), double)> _canvasDue = {};

  /// How view [viewId] shows models: its own pick, else shaded in a fixed or
  /// custom view and as they export through the comp's own camera.
  BridgeModelDisplay displayOf(int viewId) {
    final view = _surfaceOf(viewId);
    if (view == null) return BridgeModelDisplay.final_;
    return _displayIn(view, viewPoseOf(viewId));
  }

  BridgeModelDisplay _displayIn(ViewerSurface view, BridgeCameraPose? pose) =>
      pose == null
          ? view.cameraDisplay ?? BridgeModelDisplay.final_
          : view.viewDisplay ?? BridgeModelDisplay.shaded;

  bool facesShown(int viewId) => _surfaceOf(viewId)?.faces ?? false;

  void setModelDisplay(int viewId, {BridgeModelDisplay? display, bool? faces}) {
    final view = _surfaceOf(viewId);
    final comp = view == null ? null : compFor(view);
    if (view == null || comp == null) return;
    if (display != null && viewPoseOf(viewId) == null) {
      view.cameraDisplay = display;
    } else if (display != null) {
      view.viewDisplay = display;
    }
    view.faces = faces ?? view.faces;
    rememberSession();
    _cameraMoved(view, comp);
  }

  void toggleLines(int viewId) {
    final view = _surfaceOf(viewId);
    if (view == null) return;
    final now = displayOf(viewId);
    if (now == BridgeModelDisplay.wireframe) {
      setModelDisplay(viewId,
          display: view.beforeLines ?? BridgeModelDisplay.shaded);
    } else {
      view.beforeLines = now;
      setModelDisplay(viewId, display: BridgeModelDisplay.wireframe);
    }
  }

  /// Whether view [viewId]'s comp draws a model, its own or inside a
  /// precomp. Asked of the engine once per comp and document revision.
  bool holdsModels(int viewId) {
    final view = _surfaceOf(viewId);
    final comp = view == null ? null : compFor(view);
    return comp != null && _holdsModels(comp);
  }

  BridgeBlenderState? modelWaitingIn(int viewId) {
    if (models.states.isEmpty) return null;
    final view = _surfaceOf(viewId);
    final comp = view == null ? null : compFor(view);
    try {
      for (final id in comp?.drawnModels() ?? const <UuidValue>[]) {
        if (models.states['$id'] case final state?) return state;
      }
    } catch (_) {}
    return null;
  }

  bool _holdsModels(CompositionReference comp) {
    final id = comp.internalid.toString();
    final revision = model.heldRevision;
    final was = _modelsIn[id];
    if (was != null && was.$1 == revision) return was.$2;
    var holds = true;
    try {
      holds = comp.holdsModels();
    } catch (_) {
      // No worker yet. Taken as holding one, which only asks the engine.
    }
    _modelsIn[id] = (revision, holds);
    return holds;
  }

  final Map<String, (int?, bool)> _modelsIn = {};

  /// Whether view [viewId] is a fixed or custom view drawn as lines only with
  /// no model in its comp, which leaves the engine nothing to draw: the
  /// layers are all outlined over the picture. Read from what the engine last
  /// said, so a build never asks it.
  bool linesOnly(int viewId) {
    final view = _surfaceOf(viewId);
    return view != null &&
        viewPoseOf(viewId) != null &&
        displayOf(viewId) == BridgeModelDisplay.wireframe &&
        _modelsIn[view.compId]?.$2 == false;
  }

  /// A 3D viewport's view ended a drag or a flight: the Viewer's own menu
  /// under the button that did it stays shut. Cleared by the next press.
  bool viewerNavigated = false;

  /// How fast a 3D viewport flies, as a share of its scene's own pace, set
  /// with the wheel mid-flight and kept for the session.
  double flySpeed = 1;

  /// The view Scopes and Levels read: the active one, or with a 3D viewport
  /// in front, a view of the same comp beside it, as a viewport's picture has
  /// the ground drawn in.
  int get measuredViewId {
    final active = views.active;
    if (active == null || !views.isViewport(active)) return activeViewId;
    for (final view in views.views) {
      if (!views.isViewport(view) &&
          view.mode == ViewMode.composition &&
          view.compId == active.compId) {
        return view.engineId;
      }
    }
    return activeViewId;
  }

  double get measuredScale => _scaleFor(_surfaceOf(measuredViewId));

  bool isViewport(int viewId) {
    final view = _surfaceOf(viewId);
    return view != null && views.isViewport(view);
  }

  bool viewportOrtho(int viewId) {
    final view = _surfaceOf(viewId);
    final id = view == null ? null : compFor(view)?.internalid.toString();
    return id != null &&
        view!.cameraViews[id] == ViewerView.free &&
        view.orthoZooms.containsKey(id);
  }

  /// Turn view [viewId]'s free view orthographic, standing [distance] off,
  /// or back to the lens it had. [snapped] is the corner axes' doing, which
  /// the next orbit takes back.
  void setViewportOrtho(
    int viewId,
    bool on, {
    required double distance,
    bool snapped = false,
  }) {
    final view = _surfaceOf(viewId);
    final id = view == null ? null : compFor(view)?.internalid.toString();
    final seen = viewPoseOf(viewId);
    if (view == null ||
        id == null ||
        seen == null ||
        view.cameraViews[id] != ViewerView.free) {
      return;
    }
    view.snappedOrtho = on && snapped;
    if (on == view.orthoZooms.containsKey(id)) return;
    final pose = poseOfView(seen);
    if (on) {
      view.orthoZooms[id] = pose.zoom;
      setViewerViewPose(viewOfPose(orthographic(pose, distance)),
          viewId: viewId);
    } else {
      final zoom = view.orthoZooms.remove(id) ?? pose.zoom;
      setViewerViewPose(viewOfPose(perspective(pose, distance, zoom)),
          viewId: viewId);
    }
    rememberSession();
  }

  /// Put view [viewId], a 3D viewport, on its free view at [pose]: where plain
  /// navigation takes it from the comp's camera or a fixed view. From a fixed
  /// view it stays flat, going back to [flatLens] at the next orbit.
  void dropToFreeView(int viewId, BridgeCameraPose pose, {double? flatLens}) {
    final view = _surfaceOf(viewId);
    final id = view == null ? null : compFor(view)?.internalid.toString();
    if (view == null || id == null) return;
    setViewerView(ViewerView.free, viewId: viewId);
    if (flatLens == null) {
      view.orthoZooms.remove(id);
      view.snappedOrtho = false;
    } else {
      view.orthoZooms[id] = flatLens;
      view.snappedOrtho = true;
    }
    setViewerViewPose(pose, viewId: viewId);
    rememberSession();
  }

  void leaveSnappedOrtho(int viewId, {required double distance}) {
    if (_surfaceOf(viewId)?.snappedOrtho ?? false) {
      setViewportOrtho(viewId, false, distance: distance);
    }
  }

  bool recallViewSlot(int slot) {
    final view = views.active;
    if (view == null || compFor(view) == null || cameraDragging) return false;
    setViewerView(view.viewSlots[slot], viewId: view.engineId);
    return true;
  }

  bool assignViewSlot(int slot) {
    final view = views.active;
    if (view == null || compFor(view) == null) return false;
    view.viewSlots[slot] = viewOf(view.engineId);
    rememberSession();
    notifyListeners();
    return true;
  }

  /// Put the active view back on its comp's own camera. False when it is
  /// there already, so the key is left for anything else that wants it.
  bool backToActiveCamera() {
    final view = views.active;
    if (view == null ||
        cameraDragging ||
        viewOf(view.engineId) == ViewerView.activeCamera) {
      return false;
    }
    setViewerView(ViewerView.activeCamera, viewId: view.engineId);
    return true;
  }

  /// Switch the active view back to the 3D view it was on before, After
  /// Effects' Escape, which toggles between the two. False with none.
  bool switchToLastView() {
    final view = views.active;
    final comp = view == null ? null : compFor(view);
    final last = view?.lastViews[comp?.internalid.toString()];
    if (view == null || last == null || cameraDragging) return false;
    setViewerView(last, viewId: view.engineId);
    return true;
  }

  void resetViewerView({required int viewId}) {
    final view = _surfaceOf(viewId);
    final comp = view == null ? null : compFor(view);
    if (view == null || comp == null) return;
    final look = viewOf(viewId);
    if (look == ViewerView.activeCamera) return;
    view.cameraPoses.remove('${comp.internalid}/${look.name}');
    setViewerView(look, viewId: viewId);
  }

  /// A Look at or a Reset the active Viewer view has been asked for. A
  /// notifier, as [viewerZoomRequest] is: the Viewer holds what it needs.
  final ValueNotifier<(int, ViewerCameraCommand)?> viewerCameraRequest =
      ValueNotifier(null);
  int _viewerCameraRequests = 0;

  void requestViewerCamera(ViewerCameraCommand command) =>
      viewerCameraRequest.value = (++_viewerCameraRequests, command);

  ViewerView lastCustomViewOf(int viewId) =>
      _surfaceOf(viewId)?.lastCustom ?? ViewerView.custom1;

  /// Whether Viewer view [viewId] draws the 3D ground and the corner axes:
  /// its own pick, or both in a fixed or custom view and only the axes
  /// through the comp's own camera, as After Effects has them.
  ({bool ground, bool axes}) viewerAidsOf(int viewId) {
    final view = _surfaceOf(viewId);
    return (
      ground: view?.ground ?? viewPoseOf(viewId) != null,
      axes: view?.axes ?? true,
    );
  }

  void setViewerAids(int viewId, {bool? ground, bool? axes}) {
    final view = _surfaceOf(viewId);
    if (view == null) return;
    view.ground = ground ?? view.ground;
    view.axes = axes ?? view.axes;
    notifyListeners();
    rememberSession();
    // A 3D viewport's ground is drawn into its picture.
    final comp = compFor(view);
    if (views.isViewport(view) && comp != null) _cameraMoved(view, comp);
  }

  bool motionPathsShown(int viewId) => _surfaceOf(viewId)?.motionPaths ?? true;

  void setMotionPathsShown(int viewId, bool on) {
    final view = _surfaceOf(viewId);
    if (view == null || view.motionPaths == on) return;
    view.motionPaths = on;
    notifyListeners();
    rememberSession();
  }

  void setViewerView(ViewerView look, {required int viewId}) {
    final view = _surfaceOf(viewId);
    final comp = view == null ? null : compFor(view);
    if (view == null || comp == null) return;
    final id = comp.internalid.toString();
    final was = view.cameraViews[id] ?? ViewerView.activeCamera;
    final fixed = look.fixed;
    if (fixed == null) {
      // A 3D viewport keeps the choice, or it would go back to its free view.
      if (views.isViewport(view)) {
        view.cameraViews[id] = look;
      } else {
        view.cameraViews.remove(id);
      }
    } else {
      // Asked once: where a Top view looks from depends on the comp's size and
      // nothing else, and a custom view starts from the three-quarter pose and
      // is its own from then on.
      final key = '$id/${look.name}';
      if (!view.cameraPoses.containsKey(key)) {
        try {
          final size = comp.getSize();
          view.cameraPoses[key] = cameraViewPose(
            view: fixed,
            width: size.width.toDouble(),
            height: size.height.toDouble(),
          );
        } catch (_) {
          return;
        }
      }
      view.cameraViews[id] = look;
      if (look.orbits) view.lastCustom = look;
    }
    if (look != was) view.lastViews[id] = was;
    _cameraMoved(view, comp);
  }

  /// Keep what a camera drag did to view [viewId]'s view, and show it. A
  /// fixed view keeps its track and dolly the same way a custom view keeps
  /// everything.
  void setViewerViewPose(BridgeCameraPose pose, {required int viewId}) {
    final view = _surfaceOf(viewId);
    final comp = view == null ? null : compFor(view);
    if (view == null || comp == null) return;
    final id = comp.internalid.toString();
    final looking = view.cameraViews[id];
    if (looking == null) return;
    view.cameraPoses['$id/${looking.name}'] = pose;
    _cameraMoved(view, comp);
  }

  /// Say a view's new 3D view at once, playing or not, and ask that view for
  /// its picture again whichever view is active.
  void _cameraMoved(ViewerSurface view, CompositionReference comp) {
    _pushCameraView(view, comp);
    _askedFor.remove(view.engineId);
    notifyListeners();
    if (playing.value && view.engineId != _lead) _askForView(view);
    requestFrame();
  }

  /// What each view was last told it looks through, by engine id. A worker is
  /// born knowing no view, which reads here as null.
  final Map<int,
          (String, BridgeCameraPose?, int?, (int, int), BridgeModelLook)?>
      _pushedCamera = {};

  /// Tell the engine which pose [view] draws [comp] through, when that has
  /// changed. The engine latches it per view, so this is said when the view
  /// or its comp changes and not once per render. A 3D viewport's is a draft
  /// with its ground drawn in.
  void _pushCameraView(ViewerSurface view, CompositionReference comp) {
    final id = comp.internalid.toString();
    final pose = _poseIn(view, id);
    final viewport = views.isViewport(view);
    final ground = viewport && viewerAidsOf(view.engineId).ground
        ? theme.textMuted.toARGB32()
        : null;
    final canvas = viewport ? view.canvas : (0, 0);
    // A comp with no model keeps the names its frames have always had.
    final models = _holdsModels(comp);
    final look = BridgeModelLook(
      display: models ? _displayIn(view, pose) : BridgeModelDisplay.final_,
      faces: models && view.faces,
    );
    final plain = pose == null &&
        !viewport &&
        look.display == BridgeModelDisplay.final_ &&
        !look.faces;
    final target = plain ? null : (id, pose, ground, canvas, look);
    if (_pushedCamera[view.engineId] == target) return;
    try {
      comp.setCameraView(
        pose: pose,
        view: view.engineId,
        draft: viewport,
        ground: ground,
        canvas: canvas,
        look: look,
      );
    } catch (_) {
      return;
    }
    _pushedCamera[view.engineId] = target;
  }

  void _recolourGrounds() {
    for (final view in views.views) {
      final comp = compFor(view);
      if (comp == null || !views.isViewport(view)) continue;
      final was = _pushedCamera[view.engineId];
      _pushCameraView(view, comp);
      if (_pushedCamera[view.engineId] != was) {
        _askedFor.remove(view.engineId);
        requestFrame();
      }
    }
  }

  // --- The per-project session ---------------------------------------------
  //
  // Where the user had got to in *this* document: the comps on the tab strip,
  // which one was fronted, where the playhead sat, what was selected. It is
  // kept in the workspace store keyed by the project's path rather than in the
  // `.lum`, because none of it is the document — a project file must stay
  // byte-identical between two saves of the same work and must not carry one
  // machine's habits to another (docs/10 §1.1, §2). The panel arrangement and
  // which panel each tab group fronts are already persisted there too, app-wide.

  /// The project whose session is on screen. Compared by identity, so a
  /// document swapped underneath the shell is noticed the moment it is adopted.
  ProjectReference? _sessionProject;

  late final AppLifecycleListener _lifecycle;

  DateTime _proAsked = DateTime(0);

  /// Write down where the user is. A project with no file has nowhere to be
  /// written to — the sessions are keyed by path — so this is a no-op until it
  /// has been saved once.
  void rememberSession() {
    _noteCompWorkspace();
    // Restoring moves the fronted comp and the selection, and each of those
    // moves would be written back — over the very session being read.
    if (_restoring || _app.awaitingRecovery) return;
    final String? path;
    try {
      path = _app.project?.path();
    } catch (_) {
      return;
    }
    if (path == null) return;
    workspace.rememberSession(path, session());
  }

  void _noteCompWorkspace() {
    if (_restoring) return;
    if (_selectedComp case final comp?) {
      workspace.noteCompWorkspace(comp.internalid.toString());
    }
  }

  void _writeSession() {
    rememberSession();
    workspace.flushSession();
  }

  SavedSession session() {
    // The fronted comp's own record is only written when it is left, so the
    // live playhead is folded in here: a session written mid-work has to say
    // where the user actually is, not where they last arrived from.
    final front = _selectedComp?.internalid.toString();
    // The same goes for the Timeline's zoom and scroll.
    noteTimelineView?.call();
    final compRecords = Map.of(compViews);
    if (front != null) {
      compRecords[front] = (
        frame: playheadFrame.value,
        extent: compRecords[front]?.extent ?? 0,
        zoom: compRecords[front]?.zoom ?? newCompView.zoom,
        scroll: compRecords[front]?.scroll ?? newCompView.scroll,
        scrollY: compRecords[front]?.scrollY ?? newCompView.scrollY,
      );
    }
    return SavedSession(
        openComps: [for (final id in openComps) id.toString()],
        activeComp: front,
        frame: playheadFrame.value,
        compViews: compRecords,
        viewerViews: views.toProjectJson(),
        viewerLayout: views.toWorkspaceJson(),
        selectedLayer: selectedLayer.value?.internallayerId.toString(),
        dock: workspace.dock.toJson(),
        preset: _presetOnFile,
        userWorkspace: workspace.activeUserWorkspace,
        borrowed: workspace.borrowed,
        setupDocks: _sessionSetupDocks(),
        viewerLooks: Map.of(viewerLooks),
        cutTrackHeights: {
          for (final e in cutTrackHeights.entries)
            if (e.value.isNotEmpty) e.key: Map.of(e.value),
        },
        previewResolutions: {
          for (final e in previewResolutions.entries) e.key: e.value.name,
        },
        regionsOfInterest: {
          for (final e in regionsOfInterest.entries) e.key: List.of(e.value),
        },
        viewerOverlays: Map.of(viewerOverlaysByComp),
        guides: {
          for (final e in guidesByComp.entries) e.key: List.of(e.value),
        },
        compWorkspaces: Map.of(workspace.compWorkspaces),
        stars: projectStars.toList(),
        posters: Map.of(projectPosters),
        recentItems: List.of(recentProjectItems),
        projectFolder: projectFolder,
        projectPins: projectPins,
        folds: folds.toJson());
  }

  String get _presetOnFile => workspace.borrowed
      ? workspace.activePreset?.name ?? ''
      : workspace.presetOnFile;

  Map<String, Map<String, dynamic>> _projectSetupDocks() {
    final path = _app.project?.path();
    final session = path == null ? null : workspace.sessionFor(path);
    return session == null || (session.borrowed && !workspace.borrowed)
        ? const {}
        : session.setupDocks;
  }

  Map<String, Map<String, dynamic>> _sessionSetupDocks() {
    final before = _projectSetupDocks();
    final setup = displaySetup;
    return setup.isEmpty
        ? before
        : rememberSetupDock(before, setup, {
            ...workspace.dock.toJson(),
            setupWorkspace: workspace.activeUserWorkspace ?? '',
            setupPreset: _presetOnFile,
          });
  }

  /// The same thing as JSON, for the copy that goes inside the `.lum` so it
  /// travels with a project shared with someone else. Without the floating
  /// windows or the other displays' arrangements: those are this machine's.
  String sessionJson() {
    final json = session().toJson()
      ..['dock'] = withoutWindows(workspace.dock)
      ..remove('setup_docks')
      ..remove('comp_workspaces')
      ..remove('user_workspace')
      ..remove('borrowed');
    return jsonEncode(json);
  }

  bool _restoring = false;

  SavedSession? _embeddedSession(ProjectReference project) {
    try {
      final json = project.uiState();
      if (json == null) return null;
      final decoded = jsonDecode(json);
      if (decoded is! Map) return null;
      return SavedSession.fromJson(decoded.cast<String, dynamic>());
    } catch (_) {
      // A project written by another build may describe an interface this one
      // does not have. Opening it must still work; it simply opens arranged the
      // way this machine already was.
      return null;
    }
  }

  /// Put the panels where the session says, if it says anything about them.
  ///
  /// A layout naming a panel this build does not have loses **that pane** and
  /// keeps the rest ([`DockNode.fromJson`]) — a panel folded away must not cost
  /// anyone their arrangement. Anything else malformed is dropped whole rather
  /// than half-applied: the arrangement is a hint, and the one on screen is a
  /// perfectly good fallback.
  void _applyDock(
      Map<String, dynamic>? json, void Function(DockSplit dock) show) {
    if (json == null) return;
    try {
      final parsed = DockNode.fromJson(json);
      if (parsed is! DockSplit) return;
      show(parsed);
      workspace.touch();
    } catch (_) {
    }
  }

  /// Journal replay keeps the project handle and replaces its contents.
  /// A composition in the saved workspace may only exist after this replay.
  void restoreRecoveredSession() {
    _adoptProjectSession(recovered: true);
    if (selectedComp == null) {
      final first = _app.comps().firstOrNull;
      if (first != null) setSelectedComp(first.$1);
    }
    requestFrame();
  }

  void _adoptProjectSession({bool recovered = false}) {
    final project = _app.project;
    if (!recovered && identical(project, _sessionProject)) return;
    _sessionProject = project;
    _forgetSources();

    var restoredArrangement = false;
    _restoring = true;
    try {
      // Nothing from the previous document may outlive it: its comp ids, its
      // playhead and its selection all belong to a project no longer loaded.
      playing.value = false;
      _loop = null;
      _playedFrom = null;
      _lead = null;
      _clock.stop();
      _clockWatch.stop();
      _besideAsked.clear();
      _besideTook.clear();
      _viewportAsked.clear();
      _viewportWaiting.clear();
      openComps.clear();
      clearSelection();
      selectedProjectItem.value = null;
      selectedProjectItems.value = const [];
      playheadFrame.value = 0;
      viewerLooks.clear();
      grade.compareWith(null);
      cutTrackHeights.clear();
      previewResolutions.clear();
      regionsOfInterest.clear();
      viewerOverlaysByComp.clear();
      guidesByComp.clear();
      workspace.compWorkspaces.clear();
      projectStars.clear();
      projectPosters.clear();
      recentProjectItems.clear();
      projectFolder = '';
      projectPins = const [];
      projectSession++;
      // The views go with the project: what each was showing is a reference to
      // project content, and their engine ids belong to a worker that has
      // stopped (docs/impl/multi-viewer.md §4.2).
      views.restore(null, null);
      // Replay retains the running worker and its Flutter texture registrations.
      if (!recovered) {
        for (final controller in _controllers.values) {
          unawaited(controller.dispose());
        }
        _controllers.clear();
        _viewTextures.clear();
      }
      _askedFor.clear();
      _viewportAsked.clear();
      _viewportWaiting.clear();
      _pushedCamera.clear();
      // Another project's colour config names another project's views.
      _colourView = null;
      // A new project is a new worker, and a new worker is born knowing
      // nothing of this session's look — the empty record is what makes the
      // first front tell it everything, the grid included.
      _pushedLooks.clear();
      setSelectedComp(null);
      // After the unfronting, not before it: letting go of a comp writes down
      // where it was, and that note belongs to the project just closed.
      compViews.clear();
      cutWindows.clear();
      keyedClips.clear();
      folds.clear();

      final path = project?.path();
      if (path == null) {
        workspace.giveBackDock();
        return;
      }
      workspace.rememberProject(path);

      // This machine's own record of the project comes first: it is the more
      // recent account of what *this* user was doing, and it is kept up to date
      // between saves. The one in the file is what a project arriving from
      // somebody else brings with it, so it answers exactly when there
      // is no local record — the first time this project is opened here.
      final here = workspace.sessionFor(path);
      final session = here ?? _embeddedSession(project!);
      if (session?.dock == null) workspace.giveBackDock();
      if (session == null) return;
      projectStars.addAll(session.stars);
      projectPosters.addAll(session.posters);
      recentProjectItems.addAll(session.recentItems);
      projectFolder = session.projectFolder;
      projectPins = session.projectPins;
      final forSetup = session.setupDocks[displaySetup];
      final dock =
          forSetup != null && (_floats(forSetup) || _floats(session.dock))
              ? forSetup
              : session.dock;
      final same = jsonEncode(bareSetupDock(dock)) == jsonEncode(session.dock);
      final preset = same ? session.preset : dock?[setupPreset];
      _applyDock(
          dock,
          here == null || here.borrowed
              ? (theirs) => workspace.borrowDock(theirs, saved: preset)
              : (saved) => workspace.openDock(saved,
                  preset: preset,
                  user: same ? session.userWorkspace : dock?[setupWorkspace]));
      restoredArrangement = true;

      final known = {
        for (final (comp, _) in _app.comps()) comp.internalid.toString(): comp,
      };
      // Only for comps this document still has: a look kept against a comp id
      // that has gone would be written back out for ever.
      viewerLooks.addEntries(
        session.viewerLooks.entries.where((e) => known.containsKey(e.key)),
      );
      for (final e in session.cutTrackHeights.entries) {
        if (known.containsKey(e.key)) cutTrackHeights[e.key] = Map.of(e.value);
      }
      // Same rule for the per-comp resolutions, plus: a name this build does
      // not have (a project written by a newer one) simply reads as the
      // default rather than stopping the project from opening.
      for (final e in session.previewResolutions.entries) {
        if (!known.containsKey(e.key)) continue;
        for (final r in PreviewResolution.values) {
          if (r.name == e.value) previewResolutions[e.key] = r;
        }
      }
      for (final e in session.regionsOfInterest.entries) {
        if (known.containsKey(e.key)) {
          regionsOfInterest[e.key] = List.of(e.value);
        }
      }
      // The marks over each comp and the guides on it, same rule
      // again: an overlay or a guide kept against a comp id that has gone
      // would be written back out for ever.
      viewerOverlaysByComp.addEntries(
        session.viewerOverlays.entries.where((e) => known.containsKey(e.key)),
      );
      for (final e in session.guides.entries) {
        if (known.containsKey(e.key)) guidesByComp[e.key] = List.of(e.value);
      }
      compViews.addEntries(
        session.compViews.entries.where((e) => known.containsKey(e.key)),
      );
      workspace.compWorkspaces.addEntries(session.compWorkspaces.entries
          .where((e) => known.containsKey(e.key)));
      folds.restore(session.folds);
      // The views, both halves: what each shows and its lock out of the
      // project, the layout out of the workspace. Before the comps are
      // fronted, because fronting one puts it into a view.
      views.restore(session.viewerViews, session.viewerLayout);
      _forgetClosedViewers();
      // A view bound to a composition this document no longer has shows the
      // empty state rather than a picture of something else, and its lock is
      // the user's to clear.
      for (final view in views.views) {
        if (view.compId != null && !known.containsKey(view.compId)) {
          view.compId = null;
        }
      }
      // **The look was per composition and is now per view**
      // (docs/impl/multi-viewer.md §1.3). A project written before that has
      // its looks keyed by composition, so the first view bound to each takes
      // that composition's, and no project opens looking different from how
      // it was left.
      for (final view in views.views) {
        final stored = viewerLooks[view.compId];
        if (stored != null && view.look == neutralLook) view.look = stored;
      }
      for (final id in session.openComps) {
        final comp = known[id];
        if (comp != null) openComps.add(comp.internalid);
      }
      final front = known[session.activeComp] ??
          (openComps.isEmpty ? null : known[openComps.first.toString()]);
      // A session written before the per-comp record existed still says where
      // the fronted comp's playhead was, and that answer is not thrown away.
      final activeComp = session.activeComp;
      if (activeComp != null &&
          known.containsKey(activeComp) &&
          !compViews.containsKey(activeComp)) {
        rememberCompView(activeComp,
            frame: session.frame < 0 ? 0 : session.frame);
      }
      setSelectedComp(front);
      // Unless there is no comp left to be in: no comp remembers the frame,
      // but the frame the user was on is still the frame.
      if (front == null) {
        playheadFrame.value = session.frame < 0 ? 0 : session.frame;
      }

      final wanted = session.selectedLayer;
      if (front == null || wanted == null) return;
      for (final layer in front.getLayers()) {
        if (layer.internallayerId.toString() == wanted) {
          setSelection([layer]);
          break;
        }
      }
    } finally {
      _restoring = false;
      // **A project arriving fronts the Project panel** (item 6.35) — a new
      // one, an opened one, and the empty one that replaces a closed one.
      // What is in the document is where work on it starts, and the panels
      // left fronted belong to the document that has just gone. UNLESS a
      // session restored its own arrangement: the project opens as it was
      // left (docs/07 §1.6, the session-restore promise), and that account
      // includes which tabs were fronted — the more specific rule wins.
      if (!restoredArrangement) frontPanel(Panel.project);
      // A project that opens with no composition fronted has no picture to
      // wait for, so the opening card would stand for ever waiting on a frame
      // nobody is going to ask for. In the `finally` because every early
      // return above is one of those cases.
      if (selectedComp == null) _app.previewReady();
    }
  }

  /// **A comp can be taken out from under the user.** Pre-compose, step into
  /// the new comp, undo: the layer comes back and the comp it pointed at stops
  /// existing, with the Timeline still fronting it. Every panel then reads a
  /// comp the engine has never heard of, which is what put a bridge error on
  /// screen where the timeline should be.
  ///
  /// So the same rule the layer selection follows applies to the
  /// fronted comp: what has gone cannot stay fronted. Where to go instead, in
  /// order — the comp the user was in before this one, if it is still there;
  /// else the nearest open tab, left first and then right; else nothing
  /// fronted at all, which is the state the shell starts in and draws fine.
  void _frontLiveCompIfFrontedOneHasGone() {
    if (!model.compGone) return;
    final gone = _selectedComp!.internalid;
    final known = {
      for (final (comp, _) in _app.comps()) comp.internalid: comp,
    };
    final where = openComps.indexOf(gone);
    final at = where < 0 ? 0 : where;
    openComps.remove(gone);
    // A Viewer pane held to the gone comp lets go of it too, or it would go
    // on asking the engine for a comp that is not there.
    for (final view in views.views) {
      if (view.compId == gone.toString()) view.compId = null;
    }

    // Where the user came from, then leftwards from where the gone tab stood,
    // then rightwards — after the removal the tab that stood at `at` is the
    // right-hand neighbour.
    final order = <UuidValue?>[
      _previousComp,
      for (var i = at - 1; i >= 0; i--) openComps[i],
      for (var i = at; i < openComps.length; i++) openComps[i],
    ];
    CompositionReference? next;
    for (final id in order) {
      final candidate = id == null ? null : known[id];
      // Asked of the engine, not of the cached item walk: the walk is only
      // re-read when the change stream says the tree moved, and this runs on
      // the model's refresh, which can be the earlier of the two. Fronting a
      // comp that is *also* gone would land straight back here.
      if (candidate != null && _stillThere(candidate)) {
        next = candidate;
        break;
      }
    }
    _previousComp = null;
    setSelectedComp(next);
  }

  bool _stillThere(CompositionReference comp) {
    try {
      comp.getSettings();
      return true;
    } catch (_) {
      return false;
    }
  }

  /// Drop a comp's tab where [target]'s tab sits. The strip is drawn in this
  /// list's order, so moving the entry is the whole reorder — and it rides
  /// along in the session, like the rest of the tab strip.
  void moveComp(UuidValue id, UuidValue target) {
    final from = openComps.indexOf(id);
    final to = openComps.indexOf(target);
    if (from < 0 || to < 0 || from == to) return;
    openComps.removeAt(from);
    openComps.insert(to, id);
    rememberSession();
    notifyListeners();
  }

  /// Close a comp's Timeline tab. When the closed tab was fronted, [fallback]
  /// — the tab bar's nearest remaining neighbour — fronts instead.
  void closeComp(UuidValue id, {CompositionReference? fallback}) {
    openComps.remove(id);
    // A custom view is kept for as long as the comp is open and no longer.
    for (final view in views.views) {
      view.cameraViews.remove(id.toString());
      view.cameraPoses.removeWhere((key, _) => key.startsWith('$id/'));
    }
    if (_selectedComp?.internalid == id) {
      setSelectedComp(fallback);
    } else {
      rememberSession();
      notifyListeners();
    }
  }
}

class _NodePlayhead extends ValueListenable<int> {
  final LumitUiState _ui;
  const _NodePlayhead(this._ui);

  @override
  int get value => _ui.nodeFrame(_ui.playheadFrame.value);
  @override
  void addListener(VoidCallback listener) => _ui.playheadFrame.addListener(listener);
  @override
  void removeListener(VoidCallback listener) => _ui.playheadFrame.removeListener(listener);
}

class ExportSource {
  final CompositionReference comp;
  final BridgeExportSpec? Function(int, bool) sample;
  final (int, int) range;
  final void Function(int start, int end)? mark;
  ExportSource(this.comp, this.sample, {required this.range, this.mark});
}
