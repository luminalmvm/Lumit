import '../panels/paste_attributes.dart';
import '../panels/transition_lane.dart';

import 'dart:async' show Timer, unawaited;
import 'dart:io';
import 'dart:ui' show ImageFilter;

import 'package:flutter/foundation.dart' show kIsWeb;
import 'package:flutter/gestures.dart' show GestureBinding;
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:lumit_flutter/l10n/strings.dart';
import 'package:lumit_flutter/panels/control_rows.dart' show addToControlsRow;
import 'package:lumit_flutter/panels/grade_actions.dart' show runGradeAction;
import 'package:lumit_flutter/panels/grade_clipboard.dart' show copyGrade, pasteGrade;
import 'package:lumit_flutter/panels/layer_fold_frb.dart'
    show laneKeyFrames, layerKeys;
import 'package:lumit_flutter/panels/noise_actions.dart'
    show learnSelectedNoise, toggleRemovedOnly;
import 'package:lumit_flutter/panels/panels_frb.dart';
import 'package:lumit_flutter/panels/timeline_extras_frb.dart';
import 'package:lumit_flutter/panels/timeline_group_row_frb.dart';
import 'package:lumit_flutter/panels/transcript_panel_frb.dart'
    show transcriptKeyOf;
import 'package:lumit_flutter/panels/viewer_camera.dart'
    show cameraFromView, cameraToView, isFlyKey;
import 'package:lumit_flutter/shell/ai_import_dialog.dart';
import 'package:lumit_flutter/shell/precompose_dialog_frb.dart';
import 'package:lumit_flutter/shell/dock_widget.dart';
import 'package:lumit_flutter/shell/first_run_frb.dart';
import 'package:lumit_flutter/shell/flowchart_frb.dart';
import 'package:lumit_flutter/shell/extension_install_frb.dart';
import 'package:lumit_flutter/shell/look_fade.dart';
import 'package:lumit_flutter/shell/style_import.dart';
import '../state/comp_time.dart' show frameAtTime, markersOf;
import '../state/export_session.dart';
import '../state/preset_export.dart' show readExportSettings;
import 'package:lumit_flutter/shell/fx_console_frb.dart'
    show lastKnownPointerPosition;
import 'package:lumit_flutter/shell/library_window.dart' show showLibrary;
import 'package:lumit_flutter/panels/retime_commands.dart' show holdHere, retimeTargets,
    retimeClips, speedGraphRow, toggleClipRetime;
import 'package:lumit_flutter/panels/template_place.dart'
    show installTemplateFiles;
import 'package:lumit_flutter/panels/caption_layers.dart'
    show stepToCaption;
import 'package:lumit_flutter/shell/menu_animation_frb.dart';
import 'package:lumit_flutter/shell/menu_bar_frb.dart';
import 'package:lumit_flutter/shell/menu_layer_frb.dart';
import 'package:lumit_flutter/shell/portfolio_window.dart'
    show portfolioOffered, showPortfolio;
import 'package:lumit_flutter/shell/over_budget_window.dart';
import 'package:lumit_flutter/shell/project_history_window.dart'
    show saveVersionFrb;
import 'package:lumit_flutter/shell/pro_window.dart' show showProWindow;
import 'package:lumit_flutter/shell/project_settings_frb.dart';
import 'package:lumit_flutter/shell/resolve_import.dart';
import 'package:lumit_flutter/shell/resolve_project.dart';
import 'package:lumit_flutter/shell/run_script_frb.dart'
    show installEventScripts;
import 'package:lumit_flutter/shell/settings_window_frb.dart';
import 'package:lumit_flutter/shell/share_dialog_frb.dart';
import 'package:lumit_flutter/shell/splash.dart';
import 'package:lumit_flutter/shell/activity.dart';
import 'package:lumit_flutter/shell/tool_bar_frb.dart';
import 'package:lumit_flutter/shell/tour_frb.dart';
import 'package:lumit_flutter/state/group_clock.dart';
import 'package:lumit_flutter/theme/style_sheet.dart';
import 'package:lumit_flutter/shell/unsaved_changes_frb.dart';
import 'package:lumit_flutter/shell/vector_export_frb.dart';
import 'package:lumit_flutter/shell/video_monitor.dart';
import 'package:lumit_flutter/shell/welcome_frb.dart';
import 'package:lumit_flutter/shell/window_drop_frb.dart';
import 'package:lumit_flutter/shell/window_frame.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart'
    show CompositionReference;
import 'package:lumit_flutter/src/rust/api/layer.dart' show BridgeLayerSwitch;
import 'package:lumit_flutter/src/rust/api/model.dart' show BridgeModelDisplay;
import 'package:lumit_flutter/src/rust/api/state.dart' show OpenProgress;
import 'package:lumit_flutter/state/dock.dart';
import 'package:lumit_flutter/state/drag_payloads.dart' show EffectDragData;
import '../state/effect_target.dart';
import 'package:lumit_flutter/state/keymap.dart' show KeymapState, chordText;
import 'package:lumit_flutter/state/pro_reminder.dart';
import 'package:lumit_flutter/state/settings.dart'
    show LoopMode, ToolBarPosition, effectiveUiScale;
import 'package:lumit_flutter/src/rust/api/keymap.dart';
import 'package:lumit_flutter/state/viewer_view.dart';
import 'package:lumit_flutter/state/app_state.dart';
import 'package:lumit_flutter/state/share.dart';
import 'package:lumit_flutter/state/template_library.dart'
    show TemplateUpdates;
import 'package:lumit_flutter/state/tools.dart' show ToolGroup;
import 'package:lumit_flutter/state/ui_state.dart';
import 'package:lumit_flutter/shell/usage_notice.dart';
import 'package:lumit_flutter/state/usage_data.dart' show UsageData;
import 'package:lumit_flutter/state/viewer_views.dart';
import 'package:lumit_flutter/state/window_backdrop.dart';
import 'package:lumit_flutter/theme/motion.dart';
import 'package:lumit_flutter/theme/theme.dart' show AnimationLevel;
import 'package:lumit_flutter/widgets/escape_ladder.dart';
import 'package:lumit_flutter/widgets/controls.dart';
import 'package:lumit_flutter/widgets/ui_scale.dart';
import 'package:provider/provider.dart';

class LumitAppNew extends StatelessWidget {
  final LumitState state;
  final LumitUiState uiState;

  /// Whether to open on the welcome screen. False when a project came
  /// in on the command line: that is already the answer the screen asks for.
  final bool welcome;

  const LumitAppNew(this.state, this.uiState, {super.key, this.welcome = true});

  @override
  Widget build(BuildContext context) {
    // WidgetsApp-level infrastructure only — no Material chrome
    // (docs/archive/flutter-port/04 "Why not Material chrome"): Material's own
    // greys show through wherever a panel does not paint.
    //
    // Told the language again whenever the settings change, so the interface
    // turns to read right to left, or back, as the language is picked.
    return LanguageChange(
      settings: uiState.workspace,
      locale: () => uiState.locale,
      child: ListenableBuilder(
      listenable: uiState.workspace,
      builder: (context, _) => MaterialApp(
      debugShowCheckedModeBanner: false,
      scrollBehavior: const HouseScrollBehavior(),
      // Lumit's own strings come from the `l10n` global rather than from
      // context (l10n/strings.dart); these delegates are still needed for the
      // parts of Flutter that do ask the tree — text selection menus, the
      // Material and Cupertino widgets under a dialogue, and the text direction
      // a right-to-left language would want.
      locale: uiState.locale,
      localizationsDelegates: Strings.localizationsDelegates,
      supportedLocales: Strings.supportedLocales,
      actions: {
        ...WidgetsApp.defaultActions,
        NextFocusIntent: _TabOnwards(),
        PreviousFocusIntent: _TabBack(),
        DirectionalFocusIntent: _ArrowOnwards(),
      },
      home: ChangeNotifierProvider.value(
        value: state,
        child: ChangeNotifierProvider.value(
          value: uiState,
          child: ListenableBuilder(
            listenable: uiState,
            builder: (context, _) => ThemeScope(
              theme: uiState.workspace.themeAt(
                  MediaQuery.devicePixelRatioOf(context) *
                      effectiveUiScale(uiState.workspace.interface.uiScale)),
              // The system's own "reduce motion" setting brings Lumit down to
              // Minimal, which keeps the short cues that say what happened.
              // Only Lumit's own None stills everything.
              animationLevel: MediaQuery.disableAnimationsOf(context) &&
                      uiState.workspace.animationLevel == AnimationLevel.all
                  ? AnimationLevel.minimal
                  : uiState.workspace.animationLevel,
              showTooltips: uiState.workspace.interface.showTooltips,
              wireStyle: uiState.workspace.interface.wireStyle,
              child: LookChange(
                  workspace: uiState.workspace,
                  child: _RoomPicture(
                  child: ColoredBox(
                  // Under Lantern the menu and toolbar bands sit on the room,
                  // the ground the cards stand in; the flat shapes keep the
                  // deepest surface.
                  color: !uiState.theme.tokens.roomed
                      ? uiState.theme.surface0
                      : WindowBackdrop.showing
                          ? WindowBackdrop.tint
                          : uiState.theme.room,
                  child: UiScaleView(
                    scale: uiState.workspace.interface.uiScale,
                    // Over the Overlay, so a dialogue's scrim never covers
                    // the way to close or minimise the window.
                    child: WindowFrame(
                      theme: uiState.theme,
                      child: Overlay(initialEntries: [
                        OverlayEntry(
                            builder: (context) => BootGate(welcome: welcome))
                      ]),
                    ),
                  ),
                ),
                ),
                ),
            ),
          ),
        ),
      ),
    )));
  }
}

