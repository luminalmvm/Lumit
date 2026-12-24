// The line between this computer and the account's phones.
//
// While the account has Pro, Lumit holds one socket to the account's room on
// the server and says there, once a second, what it is exporting and what it
// could, so a phone can show it. A phone joins the account by scanning a code
// this computer shows ([pair]), and the room says when one has. A phone may
// start, pause, move, cancel and remove exports through the room too, export
// one again, and have a finished one sent as a preview, unless Settings says
// not to ([_command]). While one is looking, it is shown what the running
// export has got to ([_still]).
//
// Only names go up: the project's and each export's file, never a path, and
// nothing a phone sends is used as one. Nothing here is on a rebuild path.

import 'dart:async';
import 'dart:convert';
import 'dart:io' hide Platform;
import 'dart:math' as math;

import 'package:flutter/foundation.dart';
import 'package:flutter/gestures.dart' show GestureBinding, PointerEvent;
import 'package:flutter/services.dart' show HardwareKeyboard, KeyEvent;
import 'package:flutter/widgets.dart' show AppLifecycleState, WidgetsBinding;
import 'package:lumit_flutter/l10n/strings.dart';
import 'package:lumit_flutter/panels/timeline_extras_frb.dart'
    show workAreaFrames;
import 'package:lumit_flutter/shell/about_window_frb.dart' show lumitVersion;
import 'package:lumit_flutter/shell/export_dialog_frb.dart'
    show exportDefaultPath;
import 'package:lumit_flutter/shell/status_line_frb.dart'
    show statusLineExportStarted;
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/export.dart';
import 'package:lumit_flutter/src/rust/api/project.dart';
import 'package:lumit_flutter/src/rust/api/state.dart' show ScopedChange;
import 'package:uuid/uuid.dart' show UuidValue;

import 'account.dart';
import 'app_state.dart';
import 'preset_export.dart';
import 'reviews.dart';
import 'updates.dart' show versionFromBootLine;
import 'workspace.dart';
import 'package:lumit_flutter/state/platform.dart'
    if (dart.library.js_interop) 'package:lumit_flutter/state/platform_web.dart';

/// A computer or phone signed in to the account. [me] is this computer.
typedef AccountDevice = ({String id, String name, bool phone, bool me});

class PhoneLine extends ChangeNotifier {
  final AccountState account;
  final LumitState app;
  final Workspace workspace;

  final ReviewsState reviews;

  PhoneLine(this.account, this.app, this.workspace, this.reviews);

  /// The phone that last took the code this computer showed, by name. The
  /// Add a phone window clears it as it opens.
  String? justPaired;

  Timer? _beat, _retry;
  WebSocket? _live;
  bool _started = false, _gone = false;

  /// The account the line is held for, or null while there should be none.
  String? _for;
  int _look = 0;

  /// The last thing said, so the same thing is not said again.
  String? _said;

  /// The open project's compositions as said, read again after the project
  /// or anything in it changes rather than every second.
  List<Map<String, Object>>? _comps;
  ProjectReference? _compsOf;
  StreamSubscription<ScopedChange>? _changes;

  /// When each export was first seen running, and first seen finished, in
  /// unix seconds, by its id in the queue. One that was held is said to have
  /// begun later by as long as it was, so its time left comes out right.
  final Map<int, int> _ran = {}, _ended = {};

  /// Since when each held one has been.
  final Map<int, int> _held = {};

  /// The last preview a phone asked for, and the export it asked on.
  (ReviewSend, int)? _asked;

  /// Whether a phone has its app open, as the room says.
  bool _watched = false;
  int _beats = 0;

  /// When the pointer or a key was last used in this window.
  DateTime _used = DateTime.now();

  /// Set by [RemoteExports], which sends exports to the account's other
  /// computers and takes theirs: what it adds to what this computer says,
  /// to each item, and to the queue, and what it is told.
  Map<String, Object?> Function()? sayAlso;
  Map<String, Object?> Function(BridgeExportQueueItem item)? itemAlso;
  List<Map<String, Object?>> Function()? queueAlso;

  /// The account's computers as the room lists them, a command another
  /// computer sent here, or the answer to one sent from here.
  void Function(Map<dynamic, dynamic> j)? heardAlso;

