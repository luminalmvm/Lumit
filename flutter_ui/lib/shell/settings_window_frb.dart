// The Settings window, on the flutter_rust_bridge API.
//
// **The shape.** A window 880×600: a 200px sidebar down the left, with the
// search well at its top and the pages under it, and the page itself on the
// right under a header carrying its name, Reset page and a close mark. A page
// is a stack of *sections*, each a heading over a rounded card of rows, and a
// row is a name with its control at the far edge. Every setting takes effect as it
// is changed, so there is no footer and nothing to confirm. The sidebar, the
// header and the card are drawn differently under each style.
//
// **What lives where.** Appearance is Dart's own: the theme is the frontend's
// and the engine has no opinion about it. Timeline and Viewer are working
// preferences, persisted in the workspace file. Preview and cache is mostly a
// readout of the engine with a button — the cache budgets are the numbers here
// that change engine behaviour, and even those are not part of the document, so
// nothing in this window is undoable.
//
// **Shortcuts** is the one page that is not a settings form: it is a table of
// every shortcut, grouped by where it is live, with the action on the left and
// its chord on the right — click a chord and press the keys you want.
// It edits the engine's keymap, not a copy, so what the table shows is what the
// page the field finds rows by name across all the pages and lists them under
// their page names, and on this one it asks the engine the same question.

import 'dart:async';
import 'dart:io' hide Platform;
import 'dart:math' as math;

import 'package:flutter/foundation.dart'
    show TargetPlatform, defaultTargetPlatform, kDebugMode, kIsWeb, setEquals;
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_rust_bridge/flutter_rust_bridge_for_generated.dart'
    show RustStreamSink;
import 'package:lumit_flutter/state/platform.dart'
    if (dart.library.js_interop) 'package:lumit_flutter/state/platform_web.dart';
import 'package:lumit_flutter/main.dart';
import 'package:lumit_flutter/src/rust/api/audio.dart';
import 'package:lumit_flutter/src/rust/api/audio_plugins.dart';
import 'package:lumit_flutter/src/rust/api/blender.dart';
import 'package:lumit_flutter/src/rust/api/cache.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart' show BridgeShuttleAudio;
import 'package:lumit_flutter/l10n/engine_labels.dart';
import 'package:lumit_flutter/panels/cut_kinds.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart'
    show BridgeExpressionLanguage, BridgeFfxImport, BridgeScanProgress, importFfxPresets;
import 'package:lumit_flutter/src/rust/api/export.dart';
import 'package:lumit_flutter/src/rust/api/extensions.dart';
import 'package:lumit_flutter/src/rust/api/keymap.dart';
import 'package:lumit_flutter/src/rust/api/mixer.dart' show setTouchReturnMs;
import 'package:lumit_flutter/src/rust/api/project.dart';
import 'package:lumit_flutter/src/rust/api/script.dart' show listScripts;
import 'package:lumit_flutter/src/rust/api/shell.dart';
import 'package:lumit_flutter/src/rust/api/surface.dart';
import 'package:lumit_flutter/src/rust/api/system.dart';
import 'package:provider/provider.dart';

import '../icons/lumit_icon.dart' as glyph;
import '../icons/lumit_icons.dart';
import '../l10n/strings.dart';
import '../panels/effect_param_row_frb.dart' show effectSchema;
import '../state/addons.dart';
import '../state/addons_engine.dart';
import '../state/app_icon.dart';
import '../state/background.dart';
import '../state/control_surfaces.dart';
import '../state/expression_language.dart';
import '../state/extensions.dart';
import '../state/external_links.dart';
import '../state/file_dialogs.dart';
import '../state/keymap.dart';
import '../state/setting_defaults.dart';
import '../state/settings.dart';
import '../state/updates.dart';
import '../state/workspace.dart';
import '../theme/custom_theme.dart';
import '../icons/icon_style.dart';
import '../theme/motion.dart';
import '../theme/style_sheet.dart' show styleFileExtension;
import '../theme/theme.dart';
import '../theme/theme_file.dart';
import '../widgets/accent_swatches.dart';
import '../widgets/controls.dart';
import '../widgets/edge_fade.dart';
import '../widgets/escape_ladder.dart';
import 'about_window_frb.dart';
import 'cache_confirm_frb.dart';
import 'dialog_frame.dart' show dialogSurface;
import 'usage_notice.dart' show showUsageSent;
import 'extension_install_frb.dart';
import 'export_dialog_frb.dart'
    show
        exportDestinationAsk,
        exportDestinationFolder,
        exportDestinationProject,
        exportTokenComp,
        exportTokenDate;
import 'keymap_keyboard.dart';
import 'menu_bar_frb.dart';
import 'resolve_install.dart';
import 'run_script_frb.dart' show scriptsFolderIn;
import 'settings_account.dart';
import 'settings_rows.dart';
import 'settings_timeline_cache.dart';
import 'settings_rows_near.dart';
import 'settings_scheme_grid.dart';
import 'style_import.dart';
import 'theme_editor_frb.dart';
import 'theme_name_dialog.dart';
import 'update_dialog_frb.dart';
import 'window_frame.dart';

part 'settings_audio_plugins.dart';

/// The smallest budget worth setting, in MiB. Below this the cache holds a
/// frame or two and costs more in bookkeeping than it saves.
const double _minBudgetMib = 64;

/// The ceiling when the machine will not say how much it has: every platform
/// but Windows, so far. Generous rather than clever — the engine clamps to
/// what it can actually allocate either way.
const double _unknownMemoryMib = 16384;


const Size settingsWindowSize = Size(880, 600);

/// Below this the sidebar and the widest setting row stop fitting side by side.
const Size settingsMinSize = Size(700, 440);

const double settingsHeaderHeight = 56;

/// As wide as a page's rows go. A window pulled wider than this keeps its rows
/// together in the middle rather than leaving a name a long way from its
/// control.
const double settingsPageMeasure = 720;

const double settingsSidebarWidth = 200;
const double settingsNavRow = 30;
const double settingsNavGroupGap = 12;
const double settingsNavInset = 10;

const double settingsSearchHeight = 30;

const double settingsCloseGlyph = 14;

const double _ddWide = 180;
const double _ddNarrow = 120;

const double _scaleTrack = 160;
const double _scaleWell = 70;

const double _swatch = 14;

/// The page's scrollbar: six pixels of gutter, two in from the right edge and
/// eight clear at each end. Named because the scrollbar is drawn to them and
/// the strip that answers a drag on it has to sit exactly on top (6.16).
const double _gutterThickness = 6;
const double _gutterInset = 2;
const double _gutterEnds = 8;

enum SettingsPage {
  general,
  appearance,
  shortcuts,
  timeline,
  viewer,
  audio,
  audioPlugins,
  autosave,
  export,
  previewAndCache,
  addons,
  account;

  /// A page the sidebar stands a little apart from the one above: how you work,
  /// the panels, what gets written, and what comes from outside.
  bool get startsGroup =>
      this == timeline || this == autosave || this == addons;

  /// The name in the sidebar. A getter rather than a constructor argument
  /// because an enum constant is built once, at start-up, and the language can
  /// change after that.
  String get label => switch (this) {
        SettingsPage.general => l10n.settingsPageGeneral,
        SettingsPage.account => l10n.settingsAccount,
        SettingsPage.appearance => l10n.settingsPageAppearance,
        SettingsPage.timeline => l10n.panelTimeline,
        SettingsPage.viewer => l10n.panelViewer,
        SettingsPage.audio => l10n.settingsPageAudio,
        SettingsPage.audioPlugins => l10n.settingsPageAudioPlugins,
        SettingsPage.autosave => l10n.settingsPageAutosave,
        SettingsPage.export => l10n.settingsPageExport,
        SettingsPage.addons => l10n.settingsPageAddons,
        SettingsPage.previewAndCache => l10n.settingsPagePreviewAndCache,
        SettingsPage.shortcuts => l10n.settingsPageShortcuts,
      };

  /// The pages in the sidebar. A page has no account, addons or extensions.
  static List<SettingsPage> get shown => [
        for (final page in values)
          if (!kIsWeb ||
              (page != account && page != addons && page != audioPlugins))
            page,
      ];
}

/// Open Settings, on [initialPage] when somewhere else has a reason to send the
/// user to a particular one (an effect whose addon is missing, say), and
/// scrolled to the row called [row] when it has a reason to send them to one
/// setting (the command palette).
Future<void> showSettingsWindowFrb(BuildContext context,
        {SettingsPage initialPage = SettingsPage.general, String? row}) =>
    showLumitModal<void>(
      context: context,
      id: 'settings',
      initialSize: settingsWindowSize,
      minSize: settingsMinSize,
      builder: (close) => _SettingsWindow(
          onClose: () => close(null), initialPage: initialPage, row: row),
    );

/// The name of every row on [page], for the command palette.
///
/// Read by running the page's own builder on a window that is never shown,
/// which notes each name as the search is asked about it. So the palette
/// lists what the page lists, and a row added to a page is found there too. A
/// page that cannot be built this way offers no rows, rather than stopping the
/// palette opening.
List<String> settingsRowNames(SettingsPage page, LumitUiState ui) {
  // The shortcuts are the keymap's, and the palette teaches a chord on the
  // command it runs.
  if (page == SettingsPage.shortcuts) return const [];
  final window = _SettingsWindowState();
  // A set, because a name can be on a page more than once (Budget, In use).
  final names = window._names = <String>{};
  try {
    if (page == SettingsPage.previewAndCache) window._pollPerf();
    window._sectionsOf(page, ui.theme, ui);
  } catch (_) {
    // Whatever was noted before the builder gave up still stands.
  }
  window._filenameTemplate.dispose();
  window._scroll.dispose();
  return names.toList();
}

class _SettingsWindow extends StatefulWidget {
  final VoidCallback onClose;
  final SettingsPage initialPage;

  /// The row to open scrolled to, by name. Null opens the page at its top.
  final String? row;
  const _SettingsWindow(
      {required this.onClose, required this.initialPage, this.row});

  @override
  State<_SettingsWindow> createState() => _SettingsWindowState();
}

/// Whether a cache-location choice is this project's or the application's
/// (docs/07 §15). Interface-only: the engine stores the two in different places —
/// one in the document, one in the settings file — and this is the control that
/// says which the user means.
enum CacheScope { everywhere, thisProject }

class _SettingsWindowState extends State<_SettingsWindow> {
  BridgeAudioPlugins? _audioPlugins;
  AudioPluginScan? _pluginScan;
  BridgeScanProgress? _pluginProgress;
  bool _updatingPlugins = false;
  void _updatePluginSettings(VoidCallback change) => setState(change);
  late SettingsPage _page = SettingsPage.shown.contains(widget.initialPage)
      ? widget.initialPage
      : SettingsPage.general;

  /// How many times the page has been changed since the window opened. The
  /// page the window opens on arrives with the window, and every page after
  /// it makes a small entrance of its own (docs/15 §8).
  int _pageTurns = 0;

  /// "Render plugins on the graphics card", read once as the window opens.
  bool _pluginsOnCard = true;
  final bool _resolveLinkShown = resolveLinkAvailable();
  bool _resolveLink = resolveLinkInstalled();

  /// The largest picture and the sizes this machine can take, read once as
  /// the window opens.
  int _largest = 8192;
  List<int> _largestChoices = const [8192];

  /// What the largest picture is on a new install: the engine's 8192, or
  /// the most this machine takes below it.
  int get _largestShipped => _largestChoices
      .lastWhere((side) => side <= 8192, orElse: () => _largestChoices.first);

