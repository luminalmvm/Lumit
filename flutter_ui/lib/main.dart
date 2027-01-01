
import 'dart:async';
import 'dart:io' show File;

import 'package:flutter/foundation.dart' show kDebugMode, kIsWeb;
import 'package:flutter/material.dart';
import 'package:flutter_rust_bridge/flutter_rust_bridge_for_generated.dart'
    show RustStreamSink;
import 'package:lumit_flutter/data/expressions_metadata.dart';
import 'package:lumit_flutter/panels/effect_param_row_frb.dart';
import 'package:lumit_flutter/src/rust/api/cache.dart'
    show clearCache, clearVramCache;
import 'package:lumit_flutter/l10n/strings.dart';
import 'package:lumit_flutter/shell/about_window_frb.dart' show lumitVersion;
import 'package:lumit_flutter/shell/splash_window.dart';
import 'package:lumit_flutter/src/rust/api/connections.dart'
    show startComputers;
import 'package:lumit_flutter/src/rust/api/effect.dart'
    show BridgeScanProgress, BridgeScanStage, rescanPlugins;
import 'package:lumit_flutter/src/rust/api/export.dart' show exportQueueRestore;
import 'package:lumit_flutter/src/rust/api/system.dart' show prepareGraphics;
import 'package:lumit_flutter/src/rust/frb_generated.dart';
import 'package:lumit_flutter/state/install_site.dart';
import 'package:lumit_flutter/probe/perf_probe.dart';
import 'package:lumit_flutter/shell/app_shell.dart';
import 'package:lumit_flutter/shell/pop_out.dart';
import 'package:lumit_flutter/shell/startup_failure.dart';
import 'package:lumit_flutter/shell/steady_press.dart';
import 'package:lumit_flutter/state/app_state.dart';
import 'package:lumit_flutter/state/background.dart';
import 'package:lumit_flutter/state/bridge_trace.dart';
import 'package:lumit_flutter/state/faults.dart';
import 'package:lumit_flutter/state/files.dart'
    if (dart.library.js_interop) 'package:lumit_flutter/state/files_web.dart';
import 'package:lumit_flutter/state/platform.dart'
    if (dart.library.js_interop) 'package:lumit_flutter/state/platform_web.dart';
import 'package:lumit_flutter/state/preset_export.dart'
    show readExportSettings;
import 'package:lumit_flutter/state/ui_state.dart';
import 'package:lumit_flutter/state/updates.dart' show versionFromBootLine;
import 'package:lumit_flutter/theme/theme.dart' show AnimationLevel;
import 'package:lumit_flutter/state/usage_data.dart' show UsageData;
import 'package:lumit_flutter/state/workspace.dart'
    show onUnread, sayUnread;
import 'package:lumit_flutter/widgets/wave.dart';

// main.dart is the entry point and nothing else; the shell's parts live beside
// it and are re-exported here so every existing `main.dart` import still finds
// them.
export 'package:lumit_flutter/shell/app_shell.dart';
export 'package:lumit_flutter/state/app_state.dart';
export 'package:lumit_flutter/state/bridge_trace.dart';
export 'package:lumit_flutter/state/ui_state.dart';

Future<void> main(List<String> args) async {
  UsageData.launch.start();
  enablePopOut();
  LumitBinding.ensureInitialized();

  // Before anything that could fault. A widget whose build throws is
  // replaced by Flutter with a blank grey rectangle in a release build, and the
  // exception is printed to a console a windowed Windows build does not have —
  // so until this line existed, a broken panel and an empty one looked the
  // same and left nothing behind either way. See state/faults.dart.
  recordFaults();
  try {
    await _start(args);
  } catch (error, stack) {
    // The window is invisible until Flutter's first frame, and nothing before
    // `runApp` draws one — so anything thrown on the way up left Lumit as a
    // process in Task Manager and nothing on screen, with the message on a
    // standard error nobody has (reported against 0.3.0). Say what happened
    // instead: in a window, and — through the same recorder a faulting panel
    // uses — in the diagnostics file.
    recordFault('start-up failed: $error', stack);
    // The browser build's diagnostics file is in the page's memory, so the
    // console is where the reason can be read.
    if (kIsWeb) debugPrint('start-up failed: $error\n$stack');
    await BootSplash.handOver();
    runApp(StartupFailureApp('$error'));
  }
}