  /// A phone's `queue` naming another computer to do the work: why not, or
  /// null once it is on its way there.
  Future<String?> Function(Map<dynamic, dynamic> j)? queueOn;

  bool send(Map<String, Object?> j) {
    final socket = _live;
    if (socket == null) return false;
    socket.add(jsonEncode(j));
    return true;
  }

  /// The queue as it is now, rather than at the next beat.
  void sayNow() => _say();

  /// Begin following the account. Not called by a test, which keeps a test
  /// run off the network.
  void start() {
    if (_started) return;
    _started = true;
    _changes = app.onChange.listen((_) => _comps = null);
    GestureBinding.instance.pointerRouter.addGlobalRoute(_touched);
    HardwareKeyboard.instance.addHandler(_typed);
    account.addListener(_accountChanged);
    _accountChanged();
  }

  void _touched(PointerEvent _) => _used = DateTime.now();

  bool _typed(KeyEvent _) {
    _used = DateTime.now();
    return false;
  }

  /// Somebody is in front of this window, so their phone needn't say what it
  /// shows. A window left in front while they are away doesn't count.
  bool get _here =>
      WidgetsBinding.instance.lifecycleState == AppLifecycleState.resumed &&
      DateTime.now().difference(_used) < const Duration(minutes: 1);

  /// Another account, none, or Pro come or gone: the line there was is not
  /// this one's.
  void _accountChanged() {
    final who = account.pro ? account.account?.id : null;
    if (who == _for) return;
    _for = who;
    _look++;
    _beat?.cancel();
    _retry?.cancel();
    unawaited(_live?.close());
    _live = null;
    if (who != null) unawaited(_listen(0, _look));
  }

  Uri get _room {
    final base = Uri.parse(cloudUrl);
    return base.replace(
        scheme: base.scheme == 'http' ? 'ws' : 'wss', path: '/v1/room');
  }

  /// One that drops is tried again, a little later each time, for as long as
  /// the account has Pro.
  Future<void> _listen(int tries, int look) async {
    var joined = false;
    try {
      final token = await account.accessToken();
      final socket = await WebSocket.connect('$_room', headers: {
        if (token != null) 'Authorization': 'Bearer $token',
      }).timeout(const Duration(seconds: 10));
      if (_gone || look != _look) {
        unawaited(socket.close());
        return;
      }
      _live = socket;
      joined = true;
      socket.pingInterval = const Duration(seconds: 20);
      _said = null;
      _watched = false;
      _say();
      // Once a second, which is as often as the server will hear one.
      _beat = Timer.periodic(const Duration(seconds: 1), (_) {
        _say();
        // Each is of a frame written since the one before was fetched.
        if (_watched && _beats++ % 3 == 0) unawaited(_still());
      });
      await for (final message in socket) {
        if (message is String) _heard(message);
      }
    } on WebSocketException {
      // Turned away: Pro may have ended, or the sign-in with it. Reading the
      // account again finds out, and closes the line if so.
      if (!joined) unawaited(account.refreshAccount());
    } catch (_) {
      // Offline, or the line dropped.
    }
    if (_gone || look != _look) return;
    _beat?.cancel();
    _live = null;
    _retry = Timer(Duration(seconds: math.min(30, 2 << math.min(tries, 4))),
        () => _listen(joined ? 1 : tries + 1, look));
  }

  void _say() {
    final socket = _live;
    if (socket == null) return;
    final now = DateTime.now().millisecondsSinceEpoch ~/ 1000;
    final items = exportQueueList();
    final ids = {for (final item in items) item.id};
    for (final times in [_ran, _ended, _held]) {
      times.removeWhere((id, _) => !ids.contains(id));
    }
    final said = jsonEncode({
      'type': 'state',
      'platform': Platform.operatingSystem,
      'version': versionFromBootLine(lumitVersion()) ?? '',
      'project': projectNameFor(app.project?.path()),
      'queue': [
        // A preview on its way is told of by itself, not as an export.
        for (final item in items)
          if (!isReviewExport(item.path)) _item(item, now),
        ...?queueAlso?.call(),
      ],
      'compositions': _compositions(),
      // A small file, read again each time so a preset saved shows at once.
      'presets': [for (final preset in exportPresetList()) preset.name],
      'remote': workspace.phonesExport,
      'does': const ['move', 'again', 'pause'],
      'here': _here,
      if (_sending() case final sending?) 'sending': sending,
      ...?sayAlso?.call(),
    });
    if (said == _said) return;
    _said = said;
    socket.add(said);
  }