  @override
  void initState() {
    super.initState();
    _pluginsOnCard = pluginsOnGraphicsCard();
    _largest = largestPicture();
    _largestChoices = largestPictureChoices();
    unawaited(_findBlender());
    // The surfaces' rows follow the hardware while the window is up: a
    // device plugged in, the Hub starting, a control learned.
    if (!kIsWeb) {
      final surfaces =
          Provider.of<LumitUiState>(context, listen: false).surfaces;
      _surfaces = surfaces;
      surfaces.watchPorts();
      surfaces.tangent.addListener(_surfacesMoved);
      surfaces.ports.addListener(_surfacesMoved);
      surfaces.learning.addListener(_surfacesMoved);
    }
    // Preview and cache draws its readings in the first frame, so a window
    // opened straight onto it has to have them by then.
    if (widget.initialPage == SettingsPage.previewAndCache) _pollPerf();
    // A page that reads something on entry has to be given its entry, and that
    // cannot happen while the first frame is being built.
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (!mounted) return;
      _showPage(widget.initialPage);
      final wanted = _wantedRow.currentContext;
      if (wanted != null) Scrollable.ensureVisible(wanted, alignment: 0.2);
    });
  }

  final GlobalKey _wantedRow = GlobalKey();

  ControlSurfaces? _surfaces;

  void _surfacesMoved() {
    if (mounted) setState(() {});
  }

  late final List<BridgeSurfaceTarget> _surfaceTargets = surfaceTargets();
  BridgeSurfaceTarget? _learnTarget;

  /// The Blender 3D models open with, once looked for. Asking each one its
  /// version takes a moment, so the row fills in when the answer comes.
  BridgeBlender? _blender;
  bool _blenderLooked = false;

  Future<void> _findBlender() async {
    final found = await findBlender();
    if (mounted) {
      setState(() {
        _blender = found;
        _blenderLooked = true;
      });
    }
  }

  void _chooseBlender(LumitUiState ui, String path) {
    ui.workspace.setBlenderPath(path);
    chooseBlender(path: path);
    ui.requestFrame();
    // The old answer stays until the new one lands, so the line doesn't blink.
    setState(() {});
    unawaited(_findBlender());
  }

  /// Whether this build has put [_wantedRow] on a row yet. A name can be on a
  /// page more than once and a key can be in the tree only once.
  bool _wantedKeyed = false;

  /// Where [settingsRowNames] collects a page's row names. Null in a window
  /// that is on screen.
  Set<String>? _names;

  String _query = '';

  /// Whether the search is listing rows from every page.
  bool get _everywhere => _query.isNotEmpty;

  String get _asked =>
      _query.isEmpty && _page == SettingsPage.shortcuts
          ? _shortcutSearch.text
          : _query;

  /// The Preview and cache page's engine readouts, captured in one sweep so
  /// `build()` never crosses the bridge (the standing rebuild-path rule —
  /// these were ~8 calls per rebuild, re-triggered by every switch
  /// `setState` anywhere in the window). Refreshed on page entry, once a
  /// second while the page is up, and by any control that changes what
  /// they report.
  ({
    BridgeCacheStats ram,
    BridgeVramCacheStats vram,
    BridgeDiskCacheStats disk,
    BridgePlaybackTier tier,
    BridgeMemoryReport? memory,
    BridgeGovernorReport governor,
    BridgeProjectCacheLocation? own,
  })? _perf;
  Timer? _perfTimer;
  int? _diskCeiling;

  /// What the machine can play through, asked for when the Audio page comes
  /// forward and again after a change. Asking the sound system is a slow
  /// call, so it is made off the interface thread (see [_readAudio]) and never
  /// from `build()`. Null until the first answer is in.
  BridgeAudioDevices? _audio;

  /// The Export page's two engine readings — what the export dialog opens on,
  /// and the presets it could open on — taken when the page comes forward and
  /// after every edit. Null until the page has been opened once.
  BridgeExportDefaults? _exportDefaults;
  List<BridgeExportPresetEntry> _exportPresets = const [];

  /// The filename template, held by a controller so it can be typed into and
  /// committed on Enter or on clicking away rather than on every keystroke.
  final TextEditingController _filenameTemplate = TextEditingController();

  void _pollPerf() {
    _perf = (
      ram: cacheStats(),
      vram: vramCacheStats(),
      disk: diskCacheStats(),
      tier: playbackTier(),
      // Only read when it is going to be drawn: the report is a debug-build
      // instrument, and a release build should not be making the call at all.
      memory: kDebugMode ? memoryReport() : null,
      // Unlike the memory report above, this is not a debug instrument: a
      // ladder nobody can see stepping is a bug in itself (docs/13 §4,
      // "silent degradation is a bug"). It ships.
      governor: governorReport(),
      // Unmounted is [settingsRowNames], which wants the names and no more.
      own: mounted ? _project(context)?.cacheLocation() : null,
    );
    if (!mounted) return;
    diskCacheCeiling().then((ceiling) {
      if (mounted && ceiling != _diskCeiling) {
        setState(() => _diskCeiling = ceiling);
      }
    });
  }

  /// Front [page]. Preview and cache polls on entry and keeps a slow tick while
  /// it is up, so its readouts stay live without a bridge call in `build()`.
  void _showPage(SettingsPage page) {
    setState(() {
      if (page != _page) _pageTurns++;
      _page = page;
      if (page == SettingsPage.previewAndCache) _pollPerf();
      // Re-read rather than cache for the session: a device can be plugged in
      // while Settings is open, and stepping off the page and back is the
      // obvious way to ask again.
      if (page == SettingsPage.audio) _readAudio();
      if (page == SettingsPage.export) _readExportDefaults();
      if (page == SettingsPage.shortcuts) {
        _keymapState()?.query = _shortcutSearch.text;
      }
    });
    // Outside the setState above because the service notifies as it reads, and
    // a setState inside a setState is a rebuild asked for twice.
    if (page == SettingsPage.addons) {
      _watchAddons();
    } else {
      _unwatchAddons();
    }
    if (page == SettingsPage.audioPlugins) unawaited(_readAudioPlugins());
    if (page == SettingsPage.previewAndCache) {
      _perfTimer ??= Timer.periodic(
          const Duration(seconds: 1), (_) => setState(_pollPerf));
    } else {
      _perfTimer?.cancel();
      _perfTimer = null;
    }
  }

  /// What each page reads as it comes forward, read for all of them at once:
  /// a search draws rows from every page, and Preview and cache keeps its slow
  /// tick while it does.
  void _readEveryPage() {
    _pollPerf();
    _perfTimer ??=
        Timer.periodic(const Duration(seconds: 1), (_) => setState(_pollPerf));
    _readAudio();
    _readExportDefaults();
    _watchAddons();
  }

  /// Ask the sound system what it offers and draw the answer when it comes.
  /// The asking takes a couple of hundred milliseconds on Windows, long
  /// enough to hold the page turn up, so the page comes forward with what it
  /// knew last and the list catches up behind it.
  ///
  /// Only the last asking is drawn. Two can be out at once, one from the page
  /// coming forward and one from a choice made on it, and the older answer
  /// may be the later to arrive.
  void _readAudio() {
    final ask = ++_audioAsks;
    listAudioDevices().then((found) {
      if (mounted && ask == _audioAsks) setState(() => _audio = found);
    });
  }

  int _audioAsks = 0;

  /// A press on a page's name, in the sidebar or over its rows in a search.
  /// It ends the search, because the page is where the press was going.
  void _openPage(SettingsPage page) {
    _search?.clear();
    _showPage(page);
  }

  KeymapState? _keymapState() =>
      Provider.of<LumitUiState>(context, listen: false).keymap;

  /// An engine-changing control on the Preview and cache page: apply, then read
  /// the page's numbers back in the same frame so the rows show the answer.
  void _perfEdit(VoidCallback apply) => setState(() {
        apply();
        _pollPerf();
      });

  bool _matches(String title) {
    if (kIsWeb && settingsNotInPage.contains(title)) return false;
    // [settingsRowNames] is asking what the rows are called, not for the rows.
    if (_names case final names?) {
      names.add(title);
      return false;
    }
    return _keepEveryRow || _saysQuery(title);
  }

  bool _saysQuery(String title) =>
      _asked.isEmpty || title.toLowerCase().contains(_asked.toLowerCase());

  /// Set while a page is built whole for [_found]: every row is built, the
  /// ones whose names say the query are noted in [_matched], and
  /// [_sections] keeps a section whole or only those, by its name.
  bool _keepEveryRow = false;
  final Set<Widget> _matched = {};

  /// Whether the page being built whole is itself named by the query, which
  /// keeps all of it.
  bool _pageNamed = false;

  Widget _listed(String title, Widget child) {
    final row = _keyed(title, child);
    if (_keepEveryRow && _saysQuery(title)) _matched.add(row);
    return row;
  }

  Widget? _wide(LumitTheme t, String title, Widget child,
      [SettingState? setting]) {
    if (!_matches(title)) return null;
    return _listed(
        title,
        withSetting(t, _carry(setting, child), Padding(
          padding: const EdgeInsets.symmetric(horizontal: settingsRowPadding),
          child: child,
        )));
  }

  Widget? _row(LumitTheme t, String title, Widget control,
      {String description = '', String searchTerms = ''}) {
    final searchable = searchTerms.isEmpty ? title : '$title $searchTerms';
    if (!_matches(searchable)) return null;
    final row = _keyed(title, settingsRow(t, title, description, control));
    if (_keepEveryRow && _saysQuery(searchable)) _matched.add(row);
    return row;
  }

  Widget _keyed(String name, Widget row) {
    if (name != widget.row || _wantedKeyed) return row;
    _wantedKeyed = true;
    return KeyedSubtree(key: _wantedRow, child: row);
  }

  SettingsPage? _building;

  /// Each page's settings as they stood when it was last built: what Reset
  /// page puts back, and whether there is anything to.
  final Map<SettingsPage, List<SettingState>> _settingsOn = {};

  /// Where the setting [key] shows stands against a new install's, from the
  /// one table that knows ([shippedSettings]). A key it doesn't have gets no
  /// Reset, only [copy] if there is one.
  SettingState? _setting<T>(String key, T value, void Function(T) set,
      {String? copy}) {
    final shipped = shippedSettings[key];
    if (!shippedSettings.containsKey(key) || shipped is! T) {
      return copy == null ? null : SettingState(copy: copy);
    }
    return _noted(SettingState(
      changed: value != shipped,
      reset: () {
        set(shipped);
        if (mounted) setState(() {});
      },
      copy: copy,
    ));
  }

  SettingState _noted(SettingState setting) {
    if (_building case final page?) (_settingsOn[page] ??= []).add(setting);
    return setting;
  }

  static num? _shippedNumber(String key) => switch (shippedSettings[key]) {
        final num n => n,
        _ => null,
      };

  /// A path worth copying, or null for none chosen.
  static String? _path(String path) => path.isEmpty ? null : path;

  static Widget _carry(SettingState? setting, Widget control) =>
      setting == null ? control : SettingControl(setting: setting, child: control);

  /// Whether [page] holds anything Reset page puts back. The Shortcuts page
  /// goes back to the stock keymap; Account and Addons hold no settings.
  static bool _resettable(SettingsPage page) =>
      page != SettingsPage.account && page != SettingsPage.addons &&
      page != SettingsPage.audioPlugins;

  /// Whether Reset page would change anything on [page], from what its rows
  /// said as it was last built. The keymap is asked whole, as a search may
  /// have built only some of its rows; Preview and cache also puts the
  /// quality tier back.
  bool _changedOn(SettingsPage page) =>
      (page == SettingsPage.shortcuts &&
          (Provider.of<LumitUiState>(context, listen:false).workspace.interface.cutVegasDrags || (_keymapState()?.groups.any(
                      (g) => g.bindings.any((b) => b.chord != b.stock)) ??
                  false))) ||
      (_settingsOn[page]?.any((s) => s.changed) ?? false) ||
      (page == SettingsPage.previewAndCache && (_perf?.tier.tier ?? 1) != 1);

  /// [_changedOn] for a page that may not be on screen: the page is built
  /// unseen first, so its rows say where they stand.
  bool _pageChanged(SettingsPage page) {
    _collect(page);
    return _changedOn(page);
  }

  /// The pages holding a change, which the sidebar marks with the rows' dot.
  /// Worked out as the window opens and after each change made in it, every
  /// row counted whatever the search hides, and never while building.
  Set<SettingsPage> _changedPages = const {};

  void _searched() {}

  @override
  void setState(VoidCallback fn) {
    super.setState(fn);
    // Not on the cache readings' tick or a keystroke in the search, which
    // change no setting.
    if (fn == _pollPerf || fn == _searched) return;
    final keep = _keepEveryRow;
    _keepEveryRow = true;
    try {
      _changedPages = {
        for (final page in SettingsPage.shown)
          if (_resettable(page) && _pageChanged(page)) page,
      };
    } finally {
      _keepEveryRow = keep;
    }
  }

  void _collect(SettingsPage page) {
    final ui = Provider.of<LumitUiState>(context, listen: false);
    if (page == SettingsPage.previewAndCache && _perf == null) _pollPerf();
    if (page == SettingsPage.export && _exportDefaults == null) {
      _readExportDefaults();
    }
    _sectionsOf(page, ui.theme, ui);
  }

  /// A switch row — the drawing's pill, not a checkbox: the same answer, in the
  /// shape the Settings drawing gives it. [setting] stands in for the table's
  /// answer where the default isn't one value.
  Widget? _flag(
    LumitTheme t,
    String key,
    String title, {
    required bool value,
    required ValueChanged<bool> set,
    SettingState? setting,
  }) =>
      _row(
        t,
        title,
        _carry(setting ?? _setting(key, value, set), HouseToggle(
          key: ValueKey<String>(key),
          value: value,
          onChanged: (on) => setState(() => set(on)),
        )),
      );

  Widget _dropdown<T>({
    required String key,
    required T value,
    required List<T> options,
    required String Function(T) label,
    required ValueChanged<T> onChanged,
    String? Function(T)? group,
    double width = _ddNarrow,
    ValueChanged<T>? onPreview,
    VoidCallback? onPreviewEnd,
  }) =>
      _carry(_setting(key, value, onChanged), SizedBox(
        width: width,
        height: settingsControlHeight,
        child: BareDropdown<T>(
          key: ValueKey<String>(key),
          value: value,
          options: options,
          label: label,
          group: group,
          onChanged: onChanged,
          onPreview: onPreview,
          onPreviewEnd: onPreviewEnd,
        ),
      ));

  /// A page: its sections, in order, with the ones the search emptied dropped
  /// and the first survivor left without a rule above it. Each kicker's
  /// right-click puts the page back.
  List<Widget> _sections(
    LumitTheme t,
    List<(String, List<Widget?>)> sections,
  ) {
    final page = _building;
    final reset = page != null && _resettable(page) && _names == null
        ? () => _resetPage(page)
        : null;
    final changed = page != null && _changedOn(page);
    final out = <Widget>[];
    for (final (title, rows) in sections) {
      final built = rows.whereType<Widget>();
      // Built whole for a search: all of a section named by the query, and
      // otherwise the rows that are.
      final kept = !_keepEveryRow || _pageNamed || _saysQuery(title)
          ? built.toList()
          : built.where(_matched.contains).toList();
      if (kept.isEmpty) continue;
      out.add(settingsSection(t, title, kept,
          first: out.isEmpty, onResetPage: reset, pageChanged: changed));
    }
    return out;
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final ui = Provider.of<LumitUiState>(context);
    _wantedKeyed = false;
    final page = Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Builder(
          builder: (context) => GestureDetector(
            onSecondaryTapUp: (d) => showWindowMenu(context, d.globalPosition,
                onClose: widget.onClose),
            child: _header(t, ui),
          ),
        ),
        Expanded(child: _pageBody(t, ui)),
      ],
    );

    // No width or height of its own: the window frame around it is what has the
    // size, so the corner grip can change it.
    //
    return dialogSurface(
      context,
      t,
      Entrance.content(
        spec: ThemeScope.of(context).motion.content,
        rise: ThemeScope.of(context).motion.contentRise,
        blur: ThemeScope.of(context).motion.contentBlur,
        child: Row(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            SizedBox(
              width: _sidebarWidth(t),
              child: Row(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  Expanded(child: _sidebar(t)),
                  Container(width: 1, color: t.m.line),
                ],
              ),
            ),
            Expanded(child: page),
          ],
        ),
      ),
    );
  }

  double _sidebarWidth(LumitTheme t) => switch (t.shape) {
        ThemeShape.studio => settingsSidebarWidth,
        ThemeShape.lantern => settingsSidebarWidth + 8,
      };


  Widget _header(LumitTheme t, LumitUiState ui) => Container(
        key: const ValueKey('settings-title-strip'),
        height: settingsHeaderHeight,
        decoration: BoxDecoration(
          border: Border(bottom: BorderSide(color: t.m.line)),
        ),
        padding: const EdgeInsetsDirectional.only(
            start: settingsPagePadding + 2, end: settingsNavInset + 4),
        child: Row(
          children: [
            Expanded(
              child: Text(
                _everywhere ? l10n.settingsTitle : _page.label,
                key: const ValueKey('settings-page-title'),
                maxLines: 1,
                overflow: TextOverflow.ellipsis,
                style: t.heading.copyWith(fontSize: 18),
              ),
            ),
            if (_resettable(_page)) ...[
              _headerMark(
                t,
                key: 'settings-reset-page',
                glyphName: LumitIcons.reset,
                tooltip: l10n.settingsResetPage,
                onTap: _everywhere || !_changedOn(_page)
                    ? null
                    : () => _resetPage(_page),
              ),
              const SizedBox(width: 2),
            ],
            _headerMark(
              t,
              key: 'settings-close',
              glyphName: LumitIcons.close,
              tooltip: l10n.close,
              onTap: widget.onClose,
            ),
          ],
        ),
      );

  Widget _headerMark(
    LumitTheme t, {
    required String key,
    required String glyphName,
    required String tooltip,
    required VoidCallback? onTap,
  }) =>
      LumitTooltip(
        message: tooltip,
        child: HoverFill(
          cursor: onTap == null
              ? SystemMouseCursors.basic
              : SystemMouseCursors.click,
          radius: BorderRadius.circular(_navCorner(t)),
          child: GestureDetector(
            key: ValueKey<String>(key),
            behavior: HitTestBehavior.opaque,
            onTap: onTap,
            child: SizedBox(
              width: 30,
              height: 30,
              child: Center(
                child: glyph.LumitIcon(
                  glyphName,
                  size: settingsCloseGlyph,
                  colour: onTap == null
                      ? t.textMuted.withValues(alpha: 0.4)
                      : t.textSecondary,
                  semanticLabel: tooltip,
                ),
              ),
            ),
          ),
        ),
      );

  double _navCorner(LumitTheme t) => t.m.rMd;

  /// Whether [page] is the one marked in the sidebar. None is while a search
  /// lists rows from all of them.
  bool _marked(SettingsPage page) => _page == page && !_everywhere;

  Widget _sidebar(LumitTheme t) {
    final shape = t.shape;
    final searchEdge = shape == ThemeShape.lantern ? 12.0 : settingsNavInset + 2;
    final body = Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Padding(
          padding:
              EdgeInsets.fromLTRB(searchEdge, 14, searchEdge, 8),
          child: SizedBox(
            height: settingsSearchHeight,
            child: HouseTextField(
              key: const ValueKey('settings-search'),
              controller: _searchController(),
              width: double.infinity,
              padding: const EdgeInsets.symmetric(horizontal: 10),
              hint: l10n.searchSettings,
            ),
          ),
        ),
        Expanded(
          child: SingleChildScrollView(
            padding: const EdgeInsets.only(bottom: 12),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [
                for (final page in SettingsPage.shown) ...[
                  if (page.startsGroup)
                    const SizedBox(height: settingsNavGroupGap),
                  _navEntry(t, page),
                ],
              ],
            ),
          ),
        ),
      ],
    );
    return body;
  }

  Widget _navEntry(LumitTheme t, SettingsPage page) {
    final shape = t.shape;
    final marked = _marked(page);
    final lantern = shape == ThemeShape.lantern;
    final corner = BorderRadius.circular(t.m.rowRadius);
    final height = switch (shape) {
      ThemeShape.studio => settingsNavRow,
      ThemeShape.lantern => settingsNavRow + 4,
    };
    return Padding(
      padding: EdgeInsets.symmetric(
          horizontal: lantern ? 8 : settingsNavInset,
          vertical: lantern ? 2 : 1),
      child: pageMenu(
        _resettable(page) ? () => _resetPage(page) : null,
        changed: () => _pageChanged(page),
        HoverFill(
          selected: marked,
          radius: corner,
          child: GestureDetector(
            key: ValueKey<String>('settings-page-${page.name}'),
            behavior: HitTestBehavior.opaque,
            onTap: () => _openPage(page),
            child: _changedDot(
              t,
              page,
              height,
              Container(
                height: height,
                alignment: AlignmentDirectional.centerStart,
                padding: EdgeInsetsDirectional.only(
                    start: lantern ? 18 : 14, end: 10),
                child: Row(
                  children: [
                    Expanded(
                      child: Text(page.label,
                          maxLines: 1,
                          overflow: TextOverflow.ellipsis,
                          style: marked
                              ? t.bodyPrimary
                                  .copyWith(fontWeight: FontWeight.w500)
                              : t.body),
                    ),
                  ],
                ),
              ),
            ),
          ),
        ),
      ),
    );
  }

  Widget _changedDot(
          LumitTheme t, SettingsPage page, double height, Widget row) =>
      Stack(children: [
        row,
        if (_changedPages.contains(page))
          PositionedDirectional(
            start: 6,
            top: (height - settingsChangedMark) / 2,
            child: Container(
              key: ValueKey<String>('settings-page-changed-${page.name}'),
              width: settingsChangedMark,
              height: settingsChangedMark,
              decoration: BoxDecoration(
                  color: t.textSecondary, shape: BoxShape.circle),
            ),
          ),
      ]);

  List<Widget> _sectionsOf(SettingsPage page, LumitTheme t, LumitUiState ui) {
    final was = _building;
    _building = page;
    _settingsOn[page] = [];
    try {
      return switch (page) {
        SettingsPage.general => _general(t, ui),
        SettingsPage.account => _accountPage(ui),
        SettingsPage.appearance => _appearance(t, ui),
        SettingsPage.timeline => _timeline(t, ui),
        SettingsPage.viewer => _viewer(t, ui),
        SettingsPage.audio => _audioPage(t, ui),
        SettingsPage.audioPlugins => _audioPluginPage(t),
        SettingsPage.autosave => _autosavePage(t, ui),
        SettingsPage.export => _exportPage(t, ui),
        SettingsPage.addons => _addonsPage(t, ui),
        SettingsPage.previewAndCache => _performance(t, ui),
        SettingsPage.shortcuts => _keymap(t, ui),
      };
    } finally {
      _building = was;
    }
  }

  /// The Account page, which draws and redraws itself. Asked only what its
  /// rows are called, it says and draws nothing.
  List<Widget> _accountPage(LumitUiState ui) {
    if (_names != null) {
      accountSettingsRows().forEach(_matches);
      return const [];
    }
    if (!accountSettingsRows().any(_matches)) return const [];
    return [AccountSettings(ui: ui, matches: _matches)];
  }

  /// What a search keeps of [page]: all of it when the word is the page's name,
  /// all of a section when it is the section's, and otherwise the rows named
  /// it. So "cache" finds the cache sections, whose rows are Budget and In use.
  List<Widget> _foundOn(SettingsPage page, LumitTheme t, LumitUiState ui) {
    // The Account page keeps its own rows and answers [_matches] itself.
    if (page == SettingsPage.account) return _sectionsOf(page, t, ui);
    _keepEveryRow = true;
    _pageNamed = _saysQuery(page.label);
    _matched.clear();
    try {
      return _sectionsOf(page, t, ui);
    } finally {
      _keepEveryRow = false;
    }
  }

  /// What a search found: each page's surviving rows, live as they are on the
  /// page, under a band with the page's name. Pressing the band goes to the
  /// page.
  List<Widget> _found(LumitTheme t, LumitUiState ui) => [
        for (final page in SettingsPage.shown)
          if (_foundOn(page, t, ui) case final sections
              when sections.isNotEmpty) ...[
            pageMenu(
                _resettable(page) ? () => _resetPage(page) : null,
                changed: () => _changedOn(page),
                Padding(
                  padding: const EdgeInsetsDirectional.fromSTEB(
                      settingsPagePadding - 6, settingsSectionGap, 0, 0),
                  child: Align(
                    alignment: AlignmentDirectional.centerStart,
                    child: HoverFill(
                      radius: BorderRadius.circular(_navCorner(t)),
                      child: GestureDetector(
                        key: ValueKey<String>('settings-found-${page.name}'),
                        behavior: HitTestBehavior.opaque,
                        onTap: () => _openPage(page),
                        child: Padding(
                          padding: const EdgeInsets.symmetric(
                              horizontal: 6, vertical: 4),
                          child: Text(page.label,
                              style: t.bodyPrimary
                                  .copyWith(fontWeight: FontWeight.w500)),
                        ),
                      ),
                    ),
                  ),
                )),
            ...sections,
            ],
      ];

  Widget _pageBody(LumitTheme t, LumitUiState ui) {
    final sections = _everywhere ? _found(t, ui) : _sectionsOf(_page, t, ui);
    return Stack(children: [
      HouseScrollbar(
        controller: _scroll,
        thumbVisibility: true,
        trackVisibility: true,
        thickness: _gutterThickness,
        padding: const EdgeInsetsDirectional.fromSTEB(
            0, _gutterEnds, _gutterInset, _gutterEnds),
        // Built whole, so the thumb is sized from the page's real length rather
        // than a lazy list's guess, and without the app's own second scrollbar.
        // Faded where it is cut, so a page longer than the window says so.
        child: EdgeFade(
          axis: Axis.vertical,
          child: ScrollConfiguration(
          behavior: ScrollConfiguration.of(context).copyWith(scrollbars: false),
          child: NotificationListener<ScrollMetricsNotification>(
            onNotification: (_) {
              _resized.value++;
              return false;
            },
            child: SingleChildScrollView(
            key: ValueKey<String>(
                'settings-body-${_everywhere ? 'search' : _page.name}'),
            controller: _scroll,
            // The scroll view above is keyed by page, so this mounts afresh
            // for each one and plays once: a page comes up into place rather
            // than cutting. A search is a page of its own, so it starts from
            // its top, and typing more into it replays nothing.
            child: Entrance(
              spec: _pageTurns == 0
                  ? MotionSpec.still
                  : ThemeScope.of(context).motion.reveal,
              rise: ThemeScope.of(context).motion.revealRise,
              child: Align(
                alignment: Alignment.topCenter,
                child: ConstrainedBox(
                  constraints:
                      const BoxConstraints(maxWidth: settingsPageMeasure),
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.stretch,
                    children: [
                      ...sections,
                      if (sections.isEmpty)
                        Padding(
                          padding: const EdgeInsets.all(16),
                          child: Text(l10n.settingsNoMatches,
                              key: const ValueKey('settings-no-matches'),
                              style: t.small.copyWith(color: t.textMuted)),
                        ),
                      const SizedBox(height: settingsPagePadding + 4),
                    ],
                  ),
                ),
              ),
            ),
          ),
          ),
        ),
        ),
      ),
      // **6.16: dragging the scrollbar scrolls, it does not carry the window
      // off.** `RawScrollbar` answers a *tap* on its track and a drag on its
      // thumb, and with a mouse nothing else answers a drag at all — a list
      // is not drag-scrolled by a mouse — so a drag that began anywhere on
      // the gutter fell through to the movable window's own pan and
      // took the whole dialog with it. This claims the gutter's own six
      // pixels: translucent, so a tap still reaches the track underneath and
      // pages the way it always did, and above the thumb, whose drag it
      // reproduces exactly (the ratio below is the one the thumb is drawn
      // with).
      PositionedDirectional(
        key: const ValueKey('settings-gutter'),
        end: _gutterInset,
        top: _gutterEnds,
        bottom: _gutterEnds,
        width: _gutterThickness + scrollbarSwell,
        child: GestureDetector(
          supportedDevices: dragDevices,
          behavior: HitTestBehavior.translucent,
          onVerticalDragUpdate: _dragGutter,
        ),
      ),
    ]);
  }

  /// A drag on the gutter, in the page the drag started on.
  ///
  /// The thumb is the viewport's share of the whole page, so a pixel of gutter
  /// is worth as much of the page as a pixel of thumb: the same ratio the
  /// scrollbar draws itself with, which is what makes the thumb keep up with
  /// the pointer rather than lag behind it.
  void _dragGutter(DragUpdateDetails d) {
    if (!_scroll.hasClients) return;
    final position = _scroll.position;
    final viewport = position.viewportDimension;
    final range = position.maxScrollExtent;
    if (viewport <= 0 || range <= 0) return;
    _scroll.jumpTo(
        (position.pixels + d.delta.dy * (viewport + range) / viewport)
            .clamp(0.0, range));
  }

  /// Put [page] back the way it ships. Each row knows where its setting
  /// stands and how to put it back, so the page is built unseen and every
  /// row that differs is reset. The keymap goes back to the stock one, and
  /// Preview and cache puts the quality tier back too. It can't be undone,
  /// so it asks first.
  Future<void> _resetPage(SettingsPage page) async {
    if (!await askBefore(
        context, l10n.settingsResetPageAsk(page.label), l10n.reset)) {
      return;
    }
    if (!mounted) return;
    final ui = Provider.of<LumitUiState>(context, listen: false);
    if (page == SettingsPage.shortcuts) {
      unawaited(_resetKeymap(ui.keymap));
      return;
    }
    if (!_resettable(page)) return;
    _collect(page);
    for (final setting in [...?_settingsOn[page]]) {
      if (setting.changed) setting.reset?.call();
    }
    if (page == SettingsPage.previewAndCache) _perfEdit(resetRealtime);
    setState(() {});
  }

  Future<void> _resetKeymap(KeymapState km) async {
    await km.loadPreset(BridgeKeymapPreset.lumit);
    if (!mounted) return;
    _vegasDrags(false);
    setState(() {});
  }

  /// A speed limit for footage in a shared project, in kilobytes a second,
  /// from a short list. Whatever was typed in the Shared project window is
  /// in the list too, so this never shows a number that is not the one set.
  Widget _shareLimit(String key, int now, ValueChanged<int> set) =>
      _dropdown<int>(
        key: key,
        value: now,
        options: {0, 128, 256, 512, 1024, 2048, 5120, 10240, 25600, now}.toList()
          ..sort(),
        width: _ddWide,
        label: (limit) => limit == 0
            ? l10n.settingsShareNoLimit
            : l10n.settingsShareLimitValue(limit),
        onChanged: (limit) => setState(() => set(limit)),
      );

  List<Widget> _general(LumitTheme t, LumitUiState ui) => _sections(t, [
        (
          l10n.settingsGroupDisplay,
          [
            _row(
              t,
              l10n.settingsLanguage,
              _dropdown<String?>(
                key: 'settings-language',
                // Null first: following the machine is the default, and the one
                // choice that is not a language in the list.
                value: ui.workspace.interface.language,
                options: [null, ...languageNames.keys],
                width: _ddWide,
                // Each language names itself, so this list reads the same
                // whichever language Lumit is currently in — somebody who picked
                // one they cannot read can still find their way back.
                label: (tag) => tag == null
                    ? l10n.languageFollowSystem
                    : languageNames[tag]!,
                onChanged: (tag) => setState(() => ui.setLanguage(tag)),
              ),
            ),
          ],
        ),
        (
          l10n.settingsGroupWorkspace,
          [
            // Off means Lumit opens straight into the shell; the Viewer
            // offers the same two ways to start until something is displayed,
            // so nothing is hidden by turning this off.
            _flag(t, 'settings-welcome-on-launch', l10n.settingsWelcomeOnLaunch,
                value: ui.workspace.showWelcomeOnLaunch,
                set: ui.workspace.setShowWelcomeOnLaunch),
            // Closing the window leaves Lumit in the tray, for the phones.
            _flag(t, 'settings-keep-running', l10n.settingsKeepRunning,
                value: ui.workspace.keepRunning, set: (on) {
              ui.workspace.setKeepRunning(on);
              unawaited(applyBackground(ui.workspace));
            }),
            if (ui.workspace.keepRunning)
              _flag(t, 'settings-open-at-sign-in', l10n.settingsOpenAtSignIn,
                  value: ui.workspace.openAtSignIn, set: (on) {
                ui.workspace.setOpenAtSignIn(on);
                unawaited(applyBackground(ui.workspace));
              }),
            _row(
              t,
              l10n.settingsProjectTemplate,
              _carry(_setting('settings-project-template',
                  ui.workspace.projectTemplate, ui.workspace.setProjectTemplate,
                  copy: _path(ui.workspace.projectTemplate)), Row(
                mainAxisSize: MainAxisSize.min,
                children: [
                  HouseButton(
                    key: const ValueKey('settings-project-template'),
                    small: true,
                    onPressed: () async {
                      final path = await pickProjectToOpen();
                      if (path == null || !mounted) return;
                      setState(() => ui.workspace.setProjectTemplate(path));
                    },
                    child: Text(l10n.chooseEllipsis, style: t.small),
                  ),
                  if (ui.workspace.projectTemplate.isNotEmpty) ...[
                    const SizedBox(width: 6),
                    HouseButton(
                      key: const ValueKey('settings-project-template-clear'),
                      small: true,
                      onPressed: () =>
                          setState(() => ui.workspace.setProjectTemplate('')),
                      child: Text(l10n.clear, style: t.small),
                    ),
                  ],
                ],
              )),
              description: ui.workspace.projectTemplate,
            ),
            _row(
              t,
              l10n.settingsPanelLayout,
              HouseButton(
                key: const ValueKey('settings-reset-workspace'),
                small: true,
                onPressed: () => setState(ui.resetLayout),
                child: Text(l10n.menuResetWorkspace, style: t.small),
              ),
            ),
          ],
        ),
        if (!kIsWeb)
          (
            l10n.settingsGroupPrivacy,
            [
              _flag(t, 'settings-share-usage', l10n.usageShare,
                  value: ui.workspace.shareUsage, set: (on) {
                if (!on) ui.usage.forget();
                ui.workspace.setShareUsage(on);
              }),
              _row(
                t,
                l10n.usageSentTitle,
                HouseButton(
                  key: const ValueKey('settings-usage-sent'),
                  small: true,
                  onPressed: () => showUsageSent(context, ui.usage),
                  child: Text(l10n.usageWhatIsSent, style: t.small),
                ),
              ),
            ],
          ),
        // The same updater the Help menu drives, seen from the other side: one
        // service, two views, so they can never disagree about whether a check
        // is running or an update is waiting.
        (
          l10n.settingsGroupUpdates,
          [
            _flag(t, 'settings-auto-update', l10n.settingsAutomaticUpdates,
                value: ui.workspace.autoUpdate,
                set: ui.workspace.setAutoUpdate),
            // A nightly follows nightlies unless told not to, and a release
            // doesn't, so the default is whichever this build is.
            _flag(t, 'settings-nightly', l10n.settingsNightlyBuilds,
                value: ui.updates.followsNightly,
                set: (on) => _setNightly(ui, on),
                setting: _noted(SettingState(
                    changed:
                        ui.updates.followsNightly != ui.updates.runningNightly,
                    reset: () => _setNightly(ui, ui.updates.runningNightly)))),
            // A nightly's own icon, or the regular one. Only a nightly has
            // both to choose between.
            if (ui.updates.runningNightly && appIconCanChange)
              _flag(t, 'settings-nightly-icon', l10n.settingsNightlyIcon,
                  value: ui.workspace.nightlyIcon, set: (on) {
                ui.workspace.setNightlyIcon(on);
                ui.applyAppIcon();
              }),
            // The whole row watches the service, not just its button: the line
            // under it is the part that says what was found, and a stale
            // sentence beside a live button would be worse than either alone.
            if (_matches(l10n.settingsThisVersion))
              _listed(l10n.settingsThisVersion, ListenableBuilder(
                listenable: ui.updates,
                builder: (context, _) => settingsRow(
                  t,
                  l10n.settingsThisVersion,
                  _updateStatusLine(ui),
                  _carry(SettingState(copy: _installed), HouseButton(
                    key: const ValueKey('settings-check-updates'),
                    small: true,
                    onPressed: ui.updates.busy
                        ? null
                        : () => pressUpdateRow(
                              context,
                              updates: ui.updates,
                              notice: context.read<LumitState>().postNotice,
                              projectIsDirty: () =>
                                  context
                                      .read<LumitState>()
                                      .project
                                      ?.isDirty() ??
                                  false,
                              saveProject: () => saveProjectFrb(
                                  context.read<LumitState>(), ui,
                                  leaving: true),
                            ),
                    child: Text(ui.updates.menuLabel, style: t.small),
                  )),
                ),
              )),
          ],
        ),
        (
          l10n.settingsGroupSharing,
          [
            _row(
              t,
              l10n.settingsShareUpLimit,
              _shareLimit('settings-share-up-limit', ui.workspace.shareUpLimit,
                  (limit) => ui.workspace.setShareLimits(up: limit)),
            ),
            _row(
              t,
              l10n.settingsShareDownLimit,
              _shareLimit(
                  'settings-share-down-limit',
                  ui.workspace.shareDownLimit,
                  (limit) => ui.workspace.setShareLimits(down: limit)),
            ),
          ],
        ),
        (
          l10n.settingsGroupConnections,
          [
            _row(
              t,
              l10n.settingsDiscordStatus,
              _dropdown<DiscordStatus>(
                key: 'settings-discord-status',
                value: ui.workspace.discordStatus,
                options: DiscordStatus.values,
                width: _ddWide,
                label: (status) => switch (status) {
                  DiscordStatus.off => l10n.off,
                  DiscordStatus.app => l10n.settingsDiscordStatusApp,
                  DiscordStatus.names => l10n.settingsDiscordStatusNames,
                },
                onChanged: (status) => setState(() {
                  ui.workspace.setDiscordStatus(status);
                  ui.pushDiscordStatus();
                }),
              ),
            ),
            // Off until turned on: it is the one way another program can
            // reach the open project.
            _flag(t, 'settings-live-endpoint', l10n.settingsLiveEndpoint,
                value: ui.workspace.liveEndpoint, set: (on) {
              ui.workspace.setLiveEndpoint(on);
              ui.applyLiveEndpoint();
            }),
            // Converted once into the preset library, so the Effects &
            // presets panel lists them beside Lumit's own.
            _row(
              t,
              l10n.settingsAfterEffectsPresets,
              HouseButton(
                key: const ValueKey('settings-import-ffx'),
                small: true,
                onPressed: () => _importFfxPresets(ui),
                child: Text(l10n.menuImport, style: t.small),
              ),
              description: _ffxMessage ?? '',
            ),
            // Picked here, or the one found on the machine. Clear goes back
            // to looking.
            _row(
              t,
              l10n.settingsBlender,
              _carry(_setting('settings-blender', ui.workspace.blenderPath,
                  (String path) => _chooseBlender(ui, path),
                  copy: _path(_blender?.path ?? '')), Row(
                mainAxisSize: MainAxisSize.min,
                children: [
                  HouseButton(
                    key: const ValueKey('settings-blender'),
                    small: true,
                    onPressed: () async {
                      final path = await pickProgram();
                      if (path == null || !mounted) return;
                      _chooseBlender(ui, path);
                    },
                    child: Text(l10n.chooseEllipsis, style: t.small),
                  ),
                  if (ui.workspace.blenderPath.isNotEmpty) ...[
                    const SizedBox(width: 6),
                    HouseButton(
                      key: const ValueKey('settings-blender-clear'),
                      small: true,
                      onPressed: () => _chooseBlender(ui, ''),
                      child: Text(l10n.clear, style: t.small),
                    ),
                  ],
                ],
              )),
              description: switch ((_blenderLooked, _blender)) {
                (false, _) => '',
                (true, null) => l10n.settingsBlenderNotFound,
                (true, final found?) =>
                  l10n.settingsBlenderFound(found.version, found.path),
              },
            ),
          ],
        ),
        (l10n.settingsGroupControlSurfaces, _controlSurfaces(t, ui)),
        (
          l10n.settingsGroupScripts,
          [
            // The folder File ▸ Scripts lists. Clear goes back to Lumit's own.
            _row(
              t,
              l10n.settingsScriptsFolder,
              _carry(_setting('settings-scripts-folder',
                  ui.workspace.scriptsFolder, ui.workspace.setScriptsFolder,
                  copy: _path(ui.workspace.scriptsFolder.isEmpty
                      ? _ownScriptsFolder
                      : ui.workspace.scriptsFolder)), Row(
                mainAxisSize: MainAxisSize.min,
                children: [
                  HouseButton(
                    key: const ValueKey('settings-scripts-folder'),
                    small: true,
                    onPressed: () async {
                      final folder = await pickFolder();
                      if (folder == null || !mounted) return;
                      setState(() => ui.workspace.setScriptsFolder(folder));
                    },
                    child: Text(l10n.chooseEllipsis, style: t.small),
                  ),
                  if (ui.workspace.scriptsFolder.isNotEmpty) ...[
                    const SizedBox(width: 6),
                    HouseButton(
                      key: const ValueKey('settings-scripts-folder-clear'),
                      small: true,
                      onPressed: () =>
                          setState(() => ui.workspace.setScriptsFolder('')),
                      child: Text(l10n.clear, style: t.small),
                    ),
                  ],
                ],
              )),
              description: ui.workspace.scriptsFolder.isEmpty
                  ? _ownScriptsFolder
                  : ui.workspace.scriptsFolder,
            ),
            // The script each event runs, from the Scripts folder. None is
            // what a fresh install has.
            for (final (event, title) in [
              (ScriptEvent.export, l10n.settingsScriptAfterExport),
              (ScriptEvent.open, l10n.settingsScriptAfterOpen),
              (ScriptEvent.save, l10n.settingsScriptAfterSave),
            ])
              _row(
                t,
                title,
                _dropdown<String?>(
                  key: 'settings-event-script-${event.name}',
                  value: ui.workspace.eventScripts[event],
                  options: [
                    null,
                    ..._scriptsIn(ui.workspace.scriptsFolder),
                    // One set before the folder changed stays until replaced.
                    if (ui.workspace.eventScripts[event] case final set?
                        when !_scriptsIn(ui.workspace.scriptsFolder)
                            .contains(set))
                      set,
                  ],
                  width: _ddWide,
                  label: (script) => script ?? l10n.none,
                  onChanged: (script) => setState(
                      () => ui.workspace.setEventScript(event, script)),
                ),
              ),
          ],
        ),
      ]);

  /// Change channel, asking first on the way in: a nightly can save a project
  /// the stable version cannot open.
  Future<void> _setNightly(LumitUiState ui, bool on) async {
    if (on && !await confirmNightlyBuilds(context)) return;
    await ui.setNightlyUpdates(on);
    if (mounted) setState(() {});
  }

  /// What this build is, read over the bridge once: the row rebuilds with
  /// every update-service notification, and the installed version cannot
  /// change under a running process.
  late final String _installed = lumitProductVersion();

  late final String _ownScriptsFolder = scriptsFolderIn('') ?? '';

  /// The scripts in the Scripts folder, read from disk once for each folder
  /// the window shows.
  (String, List<String>)? _scripts;
  List<String> _scriptsIn(String chosen) {
    if (_scripts case (final folder, final scripts) when folder == chosen) {
      return scripts;
    }
    var scripts = const <String>[];
    try {
      final folder = scriptsFolderIn(chosen);
      if (folder != null) scripts = listScripts(folder: folder);
    } catch (_) {}
    _scripts = (chosen, scripts);
    return scripts;
  }

  String _updateStatusLine(LumitUiState ui) => switch (ui.updates.stage) {
        UpdateStage.upToDate => l10n.updateUpToDate(_installed),
        UpdateStage.available =>
          l10n.updateAvailable(_installed, '${ui.updates.release?.version}'),
        UpdateStage.ready =>
          l10n.updateReady(_installed, '${ui.updates.release?.version}'),
        UpdateStage.failed =>
          '$_installed. ${ui.updates.failure ?? l10n.updateCheckDidNotFinish}',
        _ => _installed,
      };

  List<Widget> _appearance(LumitTheme t, LumitUiState ui) {
    final settings = ui.workspace.interface;
    return _sections(t, [
      (
        l10n.settingsStyle,
        [
          _row(
            t,
            l10n.settingsShape,
            _dropdown<String>(
              key: 'settings-shape',
              value: ui.workspace.customStyle == null
                  ? ui.shape.name
                  : 'style:${ui.workspace.customStyle}',
              options: [
                for (final shape in ThemeShape.values) shape.name,
                for (final style in ui.workspace.styles) 'style:${style.name}',
              ],
              label: (v) => switch (v) {
                'studio' => l10n.shapeStudio,
                'lantern' => l10n.shapeLantern,
                _ => v.substring('style:'.length),
              },
              group: (v) =>
                  v.startsWith('style:') ? l10n.settingsStylesFolder : null,
              onChanged: (v) => setState(() {
                if (v.startsWith('style:')) {
                  ui.workspace.setCustomStyle(v.substring('style:'.length));
                } else {
                  ui.setShape(ThemeShape.values.byName(v));
                }
              }),
            ),
          ),
          // A person's own styles: one file each, or a folder each, in the
          // folder beside the workspace store. Read again when a file
          // changes or the window comes back.
          _row(
            t,
            l10n.settingsStylesFolder,
            Wrap(
              spacing: 6,
              runSpacing: 6,
              children: [
                HouseButton(
                  key: const ValueKey('settings-style-import'),
                  small: true,
                  onPressed: () => importStyleFromDisk(
                      context, context.read<LumitState>(), ui),
                  child: Text(l10n.menuImport, style: t.small),
                ),
                HouseButton(
                  key: const ValueKey('settings-style-package'),
                  small: true,
                  onPressed: ui.workspace.activeStyle == null
                      ? null
                      : () =>
                          makeStylePackage(context.read<LumitState>(), ui),
                  child: Text(l10n.settingsStylesMakePackage, style: t.small),
                ),
                HouseButton(
                  key: const ValueKey('settings-styles-folder'),
                  small: true,
                  onPressed: () => revealInFolder(
                      path: switch (ui.workspace.activeStyle) {
                    final style? =>
                      '${style.folder}${Platform.pathSeparator}'
                          '${style.name}.$styleFileExtension',
                    null => Workspace.stylesFolder(),
                  }),
                  child: Text(l10n.settingsStylesShowFolder, style: t.small),
                ),
              ],
            ),
            description: ui.workspace.activeStyle?.problems.firstOrNull ?? '',
          ),
          _flag(t, 'settings-reduce-transparency',
              l10n.settingsReduceTransparency,
              value: settings.reduceTransparency, set: (on) {
            settings.reduceTransparency = on;
            ui.workspace.beforeLookChange?.call();
            ui.workspace.recompose();
            ui.workspace.settingsChanged();
          }),
          _row(
            t,
            l10n.settingsLabelCase,
            _dropdown<LabelCase>(
              key: 'settings-label-case',
              value: settings.labelCase,
              options: const [
                LabelCase.caps,
                LabelCase.sentence,
                LabelCase.lower,
              ],
              label: (labelCase) => switch (labelCase) {
                LabelCase.caps => l10n.labelCaseCaps,
                LabelCase.sentence => l10n.labelCaseSentence,
                LabelCase.lower => l10n.labelCaseLower,
              },
              onChanged: (labelCase) => setState(() {
                settings.labelCase = labelCase;
                ui.workspace.recompose();
                ui.workspace.save();
              }),
            ),
          ),
          // Only Lantern has a room to choose; Studio never draws one, so the
          // row would be a dial wired to nothing.
          if (ui.shape == ThemeShape.lantern)
            _row(
              t,
              l10n.settingsRoom,
              _dropdown<LanternRoom>(
                key: 'settings-lantern-room',
                value: settings.room,
                options: LanternRoom.values,
                label: (room) => switch (room) {
                  LanternRoom.auto => l10n.roomByTheme,
                  LanternRoom.day => l10n.roomDay,
                  LanternRoom.night => l10n.roomNight,
                },
                onChanged: (room) => setState(() {
                  settings.room = room;
                  ui.workspace.recompose();
                  ui.workspace.save();
                }),
              ),
            ),
        ],
      ),
      (
        l10n.settingsGroupTheme,
        [
          if (ui.workspace.activeCustomTheme == null)
            _row(
              t,
              l10n.settingsAccent,
              _carry(
                  _setting('settings-accent', ui.workspace.accentOverride,
                      ui.workspace.setAccent,
                      copy: _hex(t.accent)),
                  _accentSwatches(t, ui))),
          _wide(
            t,
            l10n.settingsColourScheme,
            SchemeGrid(
              key: const ValueKey('settings-scheme'),
              workspace: ui.workspace,
              onChoose: (c) => setState(() => ui.workspace.choose(c)),
            ),
            _setting('settings-scheme', ui.workspace.themeChoice,
                ui.workspace.choose),
          ),
          _row(
            t,
            l10n.settingsCustomColours,
            HouseButton(
              key: const ValueKey('settings-customise'),
              small: true,
              onPressed: () async {
                await showThemeEditorFrb(context, ui);
                if (mounted) setState(() {});
              },
              child: Text(l10n.customiseEllipsis, style: t.small),
            ),
          ),
          _row(t, l10n.settingsYourThemes, _themeShelf(t, ui),
              description: _themeMessage ?? ''),
          _flag(t, 'settings-themed-splash', l10n.settingsSplashUsesThemeColour,
              value: ui.workspace.themedSplash,
              set: ui.workspace.setThemedSplash),
        ],
      ),
      (
        l10n.settingsPageInterface,
        [
          _row(t, l10n.settingsScale, _scaleRow(t, ui)),
          // On or off, and nothing in between: a tooltip is a name, never a
          // lesson (docs/07 §13.2), so there is no longer form to choose
          // between. The switch is the whole setting, and off means no
          // tooltip anywhere — `LumitTooltip` reads it from the theme scope
          // and hands back the bare control.
          _flag(t, 'settings-tooltips', l10n.settingsTooltips,
              value: settings.showTooltips, set: (on) {
            settings.showTooltips = on;
            ui.workspace.settingsChanged();
          }),
          _row(
            t,
            l10n.settingsMotion,
            _dropdown<AnimationLevel>(
              key: 'settings-animation',
              value: ui.workspace.animationLevel,
              options: AnimationLevel.values,
              label: (a) => switch (a) {
                AnimationLevel.all => l10n.motionFull,
                AnimationLevel.minimal => l10n.motionMinimal,
                AnimationLevel.none => l10n.none,
              },
              onChanged: (a) =>
                  setState(() => ui.workspace.setAnimationLevel(a)),
            ),
          ),
          // `recompose`, not `settingsChanged`: density lives on the built
          // theme, so the theme has to be rebuilt before anything is told to
          // redraw. `recompose` notifies; `save` is still ours to call.
          _flag(t, 'settings-compact', l10n.settingsCompact,
              value: settings.compact, set: (on) {
            settings.compact = on;
            ui.workspace.recompose();
            ui.workspace.save();
          }),
          _row(
            t,
            l10n.settingsChromeLabels,
            _dropdown<ChromeLabels>(
              key: 'settings-chrome-labels',
              value: settings.chromeLabels,
              options: ChromeLabels.values,
              label: (mode) => switch (mode) {
                ChromeLabels.words => l10n.chromeLabelsWords,
                ChromeLabels.icons => l10n.chromeLabelsIcons,
                ChromeLabels.iconsEverywhere =>
                  l10n.chromeLabelsIconsEverywhere,
              },
              width: _ddWide,
              onChanged: (mode) => setState(() {
                settings.chromeLabels = mode;
                ui.workspace.settingsChanged();
              }),
            ),
          ),
        ],
      ),
      (
        l10n.settingsGroupViewer,
        [
          _flag(t, 'settings-themed-scopes', l10n.settingsScopesUseThemeColour,
              value: ui.workspace.themedScopes,
              set: ui.workspace.setThemedScopes),
          // The same question for an effect's own graph (owner, desk test).
          // Off, so a Levels histogram's red channel is red and a Curves Red
          // tab draws red; on, the whole graph takes the theme.
          _flag(t, 'settings-themed-effect-graphs',
              l10n.settingsEffectGraphsUseThemeColour,
              value: ui.workspace.themedEffectGraphs,
              set: ui.workspace.setThemedEffectGraphs),
          _flag(t, 'settings-align-first', l10n.settingsAlignToFirstPicked,
              value: settings.alignToFirstPicked, set: (on) {
            settings.alignToFirstPicked = on;
            ui.workspace.settingsChanged();
          }),
          _row(
            t,
            l10n.settingsSurround,
            _dropdown<bool>(
              key: 'settings-themed-surround',
              value: ui.workspace.themedViewerSurround,
              options: const [false, true],
              label: (themed) =>
                  themed ? l10n.surroundThemeColour : l10n.surroundNeutral,
              onChanged: (themed) =>
                  setState(() => ui.workspace.setThemedViewerSurround(themed)),
            ),
          ),
          // How the Viewer's chrome is arranged round the picture, the way
          // the drawing has it. Appearance rather than the Viewer page: the
          // Viewer page is about the *image*, and this is about where the
          // chrome round it sits.
          _row(
            t,
            l10n.settingsViewerBars,
            _dropdown<ViewerBars>(
              key: 'settings-viewer-bars',
              value: settings.viewerBars,
              options: ViewerBars.values,
              label: (bars) => switch (bars) {
                ViewerBars.split => l10n.viewerBarsSplit,
                ViewerBars.top => l10n.viewerBarsTop,
                ViewerBars.bottom => l10n.viewerBarsBottom,
                ViewerBars.deck => l10n.viewerBarsDeck,
              },
              width: _ddWide,
              onChanged: (bars) => setState(() {
                settings.viewerBars = bars;
                ui.workspace.settingsChanged();
              }),
            ),
          ),
          // Where the toolbar stands. Machine-local like the scale: it is a
          // fact about the person's monitor, not about a workspace.
          _row(
            t,
            l10n.settingsToolBarPosition,
            _dropdown<ToolBarPosition>(
              key: 'settings-tool-bar-position',
              value: settings.toolBarPosition,
              options: ToolBarPosition.values,
              label: (position) => switch (position) {
                ToolBarPosition.top => l10n.toolBarTop,
                ToolBarPosition.left => l10n.toolBarLeft,
              },
              onChanged: (position) => setState(() {
                settings.toolBarPosition = position;
                ui.workspace.settingsChanged();
              }),
            ),
          ),
          _flag(t, 'settings-tool-options-beside', l10n.settingsToolOptionsBeside,
              value: settings.toolOptionsBeside, set: (on) {
            settings.toolOptionsBeside = on;
            ui.workspace.settingsChanged();
          }),
          _flag(t, 'settings-range-sliders', l10n.settingsRangeSliders,
              value: settings.rangeSliders, set: (on) {
            settings.rangeSliders = on;
            ui.workspace.settingsChanged();
          }),
          _flag(t, 'settings-command-box', l10n.settingsCommandBox,
              value: settings.commandBox, set: (on) {
            settings.commandBox = on;
            ui.workspace.settingsChanged();
          }),
          // Off unless asked for on Linux. Windows always has it, and macOS
          // keeps its own.
          if (defaultTargetPlatform == TargetPlatform.linux)
            _flag(t, 'settings-own-title-bar', l10n.settingsOwnTitleBar,
                value: linuxOwnTitleBar,
                set: (on) => setState(() => linuxOwnTitleBar = on)),
          _row(
            t,
            l10n.settingsIconSet,
            _dropdown<IconSet>(
              key: 'settings-icon-set',
              value: settings.iconSet,
              options: IconSet.values,
              label: (set) => switch (set) {
                IconSet.regular => l10n.iconSetRegular,
                IconSet.engraved => l10n.iconSetEngraved,
                IconSet.bold => l10n.iconSetBold,
              },
              onChanged: (set) => setState(() {
                settings.iconSet = set;
                ui.workspace.recompose();
                ui.workspace.save();
              }),
            ),
          ),
          // A person's own icons: one SVG per icon, named after it, in the
          // folder beside the workspace store. Read at launch and whenever
          // the window comes back.
          _row(
            t,
            l10n.settingsIconsFolder,
            _carry(SettingState(copy: IconStyle.folder), Column(
              crossAxisAlignment: CrossAxisAlignment.end,
              mainAxisSize: MainAxisSize.min,
              children: [
                Text(
                  l10n.iconsReplaced(IconStyle.overrideCount),
                  style: t.small.copyWith(color: t.textMuted),
                ),
                const SizedBox(height: 4),
                SizedBox(
                  width: 240,
                  child: Text(
                    IconStyle.folder ?? '',
                    key: const ValueKey('settings-icons-folder'),
                    style: t.small.copyWith(color: t.textMuted),
                    textAlign: TextAlign.end,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                  ),
                ),
              ],
            )),
          ),
        ],
      ),
      (
        l10n.settingsGroupPanels,
        [
          // Off by default: the Project panel's rows are a list of names,
          // and the preview card carries the picture.
          _flag(t, 'settings-project-thumbnails',
              l10n.settingsThumbnailsOnFootageRows,
              value: settings.projectThumbnails, set: (on) {
            settings.projectThumbnails = on;
            ui.workspace.settingsChanged();
          }),
          // Off by default: the lane area draws bars, and the names
          // are already a column away in the outline.
          _flag(t, 'settings-layer-names-on-bars',
              l10n.settingsLayerNamesOnLaneBars,
              value: settings.layerNamesOnBars, set: (on) {
            settings.layerNamesOnBars = on;
            ui.workspace.settingsChanged();
          }),
          _flag(t, 'settings-marker-lines', l10n.settingsMarkerLines,
              value: settings.markerLines, set: (on) {
            settings.markerLines = on;
            ui.workspace.settingsChanged();
          }),
          _flag(t, 'settings-timeline-minimap', l10n.settingsTimelineMinimap,
              value: settings.timelineMinimap, set: (on) {
            settings.timelineMinimap = on;
            ui.workspace.settingsChanged();
          }),
          _flag(t, 'settings-wheel-loops-tabs', l10n.settingsWheelLoopsTabs,
              value: settings.wheelLoopsTabs, set: (on) {
            settings.wheelLoopsTabs = on;
            ui.workspace.settingsChanged();
          }),
          _flag(t, 'settings-time-in-frames', l10n.settingsTimeInFrames,
              value: settings.timeInFrames, set: (on) {
            settings.timeInFrames = on;
            ui.workspace.settingsChanged();
          }),
          _row(
            t,
            l10n.settingsWireStyle,
            _dropdown<WireStyle>(
              key: 'settings-wire-style',
              value: settings.wireStyle,
              options: WireStyle.values,
              label: (style) => switch (style) {
                WireStyle.curved => l10n.wireStyleCurved,
                WireStyle.hanging => l10n.wireStyleHanging,
                WireStyle.angled => l10n.wireStyleAngled,
              },
              onChanged: (style) => setState(() {
                settings.wireStyle = style;
                ui.workspace.settingsChanged();
              }),
            ),
          ),
        ],
      ),
      (
        l10n.settingsGroupWaveforms,
        [
          _row(
            t,
            l10n.settingsStyle,
            _dropdown<bool>(
              key: 'settings-multiwave',
              value: settings.multiwaveWaveforms,
              options: const [true, false],
              label: (stack) =>
                  stack ? l10n.waveformFrequency : l10n.waveformPlain,
              onChanged: (stack) => setState(() {
                settings.multiwaveWaveforms = stack;
                ui.workspace.settingsChanged();
              }),
            ),
          ),
          _row(
            t,
            l10n.settingsWaveformChannels,
            _dropdown<bool>(
              key: 'settings-waveform-channels',
              value: settings.combineWaveformChannels,
              options: const [false, true],
              label: (combined) =>
                  combined ? l10n.waveformCombined : l10n.waveformSeparate,
              onChanged: (combined) => setState(() {
                settings.combineWaveformChannels = combined;
                ui.workspace.settingsChanged();
              }),
            ),
          ),
          _row(
            t,
            l10n.settingsAnchor,
            _dropdown<bool>(
              key: 'settings-waveform-from-bottom',
              value: settings.waveformsFromBottom,
              options: const [false, true],
              label: (bottom) =>
                  bottom ? l10n.waveformBottom : l10n.waveformCentre,
              onChanged: (bottom) => setState(() {
                settings.waveformsFromBottom = bottom;
                ui.workspace.settingsChanged();
              }),
            ),
          ),
          _row(
            t,
            l10n.settingsWaveformScale,
            _dropdown<WaveformScale>(
              key: 'settings-waveform-scale',
              value: settings.waveformScale,
              options: WaveformScale.values,
              label: (scale) => switch (scale) {
                WaveformScale.linear => l10n.waveformLinear,
                WaveformScale.squareRoot => l10n.waveformSquareRoot,
                WaveformScale.logarithmic => l10n.waveformLogarithmic,
              },
              onChanged: (scale) => setState(() {
                settings.waveformScale = scale;
                ui.workspace.settingsChanged();
              }),
            ),
          ),
        ],
      ),
    ]);
  }

  VoidCallback? _endAccentPreview;

  /// The six one-click accents, and the hex of whatever the accent actually
  /// is — which is not always one of the six, because the theme editor can
  /// set any colour at all and a custom theme carries its own.
  Widget _accentSwatches(LumitTheme t, LumitUiState ui) => Row(
        mainAxisSize: MainAxisSize.min,
        children: [
          AccentSwatches(
            colours: LumitTheme.accentPresets,
            chosen: LumitTheme.accentPresets
                .indexWhere((c) => _hex(c) == _hex(t.accent)),
            keyOf: (i) =>
                'settings-accent-${_hex(LumitTheme.accentPresets[i])}',
            size: _swatch,
            onShow: (i) {
              _endAccentPreview =
                  i == null ? null : () => ui.workspace.previewAccent(null);
              ui.workspace.previewAccent(
                  i == null ? null : LumitTheme.accentPresets[i]);
            },
            onPick: (i) => setState(
                () => ui.workspace.setAccent(LumitTheme.accentPresets[i])),
          ),
          const SizedBox(width: 6),
          Text(
            _hex(t.accent),
            key: const ValueKey('settings-accent-hex'),
            style: t.mono.copyWith(fontSize: 10, color: t.textMuted),
          ),
        ],
      );

  /// A colour as the drawing writes it: `#35785e`. The channels are read as
  /// the workspace file reads them, so what is shown here and what is stored
  /// there can never drift apart by a rounding.
  static String _hex(Color c) {
    String pair(double channel) =>
        (channel * 255).round().toRadixString(16).padLeft(2, '0');
    return '#${pair(c.r)}${pair(c.g)}${pair(c.b)}';
  }

  /// The interface scale: a track, the number in a well, its unit, and the
  /// note that says when it lands. **On release**, not while dragging: the
  /// scale rebuilds and re-lays out the whole application, and doing that on
  /// every tick of a drag is a slideshow.
  Widget _scaleRow(LumitTheme t, LumitUiState ui) {
    final settings = ui.workspace.interface;
    void set(double percent) => setState(() {
          settings.uiScale = percent / 100;
          ui.workspace.settingsChanged();
        });
    final unit = t.mono.copyWith(fontSize: 10, color: t.textMuted);
    final percent = settings.uiScale * 100;
    return _carry(_setting('settings-ui-scale', percent, set,
        copy: '${percent.round()}'), LayoutBuilder(builder: (context, box) => Row(
      mainAxisSize: MainAxisSize.min,
      children: [
        HouseSlider(
          key: const ValueKey('settings-ui-scale'),
          value: settings.uiScale * 100,
          min: 75,
          max: 200,
          step: 5,
          width: (box.maxWidth - _scaleWell - 40).clamp(40.0, _scaleTrack),
          showValue: false,
          commitOnRelease: true,
          onChanged: set,
        ),
        const SizedBox(width: 8),
        SizedBox(
          width: _scaleWell,
          height: settingsControlHeight,
          child: DragValueField(
            key: const ValueKey('settings-ui-scale-value'),
            value: (settings.uiScale * 100).round(),
            min: 75,
            max: 200,
            decimals: 0,
            resetTo: _shippedNumber('settings-ui-scale'),
            stageLive: false,
            onChanged: (v) => set(v.toDouble()),
          ),
        ),
        const SizedBox(width: 8),
        Text(l10n.unitSymbolPercent, style: unit),
      ],
    )));
  }

  /// What the last theme import or export said. Kept beside the
  /// buttons like the keymap page's message, and for the same reason: a file
  /// that would not read is a fact about the file, not an emergency.
  String? _themeMessage;

  /// Everything you can do to a theme that is not changing one of its colours,
  /// as one row's worth of buttons: five verbs about the same thing, where five
  /// rows saying "Duplicate", "Rename" and so on would be a list of buttons
  /// pretending to be settings.
  Widget _themeShelf(LumitTheme t, LumitUiState ui) {
    final workspace = ui.workspace;
    final custom = workspace.customThemeName;
    return Wrap(
      spacing: 6,
      runSpacing: 6,
      children: [
        HouseButton(
          key: const ValueKey('settings-theme-duplicate'),
          small: true,
          onPressed: () => setState(() {
            workspace.duplicateActiveTheme();
            _themeMessage = null;
          }),
          child: Text(l10n.menuDuplicate, style: t.small),
        ),
        HouseButton(
          key: const ValueKey('settings-theme-rename'),
          small: true,
          // Only one of the user's own can be renamed: a built-in
          // scheme's name is Lumit's, not the user's, and renaming it
          // would leave two people describing different Darks.
          onPressed: custom == null ? null : () => _renameTheme(ui),
          child: Text(l10n.renameEllipsis, style: t.small),
        ),
        HouseButton(
          key: const ValueKey('settings-theme-delete'),
          small: true,
          onPressed: custom == null
              ? null
              : () => setState(() {
                    workspace.deleteCustomTheme(custom);
                    _themeMessage = null;
                  }),
          child: Text(l10n.delete, style: t.small),
        ),
        HouseButton(
          key: const ValueKey('settings-theme-import'),
          small: true,
          onPressed: () => _importTheme(ui),
          child: Text(l10n.menuImport, style: t.small),
        ),
        HouseButton(
          key: const ValueKey('settings-theme-export'),
          small: true,
          onPressed: () => _exportTheme(ui),
          child: Text(l10n.menuExport, style: t.small),
        ),
      ],
    );
  }

  /// Rename the selected theme. The workspace decides the name it lands under,
  /// so a clash with another of the user's own is numbered rather than refused.
  Future<void> _renameTheme(LumitUiState ui) async {
    final workspace = ui.workspace;
    final from = workspace.customThemeName;
    if (from == null) return;
    final asked = await askThemeName(context,
        title: l10n.themeRenameTitle, suggested: from, confirm: l10n.rename);
    if (asked == null || !mounted) return;
    workspace.renameCustomTheme(from, asked);
    setState(() => _themeMessage = null);
  }

  /// Read a theme file and take it in under a name nothing else holds — an
  /// import never overwrites one of the user's own.
  Future<void> _importTheme(LumitUiState ui) async {
    final path = await pickThemeToOpen();
    if (path == null) return;
    final refusal = await ui.workspace.importThemeFile(path);
    if (mounted) setState(() => _themeMessage = refusal);
  }

  /// Write the theme in use out as a file. Offered from a built-in scheme too:
  /// what is exported is the colours on screen, and "the stock dark with my
  /// accent" is a perfectly good thing to send somebody.
  Future<void> _exportTheme(LumitUiState ui) async {
    final workspace = ui.workspace;
    final name = workspace.customThemeName ?? workspace.themeChoice.label;
    final path = await pickThemeSaveLocation(themeFileName(name));
    if (path == null) return;
    try {
      // Written over the scheme it came from, so the file holds only what
      // differs.
      final base = workspace.customThemeName == null
          ? workspace.colorScheme
          : workspace.activeCustomTheme?.base;
      await File(path).writeAsString(
          encodeThemeFile(CustomTheme.from(name, workspace.solidTheme, base: base)));
      if (mounted) setState(() => _themeMessage = l10n.themeExported(name));
    } catch (e) {
      if (mounted) {
        setState(() => _themeMessage = l10n.keymapFileUnwritable);
      }
    }
  }

  /// The Timeline page: how an edit behaves, and what the animation panels
  /// show. The two the first-run screen sets, plus the transport's one. They
  /// sit here as ordinary rows, and independently of each other: the screen
  /// offers its pair together, but somebody who wants Vegas ramps and After
  /// Effects imports is exactly the split docs/07 §13.1 expects to be common.
  List<Widget> _timeline(LumitTheme t, LumitUiState ui) {
    final settings = ui.workspace.interface;
    void changed() => ui.workspace.settingsChanged();
    return _sections(t, [
      (
        l10n.settingsGroupEditing,
        [
          _flag(
              t, 'settings-retime-speed-lens', l10n.settingsRetimeOpensToSpeed,
              value: settings.retimeOpensToSpeed, set: (on) {
            settings.retimeOpensToSpeed = on;
            changed();
          }),
          _flag(t, 'settings-retime-in-seconds',
              l10n.settingsRetimeValuesInSeconds,
              value: settings.retimeInSeconds, set: (on) {
            settings.retimeInSeconds = on;
            changed();
          }),
          _flag(t, 'settings-show-colour-mixing', l10n.settingsShowColourMixing,
              value: ui.workspace.showColourMixing,
              set: ui.workspace.setShowColourMixing),
          // What a recording with the game on one audio stream and the
          // microphone on another becomes when it is placed. A layer can be
          // split or merged afterwards whichever this says.
          _row(
            t,
            l10n.settingsSeveralAudioStreamsArriveAs,
            _dropdown<StreamsArrival>(
              key: 'settings-streams-arrival',
              width: _ddWide,
              value: settings.streamsArrival,
              options: StreamsArrival.values,
              label: (arrival) => switch (arrival) {
                StreamsArrival.first => l10n.streamsArrivalFirst,
                StreamsArrival.mixed => l10n.streamsArrivalMixed,
                StreamsArrival.split => l10n.streamsArrivalSplit,
              },
              onChanged: (arrival) => setState(() {
                settings.streamsArrival = arrival;
                changed();
              }),
            ),
          ),
          _flag(t, 'settings-cut-tracks-any-order',
              l10n.settingsCutTracksInAnyOrder,
              value: settings.cutTracksAnyOrder, set: (on) {
            settings.cutTracksAnyOrder = on;
            changed();
          }),
          _flag(t, 'settings-paste-at-original-time',
              l10n.settingsPasteLayersAtTheirOriginal,
              value: settings.pasteLayersAtOriginalTime, set: (on) {
            settings.pasteLayersAtOriginalTime = on;
            changed();
          }),
          _flag(t, 'settings-playhead-stays',
              l10n.settingsPlayheadStaysWherePlaybackStopped,
              value: settings.playheadStaysOnStop, set: (on) {
            settings.playheadStaysOnStop = on;
            changed();
          }),
          _flag(t, 'settings-wheel-zoom-playhead',
              l10n.settingsScrollWheelZoomsAboutPlayhead,
              value: settings.wheelZoomAtPlayhead, set: (on) {
            settings.wheelZoomAtPlayhead = on;
            changed();
          }),
          _row(
            t,
            l10n.settingsNewKeyframes,
            _dropdown<NewKeyframes>(
              key: 'settings-new-keyframes',
              width: _ddWide,
              value: settings.newKeyframes,
              options: NewKeyframes.values,
              label: (start) => switch (start) {
                NewKeyframes.neighbours => l10n.settingsNewKeyframesMatch,
                NewKeyframes.linear => l10n.easeLinear,
                NewKeyframes.bezier => l10n.keyInterpBezier,
                NewKeyframes.hold => l10n.easeHold,
              },
              onChanged: (start) => setState(() {
                settings.newKeyframes = start;
                changed();
              }),
            ),
          ),
          // Which language a new expression starts in. Each expression keeps
          // its own afterwards, and its editor can change it.
          _row(
            t,
            l10n.settingsNewExpressionsLanguage,
            _dropdown<BridgeExpressionLanguage>(
              key: 'settings-new-expressions-language',
              value: ui.workspace.defaultExpressionLanguage,
              options: expressionLanguages,
              label: expressionLanguageLabel,
              onChanged: (language) => setState(
                  () => ui.workspace.setDefaultExpressionLanguage(language)),
            ),
          ),
        ],
      ),
      (
        l10n.settingsGroupPanels,
        [
          _flag(t, 'settings-transform-in-fx',
              l10n.settingsTransformInEffectControls,
              value: settings.transformInEffectControls, set: (on) {
            settings.transformInEffectControls = on;
            changed();
          }),
          _flag(t, 'settings-fx-key-strip', l10n.settingsFxKeyStrip,
              value: ui.workspace.fxKeyStrip,
              set: ui.workspace.setFxKeyStrip),
          _flag(t, 'settings-easing-in-popup', l10n.settingsShapeEasesInAPopup,
              value: settings.easingInPopup, set: (on) {
            settings.easingInPopup = on;
            changed();
          }),
          // The Cut timeline's Quantise switch, here as well because the
          // Audio timeline reads it and has no switch of its own.
          _flag(t, 'settings-quantise-sound', l10n.settingsQuantiseSound,
              value: settings.quantiseSound, set: (on) {
            settings.quantiseSound = on;
            changed();
          }),
          _flag(t, 'settings-freeze-keeps-sound', l10n.settingsFreezeKeepsSound,
              value: settings.cutFreezeKeepsSound, set: (on) {
            settings.cutFreezeKeepsSound = on;
            changed();
          }),
          _row(t, l10n.transitionDuration, SizedBox(
            width: 80, height: settingsControlHeight,
            child: DragValueField(value: settings.transitionSeconds, min: 0.01, max: 60,
              decimals: 2, suffix: ' s', resetTo: 1,
              onChanged: (v) {setState(() => settings.transitionSeconds = v.toDouble()); changed();}),
          )),
          _row(
            t,
            l10n.settingsDefaultTransition,
            _dropdown<String?>(
              key: 'settings-default-transition',
              value: settings.cutDefaultTransition,
              options: [
                null,
                for (final kind in transitionKinds) kind.matchName,
              ],
              label: (kind) {
                if (kind == null) return l10n.cutDissolve;
                for (final each in transitionKinds) {
                  if (each.matchName == kind) return kindLabel(each);
                }
                return kind;
              },
              onChanged: (kind) {
                setState(() => settings.cutDefaultTransition = kind);
                changed();
              },
            ),
          ),
        ],
      ),
      (
        l10n.settingsGroupNodeGraphs,
        [
          _flag(t, 'settings-right-click-node-search',
              l10n.settingsRightClickOpensNodeSearch,
              value: settings.rightClickOpensNodeSearch, set: (on) {
            settings.rightClickOpensNodeSearch = on;
            changed();
          }),
          _flag(t, 'settings-tab-node-search', l10n.settingsTabOpensNodeSearch,
              value: settings.tabOpensNodeSearch, set: (on) {
            settings.tabOpensNodeSearch = on;
            changed();
          }),
          _flag(t, 'settings-shift-a-node-search',
              l10n.settingsShiftAOpensNodeSearch,
              value: settings.shiftAOpensNodeSearch, set: (on) {
            settings.shiftAOpensNodeSearch = on;
            changed();
          }),
        ],
      ),
    ]);
  }

  /// The Viewer page: how the picture is shown. What the Viewer *looks* like —
  /// its surround, its scopes' colours — is Appearance's, one section down
  /// from the theme it follows; these two are about the image itself.
  List<Widget> _viewer(LumitTheme t, LumitUiState ui) {
    final settings = ui.workspace.interface;
    return _sections(t, [
      (
        l10n.settingsGroupPicture,
        [
          _flag(t, 'settings-smooth-zoomed-viewer',
              l10n.settingsSmoothThePictureWhenZoomed,
              value: ui.workspace.smoothZoomedViewer,
              set: ui.workspace.setSmoothZoomedViewer),
          _flag(t, 'settings-show-tone-map', l10n.settingsShowTheToneMapButton,
              value: settings.showToneMap, set: (on) {
            settings.showToneMap = on;
            ui.workspace.settingsChanged();
            // Turning it off disengages the tone map as well as hiding the
            // button, so the picture has to be asked for again — the look the
            // Viewer is now reading is not the one the engine was given.
            ui.pushViewerLook();
          }),
          _flag(t, 'settings-hide-controls-while-playing',
              l10n.settingsHideControlsWhilePlaying,
              value: settings.hideControlsWhilePlaying, set: (on) {
            settings.hideControlsWhilePlaying = on;
            ui.workspace.settingsChanged();
          }),
        ],
      ),
      (
        l10n.settingsGroupSelection,
        [
          _row(
            t,
            l10n.settingsBoxSelect,
            _dropdown<BoxSelect>(
              key: 'settings-box-select',
              value: settings.boxSelect,
              options: BoxSelect.values,
              width: _ddWide,
              label: (how) => switch (how) {
                BoxSelect.window => l10n.settingsWindowSelection,
                BoxSelect.crossing => l10n.settingsCrossingSelection,
              },
              onChanged: (how) => setState(() {
                settings.boxSelect = how;
                ui.workspace.settingsChanged();
              }),
            ),
          ),
        ],
      ),
      (
        l10n.settingsGroupOrbit,
        [
          _flag(t, 'settings-invert-orbit-across',
              l10n.settingsInvertOrbitAcross,
              value: settings.invertOrbitAcross, set: (on) {
            settings.invertOrbitAcross = on;
            ui.workspace.settingsChanged();
          }),
          _flag(t, 'settings-invert-orbit-up-down',
              l10n.settingsInvertOrbitUpDown,
              value: settings.invertOrbitUpDown, set: (on) {
            settings.invertOrbitUpDown = on;
            ui.workspace.settingsChanged();
          }),
        ],
      ),
    ]);
  }

  /// Which output Lumit is heard through. The Audio page was drawn in the
  /// Settings drawing and left unbuilt until the engine could name the
  /// machine's devices.
  ///
  /// **System default is its own entry**, above the devices themselves and
  /// distinct from picking the same box by name: it means *follow the machine*,
  /// so plugging in a headset and switching to it in Windows switches Lumit
  /// too. Choosing a device by name is a promise to use that one and nothing
  /// else — and when that one is unplugged the engine plays through the default
  /// rather than falling silent, which is the line the row reports underneath
  /// itself. The choice is kept either way: plug it back in and it is used
  /// again.
  List<Widget> _audioPage(LumitTheme t, LumitUiState ui) {
    final devices = _audio;
    final chosen = ui.workspace.audioDevice;
    return _sections(t, [
      (
        l10n.settingsGroupOutput,
        [
          _row(
            t,
            l10n.settingsAudioDevice,
            _dropdown<String?>(
              key: 'settings-audio-device',
              // Null first: following the machine is the default and the one
              // choice in the list that is not a particular box.
              value: chosen,
              options: [null, ...?devices?.devices.map((d) => d.id)],
              width: _ddWide,
              label: (id) => id == null
                  ? l10n.settingsAudioSystemDefault
                  : devices?.devices
                          .firstWhere((d) => d.id == id,
                              orElse: () => BridgeAudioDevice(
                                  id: id, name: id, isDefault: false))
                          .name ??
                      id,
              onChanged: (id) => _chooseAudioDevice(ui.workspace, id),
            ),
            // A line the row has to report, which is the one thing the
            // drawing still allows under a setting: the chosen device is not
            // on this machine at the moment, or there is nothing to play
            // through at all.
            description: devices == null
                ? ''
                : devices.fellBack
                    ? l10n.settingsAudioDeviceMissing
                    : devices.active.isEmpty
                        ? l10n.settingsAudioNoDevice
                        : '',
          ),
          _row(
            t,
            l10n.settingsAudioOffset,
            _carry(_setting('settings-audio-offset', ui.workspace.audioOffsetMs,
                (int ms) => _setAudioOffset(ui.workspace, ms),
                copy: '${ui.workspace.audioOffsetMs}'), SizedBox(
              width: 70,
              height: settingsControlHeight,
              child: DragValueField(
                key: const ValueKey('settings-audio-offset'),
                value: ui.workspace.audioOffsetMs.toDouble(),
                min: -1000,
                max: 1000,
                decimals: 0,
                suffix: ' ms',
                resetTo: _shippedNumber('settings-audio-offset'),
                stageLive: false,
                onChanged: (ms) => _setAudioOffset(ui.workspace, ms.round()),
              ),
            )),
          ),
          _row(
            t,
            l10n.settingsNormaliseTo,
            _carry(_setting('settings-normalise-target',
                ui.workspace.normaliseTargetDb,
                (double db) => ui.workspace.setNormaliseTargetDb(db),
                copy: ui.workspace.normaliseTargetDb.toStringAsFixed(1)), SizedBox(
              width: 70,
              height: settingsControlHeight,
              child: DragValueField(
                key: const ValueKey('settings-normalise-target'),
                value: ui.workspace.normaliseTargetDb,
                min: -24,
                max: 0,
                decimals: 1,
                suffix: ' dB',
                resetTo: _shippedNumber('settings-normalise-target'),
                stageLive: false,
                onChanged: (db) => setState(
                    () => ui.workspace.setNormaliseTargetDb(db.toDouble())),
              ),
            )),
          ),
        ],
      ),
      (
        l10n.settingsGroupPlayback,
        [
          _flag(t, 'settings-scrub-on-drag', l10n.settingsScrubOnDrag,
              value: ui.workspace.scrubOnDrag,
              set: ui.workspace.setScrubOnDrag),
          _row(
            t,
            l10n.settingsShuttleSpeeds,
            _shuttleSpeeds(t, ui.workspace),
          ),
          _row(
            t,
            l10n.settingsShuttleStep,
            _shuttleStep(ui.workspace),
          ),
          _row(
            t,
            l10n.settingsShuttleAudio,
            _dropdown<BridgeShuttleAudio>(
              key: 'settings-shuttle-audio',
              value: ui.workspace.shuttleAudio,
              options: BridgeShuttleAudio.values,
              width: 192,
              label: (mode) => switch (mode) {
                BridgeShuttleAudio.spectral => l10n.shuttleSpectral,
                BridgeShuttleAudio.speech => l10n.shuttleSpeech,
                BridgeShuttleAudio.variSpeed => l10n.shuttleVariSpeed,
              },
              onChanged: (mode) =>
                  setState(() => ui.workspace.setShuttleAudio(mode)),
            ),
          ),
          _row(
            t,
            l10n.settingsTouchReturn,
            _carry(_setting('settings-touch-return', ui.workspace.touchReturnMs,
                (int ms) => _setTouchReturn(ui.workspace, ms),
                copy: '${ui.workspace.touchReturnMs}'), SizedBox(
              width: 70,
              height: settingsControlHeight,
              child: DragValueField(
                key: const ValueKey('settings-touch-return'),
                value: ui.workspace.touchReturnMs.toDouble(),
                min: 0,
                max: 2000,
                decimals: 0,
                suffix: ' ms',
                resetTo: _shippedNumber('settings-touch-return'),
                stageLive: false,
                onChanged: (ms) => _setTouchReturn(ui.workspace, ms.round()),
              ),
            )),
          ),
        ],
      ),
    ]);
  }

  Widget _shuttleSpeeds(LumitTheme t, Workspace workspace) {
    final speeds = workspace.selectedShuttleSpeeds;
    void change(Set<int> next) => setState(() => workspace.setShuttleSpeeds(next));
    return _carry(
      _noted(SettingState(
        changed: !setEquals(speeds, Workspace.defaultShuttleSpeeds),
        reset: () => change(Workspace.defaultShuttleSpeeds),
      )),
      Wrap(
        spacing: 3,
        runSpacing: 3,
        children: [
          for (final speed in Workspace.shuttleSpeeds)
            HouseButton(
              key: ValueKey('settings-shuttle-$speed'),
              small: true,
              active: speeds.contains(speed),
              padding: const EdgeInsets.symmetric(horizontal: 6),
              onPressed: () => change(speeds.contains(speed)
                  ? ({...speeds}..remove(speed))
                  : {...speeds, speed}),
              child: Text(l10n.viewerSpeedTimes(speed.toDouble()), style: t.small),
            ),
        ],
      ),
    );
  }

  Widget _shuttleStep(Workspace workspace) {
    const key = 'settings-shuttle-step';
    void change(double value) => setState(() => workspace.setShuttleStep(value));
    return _carry(
      _setting(key, workspace.shuttleStep, change, copy: '${workspace.shuttleStep}'),
      SizedBox(
        width: 70,
        height: settingsControlHeight,
        child: DragValueField(
          key: const ValueKey(key),
          value: workspace.shuttleStep,
          min: 0.01,
          max: 31,
          decimals: 2,
          speed: 0.01,
          reading: (value) => l10n.viewerSpeedTimes(value.toDouble()),
          resetTo: _shippedNumber(key),
          onChanged: (value) => change(value.toDouble()),
        ),
      ),
    );
  }

  void _setAudioOffset(Workspace workspace, int ms) {
    audioSetOffsetMs(ms: ms);
    setState(() => workspace.setAudioOffsetMs(ms));
  }

  void _setTouchReturn(Workspace workspace, int ms) {
    setTouchReturnMs(ms: ms);
    setState(() => workspace.setTouchReturnMs(ms));
  }

  /// Take the choice: tell the engine, write it to the settings file, and read
  /// the list back so the row says what is actually being played through.
  void _chooseAudioDevice(Workspace workspace, String? id) {
    // The empty string is the engine's word for "the system default"; null is
    // Dart's, because a settings file should not carry an empty value.
    setAudioDevice(id: id ?? '');
    workspace.setAudioDevice(id);
    _readAudio();
  }

  List<Widget?> _controlSurfaces(LumitTheme t, LumitUiState ui) {
    final surfaces = ui.surfaces;
    final workspace = ui.workspace;
    final chosen = workspace.midiInputs;
    // A chosen device that is unplugged keeps its row, switched on, so it
    // can be let go of.
    final ports = [
      ...surfaces.ports.value,
      for (final port in chosen)
        if (!surfaces.ports.value.contains(port)) port,
    ];
    final learnTarget = _learnTarget ?? _surfaceTargets.firstOrNull;
    final learning = surfaces.learning.value != null;
    return [
      _row(
        t,
        l10n.settingsTangentPanels,
        _carry(
            _setting('settings-tangent-panels', workspace.tangentPanels,
                surfaces.setTangent),
            HouseToggle(
              key: const ValueKey('settings-tangent-panels'),
              value: workspace.tangentPanels,
              onChanged: (on) => setState(() => surfaces.setTangent(on)),
            )),
        description: switch (surfaces.tangent.value) {
          BridgeTangentStatus_Waiting() => l10n.settingsTangentWaiting,
          BridgeTangentStatus_Connected(:final panels) =>
            l10n.settingsTangentConnected(panels.join(', ')),
          BridgeTangentStatus_Off() => '',
        },
      ),
      if (ports.isEmpty)
        _row(t, l10n.settingsMidiDevices, const SizedBox.shrink(),
            description: l10n.settingsMidiNone)
      else
        for (final port in ports)
          _row(
            t,
            port,
            HouseToggle(
              key: ValueKey<String>('settings-midi-$port'),
              value: chosen.contains(port),
              onChanged: (on) => setState(() => surfaces.setInput(port, on)),
            ),
          ),
      if (learnTarget != null)
        _row(
          t,
          l10n.settingsMidiLearn,
          Row(
            mainAxisSize: MainAxisSize.min,
            children: [
              SizedBox(
                width: _ddWide,
                height: settingsControlHeight,
                child: BareDropdown<BridgeSurfaceTarget>(
                  key: const ValueKey('settings-midi-learn-target'),
                  value: learnTarget,
                  options: _surfaceTargets,
                  label: surfaceTargetLabel,
                  onChanged: (to) => setState(() => _learnTarget = to),
                ),
              ),
              const SizedBox(width: 6),
              HouseButton(
                key: const ValueKey('settings-midi-learn'),
                small: true,
                onPressed: () => learning
                    ? surfaces.stopLearning()
                    : surfaces.learn(learnTarget),
                child: Text(
                    learning
                        ? l10n.settingsMidiLearning
                        : l10n.settingsMidiLearnButton,
                    style: t.small),
              ),
            ],
          ),
        ),
      for (final mapping in surfaces.mappings)
        _row(
          t,
          midiControlLabel(mapping.control),
          Row(
            mainAxisSize: MainAxisSize.min,
            children: [
              Text(surfaceTargetLabel(mapping.target), style: t.small),
              if (mapping.control.kind == BridgeMidiKind.cc) ...[
                const SizedBox(width: 6),
                SizedBox(
                  width: 190,
                  height: settingsControlHeight,
                  child: BareDropdown<BridgeMidiEncoding>(
                    value: mapping.encoding,
                    options: BridgeMidiEncoding.values,
                    label: midiEncodingLabel,
                    onChanged: (encoding) => setState(
                        () => surfaces.setEncoding(mapping, encoding)),
                  ),
                ),
              ],
              const SizedBox(width: 6),
              HouseButton(
                small: true,
                onPressed: () => setState(() => surfaces.remove(mapping)),
                child: Text(l10n.settingsMidiRemove, style: t.small),
              ),
            ],
          ),
          description: mapping.control.port,
        ),
    ];
  }

  /// How often Lumit writes a spare copy of the work, and how many it keeps.
  ///
  /// Two numbers and nothing else, because there are only two answers to give.
  /// The copies rotate beside the project in an `autosaves/` folder, newest
  /// first, and they are what the recovery dialogue offers after a session that
  /// ended badly. **Zero minutes is off** and is a setting a user is entitled
  /// to hold — the row says so underneath itself rather than refusing the
  /// number, which is the one thing the drawing still allows a line under a
  /// setting.
  ///
  /// Nothing here decides *when* a copy is due: the engine holds the timer,
  /// because the engine holds the document and is the only side that knows
  /// whether it has moved since the last one.
  List<Widget> _autosavePage(LumitTheme t, LumitUiState ui) {
    final workspace = ui.workspace;
    return _sections(t, [
      (
        l10n.settingsGroupSpareCopies,
        [
          _row(
            t,
            l10n.settingsAutosaveEvery,
            _carry(_setting('settings-autosave-minutes', workspace.autosaveMinutes,
                (int minutes) => _setAutosave(workspace,
                    minutes: minutes, keep: workspace.autosaveKeep),
                copy: '${workspace.autosaveMinutes}'), Row(
              mainAxisSize: MainAxisSize.min,
              children: [
                SizedBox(
                  width: 70,
                  height: settingsControlHeight,
                  child: DragValueField(
                    key: const ValueKey('settings-autosave-minutes'),
                    value: workspace.autosaveMinutes.toDouble(),
                    min: 0,
                    max: 240,
                    speed: 0.1,
                    decimals: 0,
                    resetTo: _shippedNumber('settings-autosave-minutes'),
                    stageLive: false,
                    onChanged: (minutes) => _setAutosave(workspace,
                        minutes: minutes.round(), keep: workspace.autosaveKeep),
                  ),
                ),
                const SizedBox(width: 8),
                Text(l10n.unitMinutes,
                    style: t.mono.copyWith(fontSize: 10, color: t.textMuted)),
              ],
            )),
          ),
          _row(
            t,
            l10n.settingsAutosaveKeep,
            _carry(_setting('settings-autosave-keep', workspace.autosaveKeep,
                (int keep) => _setAutosave(workspace,
                    minutes: workspace.autosaveMinutes, keep: keep),
                copy: '${workspace.autosaveKeep}'), SizedBox(
              width: 70,
              height: settingsControlHeight,
              child: DragValueField(
                key: const ValueKey('settings-autosave-keep'),
                value: workspace.autosaveKeep.toDouble(),
                min: 1,
                max: 50,
                speed: 0.1,
                decimals: 0,
                resetTo: _shippedNumber('settings-autosave-keep'),
                stageLive: false,
                onChanged: (keep) => _setAutosave(workspace,
                    minutes: workspace.autosaveMinutes, keep: keep.round()),
              ),
            )),
          ),
          if (kIsWeb) _row(t, l10n.settingsBrowserStorage, storageKept(t)),
        ],
      ),
    ]);
  }

  /// Take the cadence: tell the engine, then write it to the settings file.
  /// Both every time, so the two never disagree about what is in force.
  void _setAutosave(Workspace workspace,
      {required int minutes, required int keep}) {
    setAutosave(minutes: minutes, keep: keep);
    setState(() => workspace.setAutosave(minutes, keep));
  }

  /// What the export dialog opens on, when nothing in a particular export says
  /// otherwise. The Export page was the drawing's last one to be built.
  ///
  /// Three answers, and none of them is part of a project: which preset the
  /// dialog starts from, how a suggested file name is built, and where finished
  /// files are written. They live in the application's own data area beside the
  /// export-preset library, so they follow the person rather than the `.lum`.
  ///
  /// The dialog's preset strip carries a *Set as default* action for the first
  /// of the three, because that is where a person is when they decide a preset
  /// is the one they always want. This page is where the other two are set, and
  /// where all three can be read in one place.
  List<Widget> _exportPage(LumitTheme t, LumitUiState ui) {
    final defaults = _exportDefaults ?? _noExportDefaults;
    // A default naming a preset that has since been deleted reads as none,
    // rather than as a name the list cannot show.
    final preset = _exportPresets.any((p) => p.name == defaults.preset)
        ? defaults.preset
        : '';
    final folder = defaults.destination == exportDestinationFolder;
    return _sections(t, [
      (
        l10n.settingsGroupExportDefaults,
        [
          _row(
            t,
            l10n.settingsExportPreset,
            _dropdown<String>(
              key: 'settings-export-preset',
              value: preset,
              options: ['', ..._exportPresets.map((p) => p.name)],
              width: _ddWide,
              label: (name) =>
                  name.isEmpty ? l10n.settingsExportPresetNone : name,
              onChanged: (name) => _setExportDefaults(preset: name),
            ),
          ),
          _row(
            t,
            l10n.settingsExportFilename,
            _carry(_setting('settings-export-template', defaults.filenameTemplate,
                (String template) => _setExportDefaults(template: template),
                copy: _path(defaults.filenameTemplate)), SizedBox(
              width: _ddWide,
              height: settingsControlHeight,
              child: HouseTextField(
                key: const ValueKey('settings-export-template'),
                controller: _filenameTemplate,
                width: _ddWide,
                // The tokens are the field's own hint rather than a sentence
                // under the row: an empty template well has to say what
                // it takes, and a full one no longer needs to.
                hint: l10n.settingsExportFilenameHint(
                    exportTokenComp, exportTokenDate),
                submitOnLostFocus: true,
                onSubmitted: (text) =>
                    _setExportDefaults(template: text.trim()),
              ),
            )),
          ),
          _row(
            t,
            l10n.settingsExportDestination,
            // Back to asking forgets the folder too, as an unwritten store has
            // none.
            _carry(_setting('settings-export-destination', defaults.destination,
                (String to) => _setExportDefaults(destination: to, folder: ''),
                copy: folder ? _path(defaults.folder) : null), Row(
              mainAxisSize: MainAxisSize.min,
              children: [
                SizedBox(
                  width: _ddWide,
                  height: settingsControlHeight,
                  child: BareDropdown<String>(
                    key: const ValueKey('settings-export-destination'),
                    value: defaults.destination,
                    options: const [
                      exportDestinationAsk,
                      exportDestinationProject,
                      exportDestinationFolder,
                    ],
                    label: _destinationLabel,
                    onChanged: (d) => _setExportDefaults(destination: d),
                  ),
                ),
                if (folder) ...[
                  const SizedBox(width: 8),
                  HouseButton(
                    key: const ValueKey('settings-export-folder'),
                    small: true,
                    onPressed: _pickExportFolder,
                    child: Text(l10n.chooseEllipsis, style: t.small),
                  ),
                ],
              ],
            )),
            // The one thing this page has to *report*: which folder, when a
            // folder is what was chosen. A path is too long for the label
            // column, which is what the full-width line under a row is for.
            description: folder
                ? (defaults.folder.isEmpty
                    ? l10n.settingsExportNoFolder
                    : defaults.folder)
                : '',
          ),
        ],
      ),
      if (!kIsWeb)
        (
          l10n.exportWhenDone,
          [
            _flag(t, 'settings-notify-exports', l10n.settingsNotifyExports,
                value: ui.workspace.notifyExports,
                set: ui.workspace.setNotifyExports),
          ],
        ),
    ]);
  }

  static const BridgeExportDefaults _noExportDefaults = BridgeExportDefaults(
    preset: '',
    codec: '',
    filenameTemplate: '',
    destination: exportDestinationAsk,
    folder: '',
  );

  static String _destinationLabel(String destination) => switch (destination) {
        exportDestinationProject => l10n.settingsExportBesideProject,
        exportDestinationFolder => l10n.settingsExportChosenFolder,
        _ => l10n.settingsExportAsk,
      };

  /// Read the store and the preset list. Both are file reads, so they happen
  /// when the page comes forward and after an edit — never in `build`.
  void _readExportDefaults() {
    _exportDefaults = exportDefaultsGet();
    _exportPresets = exportPresetList();
    _filenameTemplate.text = _exportDefaults?.filenameTemplate ?? '';
  }

  void _setExportDefaults({
    String? preset,
    String? template,
    String? destination,
    String? folder,
  }) {
    final now = _exportDefaults ?? _noExportDefaults;
    _writeExportDefaults(BridgeExportDefaults(
      preset: preset ?? now.preset,
      // Not a row on this page: the format is remembered by the dialog's own
      // *Set as default*, and a preset chosen here brings its own.
      codec: preset == null ? now.codec : '',
      filenameTemplate: template ?? now.filenameTemplate,
      destination: destination ?? now.destination,
      folder: folder ?? now.folder,
    ));
  }

  /// Write the store, then read it back so every row shows what was actually
  /// kept. A machine with no home directory keeps nothing and says so by the
  /// rows not moving — there is no data here to lose, only a preference that
  /// this machine cannot hold.
  void _writeExportDefaults(BridgeExportDefaults next) {
    try {
      exportDefaultsSet(defaults: next);
    } catch (_) {
    }
    setState(_readExportDefaults);
  }

  Future<void> _pickExportFolder() async {
    final folder = await pickFolder();
    if (folder == null || !mounted) return;
    _setExportDefaults(destination: exportDestinationFolder, folder: folder);
  }

  // ---- Addons --------------------------------------------------------------
  //
  // Three sections: the model runtime every pack needs, what is installed, and
  // what the catalogue offers (docs/impl/addons.md §5). Everything drawn here
  // is a value the service already holds, so the page crosses the bridge only
  // in `_showPage` and in the buttons themselves.

  /// The service the page draws, reached the way the keymap is because
  /// `_showPage` has no `ui` to hand.
  AddonService _addonService() =>
      Provider.of<LumitUiState>(context, listen: false).addons;

  AddonService? _addons;

  void _watchAddons() {
    final service = _addonService();
    if (!identical(_addons, service)) {
      _addons?.removeListener(_addonsChanged);
      service.addListener(_addonsChanged);
      _addons = service;
    }
    // The page's one engine read: the scan, the runtime and the folder. Every
    // other reading it draws came with this one.
    service.refresh();
    // The extensions are listed on the same page, from their own service,
    // registered again in case another Lumit installed one.
    final extensions = context.read<LumitUiState>().extensions;
    if (!identical(_extensions, extensions)) {
      _extensions?.removeListener(_addonsChanged);
      extensions.addListener(_addonsChanged);
      _extensions = extensions;
    }
    unawaited(extensions.rescan());
  }

  ExtensionService? _extensions;

  void _unwatchAddons() {
    _addons?.removeListener(_addonsChanged);
    _addons = null;
    _extensions?.removeListener(_addonsChanged);
    _extensions = null;
  }

  Widget? _extensionRow(
          LumitTheme t, LumitUiState ui, BridgeExtension extension) =>
      _row(
        t,
        l10n.settingsExtensionName(extension.name, extension.version),
        Row(
          mainAxisSize: MainAxisSize.min,
          children: [
            if (extension.broken) ...[
              Text(l10n.settingsAddonsBroken,
                  style: t.small.copyWith(color: t.warning)),
              const SizedBox(width: 8),
            ],
            if (extension.panel)
              HouseButton(
                key:
                    ValueKey<String>('settings-extension-show-${extension.id}'),
                small: true,
                onPressed: () =>
                    setState(() => ui.toggleExtension(extension.id)),
                child: Text(
                    ui.extensionShown(extension.id)
                        ? l10n.settingsExtensionHide
                        : l10n.settingsExtensionShow,
                    style: t.small),
              ),
            HouseButton(
              key:
                  ValueKey<String>('settings-extension-remove-${extension.id}'),
              small: true,
              frameless: true,
              onPressed: () async {
                final app = context.read<LumitState>();
                if (ui.extensionShown(extension.id)) {
                  ui.toggleExtension(extension.id);
                }
                final removed = await ui.extensions.remove(extension.id);
                if (removed == BridgeExtensionRemoval.notOurs) {
                  app.postNotice(l10n.extensionNotOurs(extension.name));
                } else if (removed == BridgeExtensionRemoval.failed) {
                  app.postNotice(l10n.extensionRemoveFailed(extension.name),
                      error: true);
                }
              },
              child: Text(l10n.settingsAddonsRemove, style: t.small),
            ),
          ],
        ),
      );

  List<Widget?> _extensionRows(LumitTheme t, LumitUiState ui) {
    final service = ui.extensions;
    return [
      for (final extension in service.installed)
        _extensionRow(t, ui, extension),
      if (service.installed.isEmpty && _query.isEmpty)
        Padding(
          padding: const EdgeInsets.fromLTRB(
              settingsRowPadding, 4, settingsRowPadding, settingsSectionGap),
          child: Text(
            l10n.settingsExtensionsNone,
            key: const ValueKey('settings-extensions-none'),
            style: t.small.copyWith(color: t.textMuted),
          ),
        ),
      _row(
        t,
        l10n.settingsExtensionsInstallPackage,
        HouseButton(
          key: const ValueKey('settings-extension-install-package'),
          small: true,
          onPressed: service.busy
              ? null
              : () => unawaited(installExtensionFromPackage(
                  context, context.read<LumitState>(), service)),
          child: Text(l10n.chooseEllipsis, style: t.small),
        ),
      ),
      _row(
        t,
        l10n.settingsExtensionsInstall,
        HouseButton(
          key: const ValueKey('settings-extension-install'),
          small: true,
          onPressed: service.busy
              ? null
              : () => unawaited(installExtensionFromFolder(
                  context, context.read<LumitState>(), service)),
          child: Text(l10n.chooseEllipsis, style: t.small),
        ),
      ),
      _row(
        t,
        l10n.settingsExtensionsMakePackage,
        HouseButton(
          key: const ValueKey('settings-extension-make-package'),
          small: true,
          onPressed: service.busy
              ? null
              : () => unawaited(makeExtensionPackage(
                  context.read<LumitState>(), service)),
          child: Text(l10n.chooseEllipsis, style: t.small),
        ),
      ),
      _row(
        t,
        service.silentPlugins > 0
            ? l10n.pluginsNotAnswering(service.silentPlugins)
            : l10n.effectsPlugins,
        HouseButton(
          key: const ValueKey('settings-plugins-scan-again'),
          small: true,
          onPressed: service.scanningPlugins
              ? null
              : () => unawaited(service.scanPluginsAgain()),
          child: Text(
              service.scanningPlugins
                  ? l10n.pluginsScanning
                  : l10n.pluginsScanAgain,
              style: t.small),
        ),
      ),
    ];
  }

  /// Where extensions are found: Lumit's own folder, the machine-wide ones
  /// and the ones the person added, in the order they are scanned.
  List<Widget?> _extensionFolderRows(LumitTheme t, ExtensionService service) {
    final folders = service.scanFolders;
    final own = folders.own;
    return [
      _row(
        t,
        l10n.settingsExtensionsFolder,
        HouseButton(
          key: const ValueKey('settings-extension-show-folder'),
          small: true,
          onPressed: own == null ? null : () => revealInFolder(path: own),
          child: Text(l10n.settingsAddonsShow, style: t.small),
        ),
        description: own ?? '',
      ),
      if (folders.machine.isNotEmpty)
        _row(
          t,
          l10n.settingsExtensionsMachineFolder,
          const SizedBox.shrink(),
          description: folders.machine.join('\n'),
        ),
      for (final folder in folders.extra)
        _row(
          t,
          folder,
          HouseButton(
            key: ValueKey<String>('settings-extension-folder-remove-$folder'),
            small: true,
            frameless: true,
            onPressed: () async {
              await service.removeFolder(folder);
            },
            child: Text(l10n.settingsAddonsRemove, style: t.small),
          ),
        ),
      _row(
        t,
        l10n.settingsExtensionsAddFolder,
        HouseButton(
          key: const ValueKey('settings-extension-folder-add'),
          small: true,
          onPressed: () async {
            final folder = await pickFolder();
            if (folder == null || await service.addFolder(folder)) return;
            if (!mounted) return;
            context
                .read<LumitState>()
                .postNotice(l10n.settingsExtensionsFolderNotAdded, error: true);
          },
          child: Text(l10n.chooseEllipsis, style: t.small),
        ),
      ),
    ];
  }

  void _addonsChanged() {
    if (mounted) setState(() {});
  }

  List<Widget> _addonsPage(LumitTheme t, LumitUiState ui) {
    final service = ui.addons;
    return _sections(t, [
      (
        l10n.settingsGroupAddonRuntime,
        [
          _runtimeRow(t, service),
          if (service.showCuda) _cudaRow(t, service, ui),
          if (service.runtimeInstalled?.devices case final devices? when devices.length > 1)
            _row(
              t,
              l10n.settingsAddonsDevice,
              _dropdown<String>(
                key: 'settings-addon-device',
                width: 224,
                value: devices.contains(ui.workspace.interface.modelDevice)
                    ? ui.workspace.interface.modelDevice
                    : '',
                options: ['', ...devices],
                label: (choice) => choice.isEmpty ? l10n.speechAutomatic : choice,
                onChanged: (value) => _setDevice(ui, value),
              ),
            ),
        ],
      ),
      (
        l10n.speechPreferences,
        [
          _row(
            t,
            l10n.speechRecognitionModel,
            _dropdown<String>(
              key: 'settings-speech-model',
              width: 224,
              value: ui.workspace.interface.speechModel,
              options: const ['', 'nano'],
              label: (choice) => switch (choice) {
                'nano' => l10n.speechNano,
                _ => l10n.speechAutomatic,
              },
              onChanged: (value) => setState(() {
                ui.workspace.interface.speechModel = value;
                ui.workspace.settingsChanged();
              }),
            ),
          ),
        ],
      ),
      (
        l10n.settingsGroupAddonsInstalled,
        [
          for (final pack in service.packs) _packRow(t, service, pack),
          // Not a row with a name, so a search has nothing to find it by.
          if (service.packs.isEmpty && _query.isEmpty)
            Padding(
              padding: const EdgeInsets.fromLTRB(settingsRowPadding, 4,
                  settingsRowPadding, settingsSectionGap),
              child: Text(
                l10n.settingsAddonsNoneInstalled,
                key: const ValueKey('settings-addons-none'),
                style: t.small.copyWith(color: t.textMuted),
              ),
            ),
        ]
      ),
      (
        l10n.settingsGroupAddonsAvailable,
        [
          _row(
            t,
            l10n.settingsAddonsCatalogue,
            HouseButton(
              key: const ValueKey('settings-addon-check'),
              small: true,
              onPressed:
                  service.busy ? null : () => unawaited(service.check()),
              child: Text(l10n.settingsAddonsCheck, style: t.small),
            ),
            description: _addonsMessage(service),
          ),
          for (final offer in service.available) _offerRow(t, service, offer),
          _row(
            t,
            l10n.settingsAddonsInstallFromFile,
            HouseButton(
              key: const ValueKey('settings-addon-install-from-file'),
              small: true,
              onPressed: service.busy
                  ? null
                  : () => unawaited(_installAddonFromFile(service)),
              child: Text(l10n.chooseEllipsis, style: t.small),
            ),
          ),
          if (_resolveLinkShown)
            _flag(t, 'settings-resolve-link', l10n.settingsResolveLink,
                value: _resolveLink,
                set: (on) => unawaited(setResolveLink(on).then((done) {
                      if (done && mounted) setState(() => _resolveLink = on);
                    }))),
          _row(
            t,
            l10n.settingsAddonsFolder,
            HouseButton(
              key: const ValueKey('settings-addon-show-folder'),
              small: true,
              onPressed: service.folder == null
                  ? null
                  : () => revealInFolder(path: service.folder!),
              child: Text(l10n.settingsAddonsShow, style: t.small),
            ),
          ),
        ]
      ),
      (l10n.settingsGroupExtensions, _extensionRows(t, ui)),
      (
        l10n.settingsGroupExtensionFolders,
        _extensionFolderRows(t, ui.extensions)
      ),
    ]);
  }

  /// The runtime: what state it is in, and the one thing worth doing about it.
  ///
  /// It is the largest download on the page, so while it is coming down its row
  /// carries the bar and the Cancel every other row does. The Available section
  /// never lists it, and without this there would be minutes of nothing.
  void _setDevice(LumitUiState ui, String value) {
    selectModelDevice(value);
    setState(() {
      ui.workspace.interface.modelDevice = value;
      ui.workspace.settingsChanged();
    });
  }

  Widget? _cudaRow(LumitTheme t, AddonService service, LumitUiState ui) {
    final installed = service.cudaInstalled;
    return _row(
      t,
      l10n.settingsAddonsCuda,
      Row(mainAxisSize: MainAxisSize.min, children: [
        if (service.changingCuda)
          ..._comingDown(t, service)
        else ...[
          _licenceButton(t, 'cuda', service.cudaLicence),
          HouseButton(
            small: true,
            frameless: installed,
            onPressed: service.busy || service.runtimeInUse
                ? null
                : () async {
                    await service.setCuda(!installed);
                    if (mounted &&
                        !service.cudaInstalled &&
                        ui.workspace.interface.modelDevice == 'CUDA') {
                      _setDevice(ui, '');
                    }
                  },
            child: Text(
                installed ? l10n.settingsAddonsRemove : l10n.settingsAddonsInstall,
                style: t.small),
          ),
        ],
      ]),
      description: installed
          ? l10n.settingsAddonsDisk(byteSize(service.cudaBytes))
          : l10n.settingsAddonsDownloadDisk(
              byteSize(service.cudaDownload), byteSize(service.cudaBytes)),
      searchTerms: 'CUDA',
    );
  }

  Widget? _runtimeRow(LumitTheme t, AddonService service) {
    final installed = service.runtimeInstalled;
    final offered = service.runtimeOffered;
    final update = offered != null && service.runtimeUpdate;
    final info = _runtimeLine(service.runtime);
    final bytes = installed == null ? 0 : service.runtimeBytes(installed);
    final title = l10n.settingsAddonsRuntime;
    final coming = service.working != null &&
        service.working == (installed?.id ?? offered?.id);
    return _row(
      t,
      title,
      Row(
        mainAxisSize: MainAxisSize.min,
        children: coming
            ? _comingDown(t, service)
            : installed == null
                ? [
                    _licenceLink(t, offered),
                    HouseButton(
                      key: const ValueKey('settings-addon-runtime-install'),
                      small: true,
                      onPressed: service.busy || offered == null
                          ? null
                          : () => unawaited(service.install(offered.id)),
                      child: Text(l10n.settingsAddonsInstall, style: t.small),
                    ),
                  ]
                : [
                    if (installed.broken) ...[
                      Text(l10n.settingsAddonsBroken,
                          style: t.small.copyWith(color: t.warning)),
                      const SizedBox(width: 8),
                    ],
                    if (service.finished == installed.id) _justInstalled,
                    _licenceLink(t, installed),
                    if (update)
                      HouseButton(
                        small: true,
                        onPressed: service.busy || service.runtimeInUse
                            ? null
                            : () => unawaited(service.install(offered.id)),
                        child: Text(l10n.settingsAddonsUpdate, style: t.small),
                      ),
                    HouseButton(
                      key: const ValueKey('settings-addon-runtime-remove'),
                      small: true,
                      frameless: true,
                      onPressed: service.busy || service.runtimeInUse
                          ? null
                          : () => service.remove(installed.id),
                      child: Text(l10n.settingsAddonsRemove, style: t.small),
                    ),
                  ],
      ),
      description: [
        if (info.isNotEmpty) info,
        if (service.runtimeInUse) l10n.settingsAddonsRestart,
        if (!service.runtimeInUse && bytes > 0)
          l10n.settingsAddonsDisk(byteSize(bytes)),
        if (offered != null && (installed == null || update))
          l10n.settingsAddonsDownload(byteSize(service.runtimeDownload)),
      ].join('  '),
    );
  }

  static const Widget _justInstalled = Padding(
    padding: EdgeInsetsDirectional.only(end: 8),
    child: DoneMark(arrives: true),
  );

  List<Widget> _comingDown(LumitTheme t, AddonService service) => [
        SizedBox(
          width: 110,
          child: service.stage == AddonStage.downloading
              ? HouseProgressBar(fraction: service.fraction, height: 6)
              : const Align(
                  alignment: AlignmentDirectional.centerEnd,
                  child: DoneMark(done: false)),
        ),
        const SizedBox(width: 8),
        HouseButton(
          key: const ValueKey('settings-addon-cancel'),
          small: true,
          frameless: true,
          onPressed: service.cancel,
          child: Text(l10n.cancel, style: t.small),
        ),
      ];

  Widget _licenceLink(LumitTheme t, Addon? addon) =>
      _licenceButton(t, addon?.id ?? '', addon?.licenceUrl ?? '');

  Widget _licenceButton(LumitTheme t, String id, String url) {
    if (url.isEmpty) {
      return const SizedBox.shrink();
    }
    return Padding(
      padding: const EdgeInsetsDirectional.only(end: 8),
      child: HouseButton(
        key: ValueKey<String>('settings-addon-licence-$id'),
        small: true,
        frameless: true,
        onPressed: () => unawaited(openExternalLink(url)),
        child: Text(l10n.settingsAddonsLicence, style: t.small),
      ),
    );
  }

  /// What the runtime is doing, in one line. A library that would not load says
  /// so in its own words, which is the one place they are shown untranslated.
  String _runtimeLine(RuntimeStatus status) => switch (status.state) {
        RuntimeState.missing || RuntimeState.present => '',
        RuntimeState.loaded =>
          l10n.settingsAddonsStateLoaded(status.provider, status.version.split('+').first),
        RuntimeState.failed =>
          '${l10n.settingsAddonsStateFailed} ${status.detail}'.trim(),
      };

  Widget? _packRow(LumitTheme t, AddonService service, Addon pack) => _row(
        t,
        pack.name.isEmpty ? pack.id : pack.name,
        Row(
          mainAxisSize: MainAxisSize.min,
          children: [
            if (pack.broken) ...[
              Text(l10n.settingsAddonsBroken,
                  style: t.small.copyWith(color: t.warning)),
              const SizedBox(width: 8),
            ],
            if (service.finished == pack.id) _justInstalled,
            _licenceLink(t, pack),
            HouseButton(
              key: ValueKey<String>('settings-addon-remove-${pack.id}'),
              small: true,
              frameless: true,
              onPressed: service.busy ? null : () => service.remove(pack.id),
              child: Text(l10n.settingsAddonsRemove, style: t.small),
            ),
          ],
        ),
        description: l10n.settingsAddonsPackDetail(pack.licence,
            byteSize(pack.sizeBytes), addonTask(pack.task)),
      );

  /// One pack the catalogue offers. While it is coming down the row is the bar
  /// and a Cancel; every other button on the page is unpressable meanwhile.
  Widget? _offerRow(LumitTheme t, AddonService service, Addon offer) {
    final coming = service.working == offer.id;
    final size = service.hasRuntime ? byteSize(offer.sizeBytes)
        : l10n.settingsAddonsWithRuntime(byteSize(offer.sizeBytes + service.runtimeDownload));
    return _row(
      t,
      offer.name.isEmpty ? offer.id : offer.name,
      Row(
        mainAxisSize: MainAxisSize.min,
        children: coming
            ? _comingDown(t, service)
            : [
                _licenceLink(t, offer),
                HouseButton(
                  key: ValueKey<String>('settings-addon-install-${offer.id}'),
                  small: true,
                  onPressed: service.busy || (!service.hasRuntime && service.runtimeOffered == null)
                      ? null
                      : () => unawaited(_installOffer(service, offer)),
                  child: Text(_offerLabel(service, offer), style: t.small),
                ),
              ],
      ),
      // A pack whose training set carries terms of its own says so here, in the
      // catalogue's own words, before anything is fetched (docs/12 §6).
      description: offer.notes.isEmpty
          ? l10n.settingsAddonsOfferDetail(offer.licence, size)
          : l10n.settingsAddonsOfferTerms(offer.licence, size, offer.notes),
    );
  }

  Future<void> _installOffer(AddonService service, Addon offer) async {
    if (offer.nonCommercial &&
        !await askBefore(context,
            l10n.settingsAddonsInstallAsk(offer.name), l10n.settingsAddonsInstall,
            summary: l10n.settingsAddonsNonCommercial)) {
      return;
    }
    await service.install(offer.id);
  }

  String _offerLabel(AddonService service, Addon offer) {
    if (!service.hasRuntime && service.runtimeOffered == null) return l10n.settingsAddonsNeedsRuntime;
    return service.installedById(offer.id) == null
        ? l10n.settingsAddonsInstall
        : l10n.settingsAddonsUpdate;
  }

  String _addonsMessage(AddonService service) {
    final why = service.failure;
    return why == null ? '' : _addonFailure(why);
  }

  String _addonFailure(AddonFailure why) => switch (why) {
        AddonFailure.network => l10n.settingsAddonsFailedNetwork,
        AddonFailure.catalogue => l10n.settingsAddonsFailedCatalogue,
        AddonFailure.manifest => l10n.settingsAddonsFailedManifest,
        AddonFailure.unsupported => l10n.settingsAddonsFailedUnsupported,
        AddonFailure.incomplete => l10n.settingsAddonsFailedIncomplete,
        AddonFailure.checksum => l10n.settingsAddonsFailedChecksum,
        AddonFailure.busy => l10n.settingsAddonsFailedBusy,
        AddonFailure.refused => l10n.settingsAddonsFailedRefused,
        AddonFailure.removeRefused => l10n.settingsAddonsFailedRemove,
      };

  Future<void> _installAddonFromFile(AddonService service) async {
    final manifest = await pickAddonManifest();
    if (manifest == null || !mounted) return;
    await service.installFromFile(manifest);
  }

  /// Every shortcut, grouped by where it is live. The table is the engine's —
  /// this walks what `keymap_groups` answered and draws it. The search over
  /// it is handed to the engine as it is typed.
  List<Widget> _keymap(LumitTheme t, LumitUiState ui) {
    final km = ui.keymap;
    if (_everywhere) {
      return _sections(t, [
        (l10n.settingsGroupKeymap, _keymapFiles(t, km)),
        (l10n.keymapWheel, _wheelRows(t, km)),
        (l10n.keymapDrag, _dragRows(t, km)),
      ]);
    }
    final byBoard = _boardKeys.isNotEmpty && km.query.trim().isEmpty;
    final chords = byBoard ? km.chordsOn(_boardKeys) : null;
    final groups = [
      for (final group in km.visibleGroups)
        (
          label: group.label,
          bindings: [
            for (final b in group.bindings)
              if (chords == null || chords.containsKey((b.context, b.action)))
                b,
          ],
        ),
    ].where((g) => g.bindings.isNotEmpty).toList();
    var early = 3 * settingsRowsPerBlock;
    return [
      Padding(
        padding: const EdgeInsets.fromLTRB(
            settingsPagePadding, settingsPagePadding, settingsPagePadding, 0),
        child: SizedBox(
          height: settingsSearchHeight,
          child: HouseTextField(
            key: const ValueKey('keymap-search'),
            controller: _shortcutSearch,
            width: double.infinity,
            padding: const EdgeInsets.symmetric(horizontal: 10),
            leading: glyph.LumitIcon(LumitIcons.search,
                size: 12, colour: t.textMuted),
            hint: l10n.searchShortcuts,
          ),
        ),
      ),
      if (km.query.trim().isEmpty) ...[
        settingsSection(t, l10n.settingsGroupKeymap,
            _keymapFiles(t, km).whereType<Widget>().toList()),
        settingsSection(
            t, l10n.keymapKeyboard, [
          KeymapKeyboard(
            keymap: km,
            chosen: _boardKeys,
            onKey: (key) {
              _boardKeys = boardKeysAfter(_boardKeys, key);
              setState(_searched);
            },
          ),
        ]),
      ],
      // The clash warning. Present only when there is one, because a banner
      // that is always there is a banner nobody reads.
      if (km.conflicts.isNotEmpty)
        Padding(
          padding: const EdgeInsets.fromLTRB(16, 10, 16, 0),
          child: Container(
            key: const ValueKey('keymap-conflicts'),
            padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 8),
            decoration: BoxDecoration(
              color: t.m.wash,
              border: Border.all(color: t.warning),
              borderRadius: BorderRadius.circular(t.m.rMd),
            ),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(
                  l10n.keymapClashGlobalCount(km.conflicts.length),
                  style: t.body,
                ),
                for (final clash in km.conflicts)
                  Padding(
                    padding: const EdgeInsets.only(top: 2),
                    child: Text(
                      '${chordLabel(clash.chord)} — ${clash.actions.join(', ')}',
                      style: t.small.copyWith(color: t.textMuted),
                    ),
                  ),
              ],
            ),
          ),
        ),
      if (groups.isEmpty)
        Padding(
          padding: const EdgeInsets.all(16),
          child: Text(l10n.keymapNoMatches,
              style: t.small.copyWith(color: t.textMuted)),
        ),
      for (final group in groups)
        settingsSection(t, group.label, [
          for (final rows in settingsBlocks(group.bindings))
            SettingsRowsNear(
              count: rows.length,
              atOnce: (early -= rows.length) >= 0 ||
                  rows.any((b) => b.action == widget.row),
              moved: _moved,
              rows: () => [
                for (final b in rows)
                  _shortcutRow(t, km, b,
                      chords?[(b.context, b.action)] ?? b.chord),
              ],
            ),
        ]),
      if (!byBoard) ...[
        if (_wheelRows(t, km) case final rows when rows.isNotEmpty)
          settingsSection(t, l10n.keymapWheel, rows),
        if (_dragRows(t, km) case final rows when rows.isNotEmpty)
          settingsSection(t, l10n.keymapDrag, rows),
      ],
    ];
  }

  Widget _shortcutRow(LumitTheme t, KeymapState km, BridgeKeyBinding binding,
          String chord) =>
      _keyed(
      binding.action,
      settingsRow(
        t,
        binding.description,
        '',
        SettingControl(
          setting: _noted(SettingState(
            changed: binding.chord != binding.stock,
            reset: () async {
              await km.resetBinding(binding.context, binding.action);
              if (mounted) setState(() {});
            },
          )),
          child: _ChordCell(
            key: ValueKey('keymap-chord-${binding.context.name}-'
                '${binding.action}'),
            binding: binding,
            chord: chord,
            keymap: km,
            onChanged: () {
              if (mounted) setState(() {});
            },
          ),
        ),
      ),
    );

  List<Widget?> _keymapFiles(LumitTheme t, KeymapState km) => [
        _saying(_row(
          t,
          l10n.settingsPreset,
          _dropdown<Object?>(
            key: 'keymap-preset',
            value: km.inForce,
            options: [...BridgeKeymapPreset.values, ...km.sets, _saveSet],
            width: _ddWide,
            label: (choice) => switch (choice) {
              BridgeKeymapPreset preset => _presetName(preset),
              String set => set,
              _ when identical(choice, _saveSet) => l10n.keymapSaveSet,
              _ => l10n.custom,
            },
            onChanged: (choice) => _pickKeymap(km, choice),
          ),
          description: _presetMessage ?? '',
        )),
        // What the last import said, when it had something to say. Kept beside
        // the buttons rather than thrown as a dialogue: a keymap that would not
        // read is a fact about the file, not an emergency.
        _saying(_row(
          t,
          l10n.settingsKeymapFile,
          Row(
            mainAxisSize: MainAxisSize.min,
            children: [
              HouseButton(
                key: const ValueKey('keymap-import'),
                small: true,
                onPressed: () => _importKeymap(km),
                child: Text(l10n.menuImport, style: t.small),
              ),
              const SizedBox(width: 6),
              HouseButton(
                key: const ValueKey('keymap-export'),
                small: true,
                onPressed: () => _exportKeymap(km),
                child: Text(l10n.menuExport, style: t.small),
              ),
            ],
          ),
          description: _keymapMessage ?? '',
        )),
        _saying(_row(
          t,
          l10n.settingsKeymapAfterEffects,
          HouseButton(
            key: const ValueKey('keymap-import-ae'),
            small: true,
            onPressed: () => _importAfterEffects(km),
            child: Text(l10n.menuImport, style: t.small),
          ),
          description: _afterEffectsMessage ?? '',
        )),
      ];

  List<Widget> _wheelRows(LumitTheme t, KeymapState km) {
    return [
      for (final row in km.wheel)
        _row(
          t,
          switch (row.action) {
            BridgeWheelAction.zoomTime => l10n.keymapWheelZoomTime,
            BridgeWheelAction.scrollSideways => l10n.keymapWheelScrollSideways,
            BridgeWheelAction.zoomValues => l10n.keymapWheelZoomValues,
            BridgeWheelAction.dropperSample => l10n.keymapWheelDropperSample,
            BridgeWheelAction.cameraDolly => l10n.keymapWheelCameraDolly,
          },
          _dropdown<BridgeWheelModifier>(
            key: 'keymap-wheel-${row.action.name}',
            value: row.modifier,
            options: BridgeWheelModifier.values,
            label: (m) => switch (m) {
              BridgeWheelModifier.ctrl => l10n.keymapWheelCtrl,
              BridgeWheelModifier.alt => l10n.keymapWheelAlt,
              BridgeWheelModifier.shift => l10n.keymapWheelShift,
              BridgeWheelModifier.bare => l10n.keymapWheelBare,
            },
            onChanged: (m) async {
              await km.setWheel(row.action, m);
              if (mounted) setState(() {});
            },
          ),
        ),
    ].whereType<Widget>().toList();
  }

  List<Widget> _dragRows(LumitTheme t, KeymapState km) {
    final workspace =
        Provider.of<LumitUiState>(context, listen: false).workspace;
    final cut = _row(
      t,
      l10n.keymapDragCut,
      _dropdown<bool>(
        key: 'keymap-drag-cut',
        value: workspace.interface.cutVegasDrags,
        options: const [false, true],
        label: (vegas) =>
            vegas ? l10n.firstRunVegasName : l10n.keymapLumitDefault,
        onChanged: (vegas) {
          _vegasDrags(vegas);
          setState(() {});
        },
      ),
    );
    final row = _row(
      t,
      l10n.keymapDragBreakHandles,
      _dropdown<BridgeHandleModifier>(
        key: 'keymap-drag-break-handles',
        value: km.breakHandles,
        options: BridgeHandleModifier.values,
        label: (m) => switch (m) {
          BridgeHandleModifier.alt => l10n.keymapWheelAlt,
          BridgeHandleModifier.ctrl => l10n.keymapWheelCtrl,
        },
        onChanged: (m) async {
          await km.setBreakHandles(m);
          if (mounted) setState(() {});
        },
      ),
    );
    return [row, cut].whereType<Widget>().toList();
  }

  void _vegasDrags(bool on) {
    final workspace =
        Provider.of<LumitUiState>(context, listen: false).workspace;
    workspace.interface.cutVegasDrags = on;
    workspace.settingsChanged();
  }

  static const Object _saveSet = Object();

  static String _presetName(BridgeKeymapPreset preset) => switch (preset) {
        BridgeKeymapPreset.lumit => l10n.keymapLumitDefault,
        BridgeKeymapPreset.afterEffects => l10n.keymapAfterEffects,
        BridgeKeymapPreset.vegas => l10n.firstRunVegasName,
      };

  Future<void> _pickKeymap(KeymapState km, Object? choice) async {
    switch (choice) {
      case BridgeKeymapPreset preset:
        await km.loadPreset(preset);
        _presetLoaded(_presetName(preset));
      case String set:
        final refusal = await km.useSet(set);
        if (refusal == null) {
          _presetLoaded(set);
        } else if (mounted) {
          setState(() => _presetMessage = refusal);
        }
      case _ when identical(choice, _saveSet):
        final name = await askThemeName(context,
            title: l10n.keymapSaveSetTitle, suggested: '', confirm: l10n.save);
        if (name == null || !mounted) return;
        final saved = km.saveSet(name);
        setState(() => _presetMessage =
            saved == null ? l10n.keymapFileUnwritable : null);
    }
  }

  String? _keymapMessage;

  /// Which preset the row's buttons last loaded, said beside them: the table
  /// under it changes all at once and names nothing.
  String? _presetMessage;

  /// A row whose message arrives after a press. It opens for the line and
  /// the rows under it move down, where they used to jump.
  Widget? _saying(Widget? row) {
    if (row == null) return null;
    final reveal = ThemeScope.of(context).motion.reveal;
    // With motion off the spec has no length, which a size animation refuses.
    if (reveal.duration == Duration.zero) return row;
    final opening = AnimatedSize(
      duration: reveal.duration,
      curve: reveal.curve,
      alignment: Alignment.topCenter,
      child: row,
    );
    if (_matched.contains(row)) _matched.add(opening);
    return opening;
  }

  void _presetLoaded(String name) {
    if (!mounted) return;
    setState(() => _presetMessage = l10n.keymapPresetLoaded(name));
  }

  /// Read a keymap file and hand it to the engine, which refuses it whole if it
  /// is not one — so a wrong file costs nothing but the message.
  Future<void> _importKeymap(KeymapState km) async {
    final path = await pickKeymapToOpen();
    if (path == null) return;
    String text;
    try {
      text = await File(path).readAsString();
    } catch (e) {
      if (mounted) {
        setState(() => _keymapMessage = l10n.keymapFileUnreadable);
      }
      return;
    }
    var refusal = await km.fromJson(text);
    if (refusal == null) {
      // Kept as a set too, named after the file and never over another.
      final file = path.split(RegExp(r'[\\/]')).last;
      final stem =
          file.contains('.') ? file.substring(0, file.lastIndexOf('.')) : file;
      final taken = {for (final set in km.sets) set.toLowerCase()};
      var name = stem;
      for (var n = 2; taken.contains(name.toLowerCase()); n++) {
        name = '$stem $n';
      }
      if (km.saveSet(name) == null) refusal = l10n.keymapFileUnwritable;
    }
    if (!mounted) return;
    setState(() => _keymapMessage = refusal ?? l10n.keymapImported);
  }

  String? _afterEffectsMessage;

  String? _ffxMessage;

  Future<void> _importFfxPresets(LumitUiState ui) async {
    final folder = await pickFolder();
    if (folder == null) return;
    final BridgeFfxImport done;
    try {
      done = await importFfxPresets(folder: folder);
    } catch (_) {
      if (mounted) {
        setState(() => _ffxMessage = l10n.settingsAfterEffectsPresetsFailed);
      }
      return;
    }
    ui.presetsChanged.value++;
    if (!mounted) return;
    setState(() => _ffxMessage = l10n.settingsAfterEffectsPresetsImported(
        done.imported, done.skipped));
  }

  /// Read an After Effects shortcut file and hand it to the engine, which
  /// keeps the commands it has an action for and refuses a file with none.
  Future<void> _importAfterEffects(KeymapState km) async {
    final path = await pickAfterEffectsShortcuts();
    if (path == null) return;
    String text;
    try {
      text = await File(path).readAsString();
    } catch (e) {
      if (mounted) {
        setState(() => _afterEffectsMessage = l10n.keymapFileUnreadable);
      }
      return;
    }
    final actions = await km.importAfterEffects(text);
    if (!mounted) return;
    setState(() => _afterEffectsMessage = actions == null
        ? l10n.keymapFileUnreadable
        : l10n.keymapAfterEffectsImported(actions));
  }

  Future<void> _exportKeymap(KeymapState km) async {
    final path = await pickKeymapSaveLocation();
    if (path == null) return;
    try {
      await File(path).writeAsString(km.toJson());
      if (mounted) setState(() => _keymapMessage = l10n.keymapExported);
    } catch (e) {
      if (mounted) {
        setState(() => _keymapMessage = l10n.keymapFileUnwritable);
      }
    }
  }

  /// One controller for the search box, kept across rebuilds so typing does
  /// not reset the cursor, and released with the window.
  TextEditingController? _search;
  Set<String> _boardKeys = const {};
  late final TextEditingController _shortcutSearch = TextEditingController()
    ..addListener(() {
      _keymapState()?.query = _shortcutSearch.text;
      if (mounted) setState(_searched);
    });
  final ScrollController _scroll = ScrollController();
  final ValueNotifier<int> _resized = ValueNotifier(0);
  late final Listenable _moved = Listenable.merge([_scroll, _resized]);

  @override
  void dispose() {
    _pluginScan?.cancel();
    // A window shut with the pointer still on a swatch gets no exit, so the
    // previewed accent is put back here, once the tree has settled.
    if (_endAccentPreview case final end?) scheduleMicrotask(end);
    _perfTimer?.cancel();
    _unwatchAddons();
    if (_surfaces case final surfaces?) {
      surfaces.tangent.removeListener(_surfacesMoved);
      surfaces.ports.removeListener(_surfacesMoved);
      surfaces.learning.removeListener(_surfacesMoved);
      // Nobody is left to see what a learn would catch.
      if (surfaces.learning.value != null) surfaces.stopLearning();
    }
    _search?.dispose();
    _shortcutSearch.dispose();
    _filenameTemplate.dispose();
    _scroll.dispose();
    _resized.dispose();
    super.dispose();
  }

  TextEditingController _searchController() {
    final existing = _search;
    if (existing != null) return existing;
    final created = TextEditingController(text: _query)
      ..addListener(() {
        final was = _everywhere;
        _query = _search?.text ?? '';
        if (!mounted) return;
        // Into a search across the pages, every page's readings are wanted;
        // out of one, only those of the page that is left showing.
        if (_everywhere && !was) _readEveryPage();
        if (was && !_everywhere) _showPage(_page);
        setState(_searched);
      });
    _search = created;
    return created;
  }

  List<Widget> _performance(LumitTheme t, LumitUiState ui) {
    // Filled by [_showPage] and refreshed by the page's slow tick — never
    // read here, because this method is a rebuild path.
    final perf = _perf!;
    final stats = perf.ram;
    final vram = perf.vram;
    final tier = perf.tier;
    final memory = perf.memory;
    final governor = perf.governor;

    return _sections(t, [
      (
        l10n.settingsGroupPlayback,
        [
          _row(
            t,
            l10n.settingsWhenTheMachineCannotKeep,
            _dropdown<PlaybackMode>(
              key: 'settings-playback-mode',
              value: ui.workspace.performance.playback,
              options: PlaybackMode.values,
              width: _ddWide,
              label: (m) => m == PlaybackMode.adaptive
                  ? l10n.playbackAdaptive
                  : l10n.playbackEveryFrame,
              onChanged: (m) => setState(() {
                ui.workspace.performance.playback = m;
                ui.workspace.settingsChanged();
              }),
            ),
          ),
          // Under the two playback rows because it is the same trade in the
          // same place — how much resolution a moving picture gives up to keep
          // up — and the drawing gives Performance no group of its own for a
          // drag.
          _flag(t, 'settings-full-res-drags',
              l10n.settingsFullResolutionWhileDragging,
              value: ui.workspace.performance.fullResDragPreviews, set: (on) {
            ui.workspace.performance.fullResDragPreviews = on;
            setFullResDragPreviews(fullRes: on);
            ui.workspace.settingsChanged();
          }),
          // How far a slow drag may give up resolution, and the outline-only
          // drag: After Effects CS6's Fast Previews, for a machine that cannot
          // keep up even at the drag budget.
          _row(
            t,
            l10n.settingsAdaptiveResolutionLimit,
            _dropdown<int>(
              key: 'settings-drag-limit',
              value: ui.workspace.performance.dragResolutionLimit,
              options: const [0, 2, 4, 8, 16],
              width: _ddWide,
              label: (d) => d == 0 ? l10n.menuAuto : '1/$d',
              onChanged: (d) =>
                  setState(() => ui.setAdaptiveResolutionLimit(d)),
            ),
          ),
          _flag(t, 'settings-wireframe-drags',
              l10n.settingsWireframeWhileDragging,
              value: ui.workspace.performance.wireframeDrags,
              set: ui.setWireframeWhileDragging),
          _flag(t, 'settings-decode-at-shown-size',
              l10n.settingsDecodeAtShownSize,
              value: ui.workspace.performance.decodeAtShownSize,
              set: ui.setDecodeAtShownSize),
          _flag(t, 'settings-caps-lock-suspends',
              l10n.settingsCapsLockSuspendsViewer,
              value: ui.workspace.performance.capsLockSuspends, set: (on) {
            ui.workspace.performance.capsLockSuspends = on;
            ui.followCapsLock();
            ui.workspace.settingsChanged();
          }),
          // D3D11VA on Windows, NVDEC or VA-API on Linux, VideoToolbox on macOS.
          if (Platform.isWindows || Platform.isLinux || Platform.isMacOS)
            _flag(t, 'settings-hardware-decode', l10n.settingsHardwareDecode,
                value: ui.workspace.performance.hardwareDecode, set: (on) {
              ui.workspace.performance.hardwareDecode = on;
              setHardwareDecode(on_: on);
              ui.workspace.settingsChanged();
            }),
          _flag(t, 'settings-plugins-on-card', l10n.settingsPluginsOnCard,
              value: _pluginsOnCard, set: (on) {
            _pluginsOnCard = on;
            try {
              setPluginsOnGraphicsCard(on_: on);
            } catch (_) {
              // Not kept, but in force until Lumit closes.
            }
          }),
          // The engine's own size, held to what this card takes, is the
          // default; a file that never chose stores nothing.
          _row(
            t,
            l10n.settingsLargestPicture,
            _carry(_noted(SettingState(
              changed: _largest != _largestShipped,
              reset: () => setState(() {
                setLargestPicture(side: 8192);
                _largest = largestPicture();
                ui.workspace.performance.largestPicture = null;
                ui.workspace.settingsChanged();
                ui.requestFrame();
              }),
            )), _dropdown<int>(
              key: 'settings-largest-picture',
              value: _largest,
              options: _largestChoices,
              width: _ddWide,
              // What one picture that size holds at 16-bit.
              label: (side) => l10n.settingsLargestPictureSize(
                  '$side', byteSize(side * side * 8)),
              onChanged: (side) => setState(() {
                setLargestPicture(side: side);
                _largest = largestPicture();
                ui.workspace.performance.largestPicture = _largest;
                ui.workspace.settingsChanged();
                ui.requestFrame();
              }),
            )),
          ),
          _row(
            t,
            l10n.settingsQualityTier,
            Row(
              mainAxisSize: MainAxisSize.min,
              children: [
                Text(_tierLabel(tier.tier),
                    key: const ValueKey('settings-tier'), style: t.small),
                const SizedBox(width: 8),
                LumitTooltip(
                  message: l10n.tipResetQualityTier,
                  child: HouseButton(
                    key: const ValueKey('settings-tier-reset'),
                    small: true,
                    onPressed: () => _perfEdit(resetRealtime),
                    child: Text(l10n.reset, style: t.small),
                  ),
                ),
              ],
            ),
          ),
        ],
      ),
      (
        l10n.settingsGroupRenderedFrameCache,
        [
          _budgetRow(
            t,
            key: 'settings-cache-budget',
            bytes: stats.budgetBytes.toInt(),
            ceilingMib: _systemMib,
            onSet: (bytes) => _perfEdit(() {
              setCacheBudget(bytes: bytes);
              ui.workspace.setCacheBudgetBytes(bytes.toInt());
            }),
          ),
          _row(
            t,
            l10n.settingsInUse,
            Row(
              mainAxisSize: MainAxisSize.min,
              children: [
                Text(
                  l10n.settingsUsedMbIn(
                      mibText(stats.usedBytes.toInt()), '${stats.entries}'),
                  key: const ValueKey('settings-cache-used'),
                  style: t.small,
                ),
                const SizedBox(width: 8),
                HouseButton(
                  key: const ValueKey('settings-cache-clear'),
                  small: true,
                  onPressed: () => _perfEdit(clearCache),
                  child: Text(l10n.clear, style: t.small),
                ),
              ],
            ),
          ),
        ],
      ),
      (
        l10n.settingsGroupPreviewCacheOnTheGraphics,
        [
          _budgetRow(
            t,
            key: 'settings-vram-budget',
            bytes: vram.requestedBytes.toInt(),
            ceilingMib: _vramMib,
            onSet: (bytes) => _perfEdit(() {
              setVramCacheBudget(bytes: bytes);
              ui.workspace.setVramBudgetBytes(bytes.toInt());
            }),
          ),
          _row(
            t,
            l10n.settingsInUse,
            Row(
              mainAxisSize: MainAxisSize.min,
              children: [
                Text(
                  l10n.settingsUsedMbIn(
                      mibText(vram.usedBytes.toInt()), '${vram.entries}'),
                  key: const ValueKey('settings-vram-used'),
                  style: t.small,
                ),
                const SizedBox(width: 8),
                HouseButton(
                  key: const ValueKey('settings-vram-clear'),
                  small: true,
                  onPressed: () => _perfEdit(clearVramCache),
                  child: Text(l10n.clear, style: t.small),
                ),
              ],
            ),
          ),
        ],
      ),
      _diskCache(t, ui),
      if (!kIsWeb)
        (
          l10n.settingsWaveformsAndStrips,
          [_row(t, l10n.settingsInUse, const TimelineCacheUsage())],
        ),
      // What the governor says about all of it. Above the memory report
      // because it is the answer rather than the evidence: the report weighs
      // each store, and this is the one account they are all registered
      // against (docs/13 §3) — the place that can say whether the machine is
      // short and whether the renderer has begun stepping down for it.
      //
      // **Not debug-only**, unlike the report below. Every active rung of the
      // ladder is owed to the user in the status readout (docs/13 §4: "silent
      // degradation is a bug"), and a preview that quietly stopped caching
      // because the card filled is exactly the case that reads as "Lumit went
      // slow for no reason" when nothing says so.
      (
        l10n.settingsGroupResourceGovernor,
        [
          _governorRow(
            t,
            l10n.settingsGovernorGraphicsMemory,
            governor.vram,
            'vram',
          ),
          _governorRow(
            t,
            l10n.settingsGovernorOrdinaryMemory,
            governor.ram,
            'ram',
          ),
        ],
      ),
      // Where the memory has gone. Last on the page, under the tiers
      // it weighs: each section above reports one store, and this one reports
      // the whole process and what none of them accounts for.
      //
      // **Debug builds only** (owner, 2026-08-06). It is an instrument for
      // hunting a fault, not a setting: a shipped editor asking its user to
      // interpret live texture counts has handed them the engineering rather
      // than the tool. `kDebugMode` is false in both profile and release
      // builds, so what ships is the page without it.
      (
        l10n.settingsGroupMemory,
        memory == null
            ? <Widget?>[]
            : [
                _row(
                  t,
                  l10n.settingsThisProcess,
                  Text(
                    memory.processBytes == 0
                        ? l10n.settingsMemoryNotKnown
                        : byteSize(memory.processBytes),
                    key: const ValueKey('settings-memory-process'),
                    style: t.small,
                  ),
                ),
                _row(
                  t,
                  l10n.settingsNotHeldByAnyCache,
                  Text(
                    memory.processBytes == 0
                        ? '—'
                        : byteSize(memory.unaccountedBytes),
                    key: const ValueKey('settings-memory-unaccounted'),
                    style: t.small,
                  ),
                ),
                _row(
                  t,
                  l10n.settingsHeldByTheGraphicsDriver,
                  Text(
                    l10n.settingsMemoryTexturesBuffers(
                        '${memory.gpuTextures}', '${memory.gpuBuffers}'),
                    key: const ValueKey('settings-memory-gpu'),
                    style: t.small,
                  ),
                ),
                // The byte figures are available on Vulkan, so the row is not
                // drawn at all on a Mac rather than printing two zeroes and
                // inviting the reader to draw a conclusion from them.
                if (memory.gpuReservedBytes != 0)
                  _row(
                    t,
                    l10n.settingsGraphicsMemoryReserved,
                    Text(
                      l10n.settingsMemoryReservedInUse(
                          byteSize(memory.gpuReservedBytes),
                          byteSize(memory.gpuAllocatedBytes)),
                      key: const ValueKey('settings-memory-gpu-bytes'),
                      style: t.small,
                    ),
                  ),
                _row(
                  t,
                  l10n.settingsOpenMediaDecoders,
                  Text(
                    '${memory.openDecoders}',
                    key: const ValueKey('settings-memory-decoders'),
                    style: t.small,
                  ),
                ),
                _row(
                  t,
                  l10n.settingsFramesWaitingToBeWritten,
                  Text(
                    '${memory.parkQueueFrames}',
                    key: const ValueKey('settings-memory-parks'),
                    style: t.small,
                  ),
                ),
              ],
      ),
    ]);
  }

  /// The disk tier (docs/06 §5.4, docs/07 §15): its budget, where it lives, and
  /// what it holds. The bottom of the three-tier cache and the only one that
  /// outlives the session, which is why it has a folder at all.
  (String, List<Widget?>) _diskCache(LumitTheme t, LumitUiState ui) {
    final disk = _perf!.disk;
    // What this project says, if it says anything: a project's own choice
    // overrides the application's, so it is what the controls should show.
    final own = _perf!.own;
    final scope = own == null ? CacheScope.everywhere : CacheScope.thisProject;
    final where = own?.location ??
        cacheLocationFromName(ui.workspace.performance.diskCacheLocation ??
            BridgeCacheLocation.appData.name);
    return (
      l10n.settingsGroupFramesParkedOnDisk,
      [
        _budgetRow(
          t,
          key: 'settings-disk-budget',
          bytes: disk.budgetBytes.toInt(),
          ceilingMib: math.max(
              ((_diskCeiling ?? 500 << 30) >> 20).toDouble(),
              _minBudgetMib),
          onSet: (bytes) => _perfEdit(() {
            setDiskCacheBudget(bytes: bytes);
            ui.workspace.setDiskBudgetBytes(bytes.toInt());
          }),
        ),
        _row(
          t,
          l10n.settingsWhere,
          // A project's own choice is the project's, put back with an undo
          // rather than here.
          _carry(scope == CacheScope.everywhere
              ? _noted(SettingState(
                  changed: where != BridgeCacheLocation.appData,
                  reset: () =>
                      _setLocation(ui, BridgeCacheLocation.appData, scope),
                  copy: _path(disk.root)))
              : SettingState(copy: _path(disk.root)), Row(
            mainAxisSize: MainAxisSize.min,
            children: [
              SizedBox(
                width: _ddWide,
                height: settingsControlHeight,
                child: BareDropdown<BridgeCacheLocation>(
                  key: const ValueKey('settings-disk-location'),
                  value: where,
                  options: BridgeCacheLocation.values,
                  label: _locationLabel,
                  onChanged: (l) => _setLocation(ui, l, scope),
                ),
              ),
              if (where == BridgeCacheLocation.custom) ...[
                const SizedBox(width: 8),
                LumitTooltip(
                  message: l10n.tipChooseCacheFolder,
                  child: HouseButton(
                    key: const ValueKey('settings-disk-folder'),
                    small: true,
                    onPressed: () => _pickCacheFolder(ui, scope),
                    child: Text(l10n.chooseEllipsis, style: t.small),
                  ),
                ),
              ],
            ],
          )),
          description:
              disk.root.isEmpty ? l10n.settingsHelpNowhereToPark : disk.root,
        ),
        _row(
          t,
          l10n.settingsAppliesTo,
          _dropdown<CacheScope>(
            key: 'settings-disk-scope',
            value: scope,
            options: CacheScope.values,
            width: _ddWide,
            label: (s) => switch (s) {
              CacheScope.everywhere => l10n.scopeEverything,
              CacheScope.thisProject => l10n.scopeThisProject,
            },
            onChanged: (s) => _setScope(ui, s, where),
          ),
        ),
        _row(
          t,
          l10n.settingsInUse,
          Row(
            mainAxisSize: MainAxisSize.min,
            children: [
              Text(
                l10n.settingsUsedMbIn(
                    mibText(disk.usedBytes.toInt()), '${disk.entries}'),
                key: const ValueKey('settings-disk-used'),
                style: t.small,
              ),
              const SizedBox(width: 8),
              HouseButton(
                key: const ValueKey('settings-disk-clear'),
                small: true,
                onPressed: () async {
                  final cleared = await confirmClearDiskCache(context);
                  if (cleared && mounted) _perfEdit(() {});
                },
                child: Text(l10n.clear, style: t.small),
              ),
            ],
          ),
        ),
      ]
    );
  }

  /// The open project, or null before one exists — read through the provider
  /// rather than held, since the settings window outlives no project.
  ProjectReference? _project(BuildContext context) =>
      Provider.of<LumitState>(context, listen: false).project;

  static String _locationLabel(BridgeCacheLocation l) => switch (l) {
        BridgeCacheLocation.appData => l10n.cacheLocationWithLumit,
        BridgeCacheLocation.besideProject => l10n.cacheLocationBesideProject,
        BridgeCacheLocation.custom => l10n.cacheLocationChosenFolder,
      };

  /// Point the cache somewhere, at whichever scope is in force. The project's own
  /// choice is an op (undoable, saved in the `.lum`); the application's is a
  /// setting. Same control, same three options — only the store differs.
  void _setLocation(
    LumitUiState ui,
    BridgeCacheLocation location,
    CacheScope scope,
  ) {
    final folder = scope == CacheScope.thisProject
        ? (_project(context)?.cacheLocation()?.folder ?? '')
        : (ui.workspace.performance.diskCacheFolder ?? '');
    if (scope == CacheScope.thisProject &&
        location == BridgeCacheLocation.custom &&
        folder.isEmpty) {
      unawaited(_pickCacheFolder(ui, scope));
      return;
    }
    _perfEdit(() {
      if (scope == CacheScope.thisProject) {
        _project(context)?.setCacheLocation(
          location:
              BridgeProjectCacheLocation(location: location, folder: folder),
        );
      } else {
        // Choosing the custom option without a folder yet leaves the tier where
        // it is; the engine says so by keeping its default, and the Choose…
        // button appears beside the dropdown.
        setDiskCacheLocation(location: location, folder: folder);
        ui.workspace.setDiskCacheLocation(
            location.name, folder.isEmpty ? null : folder);
      }
    });
  }

  /// Switch between "this project decides" and "the application decides".
  /// Turning it off clears the project's override rather than copying the
  /// application's answer into it, so the project follows along afterwards.
  void _setScope(LumitUiState ui, CacheScope scope, BridgeCacheLocation where) {
    if (scope == CacheScope.thisProject &&
        where == BridgeCacheLocation.custom &&
        (ui.workspace.performance.diskCacheFolder ?? '').isEmpty) {
      unawaited(_pickCacheFolder(ui, scope));
      return;
    }
    _perfEdit(() {
      switch (scope) {
        case CacheScope.thisProject:
          _project(context)?.setCacheLocation(
            location: BridgeProjectCacheLocation(
              location: where,
              folder: ui.workspace.performance.diskCacheFolder ?? '',
            ),
          );
        case CacheScope.everywhere:
          _project(context)?.setCacheLocation(location: null);
      }
    });
  }

  Future<void> _pickCacheFolder(LumitUiState ui, CacheScope scope) async {
    final folder = await pickFolder();
    if (folder == null || !mounted) return;
    _perfEdit(() {
      if (scope == CacheScope.thisProject) {
        _project(context)?.setCacheLocation(
          location: BridgeProjectCacheLocation(
              location: BridgeCacheLocation.custom, folder: folder),
        );
      } else {
        setDiskCacheLocation(
            location: BridgeCacheLocation.custom, folder: folder);
        ui.workspace
            .setDiskCacheLocation(BridgeCacheLocation.custom.name, folder);
      }
    });
  }

  /// A cache budget: type a number of megabytes, or drag it, up to what the
  /// machine actually has.
  ///
  /// A typed box rather than a pick from a fixed list — the old dropdown could
  /// not say "3 GB on a 32 GB machine", and its options were a guess at what
  /// hardware would show up.
  Widget? _budgetRow(
    LumitTheme t, {
    required String key,
    required int bytes,
    required double ceilingMib,
    required ValueChanged<int> onSet,
  }) =>
      _row(
        t,
        l10n.settingsBudget,
        // The engine picks the shipped budget for the machine and can't be
        // asked it, so there is a number to copy but nothing to reset to.
        _carry(SettingState(copy: '${bytes >> 20}'), Row(
          mainAxisSize: MainAxisSize.min,
          children: [
            SizedBox(
              width: 110,
              height: settingsControlHeight,
              child: DragValueField(
                key: ValueKey<String>(key),
                value: (bytes >> 20).toDouble(),
                min: _minBudgetMib,
                max: ceilingMib,
                // A megabyte a pixel is far too fine on a 32 GB ceiling.
                speed: 16,
                decimals: 0,
                stageLive: false,
                onChanged: (mib) => onSet(mib.round() << 20),
              ),
            ),
            const SizedBox(width: 8),
            Text(l10n.unitMb,
                style: t.mono.copyWith(fontSize: 10, color: t.textMuted)),
          ],
        )),
      );

  /// What the machine has, in MiB, falling back to a documented ceiling when
  /// it will not say. Installed RAM is answered on all three desktops, and
  /// video memory is Windows-only so far, so that is the one that still falls
  /// back off Windows. Read once per run — the machine's memory does not
  /// change under a process, and as getters these were a bridge call per
  /// rebuild.
  static final double _systemMib = _mibOf(systemMemoryBytes());
  static final double _vramMib = _mibOf(videoMemoryBytes());

  static double _mibOf(int bytes) {
    final mib = (bytes >> 20).toDouble();
    return mib <= 0 ? _unknownMemoryMib : mib;
  }

  /// Bytes as a person reads them — MB up to a gigabyte, GB above, one
  /// decimal so 85.4 GB does not print as 85.
  /// One tier of the governor's ledger: what it holds against its ceiling, the
  /// state that puts it in, the most it ever held at once, and — only when
  /// there has been one — how many reservations it has refused.
  ///
  /// The refusal count is the line that earns this section. A tier sitting
  /// under its budget with requests being turned away is a different fault
  /// from one that is merely full, and it is invisible in every other number
  /// on this page.
  Widget? _governorRow(
    LumitTheme t,
    String title,
    BridgeTierBudget tier,
    String key,
  ) {
    final denials = tier.denials.toInt();
    return _row(
      t,
      title,
      Column(
        crossAxisAlignment: CrossAxisAlignment.end,
        mainAxisSize: MainAxisSize.min,
        children: [
          Text(
            l10n.settingsGovernorUsedOfBudget(
                byteSize(tier.usedBytes), byteSize(tier.budgetBytes)),
            key: ValueKey<String>('settings-governor-$key'),
            style: t.small,
          ),
          Text(
            _pressureLabel(tier.pressure.toInt()),
            key: ValueKey<String>('settings-governor-$key-pressure'),
            style: t.small.copyWith(color: t.textMuted),
          ),
          if (denials > 0)
            Text(
              l10n.settingsGovernorTurnedAway(denials),
              key: ValueKey<String>('settings-governor-$key-denials'),
              style: t.small.copyWith(color: t.textMuted),
            ),
          Text(
            l10n.settingsGovernorPeak(byteSize(tier.peakBytes)),
            key: ValueKey<String>('settings-governor-$key-peak'),
            style: t.small.copyWith(color: t.textMuted),
          ),
        ],
      ),
    );
  }

  /// The rung of the ladder this tier has the renderer standing on, in the
  /// user's terms rather than the engine's — what is happening to their
  /// preview, not what the number is.
  static String _pressureLabel(int pressure) => switch (pressure) {
        0 => l10n.settingsGovernorEasy,
        1 => l10n.settingsGovernorTight,
        2 => l10n.settingsGovernorSevere,
        _ => l10n.settingsGovernorFull,
      };

  static String _tierLabel(int tier) => switch (tier) {
        1 => l10n.menuFull,
        2 => l10n.menuHalf,
        3 => l10n.resolutionThird,
        _ => l10n.menuQuarter,
      };
}