BootSplash? _splash;
({String step, String detail, double fraction})? _said;

void _say(String step, {String detail = '', required double fraction}) {
  _said = (step: step, detail: detail, fraction: fraction);
  _splash?.say(step, detail: detail, fraction: fraction);
}

Future<void> _start(List<String> args) async {
  // Sweep up after an update before anything else happens: delete the
  // version we have just replaced, now that nothing is holding its files, and
  // put it back if a swap was cut in half. Never throws and never blocks — a
  // tidying problem is not a reason for an editor not to open.
  // The browser build is never installed, so there is nothing to tidy.
  if (!kIsWeb) tidyAfterUpdate(InstallSite.detect());

  // The call tracer takes StackTrace.current on every bridge call, which is
  // debugging money a release build must not spend.
  // The parked measurement probe (docs/impl/ui-performance.md §6): when a
  // build is given LUMIT_PROBE_PROJECT, bridge calls are counted per gesture.
  final probeBridge =
      probeProjectPath.isEmpty ? null : CountingBridgeHandler();
  await BridgeLib.init(
      handler: kDebugMode ? CustomHandler() : probeBridge);
  // The browser build's files live in the engine, so they come after it.
  await installFiles();
  final graphics = prepareGraphics();
  if (kIsWeb) {
    if (!await graphics) throw l10n.webNoGraphicsCard;
  } else {
    unawaited(graphics);
  }
  unawaited(Wave.load());
  final state = LumitState();
  warnBeforeLeaving(() => state.unsavedNeedsAsking);
  // macOS says what a double-click or a clicked link asked for in an event,
  // not on the command line. What has come so far joins the arguments.
  args = [...args, ...await takeOpenRequests()];
  final fromArgs = projectPathFromArgs(args) ??
      (probeProjectPath.isEmpty ? null : probeProjectPath);
  // Only allocate the blank document and its render worker when opening into
  // an empty editor. A document launch starts the worker for that file.
  if (fromArgs == null) await state.newProject();
  // An invite link clicked in a browser starts Lumit with the link, and the
  // Shared project window opens on it once there is a window to open it in.
  state.launchInvite = inviteFromArgs(args);
  state.launchFiles = [
    for (final ending in ['.lfx', '.lumstyle', '.lumt'])
      ...filesFromArgs(args, ending),
  ];
  final ui = LumitUiState(state);
  faultTheme = () => ui.workspace.theme;
  await startComputers(chosen: ui.workspace.chosenPaths);
  // A double-clicked theme is in use before anything is drawn.
  await openPresetOrTheme(state, ui, args);
  // Up once the settings are read, so it speaks the person's language.
  var loaded = false;
  Future<void> showSplash() async {
    await Future<void>.delayed(const Duration(milliseconds: 250));
    if (loaded) return;
    _splash = await BootSplash.open(
        version: versionFromBootLine(lumitVersion()) ?? '',
        step: _said?.step ?? l10n.bootLoadingExtensions,
        theme: ui.workspace.themedSplash ? ui.workspace.theme : null,
        still: ui.workspace.animationLevel != AnimationLevel.all,
        pro: ui.profiles.current.account?.pro ?? false);
    if (_said case final said?) {
      _splash?.say(said.step, detail: said.detail, fraction: said.fraction);
    }
  }

  // Every plugin is in before anything opens, so a project never draws one as
  // missing because the scan had not reached it yet.
  final scan = _scanPlugins();
  unawaited(showSplash());
  unawaited(readExportSettings());
  if (!kIsWeb && probeProjectPath.isEmpty) unawaited(_restoreExports());
  await Future.wait([
    scan,
    ExpressionsMetadata.load(),
    ExpressionTextEditingController.initSyntaxHighlighting(),
  ]);
  loaded = true;
  _say(l10n.bootStartingUp, fraction: 1);
  // A document on the command line opens over the empty project. On failure
  // openProject posts its notice and the empty project stands — the same
  // degraded-but-alive behaviour as a failed File → Open.
  for (final argument in args) {
    if (argument.startsWith('--resolve-open=') ||
        argument.startsWith('--resolve-import=')) {
      state.launchResolve = args;
    }
  }
  if (fromArgs != null) {
    WidgetsBinding.instance.addPostFrameCallback((_) {
    unawaited(state.openProject(fromArgs, launch: true).whenComplete(() async {
      if (state.project == null) await state.newProject(ask: false, blank: true);
    }));
    });
  }
  // Where a new project's template is, which is the workspace's to say. The
  // project Lumit starts on is a new one too, unless something else was asked
  // for.
  state.projectTemplate = () =>
      ui.workspace.projectTemplate.isEmpty ? null : ui.workspace.projectTemplate;
  if (fromArgs == null && state.launchResolve == null && ui.workspace.projectTemplate.isNotEmpty) {
    unawaited(state.newProject(ask: false));
  }
  // The account and its sync, which a test never starts: nothing else at
  // start-up speaks to a server of Lumit's.
  unawaited(ui.profiles.start());
  // Lumit Pro's services. The browser build has no account and sends
  // nothing anywhere.
  if (!kIsWeb) {
    ui.reviews.start();
    ui.portfolio.start();
    ui.phones.start();
    ui.friendInvites.start();
    ui.library.start();
    ui.remoteExports.start();
  }
  // Closing the window into the tray, when Settings asks for it. The frames
  // held for the preview are given back meanwhile, nobody is looking at them.
  listenToRunner(hidden: () {
    clearCache();
    clearVramCache();
  }, reopen: () {
    final project = state.project;
    // Asking this writes out the edits still on their way to the journal,
    // which the next start offers back.
    project?.endedBadly();
    return project?.path();
  });
  unawaited(applyBackground(ui.workspace));
  WidgetsBinding.instance.addPostFrameCallback((_) async {
    if (!kIsWeb && Platform.isWindows && BootSplash.isUp) {
      await WidgetsBinding.instance.waitUntilFirstFrameRasterized
          .timeout(const Duration(seconds: 10), onTimeout: () {});
    }
    await BootSplash.handOver();
  });
  if (await scan) unawaited(ui.extensions.finishPlugins());
  // Somebody who double-clicked a `.lum` has already answered the welcome
  // screen's question, so it is not put to them.
  final plain = fromArgs == null &&
      state.launchResolve == null &&
      state.launchInvite == null &&
      state.launchFiles.isEmpty;
  runApp(LumitAppNew(state, ui, welcome: plain));
  if (plain) unawaited(state.offerNeverSaved());
  onUnread = (said) => state.postNotice(said, error: true);
  // The probe drives the measured gestures and writes its table, only when
  // asked for by the define — an ordinary build compiles all of it out of reach.
  if (probeProjectPath.isNotEmpty) startPerfProbe(state, ui, probeBridge);
}