class LanguageChange extends StatefulWidget {
  final Listenable settings;
  final Locale Function() locale;
  final Widget child;
  const LanguageChange(
      {super.key,
      required this.settings,
      required this.locale,
      required this.child});

  @override
  State<LanguageChange> createState() => _LanguageChangeState();
}

class _LanguageChangeState extends State<LanguageChange> {
  late Locale _locale;

  @override
  void initState() {
    super.initState();
    _locale = widget.locale();
    widget.settings.addListener(_changed);
  }

  @override
  void didUpdateWidget(LanguageChange old) {
    super.didUpdateWidget(old);
    if (old.settings == widget.settings) return;
    old.settings.removeListener(_changed);
    widget.settings.addListener(_changed);
  }

  @override
  void dispose() {
    widget.settings.removeListener(_changed);
    super.dispose();
  }

  void _changed() {
    final locale = widget.locale();
    if (locale == _locale) return;
    _locale = locale;
    context.visitChildElements(_again);
  }

  void _again(Element element) {
    element.markNeedsBuild();
    if (element is RenderObjectElement) element.renderObject.markNeedsPaint();
    element.visitChildren(_again);
  }

  @override
  Widget build(BuildContext context) => widget.child;
}

/// A style's room picture, under the whole window. The room colour is
/// see-through then, so the picture shows wherever the room is painted.
class _RoomPicture extends StatelessWidget {
  final Widget child;
  const _RoomPicture({required this.child});

  @override
  Widget build(BuildContext context) {
    ThemeScope.of(context);
    final style = StyleSheet.current;
    final path = style?.roomPicture;
    if (style == null || path == null || StyleSheet.solid) return child;
    Widget picture = Image.file(File(path), fit: BoxFit.cover);
    if (style.roomBlur > 0) {
      picture = ImageFiltered(
        imageFilter: ImageFilter.blur(
            sigmaX: style.roomBlur,
            sigmaY: style.roomBlur,
            tileMode: TileMode.clamp),
        child: picture,
      );
    }
    return Stack(
      fit: StackFit.expand,
      children: [RepaintBoundary(child: picture), child],
    );
  }
}

/// Whether Tab has somewhere to move on from: a control holding the focus, or
/// a window that is up. With neither it would pick the first control in the
/// application, the File menu, and a focused control keeps every shortcut.
bool get _tabMovesFocus {
  final focus = FocusManager.instance.primaryFocus;
  return lumitModalOpen || (focus != null && focus is! FocusScopeNode);
}

class _TabOnwards extends NextFocusAction {
  @override
  bool isEnabled(NextFocusIntent intent) => _tabMovesFocus;
}

class _TabBack extends PreviousFocusAction {
  @override
  bool isEnabled(PreviousFocusIntent intent) => _tabMovesFocus;
}

/// The arrow keys move the focus on the same terms as Tab. Otherwise an arrow
/// pressed over the Viewer, to nudge a layer, would also park the focus on a
/// button, and every key after it would be that button's.
class _ArrowOnwards extends DirectionalFocusAction {
  @override
  bool isEnabled(DirectionalFocusIntent intent) => _tabMovesFocus;
}

/// The welcome screen, and the shell behind it once it is done. The start-up
/// splash is a window of its own and is gone before this is built
/// (shell/splash_window.dart).
///
/// **Each of the two is the window in turn**, never a card floating over a
/// half-built application: the shell is not put in the tree until the user has
/// said how they want to start, so nothing of the application shows through,
/// no dialogue (the first-run question above all) can appear underneath, and
/// no panel starts asking the engine for pictures nobody can see yet.
class BootGate extends StatefulWidget {
  /// Whether to show the welcome screen. False when a `.lum` came in on the
  /// command line (somebody who double-clicked a project has already said what
  /// they want to open) and in the tests that drive the shell.
  final bool welcome;

  const BootGate({super.key, this.welcome = true});

  @override
  State<BootGate> createState() => _BootGateState();
}

class _BootGateState extends State<BootGate> {
  /// Whether the welcome screen is the window right now. Both answers have to
  /// agree: a `.lum` on the command line stands the screen down for this launch
  /// ([BootGate.welcome]), and Settings ▸ General stands it down for every
  /// launch. Read once, here, because the shell behind it is what the
  /// setting sends somebody to.
  late bool _welcoming;

  @override
  void initState() {
    super.initState();
    _welcoming = widget.welcome &&
        context.read<LumitUiState>().workspace.showWelcomeOnLaunch;
    // Up for the whole life of the window, so this is where unsaved changes
    // are asked about, and the scripts chosen in Settings run.
    installUnsavedQuestion(context);
    installAiImportQuestion(context);
    installEventScripts(context);
    // Something asked for while the welcome screen is up, a double-clicked
    // package above all, stands it down. The shell takes it as it starts.
    if (_welcoming) noticeOpenRequests(_standDown);
    context.read<LumitState>().leaveWelcome = _standDown;
  }

  void _standDown() {
    if (!mounted || !_welcoming) return;
    setState(() {
      _welcoming = false;
      _handovers++;
    });
  }

  /// How many times the window has changed hands: welcome to shell. The first
  /// is simply there, and the shell opens in its place (docs/15 §8).
  int _handovers = 0;

  @override
  Widget build(BuildContext context) {
    // Keyed by the handover, so each window mounts afresh and plays in once.
    // The one before it is gone at once: only what arrives is animated.
    return Entrance(
      key: ValueKey<int>(_handovers),
      spec: _handovers == 0
          ? MotionSpec.still
          : ThemeScope.of(context).motion.swap,
      child: _window(),
    );
  }

  Widget _window() {
    final theme = ThemeScope.of(context).theme;
    if (_welcoming) {
      return WindowDragStrip(
        theme: theme,
        child: Stack(fit: StackFit.expand, children: [
          WelcomeScreenFrb(onDone: _standDown),
          const _OpeningCard(),
          const PositionedDirectional(
              end: 14, bottom: 28, child: NoticeCorner()),
        ]),
      );
    }
    return const LumitAppView();
  }
}

class _OpeningCard extends StatelessWidget {
  const _OpeningCard();

  @override
  Widget build(BuildContext context) {
    final state = context.read<LumitState>();
    return ValueListenableBuilder<bool>(
      valueListenable: state.opening,
      builder: (context, opening, _) => opening
          ? ValueListenableBuilder<OpenProgress?>(
              valueListenable: state.openProgress,
              // Null is the sweep, for a job that says nothing about how
              // far it has got.
              builder: (context, progress, _) =>
                  ValueListenableBuilder<VoidCallback?>(
                valueListenable: state.openCancel,
                builder: (context, cancel, _) => OpeningOverlay(
                  label: progress == null
                      ? null
                      : openPhaseLabel(progress.phase),
                  fraction: progress?.fraction,
                  onCancel: cancel,
                  cancelLabel:
                      state.openIsImport ? l10n.cancelImport : null,
                ),
              ),
            )
          : const SizedBox.shrink(),
    );
  }
}

class LumitAppView extends StatefulWidget {
  const LumitAppView({super.key});

  @override
  State<LumitAppView> createState() => _LumitAppViewState();
}

class _LumitAppViewState extends State<LumitAppView> {
  VoidCallback? _escapeRelease;

  VoidCallback? _viewEscapeRelease;