/// One row's chord cell: what runs this action, and the way to change it.
///
/// Click it and it listens for the next chord you press — the keypress is
/// swallowed while it does, so binding `Ctrl+S` does not also save. Escape
/// leaves it alone; Backspace or Delete clears the binding. It shows *every*
/// chord an action has, because an action can have two, and one the table did
/// not draw would be a key that works with nothing on screen to say so.
class _ChordCell extends StatefulWidget {
  final BridgeKeyBinding binding;
  final String chord;
  final KeymapState keymap;
  final VoidCallback onChanged;

  const _ChordCell({
    super.key,
    required this.binding,
    required this.chord,
    required this.keymap,
    required this.onChanged,
  });

  @override
  State<_ChordCell> createState() => _ChordCellState();
}

class _ChordCellState extends State<_ChordCell> {
  bool _listening = false;
  String? _refusal;

  /// Take the next chord as this row's binding. Runs on every key event while
  /// listening, and always reports the event handled so nothing else acts on
  /// the keys being bound.
  ///
  /// Listening stops the moment a chord *arrives*, not when the engine answers:
  /// the engine call is a round trip, and a cell that went on saying "press a
  /// shortcut" until it came back would invite a second press that bound the
  /// wrong key. A refusal comes back into the cell as a message beside it.
  Future<bool> _capture(KeyEvent event) async {
    if (event is! KeyDownEvent) return true;
    final chord = chordText(event);
    if (chord == 'Backspace' || chord == 'Delete') {
      _stopListening();
      await widget.keymap.unbind(widget.binding.context, widget.binding.action);
      widget.onChanged();
      return true;
    }
    // A modifier on its own is half a chord: keep listening rather than
    // binding Shift to something.
    if (chord == null) return true;
    _stopListening();
    final refusal = await widget.keymap
        .rebind(widget.binding.context, widget.binding.action, chord);
    if (mounted) setState(() => _refusal = refusal);
    widget.onChanged();
    return true;
  }