  /// Each by the id it is found again by, with whether it has a work area.
  List<Map<String, Object>> _compositions() {
    final project = app.project;
    if (_comps != null && project == _compsOf) return _comps!;
    _compsOf = project;
    try {
      return _comps = [
        for (final (comp, name) in app.comps())
          {
            'id': '${comp.internalid}',
            'name': name,
            'workArea': comp.getWorkArea() != null,
          },
      ];
    } catch (_) {
      // Closed meanwhile.
      return _comps = [];
    }
  }

  /// The preview being sent, or the last one, until the next or until it is
  /// put away here.
  Map<String, Object?>? _sending() {
    final send = reviews.sending;
    if (send == null) return null;
    return {
      'item': identical(_asked?.$1, send) ? _asked?.$2 : null,
      'name': send.title,
      'stage': send.waiting ? 'waiting' : send.stage.name,
      'done': send.done,
      'total': send.total,
      if (send.failure != null) 'error': send.failure,
      if (send.review case final review?) 'review': review.id,
    };
  }

  Map<String, Object?> _item(BridgeExportQueueItem item, int now) {
    final state = item.state;
    final paused = state is BridgeExportQueueState_Running && state.paused;
    if (state is BridgeExportQueueState_Running) {
      _ran.putIfAbsent(item.id, () => now);
    }
    if (paused) {
      _held.putIfAbsent(item.id, () => now);
    } else if (_held.remove(item.id) case final since?) {
      _ran.update(item.id, (began) => began + now - since);
    }
    if (state is BridgeExportQueueState_Done ||
        state is BridgeExportQueueState_Failed) {
      _ended.putIfAbsent(item.id, () => now);
    }
    final running = state is BridgeExportQueueState_Running ? state : null;
    return {
      'id': item.id,
      'name': item.compName,
      'file': item.path.split(RegExp(r'[/\\]')).last,
      'preset': item.preset,
      'codec': item.codec,
      'state': switch (state) {
        BridgeExportQueueState_Waiting() => 'waiting',
        BridgeExportQueueState_Running() => 'running',
        BridgeExportQueueState_Done() => 'done',
        BridgeExportQueueState_Failed() => 'failed',
      },
      'frame': running?.frame.toInt() ?? 0,
      'total': running?.total.toInt() ?? 0,
      if (paused) 'paused': true,
      'error': state is BridgeExportQueueState_Failed ? state.error : null,
      'started': _ran[item.id],
      'ended': _ended[item.id],
      ...?itemAlso?.call(item),
    };
  }

  /// What the running export has got to, for a phone that is looking. One
  /// done for another computer runs in a process of its own and has none.
  Future<void> _still() async {
    final running = exportQueueList()
        .where((item) =>
            item.state is BridgeExportQueueState_Running && item.job.isEmpty)
        .firstOrNull;
    if (running == null || isReviewExport(running.path)) return;
    try {
      final jpeg = await exportQueueStill(id: running.id);
      if (jpeg == null) return;
      send({'type': 'still', 'item': running.id, 'jpeg': base64Encode(jpeg)});
    } catch (_) {
      // The next one is a moment away.
    }
  }

  void _heard(String message) {
    final Object? j;
    try {
      j = jsonDecode(message);
    } catch (_) {
      return;
    }
    if (j is! Map) return;
    if (j['type'] == 'paired' && j['name'] is String) {
      justPaired = j['name'] as String;
      notifyListeners();
    }
    // The account's computers, what one of them asks of this one, and their
    // answers. So is a command for an export this computer sent elsewhere.
    final mirrors = queueAlso?.call() ?? const <Map<String, Object?>>[];
    final item = j['item'];
    final job = j['do'] == 'job' ||
        (j['type'] == 'command' &&
            item is int &&
            mirrors.any((mirror) => mirror['id'] == item));
    if (j['type'] == 'computers' || j['type'] == 'reply' || job) {
      heardAlso?.call(j);
      return;
    }
    if (j['type'] == 'command' && j['do'] == 'queue' && j['on'] is String) {
      unawaited(_queueOn(j));
      return;
    }
    if (j['type'] == 'watched') {
      _watched = j['on'] == true;
      _beats = 0;
    }
    if (j['type'] == 'library') onLibrary?.call();
    if (j['type'] == 'command') _command(j);
  }