  @override
  void initState() {
    super.initState();
    // Shortcuts are handled GLOBALLY, not through the focus tree. Every menu,
    // popup and palette lives in the Overlay outside this view's scope, so
    // any of them could walk focus away and never bring it back — and every
    // shortcut died until something was clicked (the space bar's recurring
    // funeral). A hardware-keyboard handler fires wherever focus is; the
    // focused-text-field guard inside _onKey keeps typing safe.
    HardwareKeyboard.instance.addHandler(_handleKey);
    FocusManager.instance.addEarlyKeyEventHandler(_afterStop);
    FocusManager.instance.addEarlyKeyEventHandler(leaveToInputMethod);
    // A pane filling the window is a full-window surface, so Escape puts the
    // arrangement back — above the selection rung, and below a dialogue over
    // the top of it (docs/07 §14.1).
    _escapeRelease = EscapeLadder.register(EscapeRung.dialog, () {
      final ui = context.read<LumitUiState>();
      if (ui.maximisedPane.value == null) return false;
      ui.maximisedPane.value = null;
      return true;
    });
    // Escape switches the Viewer back to its last 3D view, After Effects'
    // key, on the lowest rung: a menu, a drag or a selection takes it first,
    // and a field being typed in keeps it.
    _viewEscapeRelease = EscapeLadder.register(EscapeRung.view, () {
      final ui = context.read<LumitUiState>();
      final focused = FocusManager.instance.primaryFocus?.context;
      if (ui.activePanel != Panel.viewer ||
          lumitModalOpen ||
          ui.keymap.rawChordFor('viewer.3d.last') != 'Escape' ||
          (focused != null &&
              (focused.widget is EditableText ||
                  focused.findAncestorWidgetOfExactType<EditableText>() !=
                      null))) {
        return false;
      }
      return ui.switchToLastView();
    });
    // The pointer is tracked globally too, not through the widget tree: the
    // Ctrl+Space console opens at the mouse, a key event carries no position,
    // and a widget `Listener` misses everywhere no widget claims the hit (the
    // Viewer's texture, above all). One field write per event — no setState, no
    // bridge.
    GestureBinding.instance.pointerRouter.addGlobalRoute(_trackPointer);
    // A Lumit document copied while this window was away — in another Lumit
    // window, most of all — is picked up when the window comes back, so
    // Paste is live rather than greyed over something that is genuinely there.
    _clipboardWatch = AppLifecycleListener(
      onShow: () => context.read<LumitUiState>().adoptSystemClipboard(),
      onRestart: () => context.read<LumitUiState>().adoptSystemClipboard(),
      onResume: () {
        final ui = context.read<LumitUiState>();
        ui.workspace.refreshFromDisk();
        ui.adoptSystemClipboard();
        unawaited(readExportSettings());
      },
    );
    // The first-run questions, after the first frame so there is an
    // Overlay to put them in. They ask nothing on any later launch.
    WidgetsBinding.instance.addPostFrameCallback((_) {
      UsageData.launch.stop();
      if (!mounted) return;
      final ui = context.read<LumitUiState>();
      maybeShowFirstRunFrb(context, ui.workspace,
              keymap: ui.keymap, usage: ui.usage)
          .then((_) async {
        // The update check follows the questions rather than racing them:
        // the setup screen is where somebody may have just switched it off.
        ui.maybeCheckForUpdates();
        // Every launch, whichever icon was asked for: Windows keeps the
        // picture a pinned shortcut had before an update changed the icon,
        // until it is told to look again.
        ui.applyAppIcon();
        if (!mounted) return;
        await maybeShowUsageNotice(context, ui.workspace);
        ui.maybeSendUsage();
        // And the tour follows them too, in the look just chosen. Like the
        // questions it opens by itself once.
        if (!mounted) return;
        // Somebody who clicked an invite link came to join, and the tour
        // waits for a launch that is about nothing else.
        final app = context.read<LumitState>();
        final resolve = app.launchResolve;
        if (resolve != null) {
          app.launchResolve = null;
          unawaited(_openAsked(resolve));
          return;
        }
        final invite = app.launchInvite;
        if (invite != null) {
          app.launchInvite = null;
          showShareFrb(context, app, invite: invite);
          return;
        }
        if (app.launchFiles case final files when files.isNotEmpty) {
          app.launchFiles = const [];
          await _takeIn(files);
          return;
        }
        maybeShowTourFrb(context, app, ui);
      });
    });
    _share = context.read<LumitState>().share..addListener(_offerConflicts);
    TemplateUpdates.of(context.read<LumitState>(), context.read<LumitUiState>());
    listenForOpenRequests(_openAsked);
    context.read<LumitUiState>().friendInvites.onNew = (invite) {
      if (!mounted) return;
      final app = context.read<LumitState>();
      app.postNotice(
          l10n.friendInviteNotice(invite.from.name, invite.text.project),
          sticky: true,
          action: l10n.friendInviteOpen,
          onTap: () => showShareFrb(context, app));
    };
    context.read<LumitUiState>().onFrameOverBudget = (over) {
      if (mounted) {
        showFrameOverBudget(context, context.read<LumitState>(), over);
      }
    };
    _proReminder = scheduleProReminder(
        context.read<LumitState>(), context.read<LumitUiState>(), () {
      if (mounted) unawaited(showProWindow(context));
    });
  }

  Timer? _proReminder;

  /// A project, an extension package, a style, a preset, a theme or a
  /// graphics template double-clicked, or an invite link clicked in a browser, while Lumit is
  /// running. On macOS all of them come to this Lumit. Elsewhere all but a
  /// project and a link always do, and those two when it is kept running in
  /// the background. They are opened as File ▸ Open, the install window,
  /// Import style, [openPresetOrTheme], [installTemplateFiles] and the Shared
  /// project window would.
  Future<void> _openAsked(List<String> asked) async {
    if (!mounted) return;
    final app = context.read<LumitState>();
    for (final argument in asked) {
      if (argument.startsWith('--resolve-import=')) {
        unawaited(importResolveSelection(app, context.read<LumitUiState>(),
            argument.substring('--resolve-import='.length), context: context));
        return;
      }
      if (!argument.startsWith('--resolve-open=')) continue;
      String? option(String prefix) => asked
          .where((s) => s.startsWith(prefix))
          .map((s) => s.substring(prefix.length))
          .firstOrNull;
      try {
        final project = await locateResolveProject(
            app,
            option('--resolve-path=') ?? projectPathFromArgs(asked),
            option('--resolve-project='),
            context: context);
        if (!mounted || project == null) return;
        if (!sameResolveProject(app.project?.path(), project)) {
          await app.openProject(project);
          if (!mounted || !sameResolveProject(app.project?.path(), project)) {
            return;
          }
        }
        final name = argument.substring(argument.indexOf('=') + 1);
        if (name.isEmpty) return;
        final matches = app
            .comps()
            .where((c) => c.$1.internalid.toString() == name || c.$2 == name)
            .toList();
        if (matches.length != 1) {
          app.postNotice(l10n.resolveCompNotFound, error: true);
          return;
        }
        final comp = matches.single.$1;
        context.read<LumitUiState>().setSelectedComp(comp);
      } catch (error) {
        app.postNotice(l10n.resolveLinkFailed(resolveErrorText(error)),
            error: true);
      }
      return;
    }
    final project = projectPathFromArgs(asked);
    if (project != null) app.openWhenFree(project);
    openPresetOrTheme(app, context.read<LumitUiState>(), asked);
    _takeIn(asked);
    final invite = inviteFromArgs(asked);
    if (invite != null) showShareFrb(context, app, invite: invite);
  }

  Future<void> _takeIn(List<String> asked) async {
    final app = context.read<LumitState>();
    final ui = context.read<LumitUiState>();
    for (final package in filesFromArgs(asked, '.lfx')) {
      if (!mounted) return;
      await installExtensionPackage(context, app, ui.extensions, package);
    }
    for (final style in filesFromArgs(asked, '.lumstyle')) {
      if (!mounted) return;
      await importStyle(context, app, ui, style);
    }
    if (!mounted) return;
    await installTemplateFiles(context, app, ui, filesFromArgs(asked, '.lumt'));
  }

  AppLifecycleListener? _clipboardWatch;

  late final ShareState _share;

  int _held = 0;

  /// Conflicts a merge has just left open their window by themselves. Not
  /// over another window: the status line carries the count until then.
  void _offerConflicts() {
    final fresh = _held == 0 && _share.held > 0;
    _held = _share.held;
    if (fresh && mounted && !lumitModalOpen) {
      showShareConflictsFrb(context, context.read<LumitState>());
    }
    // Someone has asked this computer to export for them. Asked one at a
    // time, and each only once: answering takes it off the list.
    if (_share.exportAsks.isNotEmpty && mounted && !_asking) {
      _asking = true;
      showExportAskFrb(
              context, context.read<LumitState>(), _share.exportAsks.first)
          .whenComplete(() {
        _asking = false;
        if (mounted) _offerConflicts();
      });
    }
  }

  bool _asking = false;

  @override
  void dispose() {
    _share.removeListener(_offerConflicts);
    _proReminder?.cancel();
    HardwareKeyboard.instance.removeHandler(_handleKey);
    FocusManager.instance.removeEarlyKeyEventHandler(_afterStop);
    FocusManager.instance.removeEarlyKeyEventHandler(leaveToInputMethod);
    GestureBinding.instance.pointerRouter.removeGlobalRoute(_trackPointer);
    _escapeRelease?.call();
    _viewEscapeRelease?.call();
    _clipboardWatch?.dispose();
    super.dispose();
  }