  @override
  void dispose() {
    // The handler outlives the widget otherwise: a row scrolled out of the
    // lazy list mid-capture would go on swallowing every keypress in the app.
    if (_listening) _letGo();
    super.dispose();
  }

  /// Escape leaves the capture, and does it from the ladder's gesture rung
  /// (widgets/escape_ladder.dart) rather than from here: a chord being captured
  /// is a gesture in flight, and the press that abandons it must not also shut
  /// the window it is being captured in.
  bool _escape() {
    _stopListening();
    return true;
  }

  bool _handler(KeyEvent event) {
    if (event is KeyDownEvent &&
        event.logicalKey == LogicalKeyboardKey.escape) {
      return false;
    }
    unawaited(_capture(event));
    return true;
  }

  VoidCallback? _escapeRelease;

  void _startListening() {
    if (_listening) return;
    HardwareKeyboard.instance.addHandler(_handler);
    _escapeRelease = EscapeLadder.register(EscapeRung.gesture, _escape);
    setState(() {
      _listening = true;
      _refusal = null;
    });
  }

  void _stopListening() {
    if (!_listening) return;
    _letGo();
    setState(() => _listening = false);
  }

  void _letGo() {
    HardwareKeyboard.instance.removeHandler(_handler);
    _escapeRelease?.call();
    _escapeRelease = null;
  }