  /// A phone's `queue` for another computer to do, answered once it has gone
  /// there or is held for it.
  Future<void> _queueOn(Map<dynamic, dynamic> j) async {
    String? error;
    try {
      error = !workspace.phonesExport
          ? 'turned_off'
          : await (queueOn?.call(j) ?? Future.value('failed'));
    } catch (_) {
      error = 'failed';
    }
    send({
      'type': 'reply',
      'id': j['id'],
      'to': j['from'],
      if (error == null) 'ok': true else 'error': error,
    });
    _say();
  }

  /// Another of the account's computers changed the library. Set by the
  /// wiring to a library pass.
  VoidCallback? onLibrary;

  /// Do what a phone asked, and always answer it: ok, or why not. Said on the
  /// status line like anything else done here, and nothing opens.
  void _command(Map<dynamic, dynamic> j) {
    String? error;
    try {
      error = workspace.phonesExport ? _do(j) : 'turned_off';
    } catch (_) {
      error = 'failed';
    }
    _live?.add(jsonEncode({
      'type': 'reply',
      'id': j['id'],
      'to': j['from'],
      if (error == null) 'ok': true else 'error': error,
    }));
    _say();
  }

  String? _do(Map<dynamic, dynamic> j) {
    final what = j['do'];
    if (what == 'start') {
      exportQueueStart();
      statusLineExportStarted.value++;
      app.postNotice(l10n.phoneStartedQueue);
      return null;
    }
    if (what == 'queue') return _queue(j);
    final items = exportQueueList();
    final item = items.where((i) => i.id == j['item']).firstOrNull;
    if (item == null) return 'not_found';
    switch (what) {
      case 'preview':
        if (item.state is! BridgeExportQueueState_Done) return 'failed';
        return preview(
            item.comp, item.compName, item.rangeStartFrame, item.rangeEndFrame,
            of: item.id);
      case 'cancel':
        exportQueueCancel(id: item.id);
        app.postNotice(l10n.phoneCancelledExport(item.compName));
      case 'remove':
        exportQueueRemove(id: item.id);
        app.postNotice(l10n.phoneRemovedExport(item.compName));
      case 'pause' || 'resume':
        if (item.state is! BridgeExportQueueState_Running) return 'failed';
        exportQueuePause(id: item.id, paused: what == 'pause');
        app.postNotice(what == 'pause'
            ? l10n.phonePausedExport(item.compName)
            : l10n.phoneResumedExport(item.compName));
      case 'again':
        // In the place of the one that ran, as the queue's own menu does it.
        if (item.state is! BridgeExportQueueState_Done &&
                item.state is! BridgeExportQueueState_Failed ||
            exportQueueAgain(id: item.id) == null) {
          return 'failed';
        }
        exportQueueRemove(id: item.id);
        exportQueueStart();
        statusLineExportStarted.value++;
        app.postNotice(l10n.phoneQueuedExport(item.compName));
      case 'move':
        // Before another, or to the end. The engine counts places with the
        // one that moves already taken out.
        final before = j['before'];
        final from = items.indexOf(item);
        final to = before == null
            ? items.length
            : items.indexWhere((i) => i.id == before);
        if (to < 0) return 'not_found';
        exportQueueMove(id: item.id, index: to > from ? to - 1 : to);
      case _:
        return 'failed';
    }
    return null;
  }