  KeyEventResult _afterStop(KeyEvent event) =>
      mounted &&
              identical(event, context.read<LumitUiState>().keymap.stoppedBy)
          ? KeyEventResult.handled
          : KeyEventResult.ignored;

  void _trackPointer(PointerEvent event) {
    if (event is PointerHoverEvent ||
        event is PointerMoveEvent ||
        event is PointerDownEvent) {
      lastKnownPointerPosition = event.position;
    }
  }

  bool _handleKey(KeyEvent event) {
    if (!mounted) return false;
    // The overlay swallows the pointer; keys are routed globally rather than
    // through the tree, so they have to be swallowed here. A command aimed at
    // the document being replaced has nothing left to run against, and one
    // aimed at a document being worked on would race the job doing it.
    final app = context.read<LumitState>();
    // A camera's wheel run still open is closed before any command can
    // land inside it.
    if (event is KeyDownEvent) app.settleHistory(typing: false, moving: false);
    if (app.opening.value || app.busy.value != null) return true;
    return _onKey(
            context.read<LumitState>(), context.read<LumitUiState>(), event) ==
        KeyEventResult.handled;
  }

  @override
  Widget build(BuildContext context) {
    var uiState = context.watch<LumitUiState>();
    final state = context.watch<LumitState>();

    // The scope stays for the text fields: when one gives focus up, focus
    // falls back to the enclosing scope rather than to nothing.
    return FocusScope(
      autofocus: true,
      child: Stack(children: [
        WindowDropFrb(child: _shell(uiState, state)),
        // Over everything while a document is being read (see OpeningOverlay):
        // the shell behind it is still the previous project and swaps in one go.
        const _OpeningCard(),
        // The same card for a job working on the document that is already open
        // — beat detection, packing the project. The two never overlap: nothing can be started
        // against a document that is still being read.
        BusyOverlay(
            busy: state.busy,
            progress: state.busyProgress,
            cancel: state.busyCancel,
            cancelLabel: state.busyCancelLabel),
      ]),
    );
  }