Future<void> _restoreExports() async {
  if (await exportQueueRestore()) {
    sayUnread(File('queue-v1.json'), () => l10n.exportQueueReset);
  }
}

/// The one start-up plugin scan (docs/12 §2.6), saying on the splash which
/// bundle it is opening. A bundle that would not load is a line in the report
/// rather than anything the user is stopped by.
Future<bool> _scanPlugins() async {
  final progress = RustStreamSink<BridgeScanProgress>();
  StreamSubscription<BridgeScanProgress>? listening;
  try {
    // The sink has a stream only once the call has taken it.
    final scan = effectSchema
        .scanned(() => rescanPlugins(progress: progress, again: false));
    listening = progress.stream.listen(_sayScan, onError: (_) {});
    return (await scan).late_ > 0;
  } catch (_) {
    // A scan that failed found nothing, and Lumit runs without plugins.
  } finally {
    await listening?.cancel();
  }
  return false;
}

/// One step of the scan, as a line on the splash. The OFX bundles are most
/// of the wait, so they get most of the bar.
void _sayScan(BridgeScanProgress p) {
  final through =
      p.total == 0 ? 0.0 : (p.done + (p.effect.isEmpty ? 0 : 1)) / p.total;
  final detail = p.effect.isEmpty ? p.bundle : '${p.bundle} · ${p.effect}';
  switch (p.stage) {
    case BridgeScanStage.extensions:
      _say(l10n.bootLoadingExtensions, fraction: 0.05);
    case BridgeScanStage.effects:
      _say(l10n.bootLoadingPlugins,
          detail: detail, fraction: 0.1 + 0.75 * through);
    case BridgeScanStage.audio:
      _say(l10n.bootLoadingAudioPlugins,
          detail: detail, fraction: 0.85 + 0.15 * through);
  }
}