  /// Add a composition to the queue with a saved preset and start it, as the
  /// export dialogue's Export button would with that preset chosen: to where
  /// Settings > Export says, named as it names it, never over a file there.
  String? _queue(Map<dynamic, dynamic> j) {
    final project = app.project;
    if (project == null) return 'no_project';
    final comp = app
        .comps()
        .where((c) => '${c.$1.internalid}' == j['composition'])
        .firstOrNull
        ?.$1;
    final preset = j['preset'];
    if (comp == null || preset is! String || preset.isEmpty) return 'not_found';
    final stored = exportPresetGet(name: preset);
    if (stored == null) return 'not_found';
    final settings = comp.getSettings();
    var path = exportDefaultPath(exportDefaultsGet(),
        preset: preset,
        compName: settings.name,
        codec: stored.codec,
        projectPath: project.path());
    if (path == null) return 'no_folder';
    if (exportPathTaken(
        path: path,
        codec: stored.codec,
        captions: stored.captions,
        also: const [])) {
      path = exportFreePath(
          path: path,
          codec: stored.codec,
          captions: stored.captions,
          also: const []);
    }
    final area = j['range'] == 'whole' ? null : workAreaFrames(comp);
    final start = area?.start ?? 0;
    final end = area?.end ?? comp.durationFrames();
    final int queued;
    try {
      queued = comp.queueExport(
          spec: presetExportSpec(
              preset: preset,
              stored: stored,
              settings: settings,
              start: start,
              end: end),
          path: path,
          start: true);
    } catch (_) {
      return 'failed';
    }
    statusLineExportStarted.value++;
    app.postNotice(l10n.phoneQueuedExport(settings.name));
    // A preview is its own export, made and sent the way Send as a preview
    // does it, behind this one in the queue.
    if (j['preview'] == true) {
      _send(comp, settings.name, start, end, queued);
    }
    return null;
  }

  /// Send a finished export as a preview, the way [_queue] does: exported
  /// again at preview size, since the file itself may be any format and size.
  /// The composition is found by the id the queue or the job kept, and a
  /// range left to the default is the work area. [of] is its id in the queue.
  String? preview(UuidValue id, String name, int startFrame, int endFrame,
      {required int of}) {
    final project = app.project;
    final comp = project == null
        ? null
        : app
            .comps()
            .where((c) => c.$1.internalid.toString() == id.toString())
            .firstOrNull
            ?.$1;
    if (comp == null) return 'no_project';
    // One send at a time, and the one under way would quietly take this one's place.
    final under = reviews.sending;
    if (under != null &&
        under.stage != SendStage.done &&
        under.stage != SendStage.failed) {
      return 'busy';
    }
    final area = startFrame < 0 ? workAreaFrames(comp) : null;
    final start = area?.start ?? startFrame;
    final end = area?.end ?? endFrame;
    _send(comp, name, start, end, of);
    app.postNotice(l10n.phoneSentPreview(name));
    return null;
  }

  void _send(
      CompositionReference comp, String title, int start, int end, int of) {
    final under = reviews.sending;
    unawaited(reviews.send(comp,
        into: reviews.linkOf(comp),
        title: title,
        edge: 1080,
        start: start,
        end: end,
        project: app.project?.path() ?? ''));
    // Only if it went, as one send at a time does.
    final send = reviews.sending;
    if (send != null && !identical(send, under)) _asked = (send, of);
  }

  /// A code for a phone to scan, at its address, the same one to type in, and
  /// when it runs out. Asking again replaces the one before.
  Future<({String url, String short, DateTime expires})> pair() async {
    final j = await account.call('POST', '/v1/pair');
    final expires = j['expires'];
    return (
      url: '${j['url']}',
      short: j['short'] is String ? j['short'] as String : '',
      expires: DateTime.fromMillisecondsSinceEpoch(
          (expires is int ? expires : 0) * 1000),
    );
  }

  Future<List<AccountDevice>> devices() async {
    final j = await account.call('GET', '/v1/devices');
    return [
      if (j['devices'] case final List<dynamic> all)
        for (final d in all)
          if (d is Map)
            (
              id: '${d['id']}',
              name: '${d['name']}',
              phone: d['phone'] == true,
              me: d['me'] == true,
            ),
    ];
  }

  Future<void> rename(String id, String name) =>
      account.call('PATCH', '/v1/devices/$id', body: {'name': name});

  Future<void> forget(String id) => account.call('DELETE', '/v1/phones/$id');

  @override
  void dispose() {
    _gone = true;
    _beat?.cancel();
    _retry?.cancel();
    unawaited(_changes?.cancel());
    unawaited(_live?.close());
    if (_started) {
      account.removeListener(_accountChanged);
      GestureBinding.instance.pointerRouter.removeGlobalRoute(_touched);
      HardwareKeyboard.instance.removeHandler(_typed);
    }
    super.dispose();
  }
}