  Widget _shell(LumitUiState uiState, LumitState state) {
    final dock = VideoMonitorHost(
      child: DockWidget(
        root: uiState.split,
        buildPanel: buildPanelBodyFrb,
        onLayoutChanged: uiState.saveLayout,
        activePanel: uiState.activePane,
        maximised: uiState.maximisedPane,
        uiScale: uiState.workspace.interface.uiScale,
      ),
    );
    // Toolbar position Left: the tools go on a rail flush to the window's
    // left edge, and the menu bar's line carries the options and the
    // workspace strip, so the strip above the dock is not mounted at all.
    // The dock keeps its own inset either way.
    final rail = uiState.workspace.interface.toolBarPosition ==
        ToolBarPosition.left;
    return ActivityHost(
        child: Stack(children: [
      Column(
      children: [
        LumitMenuBarFrb(app: state),
        if (!rail) const LumitToolBarFrb(),
        // A row with or without the rail, so the dock stays where it is when
        // a style brings the rail or takes it away. Moved, it would be built
        // afresh: its panels' state lost, its floating windows shut and
        // opened again.
        Expanded(
          child: Row(
            textDirection: TextDirection.ltr,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              if (rail) const LumitToolRailFrb(),
              Expanded(child: dock),
            ],
          ),
        ),
      ],
      ),
      PositionedDirectional(
        end: 14,
        bottom: 28,
        child: const NoticeCorner(),
      ),
    ]));
  }

  /// Which keymap context the focused panel is. Panels with no bindings of
  /// their own resolve to `Global`, which is also the fallback for every other
  /// context, so nothing is lost by the mapping being partial.
  BridgeKeyContext _contextOf(LumitUiState ui, Panel? panel) =>
      switch (panel) {
        Panel.project => BridgeKeyContext.project,
        // A Viewer looking at a file is the Cut arrangement's source side, so
        // I and O mark there.
        Panel.viewer => ui.views.active?.mode == ViewMode.footage
            ? BridgeKeyContext.cut
            : BridgeKeyContext.viewer,
        // Both tables answer to the Timeline's keys: the razor, the split and
        // the transport come from there, and the Audio timeline is a timeline.
        Panel.timeline => BridgeKeyContext.timeline,
        Panel.cutTimeline || Panel.audioTimeline => BridgeKeyContext.cut,
        Panel.transcript => BridgeKeyContext.transcript,
        Panel.effectControls => BridgeKeyContext.effects,
        Panel.graph => BridgeKeyContext.nodes,
        Panel.captions => BridgeKeyContext.captions,
        Panel.grade ||
        Panel.gradeNodes ||
        Panel.shots ||
        Panel.gallery =>
          BridgeKeyContext.colour,
        Panel.mixer => BridgeKeyContext.mixer,
        _ => BridgeKeyContext.global,
      };

  /// A camera tool in hand over the Viewer gets After Effects' F and
  /// Ctrl+Shift+F for Look at, ahead of what the keys mean elsewhere, and so
  /// does a 3D view or viewport in front, which also frames everything on
  /// Shift+F.
  String? _cameraLook(LumitUiState ui, KeyEvent event) {
    final viewport = ui.isViewport(ui.activeViewId) ||
        ui.viewPoseOf(ui.activeViewId) != null;
    if ((ui.tools.tool.group != ToolGroup.camera && !viewport) ||
        ui.activePanel != Panel.viewer) {
      return null;
    }
    final look = ui.keymap.actionFor(BridgeKeyContext.tools, event);
    if (look == 'viewer.3d.frame.all') {
      return viewport ? 'viewer.3d.look.all' : null;
    }
    return look != null && look.startsWith('viewer.3d.look.') ? look : null;
  }

  bool _leftValueBox(LumitUiState ui, KeyEvent event) {
    final focus = FocusManager.instance.primaryFocus;
    final keys = HardwareKeyboard.instance;
    if (focus is! ValueEditorFocusNode ||
        event is! KeyDownEvent ||
        keys.isControlPressed ||
        keys.isMetaPressed ||
        keys.isAltPressed ||
        RegExp(r'^[0-9.+\-*/() ]?$').hasMatch(event.character ?? '')) {
      return false;
    }
    final action = ui.keymap.actionFor(_contextOf(ui, ui.activePanel), event);
    if (action != 'playback.layer.in' && action != 'playback.layer.out') {
      return false;
    }
    focus.leave();
    return true;
  }

  bool _saves(LumitUiState ui, KeyEvent event) {
    final keys = HardwareKeyboard.instance;
    return (keys.isControlPressed || keys.isMetaPressed) &&
        ui.keymap.actionFor(_contextOf(ui, ui.activePanel), event) ==
            'file.save';
  }

  /// The keyboard shortcuts, restored from the shell the port replaced.
  ///
  /// Only the ones whose engine calls exist on this bridge; the rest are on the
  /// menus. A field with focus is left alone, or every letter typed into a
  /// layer name would also be a command.
  KeyEventResult _onKey(LumitState state, LumitUiState ui, KeyEvent event) {
    if (event is! KeyDownEvent && event is! KeyRepeatEvent) {
      return KeyEventResult.ignored;
    }
    // A 3D viewport in flight has the keys to itself, and the fly keys are
    // its while the right button is down in one.
    if (ui.cameraFlying || (ui.flyKeysArmed && isFlyKey(event.physicalKey))) {
      return KeyEventResult.handled;
    }
    // A modal surface is up — a dialogue, or the FX console: its keys
    // are its own, exactly as the panels' handlers already treat it.
    // Without this, a keystroke aimed at the console's search box also ran
    // whatever shell command it happened to spell.
    if (lumitModalOpen) return KeyEventResult.ignored;
    // A field with focus keeps its keys, or typing a layer name would also run
    // commands. The focused context's own widget is the `Focus` that
    // `EditableText` builds, not the `EditableText` — so the check has to look
    // up the tree.
    final focused = FocusManager.instance.primaryFocus?.context;
    if (focused != null &&
        (focused.widget is EditableText ||
            focused.findAncestorWidgetOfExactType<EditableText>() != null) &&
        !_saves(ui, event) &&
        !_leftValueBox(ui, event)) {
      return KeyEventResult.ignored;
    }
    // A focused house control (a dialog's OK button, a tabbed-to checkbox)
    // keeps its keys the same way a text field does: Enter or Space there
    // presses the control, and must not also run a panel command underneath
    // it.
    if (FocusManager.instance.primaryFocus is ControlFocusNode &&
        !_saves(ui, event)) {
      return KeyEventResult.ignored;
    }

    // A path under way with the Pen keeps undo, redo, Backspace and Enter.
    if (ui.penKeys.any((takes) => takes(event))) return KeyEventResult.handled;

    if (ui.activePanel == Panel.transcript && transcriptKeyOf(event) != null) {
      return KeyEventResult.ignored;
    }

    final project = state.project;
    final comp = ui.selectedComp;

    final timeline = ui.timelineShortcuts[ui.activePanel]?.call(event);
    if (timeline != null && timeline.handled) {
      if (event is KeyDownEvent && timeline.action != null) {
        ui.usage.count('command', timeline.action!);
      }
      return KeyEventResult.handled;
    }
    var action = timeline != null
        ? timeline.action
        : _cameraLook(ui, event) ??
            ui.keymap.actionFor(_contextOf(ui, ui.activePanel), event);
    if (action == null) {
      // The Tools context is a context no panel *is* (docs/07 §15 scopes it to
      // the toolbar, not to a pane), so it is asked for separately and only
      // once the focused panel and the app-wide table have both declined.
      // That ordering is what keeps a panel free to claim a letter a tool also
      // uses — `C` cuts a clip in the Timeline and arms the razor everywhere
      // else — without either binding having to know about the other.
      final tool = ui.keymap.actionFor(BridgeKeyContext.tools, event);
      if (tool != null && ui.tools.handleAction(tool)) {
        if (event is KeyDownEvent) ui.usage.count('command', tool);
        return KeyEventResult.handled;
      }
      // **Panels** is the other one, and for the same reason: its three
      // bindings are about moving *between* panels, so scoping them to one
      // would make them unreachable from every other. Asked last, so a panel
      // that binds `Ctrl+F` for itself one day would still win where it is
      // focused. The engine falls back to Global from here too, which the
      // first lookup has already covered, so nothing can be dispatched twice.
      action = ui.keymap.actionFor(BridgeKeyContext.panels, event);
      if (action == null) return KeyEventResult.ignored;
    }
    // A tool action can also arrive from the primary lookup, if someone rebinds
    // one into a context a panel is. Same handler either way.
    if (ui.tools.handleAction(action)) {
      if (event is KeyDownEvent) ui.usage.count('command', action);
      return KeyEventResult.handled;
    }
    if (event is KeyRepeatEvent && _pressedOnce(action)) {
      return KeyEventResult.handled;
    }
    // The source side keeps its own time, so with it in front the transport
    // keys play and step the clip and leave the composition alone.
    final front = ui.views.active;
    if (ui.activePanel == Panel.viewer &&
        front != null &&
        front.mode == ViewMode.footage &&
        ui.driveSource(front, action)) {
      return KeyEventResult.handled;
    }
    // Multicam keys, from the Cut timeline or either side of the Viewer. A
    // digit with no multicam clip under the playhead goes to its marker.
    if (action.startsWith('multicam.')) {
      if (ui.multicam.handle(action)) return KeyEventResult.handled;
      if (!action.startsWith('multicam.cut.')) return KeyEventResult.ignored;
      action = 'marker.goto.${action.substring('multicam.cut.'.length)}';
    }

    var handled = true;
    switch (action) {
      case 'edit.redo':
        state.redo();
      case 'edit.undo':
        state.undo();
      case 'playback.toggle':
        ui.togglePlay();
      case 'playback.frame.prev':
        ui.stepFrame(-1);
      case 'playback.frame.next':
        ui.stepFrame(1);
      // `J` and `L` shuttle: each press is one step along the ladder. A held
      // key is one press, or its repeats would run straight to the top.
      case 'playback.shuttle.reverse' ||
            'playback.shuttle.forward' ||
            'playback.shuttle.fine.reverse' ||
            'playback.shuttle.fine.forward':
        if (event is KeyDownEvent) {
          ui.shuttle(action.endsWith('forward') ? 1 : -1,
              fine: action.startsWith('playback.shuttle.fine.'));
        }
      // `K` stops the transport the way Space does, and is left for anything
      // else that wants it when nothing is playing.
      case 'playback.shuttle.pause':
        if (ui.playing.value) {
          ui.stopPlayback();
        } else {
          handled = false;
        }
      case KeymapState.stopInPlace:
        if (ui.playing.value) {
          ui.keymap.stoppedBy = event;
          ui.stopPlayback(restorePlayhead: false);
          ui.requestFrame();
        } else if (ui.sourcePlaying.value) {
          ui.keymap.stoppedBy = event;
          ui.sourceStop?.call();
        } else {
          handled = false;
        }
      // `,` and `.` go to the keyframe either side of the playhead, and with
      // Ctrl to the edit point: on the selected layers, or on every layer when
      // none is selected. Found the way a property's own arrows find theirs,
      // by frame and never the one the playhead is on.
      case 'keyframe.prev' ||
            'keyframe.next' ||
            'edit.point.prev' ||
            'edit.point.next':
        final ids = ui.selectedLayerIds;
        final before = action.endsWith('prev');
        final at = ui.playheadFrame.value;
        int? to;
        void stopAt(int frame) {
          if (frame < 0 || frame >= ui.model.durationFrames) return;
          if (before ? frame >= at : frame <= at) return;
          if (to == null || (before ? frame > to! : frame < to!)) to = frame;
        }

        final keyed = action.startsWith('keyframe');
        if (keyed && comp != null) {
          for (final marker in markersOf(comp)) {
            if (!marker.isBeat) stopAt(frameAtTime(comp, marker.time));
          }
          final work = ui.model.heldWorkArea;
          if (!ui.isCutEditing && !work.whole) {
            stopAt(work.start);
            stopAt(work.end - 1);
          }
        }
        for (final entry in ui.model.layers) {
          if (ids.isNotEmpty && !ids.contains(entry.layer.internallayerId)) {
            continue;
          }
          final frames = keyed
              ? [
                  for (final key in layerKeys(
                    entry: entry,
                    hasAudio: ui.model.media.hasAudio(entry),
                  ))
                    for (final at in laneKeyFrames([key], ui.model.fps,
                        onClock(compOfLayer(entry.layer), entry.layer)))
                      (at + 1e-6).floor(),
                ]
              : [
                  for (final clip in entry.layer.getClips())
                    for (final edge in [clip.startFrame, clip.endFrame])
                      compFrameOf(entry.layer, edge, near: at),
                ];
          frames.forEach(stopAt);
          if (keyed) {
            for (final marker in entry.info.markers) {
              stopAt(compFrameOf(entry.layer, marker.frame, near: at));
            }
          }
        }
        if (to == null) {
          handled = false;
        } else {
          ui.scrubTo(to!);
        }
      case 'playback.comp.start':
        ui.scrubTo(0);
      case 'playback.loop.toggle':
        ui.workspace.setLoopMode(
            ui.workspace.performance.loop == LoopMode.once
                ? LoopMode.workArea
                : LoopMode.once);
      case 'playback.comp.end':
        final last = (comp?.durationFrames() ?? 1) - 1;
        ui.scrubTo(last < 0 ? 0 : last);
      case 'playback.frame.prev10':
        ui.stepFrame(-10);
      case 'playback.frame.next10':
        ui.stepFrame(10);
      // The ends of the work area (Shift+Home / Shift+End). A comp nobody has
      // narrowed reads as the whole comp, so the pair always has
      // somewhere to go — the same rule B and N set it by.
      case 'playback.workarea.start' || 'playback.workarea.end':
        if (comp == null) {
          handled = false;
        } else {
          final selection = ui.activeCutTimeSelection;
          final work = ui.isCutEditing ? null : comp.getWorkArea();
          final start = action.endsWith('start');
          final last = comp.durationFrames() - 1;
          if (selection != null) {
            ui.scrubTo(_endFrame(selection.start, selection.end, last,
                start: start));
          } else if (work == null) {
            ui.scrubTo(start ? 0 : (last < 0 ? 0 : last));
          } else {
            ui.scrubTo(_endFrame(comp.frameAtTime(time: work.inPoint),
                comp.frameAtTime(time: work.outPoint), last,
                start: start));
          }
        }
      // The ends of the selected layer's bar (`I` and `O`). From the read
      // model, which already holds both in composition frames — the same pair
      // the Timeline draws the bar between.
      case 'playback.layer.in' || 'playback.layer.out':
        final ids = ui.selectedLayerIds;
        final entry = ids.isEmpty
            ? null
            : ui.model.layers
                .where((e) => ids.contains(e.layer.internallayerId) && e.info.hasTimelineSpan)
                .firstOrNull;
        if (entry == null) {
          handled = false;
        } else {
          final (from, to) = shownEnds(entry, ui.model.fps);
          ui.scrubTo(_endFrame(from.ceil(), to.ceil(),
              (comp?.durationFrames() ?? 1) - 1,
              start: action == 'playback.layer.in'));
        }
      case 'layer.retime.hold':
        holdHere(context, ui);
      case 'layer.retime.speed':
        final show = speedGraphRow(context, ui);
        if (show == null) {
          handled = false;
        } else {
          show();
        }
      case 'layer.retime.ramp':
        final ramp = rampRow(context, ui);
        if (ramp == null) {
          handled = false;
        } else {
          ramp();
        }
      case 'effect.apply.last':
        final layers = ui.selectedLayers.value;
        final last = EffectDragData.last;
        if (layers.isEmpty || last == null) {
          handled = false;
        } else {
          addEffectToLayers(state, ui, layers, last);
        }
      case 'effect.remove.all':
        final targets = selectedEffectTargets(ui, ui.selectedLayers.value);
        if (targets.isEmpty) {
          handled = false;
        } else {
          removeAllEffects(state, ui, targets);
        }
      case 'effect.learn':
        handled = learnSelectedNoise(ui);
      case 'effect.listen':
        handled = toggleRemovedOnly(ui);
      case 'layer.retime.enable':
        // Give the selected layer a Retime, or take it away again (docs/04
        // §12). On installs the identity map, so the picture does not move —
        // it just gains a row above Transform to key. Ctrl+Alt+T by default:
        // AE's own Time Remap chord, and one Windows cannot steal.
        // The Composition menu carries the command too.
        final retimeClipsPicked = retimeClips(ui);
        final layer = ui.selectedLayer.value;
        if (retimeClipsPicked.isNotEmpty) {
          toggleClipRetime(context, retimeClipsPicked,
              retimeClipsPicked.any((item) => !item.clip.retimed));
        } else if (layer == null || !retimeTargets(ui).any((e) => e.layer == layer && !e.info.switches.locked)) {
          handled = false;
        } else {
          state.toggleRetime(layer);
        }
      case 'layer.new.light.point' ||
            'layer.new.solid' ||
            'layer.new.audio' ||
            'layer.new.bus' ||
            'layer.new.sequence' ||
            'layer.new.text' ||
            'layer.new.camera' ||
            'layer.new.adjustment' ||
            'layer.new.null' ||
            'layer.new.particles' ||
            'layer.new.smoke' ||
            'layer.new.cloud' ||
            'layer.new.card':
        if (comp == null) {
          handled = false;
        } else {
          newLayerFrb(context, ui, comp, action);
        }
      // The Viewer's own magnification and preview resolution (docs/07 §2.2,
      // §15). Both are asked for rather than done here: the magnification
      // belongs to the Viewer panel, and the resolution is a number every
      // render request already carries.
      case 'viewer.zoom.in':
        ui.requestViewerZoom(ViewerZoomCommand.zoomIn);
      case 'viewer.zoom.out':
        ui.requestViewerZoom(ViewerZoomCommand.zoomOut);
      case 'viewer.zoom.fit':
        ui.requestViewerZoom(ViewerZoomCommand.fit);
      case 'viewer.res.full':
        ui.setPreviewResolution(PreviewResolution.full);
      case 'viewer.res.half':
        ui.setPreviewResolution(PreviewResolution.half);
      case 'viewer.res.quarter':
        ui.setPreviewResolution(PreviewResolution.quarter);
      // `Ctrl+R` puts the rulers up and takes them down (§15's table).
      // Per comp, like every other mark over the picture.
      case 'viewer.guides.toggle':
        ui.setViewerOverlays(guides: !ui.viewerOverlays.guides);
      case 'viewer.rulers.toggle':
        ui.setViewerOverlays(rulers: !ui.viewerOverlays.rulers);
      // And `Ctrl+'` the **transparency** grid — the checkerboard behind the
      // picture, which is what §15's table gives this chord to. The grid drawn
      // *over* the picture is the View menu's Show grid and has no chord.
      case 'viewer.grid.toggle':
        ui.setViewerGrid(!ui.viewerGrid);
      // Several views (docs/impl/multi-viewer.md §5). Each of these acts on
      // the Viewer pane the keyboard is pointed at, or the first one in the
      // arrangement when the focus is somewhere else.
      case 'viewer.new':
        ui.addViewerPanel();
      case 'viewer.new.viewport':
        ui.addViewportPanel();
      case 'viewer.view.next':
        ui.views.cycle(1);
        ui.frontView(ui.views.activeId ?? '');
      case 'viewer.view.prev':
        ui.views.cycle(-1);
        ui.frontView(ui.views.activeId ?? '');
      case 'viewer.lock.toggle':
        final view = ui.views.active;
        if (view == null) {
          handled = false;
        } else {
          ui.setViewLocked(view.id, !view.locked);
        }
      case 'viewer.layout.one':
        handled = ui.setViewerLayout(ViewLayout.one);
      case 'viewer.layout.two':
        handled = ui.setViewerLayout(ViewLayout.twoAcross);
      case 'viewer.layout.four':
        handled = ui.setViewerLayout(ViewLayout.four);
      case 'viewer.layout.orientation':
        handled = ui.turnViewerLayout();
      case 'viewer.cinema':
        ui.toggleCinema();
      case 'viewer.compare':
        handled = ui.toggleCompare();
      case 'viewer.preview.always':
        ui.toggleAlwaysPreview();
      // The 3D view shortcuts, After Effects' F10 to F12, and Shift to set
      // one to the view in front.
      case 'viewer.3d.slot.1' || 'viewer.3d.slot.2' || 'viewer.3d.slot.3':
        handled = ui.recallViewSlot(int.parse(action[action.length - 1]) - 1);
      case 'viewer.3d.assign.1' ||
            'viewer.3d.assign.2' ||
            'viewer.3d.assign.3':
        handled = ui.assignViewSlot(int.parse(action[action.length - 1]) - 1);
      // Plain Escape is the ladder's lowest rung (initState), so it only
      // acts once nothing else wanted the press. Any other chord acts here.
      case 'viewer.3d.last':
        handled = chordText(event) != 'Escape' && ui.switchToLastView();
      case 'viewer.3d.camera':
        handled = ui.backToActiveCamera();
      case final fixed when fixed.startsWith('viewer.3d.view.'):
        final look = ViewerView.values.where((v) => v.action == fixed);
        final view = ui.views.active;
        handled = look.isNotEmpty && view != null;
        if (handled) ui.setViewerView(look.first, viewId: view.engineId);
      case 'viewer.3d.look.selected':
        ui.requestViewerCamera(ViewerCameraCommand.lookAtSelected);
      case 'viewer.3d.look.all':
        ui.requestViewerCamera(ViewerCameraCommand.lookAtAll);
      case 'viewer.3d.reset':
        ui.requestViewerCamera(ViewerCameraCommand.reset);
      case 'viewer.3d.camera.new':
        handled = cameraFromView(state, ui);
      case 'viewer.3d.camera.move':
        handled = cameraToView(state, ui);
      case 'viewer.3d.place':
        ui.requestViewerCamera(ViewerCameraCommand.placeOnSurface);
      case 'viewer.look.lines':
        ui.toggleLines(ui.activeViewId);
      case 'viewer.look.faces':
        ui.setModelDisplay(ui.activeViewId,
            faces: !ui.facesShown(ui.activeViewId));
      case 'viewer.look.final':
        ui.setModelDisplay(ui.activeViewId, display: BridgeModelDisplay.final_);
      case 'viewer.look.shaded':
        ui.setModelDisplay(ui.activeViewId, display: BridgeModelDisplay.shaded);
      case 'viewer.look.wireframe':
        ui.setModelDisplay(ui.activeViewId,
            display: BridgeModelDisplay.wireframe);
      case 'viewer.look.shaded_wire':
        ui.setModelDisplay(ui.activeViewId,
            display: BridgeModelDisplay.shadedWire);
      case 'viewer.look.normals':
        ui.setModelDisplay(ui.activeViewId,
            display: BridgeModelDisplay.normals);
      case 'panel.maximise':
        ui.toggleMaximisedPane(ui.maximisedPane.value ?? pointedPane);
      case 'panel.float':
        final pane = ui.activePane.value;
        handled = pane != null && DockCommands.float(pane);
      case 'panel.dock':
        final pane = ui.activePane.value;
        handled = pane != null && DockCommands.dock(pane);
      case 'window.monitor':
        unawaited(ui.toggleVideoMonitor());
      case 'panel.focus.next':
        handled = ui.cyclePanelFocus(1);
        if (ui.activePane.value case final pane? when handled) {
          DockCommands.front(pane);
        }
      case 'panel.focus.prev':
        handled = ui.cyclePanelFocus(-1);
        if (ui.activePane.value case final pane? when handled) {
          DockCommands.front(pane);
        }
      case 'panel.search.focus':
        handled = ui.requestPanelSearch();
      case 'console.open':
        // The menu bar owns the console's lists too, so the key asks for it
        // rather than assembling a second one.
        ui.requestConsole();
      case 'comp.flowchart':
        // Only with nothing focused, since a graph canvas holding the focus
        // has a Tab of its own. Not on a held key either, which would reopen
        // the chart Tab had just shut.
        handled = event is KeyDownEvent &&
            FocusManager.instance.primaryFocus is FocusScopeNode &&
            openFlowchartFrb(context, ui);
      case 'palette.open':
        // The menu bar owns the palette's list of commands, so the key asks
        // for it rather than assembling a second one (docs/07 §12).
        ui.requestPalette();
      // `X` in the Timeline: the eye, for every selected layer at once, taking
      // the first one's state as the state they all end up in — the switch
      // cells' own rule, so a mixed selection comes out even.
      case 'layer.toggle.visible':
        final ids = ui.selectedLayerIds;
        final entries = [
          for (final entry in ui.model.layers)
            if (ids.contains(entry.layer.internallayerId) &&
                !entry.info.switches.locked)
              entry,
        ];
        if (comp == null || ids.isEmpty) {
          handled = false;
        } else if (entries.isNotEmpty) {
          comp.setSwitchOnLayers(
            clicked: entries.first.layer.internallayerId,
            layers: [for (final e in entries) e.layer.internallayerId],
            switch_: BridgeLayerSwitch.visible,
            on_: !entries.first.info.switches.visible,
          );
          state.notifyDocumentChanged();
        }
      case 'layer.duplicate' || 'effect.duplicate':
        handled = duplicateSelectionFrb(state, ui);
      // The light fold, beside the heavy one below it. Ctrl+G gathers
      // the selected run into a named band in the outline; the engine refuses
      // a selection that is not an unbroken run of the stack, which is the
      // whole of the rule and the reason nothing here checks it first.
      case 'layer.group':
        if (comp == null) {
          handled = false;
        } else if (ui.selectedLayers.value.isEmpty) {
          newLayerFrb(context, ui, comp, 'layer.new.group');
        } else if (groupSelectedLayers(
          comp: comp,
          layerIds: [
            for (final l in ui.selectedLayers.value) l.internallayerId
          ],
          name: l10n.groupDefaultName,
        )) {
          state.notifyDocumentChanged();
        } else {
          // A scattered selection, or one already in a group: the engine said
          // no, and the interface's answer is to leave the stack alone rather
          // than rearrange it to make the group possible.
          handled = false;
        }
      case 'layer.ungroup':
        if (comp == null) {
          handled = false;
        } else if (ungroupSelection(
          comp: comp,
          layerIds: ui.selectedLayerIds,
        )) {
          state.notifyDocumentChanged();
        } else {
          handled = false;
        }
      case 'layer.precompose':
        // Ctrl+Shift+C asks before it packs (docs/07 §13.4): the dialogue is
        // where the two questions live, and the engine call is one line of it.
        final layers = ui.selectedLayers.value;
        if (comp == null || (layers.isEmpty && ui.selectedCutPlacements.isEmpty)) {
          handled = false;
        } else {
          showPrecomposeDialogFrb(
            context: context,
            comp: comp,
            selectedLayers: layers,
            selectedClips: ui.selectedCutPlacements,
            ui: ui,
            workspace: ui.workspace,
          );
        }
      case 'file.new':
        state.newProject();
      case 'file.open':
        openProjectFrb(state);
      case 'file.save.as':
        saveProjectFrb(state, ui, forcePicker: true);
      case 'file.save.version':
        saveVersionFrb(context, state, ui);
      case 'file.import':
        importFootageFrb(context, state);
      case 'file.export' || 'export.queue.add':
        if (comp == null) {
          handled = false;
        } else {
          exportFrb(context);
        }
      case 'export.again':
        if (comp == null) {
          handled = false;
        } else {
          unawaited(exportAgain(context, comp));
        }
      case 'file.export.vector':
        if (comp == null) {
          handled = false;
        } else {
          showVectorExportFrb(context);
        }
      case 'export.remote':
        if (comp == null || kIsWeb) {
          handled = false;
        } else {
          exportRemoteFrb(context);
        }
      case 'comp.frame.save':
        if (comp == null) {
          handled = false;
        } else {
          saveCompFrameFrb(context, ui, comp);
        }
      case 'comp.new':
        if (project == null) {
          handled = false;
        } else {
          newCompositionFrb(context, state);
        }
      case 'comp.settings':
        if (comp == null) {
          handled = false;
        } else {
          compSettingsFrb(context, state);
        }
      case 'cut.paste.attributes' || 'cut.paste.lastAttributes':
        pasteAttributes(context, ui, repeat: action == 'cut.paste.lastAttributes');
      case 'edit.copy':
        handled = copySelectionFrb(ui);
      case 'grade.copy':
        handled = copyGrade(ui);
      case 'grade.paste':
        handled = pasteGrade(state, ui);
      case 'edit.cut':
        handled = cutSelectionFrb(state, ui);
      case 'edit.paste':
        // Reading the system clipboard is asynchronous, so the chord is taken
        // and the paste lands a frame later rather than being declined here.
        pasteSelectionFrb(state, ui, comp, ui.selectedLayer.value);
      case 'edit.select.all':
        // The focused panel answers first: "everything" is the items
        // in the Project panel, the effects on the layer, the nodes in the
        // graph. Only where no panel claims it does it mean every layer.
        if (ui.requestSelectAll()) {
          handled = true;
        } else if (comp == null) {
          handled = false;
        } else {
          ui.setSelection(comp.getLayers());
        }
      case 'edit.deselect.all':
        ui.clearSelection();
      case 'app.settings':
        showSettingsWindowFrb(context);
      case 'project.settings':
        if (project == null) {
          handled = false;
        } else {
          showProjectSettingsFrb(context, project);
        }
      case 'file.save':
        saveProjectFrb(state, ui);
      case 'workarea.set.start' || 'workarea.set.end':
        handled = !ui.isCutEditing && _setWorkAreaEnd(state, ui, comp,
            isStart: action == 'workarea.set.start');
      // Markers. `Shift+M` (or AE's numpad `*`) drops a plain cue at
      // the playhead; `Ctrl`+digit sets the numbered one and the bare digit
      // returns to it. The numbered pair is the whole point — the key that
      // marks a moment is the key that goes back to it.
      // Keep old custom region bindings as an alias of the marker action.
      case 'marker.add' || 'marker.add.region':
        // With the source side in front the marker goes on its footage, at
        // the frame shown.
        if (ui.activePanel == Panel.viewer &&
            front != null &&
            front.mode == ViewMode.footage &&
            !front.angles) {
          ui.addSourceMarker(front);
        } else if (comp == null) {
          handled = false;
        } else {
          addMarkerAtPlayheadFrb(ui, comp);
          state.notifyDocumentChanged();
        }
      case 'marker.prev' || 'marker.next':
        handled = comp != null &&
            stepToMarkerFrb(ui, comp, back: action == 'marker.prev');
      case final id when id.startsWith('marker.add.'):
        if (comp == null) {
          handled = false;
        } else {
          addMarkerFrb(
            comp,
            frame: ui.playheadFrame.value,
            label: id.substring('marker.add.'.length),
          );
          state.notifyDocumentChanged();
        }
      // `Alt+Shift+1…9` switches workspace by its position on the strip
      // (docs/07 §15) — the shipped presets first, then the user's own. A slot
      // past the end of the strip is left unhandled: it is a key that has not
      // been given a meaning yet, not a failure to report.
      case final id when id.startsWith('workspace.switch.'):
        final slot = int.tryParse(id.substring('workspace.switch.'.length));
        handled = slot != null && ui.workspace.switchToWorkspaceSlot(slot);
      case final id when id.startsWith('marker.goto.'):
        // Nothing bound to that digit yet is not a failure to report — it is a
        // key that has not been given a meaning. Left unhandled so it still
        // reaches whatever else wants it.
        final at = comp == null
            ? null
            : markerFrameFrb(comp, id.substring('marker.goto.'.length));
        if (at == null) {
          handled = false;
        } else {
          // Through the scrub, so a digit pressed mid-playback lands where it
          // says rather than being overwritten by the next frame that arrives.
          ui.scrubTo(at);
        }
      // I and O mark the source while the source viewer is active.
      case 'cut.mark.in' || 'cut.mark.out':
        if (ui.sourceView case final view?
            when ui.activePanel != Panel.cutTimeline) {
          ui.markSource(view, markIn: action == 'cut.mark.in');
        } else {
          handled = false;
        }
      case 'cut.goto.in' || 'cut.goto.out':
        final view = ui.sourceView;
        final mark =
            action == 'cut.goto.in' ? view?.sourceIn : view?.sourceOut;
        if (view == null || mark == null) {
          handled = false;
        } else {
          ui.seekFootageView(view, mark);
        }
      case 'cut.insert' || 'cut.overwrite':
        if (ui.sourceView case final view?) {
          ui.placeSource(view, insert: action == 'cut.insert');
        }
      case 'cut.replace':
        if (ui.sourceView case final view?) ui.replaceSource(view);
      case 'cut.fit.fill':
        if (ui.sourceView case final view?) ui.fitSource(view);
      // The Captions panel answers its own keys; taken here so nothing else
      // does. The previous and next caption work wherever focus is.
      case 'captions.split' || 'captions.merge' || 'captions.add':
        handled = ui.activePanel == Panel.captions;
      case 'captions.prev' || 'captions.next':
        handled = stepToCaption(ui, forward: action == 'captions.next');
      // The Transcript panel's keys act on its own words, on its own key
      // handler; taken here the same way.
      case final id when id.startsWith('transcript.'):
        handled = ui.activePanel == Panel.transcript;
      case 'edit.delete.selection':
        if (ui.activePanel!=Panel.project && removeTransition(ui)) break;
        // A panel holding a finer selection than the layer one gets the key
        // first — a selected mask row is what Delete is about, not the
        // layer under it.
        if (ui.deleteClaim?.call() ?? false) {
          break;
        }
        // Delete never reaches past the focused panel. Layers only go from a
        // panel that shows layers, so effects picked in Effect controls cannot
        // take the layer with them when their claim misses.
        if (!const {
          Panel.timeline,
          Panel.audioTimeline,
          Panel.cutTimeline,
          Panel.viewer,
          Panel.hierarchy,
        }.contains(ui.activePanel)) {
          handled = false;
          break;
        }
        // The whole selection, not just the primary: with several
        // layers boxed in the Viewer, Delete taking one of them would be a
        // surprise every time.
        final layers = ui.selectedLayers.value;
        if (layers.isEmpty && ui.selectedGroupHeader.value == null) {
          handled = false;
        } else {
          deleteLayersFrb(state, ui, layers);
        }
      // The Animation menu's keyframe rows, pressed from the keyboard. Each
      // is the row itself, so a key and its menu row cannot come to differ,
      // and a row that would be greyed out leaves the key alone.
      case 'keyframe.toggle':
        handled = setKeyframeRow(state, ui).press();
      case final id when id.startsWith('keyframe.toggle.'):
        handled = toggleTransformKeys(
            state, ui, id.substring('keyframe.toggle.'.length));
      case 'keyframe.hold.toggle':
        handled = toggleHoldRow(state, ui).press();
      case 'keyframe.interpolation':
        handled = keyframeInterpolationRow(context, state, ui).press();
      case 'keyframe.speed':
        handled = keyframeSpeedRow(context, state, ui).press();
      case 'expression.add':
        handled = addExpressionRow(context, state, ui).press();
      case 'template.controls.add':
        handled = addToControlsRow(ui).press();
      case 'layer.stabilise':
        handled = stabiliseRow(state, ui).press();
      // The Layer menu's rows the same way. Stepping the blend mode repeats
      // while the key is held, and stops at either end of the list.
      case 'layer.blend.next':
        handled = blendStepRow(state, ui, by: 1).press();
      case 'layer.blend.prev':
        handled = blendStepRow(state, ui, by: -1).press();
      case 'layer.lock.toggle':
        handled = lockRow(state, ui).press();
      case 'layer.unlock.all':
        handled = unlockAllRow(state, ui).press();
      case 'layer.order.up' ||
            'layer.order.down' ||
            'layer.order.top' ||
            'layer.order.bottom':
        handled = MenuEntry.pressAction(arrangeRows(state, ui), action);
      case 'layer.centre' ||
            'layer.centre.anchor' ||
            'layer.fit' ||
            'layer.fit.width' ||
            'layer.fit.height':
        handled = MenuEntry.pressAction(transformRows(state, ui), action);
      case 'layer.project.from.camera':
        handled =
            MenuEntry.pressAction([projectFromCameraRow(state, ui)], action);
      case 'mask.feather' || 'mask.invert':
        handled =
            MenuEntry.pressAction(maskRows(context, state, ui), action);
      case 'layer.settings':
        final layer = ui.selectedLayer.value;
        if (layer == null) {
          handled = false;
        } else {
          layerSettingsOf(context, state, ui, layer);
        }
      // Up and down the stack with the selection, and along the Timeline
      // with the layers themselves. Keyboard only, like the frame steps.
      case 'layer.select.next':
        handled = selectNeighbourLayer(ui, by: 1);
      case 'layer.select.prev':
        handled = selectNeighbourLayer(ui, by: -1);
      case 'layer.shift.earlier':
        handled = shiftSelectedLayers(state, ui, -1);
      case 'layer.shift.later':
        handled = shiftSelectedLayers(state, ui, 1);
      case 'layer.shift.earlier10':
        handled = shiftSelectedLayers(state, ui, -10);
      case 'layer.shift.later10':
        handled = shiftSelectedLayers(state, ui, 10);
      case 'comp.trim.workarea':
        final trim = trimCompAction(state, ui, comp);
        if (trim == null) {
          handled = false;
        } else {
          trim();
        }
      case 'export.queue.open':
        openExportPage(context: context);
      case 'library.open':
        showLibrary(context);
      case 'portfolio.open':
        if (portfolioOffered(ui.account)) {
          unawaited(showPortfolio(context));
        } else {
          handled = false;
        }
      case 'help.open':
        openLumitHelp(state);
      case 'viewer.controls.toggle':
        ui.setViewerLayerControls(!ui.viewerLayerControls);
      case 'viewer.snap.grid.toggle':
        ui.tools.snapToGrid = !ui.tools.snapToGrid;
      case 'path.points.transform':
        ui.requestPointsTurn();
      case 'viewer.points.sweep':
        break;
      case final id when id.startsWith('panel.toggle.'):
        final panel = Panel.values
            .where((panel) => panelToggleAction(panel) == id)
            .firstOrNull;
        if (panel == null) {
          handled = false;
        } else {
          togglePanel(ui, panel);
        }
      // A bound action this shell has no call for yet — the menus carry those.
      // Ignored rather than swallowed, so the key still reaches whatever else
      // wants it. The grading keys are the Colour workspace's.
      default:
        handled = runGradeAction(state, ui, action);
    }
    if (handled && event is KeyDownEvent) ui.usage.count('command', action);
    return handled ? KeyEventResult.handled : KeyEventResult.ignored;
  }
}