  @override
  Widget build(BuildContext context) {
    final t = ThemeScope.of(context).theme;
    final chord = widget.chord;
    final label = _listening
        ? l10n.keymapPressAShortcut
        : chord.isEmpty
            ? l10n.keymapNotSet
            : {
                chord,
                ...widget.keymap
                    .chordsOf(widget.binding.context, widget.binding.action),
              }.map(chordLabel).join(' · ');
    return Row(
      mainAxisSize: MainAxisSize.min,
      children: [
        if (_refusal != null)
          Padding(
            padding: const EdgeInsetsDirectional.only(end: 6),
            child: Text(_refusal!, style: t.small.copyWith(color: t.error)),
          ),
        TapRegion(
          onTapOutside: (_) => _stopListening(),
          child: GestureDetector(
            behavior: HitTestBehavior.opaque,
            onTap: _startListening,
            child: HoverMark(
              builder: (context, lit) => Container(
                constraints: const BoxConstraints(minWidth: 110),
                height: settingsControlHeight,
                alignment: Alignment.center,
                padding: const EdgeInsets.symmetric(horizontal: 8),
                decoration: t.m.raisedBox(
                    context, {if (lit > 0.5) WidgetState.hovered},
                    radius: t.m.rSm),
                foregroundDecoration: _listening
                    ? t.m.focusRing(radius: t.m.rSm, inset: true)
                    : null,
                child: Text(
                  label,
                  textAlign: TextAlign.center,
                  style: chord.isEmpty && !_listening
                      ? t.small.copyWith(color: t.textMuted)
                      : t.small,
                ),
              ),
            ),
          ),
        ),
      ],
    );
  }
}