int _endFrame(int inFrame, int outFrame, int last, {required bool start}) {
  final frame = start || outFrame - 1 < inFrame ? inFrame : outFrame - 1;
  return frame.clamp(0, last < 0 ? 0 : last);
}

/// One end of the work area set to the playhead. The work area is the span
/// the Viewer previews and the export writes, so this is a one-key job; a
/// comp that has never had one set reads as the whole comp, so there is
/// always an end to move. False with no comp to set it on.
bool _setWorkAreaEnd(LumitState state, LumitUiState ui,
    CompositionReference? comp,
    {required bool isStart}) {
  if (comp == null) return false;
  comp.setWorkArea(
    span: workAreaWith(
      comp: comp,
      current: comp.getWorkArea(),
      wanted: ui.playheadFrame.value + (isStart ? 0 : 1),
      isStart: isStart,
    ),
  );
  state.notifyDocumentChanged();
  return true;
}

/// Whether a held key must not repeat [action]: the commands that flip
/// something or open a window, where a second firing undoes or doubles the
/// first.
bool _pressedOnce(String action) =>
    action.contains('.toggle') ||
    action.startsWith('layer.new.') ||
    action.startsWith('viewer.new') ||
    action.startsWith('viewer.look.') ||
    action.startsWith('grade.node.') ||
    const {
      'edit.delete.selection',
      'edit.cut',
      'playback.toggle',
      'keyframe.hold.toggle',
      'keyframe.interpolation',
      'keyframe.speed',
      'expression.add',
      'effect.learn',
      'effect.listen',
      'template.controls.add',
      'layer.group',
      'layer.ungroup',
      'layer.stabilise',
      'layer.retime.enable',
      'layer.retime.hold',
      'layer.retime.ramp',
      'layer.retime.speed',
      'layer.unlock.all',
      'layer.centre',
      'layer.centre.anchor',
      'layer.fit',
      'layer.fit.width',
      'layer.fit.height',
      'layer.settings',
      'mask.feather',
      'mask.invert',
      'comp.trim.workarea',
      'export.queue.add',
      'export.queue.open',
      'library.open',
      'portfolio.open',
      'help.open',
      'panel.maximise',
      'panel.float',
      'window.monitor',
      'grade.still.grab',
      'grade.matte',
      'grade.lightbox',
      'grade.compare',
      'viewer.layout.orientation',
      'viewer.cinema',
      'viewer.compare',
      'viewer.preview.always',
      'path.points.transform',
    }.contains(action);

/// A preset or a theme double-clicked, as Lumit starts or while it runs. The
/// preset goes onto the selected layer as Apply animation preset puts it, and
/// the theme is taken in and used as Settings' Import does.
Future<void> openPresetOrTheme(
    LumitState app, LumitUiState ui, List<String> asked) async {
  for (final preset in filesFromArgs(asked, '.lumfx')) {
    final layer = ui.selectedLayer.value;
    if (layer == null) {
      app.postNotice(l10n.selectALayer);
    } else {
      await applyPresetFile(app, layer, preset, ui.playheadFrame.value);
    }
  }
  for (final theme in filesFromArgs(asked, '.lumtheme')) {
    final refusal = await ui.workspace.importThemeFile(theme);
    if (refusal != null) app.postNotice(refusal, error: true);
  }
}
