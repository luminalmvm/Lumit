
import 'dart:async';
import 'dart:convert';
import 'dart:io' hide Platform;
import 'dart:math';
import 'dart:ui';

import 'package:crypto/crypto.dart';
import 'package:flutter/foundation.dart';
import 'package:lumit_flutter/src/rust/api/composition.dart';
import 'package:lumit_flutter/src/rust/api/effect.dart'
    show BridgeExpressionLanguage;
import 'package:lumit_flutter/src/rust/api/library.dart' show libraryUseHome;

import '../l10n/strings.dart';
import '../theme/custom_theme.dart';
import '../theme/materials.dart';
import '../theme/style_sheet.dart';
import '../theme/theme_file.dart';
import 'window_backdrop.dart';
import '../icons/icon_style.dart';
import '../theme/theme.dart';
import '../theme/theme_tokens.dart' show applyTokens;
import 'dock.dart';
import 'expression_language.dart';
import 'faults.dart' show recordFault;
import 'landed.dart';
import 'settings.dart';
import 'package:lumit_flutter/state/platform.dart'
    if (dart.library.js_interop) 'package:lumit_flutter/state/platform_web.dart';

/// How the Viewer is looking at one composition: exposure in stops and whether
/// the tone map is engaged. A record, because records compare by value, which
/// is what [SavedSession]'s equality needs.
typedef ViewerLook = ({double stops, bool toneMap});

const ViewerLook neutralLook = (stops: 0.0, toneMap: false);

enum LayerStaggerOrder { topDown, bottomUp, clicked, random }

/// Where the user was in one composition when they last left it: the playhead
/// frame, the Timeline's magnification, and how far through its scrollable
/// range the lanes were scrolled (0 at the left, 1 at the right — a fraction
/// rather than a pixel offset so the view comes back to the same stretch of
/// time whatever width the panel has since been dragged to). [scrollY] is how
/// far down the layers were scrolled, in pixels, since rows keep their height.
///
/// A record for the same reason [ViewerLook] is: a few numbers with no
/// behaviour, compared by value.
typedef CompView = ({int frame, int extent, double zoom, double scroll, double scrollY});

const CompView newCompView = (frame: 0, extent: 0, zoom: 1.0, scroll: 0.0, scrollY: 0.0);

/// Which of the Viewer's marks are drawn over one composition: the proportional
/// grid, the title/action safe rectangles, the rulers along the picture's
/// top and left edges, and the outline of how far a node graph's picture
/// reaches past the frame.
typedef ViewerOverlays = ({bool grid, bool safeAreas, bool rulers, bool guides, bool reach});

const ViewerOverlays noViewerOverlays =
    (grid: false, safeAreas: false, rulers: false, guides: true, reach: false);

/// How far a node graph composition's picture reaches past its frame, in
/// comp pixels from the frame's top-left corner, and whether it got as far as
/// a box may keep.
typedef ViewerReach = ({Rect rect, bool atLimit});

/// One guide dragged out of a ruler: where it sits in **comp pixels**, and
/// which way it runs.
///
/// [vertical] is the line's own direction, so a vertical guide is a constant
/// *x* and a horizontal one a constant *y* — the same reading Photoshop and
/// After Effects have taught. Comp pixels rather than fractions because that is
/// what the rulers count and what a layer's Position is measured in; a guide at
/// 960 is at 960 whatever the picture is magnified to.
typedef ViewerGuide = ({double at, bool vertical});

/// The per-project session restored on open: which compositions are open, which
/// is fronted, where the playhead sits, and which layer is selected. Ids are the
/// snapshot's own string ids (the Flutter port keys by them, not Uuid). Stale
/// ids are validated against the document on restore and fall back to defaults,
/// so a session that names a since-deleted comp/layer never crashes.
class SavedSession {
  final List<String> openComps;
  final String? activeComp;
  final int frame;
  final String? selectedLayer;

  /// The Viewer's exposure and tone map, per composition id. A way of
  /// *looking*, not an edit to the work: it rides in the session (and thus in
  /// the `.lum`'s `ui_state` blob) rather than in the document, so Ctrl+Z never
  /// undoes an exposure nudge and setting one does not make the project dirty.
  /// Comps looking at neutral are simply absent.
  final Map<String, ViewerLook> viewerLooks;

  /// The preview resolution of each composition, by id (docs/07 §2.2 item 2),
  /// as the enum's name. Session state for the same reason the looks are:
  /// choosing how coarsely to preview a shot is a way of working on it, not an
  /// edit to it, and it must never reach an export (glossary §5). Comps never
  /// given one are simply absent.
  final Map<String, String> previewResolutions;

  /// The region of interest of each composition, by id (docs/07 §2.2 item 7),
  /// as comp fractions `[u0, v0, u1, v1]`. Session state for the same reason
  /// the resolutions are: choosing which corner to work on is a way of working,
  /// not an edit, and it must never reach an export. Comps looking at the whole
  /// frame — the default — are simply absent.
  final Map<String, List<double>> regionsOfInterest;

  /// Which marks the Viewer draws over each composition, by id: the grid, the
  /// safe rectangles and the rulers.
  ///
  /// **Session state.** Which scaffolding you want over a shot is a way of
  /// looking at it rather than an edit to it: it never reaches an op, Ctrl+Z
  /// never undoes a tick, and no export has ever seen one. Comps with nothing
  /// drawn — the default — are simply absent.
  final Map<String, ViewerOverlays> viewerOverlays;

  /// The guides dragged out of each composition's rulers, by id, in comp
  /// pixels. Session state for the overlays' reason, and kept beside them
  /// because a guide is a mark over the picture like any other. Comps with no
  /// guides are simply absent.
  final Map<String, List<ViewerGuide>> guides;

  /// Where the user was in each composition, by id — the playhead and the
  /// Timeline's view. Session state for the same reason the looks are: standing
  /// somewhere in a comp is not an edit to it, so it never reaches an op and
  /// Ctrl+Z never undoes a scrub. The comp fronted when the session was written
  /// is also in [frame], which stays the answer for a session written by a
  /// build that had none of this.
  final Map<String, CompView> compViews;

  /// How the panels were arranged for this project, as [DockSplit.toJson] — the
  /// arrangement itself, not the name of a preset, because the sizes and
  /// positions a user drags to are the arrangement.
  ///
  /// Held as raw JSON rather than as a [DockSplit], because this class is
  /// compared to decide whether anything needs writing, and a dock tree is
  /// mutated in place as panels are dragged: the object would be equal to
  /// itself after every change. Raw JSON also means an arrangement naming a
  /// panel this build has never heard of survives being read and written back.
  final Map<String, dynamic>? dock;

  final String? preset;
  final String? userWorkspace;
  final bool borrowed;

  /// What each Viewer view is showing and whether it is locked
  /// (docs/impl/multi-viewer.md §4.2). Project state, because a view bound to
  /// a composition is a reference to project content and a workspace is a
  /// file people send each other (docs/07 §1.5).
  final List<dynamic> viewerViews;

  /// Which Viewer pane lays out which views, and how. The other half of the
  /// same thing, and workspace state, because it is the panel arrangement.
  final Map<String, dynamic>? viewerLayout;

  /// What is twirled open or shut in the Timeline and Effect Controls, as
  /// [PanelFolds.toJson]. Raw JSON for [dock]'s reason.
  final Map<String, dynamic>? folds;

  /// The arrangement this project had with each set of displays it has been
  /// open with, by [displaySetupOf]: a laptop alone and a laptop with a second
  /// screen each bring back their own. This machine's record only: the copy
  /// that travels in the `.lum` has none.
  final Map<String, Map<String, dynamic>> setupDocks;

  /// How tall each row of the Cut timeline stands where it has been dragged
  /// off the usual height, by composition id and then row id. Session state
  /// for the reason the looks are: a way of working on the cut, not an edit
  /// to it. A composition with every row at the usual height is absent.
  final Map<String, Map<String, double>> cutTrackHeights;

  final Map<String, String> compWorkspaces;

  final List<String> stars;
  final Map<String, int> posters;
  final List<String> recentItems;

  /// The folder the Project panel shows, and the folders open beside it.
  final String projectFolder;
  final List<String> projectPins;

  const SavedSession({
    this.openComps = const [],
    this.activeComp,
    this.frame = 0,
    this.selectedLayer,
    this.dock,
    this.preset,
    this.userWorkspace,
    this.borrowed = false,
    this.viewerLooks = const {},
    this.previewResolutions = const {},
    this.regionsOfInterest = const {},
    this.viewerOverlays = const {},
    this.guides = const {},
    this.compViews = const {},
    this.viewerViews = const [],
    this.viewerLayout,
    this.folds,
    this.cutTrackHeights = const {},
    this.setupDocks = const {},
    this.compWorkspaces = const {},
    this.stars = const [],
    this.posters = const {},
    this.recentItems = const [],
    this.projectFolder = '',
    this.projectPins = const [],
  });

  Map<String, dynamic> toJson() => {
        'open_comps': openComps,
        'active_comp': activeComp,
        'frame': frame,
        'selected_layer': selectedLayer,
        'dock': dock,
        if (preset != null) 'preset': preset,
        if (userWorkspace != null) 'user_workspace': userWorkspace,
        if (borrowed) 'borrowed': true,
        'viewer_views': viewerViews,
        'viewer_layout': viewerLayout,
        'folds': folds,
        'cut_track_heights': cutTrackHeights,
        if (setupDocks.isNotEmpty) 'setup_docks': setupDocks,
        if (compWorkspaces.isNotEmpty) 'comp_workspaces': compWorkspaces,
        if (stars.isNotEmpty) 'stars': stars,
        if (posters.isNotEmpty) 'posters': posters,
        if (recentItems.isNotEmpty) 'recent_items': recentItems,
        if (projectFolder.isNotEmpty) 'project_folder': projectFolder,
        if (projectPins.isNotEmpty) 'project_tabs': projectPins,
        'viewer_looks': {
          for (final e in viewerLooks.entries)
            e.key: {'stops': e.value.stops, 'tone_map': e.value.toneMap},
        },
        'preview_resolutions': previewResolutions,
        'regions_of_interest': regionsOfInterest,
        'viewer_overlays': {
          for (final e in viewerOverlays.entries)
            e.key: {
              'grid': e.value.grid,
              'safe_areas': e.value.safeAreas,
              'rulers': e.value.rulers,
              'guides': e.value.guides,
              'reach': e.value.reach,
            },
        },
        'guides': {
          for (final e in guides.entries)
            e.key: [
              for (final g in e.value) {'at': g.at, 'vertical': g.vertical},
            ],
        },
        'comp_views': {
          for (final e in compViews.entries)
            e.key: {
              'frame': e.value.frame,
              'zoom': e.value.zoom,
              'scroll': e.value.scroll,
              'scroll_y': e.value.scrollY,
              if (e.value.extent > 0) 'extent': e.value.extent,
            },
        },
      };

  /// The per-comp resolutions out of a session's JSON, dropping anything that
  /// is not a plain string — a name this build has never heard of is left for
  /// the caller to resolve, so a project from a newer build opens rather than
  /// failing.
  static Map<String, String> _resolutionsFromJson(Object? raw) {
    if (raw is! Map) return const {};
    return {
      for (final e in raw.entries)
        if (e.key is String && e.value is String)
          e.key as String: e.value as String,
    };
  }

  /// The looks out of a session's JSON, dropping any entry that is not the
  /// shape this build writes — a project from another build must open, looking
  /// neutral, rather than fail to open.
  static Map<String, ViewerLook> _looksFromJson(Object? raw) {
    if (raw is! Map) return const {};
    return {
      for (final e in raw.entries)
        if (e.key is String &&
            e.value is Map &&
            (e.value as Map)['stops'] is num)
          e.key as String: (
            stops: ((e.value as Map)['stops'] as num).toDouble(),
            toneMap: (e.value as Map)['tone_map'] == true,
          ),
    };
  }

  factory SavedSession.fromJson(Map<String, dynamic> j) => SavedSession(
        openComps: j['open_comps'] is List
            ? [
                for (final c in j['open_comps'] as List)
                  if (c is String) c
              ]
            : const [],
        activeComp:
            j['active_comp'] is String ? j['active_comp'] as String : null,
        frame: j['frame'] is num ? (j['frame'] as num).toInt() : 0,
        selectedLayer: j['selected_layer'] is String
            ? j['selected_layer'] as String
            : null,
        dock: j['dock'] is Map
            ? (j['dock'] as Map).cast<String, dynamic>()
            : null,
        preset: j['preset'] is String ? j['preset'] as String : null,
        userWorkspace: j['user_workspace'] is String
            ? j['user_workspace'] as String
            : null,
        borrowed: j['borrowed'] == true,
        viewerLooks: _looksFromJson(j['viewer_looks']),
        previewResolutions: _resolutionsFromJson(j['preview_resolutions']),
        regionsOfInterest: _regionsFromJson(j['regions_of_interest']),
        viewerOverlays: _overlaysFromJson(j['viewer_overlays']),
        guides: _guidesFromJson(j['guides']),
        compViews: _compViewsFromJson(j['comp_views']),
        viewerViews:
            j['viewer_views'] is List ? j['viewer_views'] as List : const [],
        viewerLayout: j['viewer_layout'] is Map
            ? (j['viewer_layout'] as Map).cast<String, dynamic>()
            : null,
        folds: j['folds'] is Map
            ? (j['folds'] as Map).cast<String, dynamic>()
            : null,
        cutTrackHeights: _heightsFromJson(j['cut_track_heights']),
        setupDocks: setupDocksFromJson(j['setup_docks']),
        compWorkspaces: {
          if (j['comp_workspaces'] case final Map kept)
            for (final e in kept.entries)
              if ((e.key, e.value) case (final String id, final String tab))
                id: tab,
        },
        stars: _idsFromJson(j['stars']),
        posters: {
          if (j['posters'] case final Map<dynamic, dynamic> posters)
            for (final e in posters.entries)
              if (e.key is String && e.value is int)
                e.key as String: e.value as int,
        },
        recentItems: _idsFromJson(j['recent_items']),
        projectFolder:
            j['project_folder'] is String ? j['project_folder'] : '',
        projectPins: _idsFromJson(j['project_tabs']),
      );

  static List<String> _idsFromJson(Object? raw) =>
      raw is List ? raw.whereType<String>().toList() : const [];

  static Map<String, Map<String, double>> _heightsFromJson(Object? raw) {
    if (raw is! Map) return const {};
    return {
      for (final comp in raw.entries)
        if (comp.key is String && comp.value is Map)
          comp.key as String: {
            for (final row in (comp.value as Map).entries)
              if (row.key is String && row.value is num)
                row.key as String: (row.value as num).toDouble(),
          },
    };
  }

  /// The arrangement compared by value. Encoding is the cheap deep compare
  /// here: both sides are built key-by-key in the same order by [toJson], so
  /// equal trees encode identically.
  String get _dockKey => dock == null ? '' : jsonEncode(dock);
  String get _foldsKey => folds == null ? '' : jsonEncode(folds);
  String get _heightsKey =>
      cutTrackHeights.isEmpty ? '' : jsonEncode(cutTrackHeights);
  String get _viewsKey => jsonEncode([viewerViews, viewerLayout]);
  String get _setupsKey => setupDocks.isEmpty ? '' : jsonEncode(setupDocks);

  @override
  bool operator ==(Object other) =>
      other is SavedSession &&
      other.activeComp == activeComp &&
      other.frame == frame &&
      other.selectedLayer == selectedLayer &&
      other._dockKey == _dockKey &&
      other.preset == preset &&
      other.userWorkspace == userWorkspace &&
      other.borrowed == borrowed &&
      other._foldsKey == _foldsKey &&
      other._heightsKey == _heightsKey &&
      other._setupsKey == _setupsKey &&
      other._viewsKey == _viewsKey &&
      mapEquals(other.viewerLooks, viewerLooks) &&
      mapEquals(other.previewResolutions, previewResolutions) &&
      mapEquals(other.viewerOverlays, viewerOverlays) &&
      other._guideKey == _guideKey &&
      other._regionKey == _regionKey &&
      mapEquals(other.compViews, compViews) &&
      mapEquals(other.compWorkspaces, compWorkspaces) &&
      mapEquals(other.posters, posters) &&
      listEquals(other.stars, stars) &&
      listEquals(other.recentItems, recentItems) &&
      other.projectFolder == projectFolder &&
      listEquals(other.projectPins, projectPins) &&
      listEquals(other.openComps, openComps);

  @override
  int get hashCode => Object.hash(
        activeComp,
        frame,
        selectedLayer,
        Object.hash(_dockKey, preset, userWorkspace, borrowed, _viewsKey),
        _foldsKey,
        _setupsKey,
        Object.hashAll(openComps),
        Object.hashAll([
          for (final e in viewerLooks.entries) Object.hash(e.key, e.value),
        ]),
        Object.hashAll([
          for (final e in previewResolutions.entries)
            Object.hash(e.key, e.value),
        ]),
        _regionKey,
        Object.hashAll([
          for (final e in compViews.entries) Object.hash(e.key, e.value),
        ]),
        Object.hashAll([
          for (final e in viewerOverlays.entries) Object.hash(e.key, e.value),
        ]),
        _guideKey,
        Object.hashAll([
          ...stars,
          ...recentItems,
          projectFolder,
          ...projectPins,
          for (final e in posters.entries) Object.hash(e.key, e.value),
        ]),
      );

  /// The guides compared (and hashed) as text, for [_regionKey]'s reason: a map
  /// of *lists* compares by identity, so two equal sets of guides would read as
  /// different and the session would rewrite itself on every frame.
  String get _guideKey => guides.isEmpty
      ? ''
      : jsonEncode({
          for (final e in guides.entries)
            e.key: [
              for (final g in e.value) [g.at, g.vertical],
            ],
        });

  /// The regions compared (and hashed) as text: a map of *lists* compares by
  /// identity under `mapEquals`, so two equal regions would read as different
  /// and the session would rewrite itself on every frame.
  String get _regionKey => regionsOfInterest.isEmpty
      ? ''
      : jsonEncode({
          for (final e in regionsOfInterest.entries) e.key: e.value,
        });
}

/// The per-comp views out of a session's JSON, keeping only entries that carry
/// a frame — a session from another build, or a hand-edited one, leaves the
/// comp at its default rather than stopping the project from opening. The zoom
/// is held at or above 1 (fit-to-panel is as far out as the Timeline goes) and
/// the scroll inside 0..1, so a nonsense number cannot strand the lanes
/// somewhere the user cannot scroll back from.
Map<String, CompView> _compViewsFromJson(Object? raw) {
  if (raw is! Map) return const {};
  final out = <String, CompView>{};
  for (final e in raw.entries) {
    final k = e.key;
    final v = e.value;
    if (k is! String || v is! Map || v['frame'] is! num) continue;
    final zoom = v['zoom'] is num ? (v['zoom'] as num).toDouble() : 1.0;
    final scroll = v['scroll'] is num ? (v['scroll'] as num).toDouble() : 0.0;
    final scrollY =
        v['scroll_y'] is num ? (v['scroll_y'] as num).toDouble() : 0.0;
    if (!zoom.isFinite || !scroll.isFinite || !scrollY.isFinite) continue;
    out[k] = (
      frame: max(0, (v['frame'] as num).toInt()),
      extent: v['extent'] is num ? (v['extent'] as num).toInt().clamp(0, 0x7fffffff) : 0,
      zoom: zoom < 1.0 ? 1.0 : zoom,
      scroll: scroll.clamp(0.0, 1.0),
      scrollY: max(0.0, scrollY),
    );
  }
  return out;
}

/// The per-comp overlays out of a session's JSON. A missing or malformed switch
/// reads as off, which is what a session written by a build that had fewer of
/// them gets: the marks it did ask for, and nothing invented.
Map<String, ViewerOverlays> _overlaysFromJson(Object? raw) {
  if (raw is! Map) return const {};
  final out = <String, ViewerOverlays>{};
  for (final e in raw.entries) {
    final k = e.key;
    final v = e.value;
    if (k is! String || v is! Map) continue;
    final overlays = (
      grid: v['grid'] == true,
      safeAreas: v['safe_areas'] == true,
      rulers: v['rulers'] == true,
      guides: v['guides'] != false,
      reach: v['reach'] == true,
    );
    if (overlays != noViewerOverlays) out[k] = overlays;
  }
  return out;
}

/// The per-comp guides out of a session's JSON, keeping only entries that are a
/// finite position — a hand-edited or truncated session leaves the comp with
/// the guides that did read, and an app that opens.
Map<String, List<ViewerGuide>> _guidesFromJson(Object? raw) {
  if (raw is! Map) return const {};
  final out = <String, List<ViewerGuide>>{};
  for (final e in raw.entries) {
    final k = e.key;
    final v = e.value;
    if (k is! String || v is! List) continue;
    final lines = <ViewerGuide>[
      for (final g in v)
        if (g is Map && g['at'] is num && (g['at'] as num).toDouble().isFinite)
          (at: (g['at'] as num).toDouble(), vertical: g['vertical'] == true),
    ];
    if (lines.isNotEmpty) out[k] = lines;
  }
  return out;
}

/// The per-comp regions out of a session's JSON, keeping only entries that are
/// four finite numbers. Anything else is no region, which is also what a
/// hand-edited or truncated session file gets: the whole frame, and an app that
/// opens.
Map<String, List<double>> _regionsFromJson(Object? raw) {
  if (raw is! Map) return const {};
  final out = <String, List<double>>{};
  for (final e in raw.entries) {
    final k = e.key;
    final v = e.value;
    if (k is! String || v is! List || v.length != 4) continue;
    final nums = [
      for (final n in v)
        if (n is num) n.toDouble()
    ];
    if (nums.length == 4 && nums.every((n) => n.isFinite)) out[k] = nums;
  }
  return out;
}

/// The extension one of the user's own workspaces is written under (docs/07
/// §1.4). Lumit's own rather than a plain `.json`, so the picker can offer just
/// workspaces — the same reasoning as the shared theme's.
const String workspaceFileExtension = 'lumworkspace';

/// What the file says it is. Checked on read, so a stray `.json` renamed to
/// `.lumworkspace` is refused rather than half-loaded.
const String workspaceFileFormat = 'lumit-workspace';

/// One of the user's own saved arrangements (docs/07 §1.4): a name and the
/// panel tree under it.
///
/// **Stored per user, never in the project** — one human-readable file each in
/// `workspaces/` beside the settings, so a workspace can be sent to somebody.
/// The stored file and the exported file are the same document, which is what
/// makes *Export* a copy rather than a second format to keep in step.
///
/// The tree is held as raw JSON for the same reason [SavedSession.dock] is: a
/// dock tree is mutated in place as panels are dragged, so a parsed one would
/// quietly change under the name that saved it.
class UserWorkspace {
  final String name;
  final Map<String, dynamic> dock;

  const UserWorkspace(this.name, this.dock);

  Map<String, dynamic> toJson() => {
        'format': workspaceFileFormat,
        'version': 1,
        'name': name,
        'dock': dock,
      };

  /// The document as text — indented, with a trailing newline, because this is
  /// a file people are meant to be able to read and diff.
  String encode() =>
      '${const JsonEncoder.withIndent('  ').convert(toJson())}\n';

  /// Read one back, or null when [raw] is not a workspace at all. Never
  /// throws: picking the wrong file is a normal thing to do, and the caller
  /// says so in a sentence rather than falling over.
  static UserWorkspace? fromJson(Object? raw) {
    if (raw is! Map) return null;
    final format = raw['format'];
    if (format is String && format != workspaceFileFormat) return null;
    final name = raw['name'];
    final dock = raw['dock'];
    if (name is! String || name.trim().isEmpty || dock is! Map) return null;
    final tree = dock.cast<String, dynamic>();
    // An arrangement that does not parse is not an arrangement. Checked here
    // rather than on use, so a broken file is refused at the door instead of
    // becoming a workspace that does nothing when it is picked.
    try {
      if (DockNode.fromJson(tree) is! DockSplit) return null;
    } catch (_) {
      // `DockNode.fromJson` throws on a node it does not recognise, which a
      // hand-edited or truncated file is full of. Refused, not raised.
      return null;
    }
    return UserWorkspace(name.trim(), _upgradedDock(tree));
  }
}

/// Write [text] to [file] whole or not at all: into a file beside it, which
/// then takes its place. Writing straight into it empties it first, so a full
/// disk or a crash part of the way through left no settings at all.
void writeWhole(File file, String text, {int tries = _freeTries}) {
  _dropAside(file);
  final next = _beside(file, 'next');
  next.writeAsStringSync(text, flush: true);
  try {
    whenFree(() => next.renameSync(file.path), tries: tries);
  } on FileSystemException {
    try {
      // Windows only refuses while something else has the file open.
      if (Platform.isWindows) rethrow;
      file.writeAsStringSync(text, flush: true);
    } finally {
      next.deleteSync();
    }
  }
}

const int _freeTries = 40;
const Duration _freeWait = Duration(milliseconds: 5);
const Duration _lockLasts = Duration(seconds: 10);

bool _mayPass(Object error) =>
    Platform.isWindows &&
    (error is FileSystemException || error is FormatException);

bool _damaged(Object error) =>
    error is! FileSystemException || error.osError == null;

T whenFree<T>(T Function() use, {int tries = _freeTries}) {
  for (; tries > 0; tries--) {
    try {
      return use();
    } catch (error) {
      if (!_mayPass(error)) rethrow;
      sleep(_freeWait);
    }
  }
  return use();
}

@visibleForTesting
int besideOwner = kIsWeb ? 0 : pid;

File _beside(File file, String end) => File('${file.path}.$besideOwner.$end');

final _besideName = RegExp(r'\.json\.\d+\.(aside|next)$');

void _sweepBeside(Directory folder) {
  final old = DateTime.now().subtract(const Duration(days: 1));
  try {
    for (final file in folder.listSync().whereType<File>()) {
      if (!_besideName.hasMatch(file.path)) continue;
      if (file.lastModifiedSync().isBefore(old)) file.deleteSync();
    }
  } on FileSystemException {
    return;
  }
}

final Map<String, _Aside> _aside = {};
final Map<String, int> _newer = {};

void _dropAside(File file) {
  _newer.update(file.path, (n) => n + 1, ifAbsent: () => 1);
  final own = _aside[file.path];
  if (own == null) return;
  try {
    whenFree(() => _deleteAny(own.part), tries: own.landing ? _freeTries : 0);
  } on FileSystemException {
    return;
  }
}

void deleteWhole(File file) {
  _dropAside(file);
  whenFree(() => _deleteAny(file));
}

void _deleteAny(File file) {
  if (file.existsSync()) file.deleteSync();
}

class _Aside {
  final File part;
  final Completer<void> over = Completer();
  bool landing = false;

  _Aside(this.part);
}

/// [writeWhole] without the wait. False if [file] is newer.
Future<bool> writeAside(File file, String text) async {
  final path = file.path;
  final newer = _newer[path];
  bool late() => _newer[path] != newer;
  for (var before = _aside[path]; before != null; before = _aside[path]) {
    await before.over.future;
  }
  if (late()) return false;
  final own = _aside[path] = _Aside(_beside(file, 'aside'));
  try {
    await own.part.writeAsString(text, flush: true);
    for (var tries = _freeTries; !late(); tries--) {
      own.landing = true;
      try {
        await own.part.rename(path);
        break;
      } on FileSystemException catch (error) {
        if (tries <= 0 || !_mayPass(error)) rethrow;
        own.landing = false;
        await Future<void>.delayed(_freeWait);
      }
    }
  } on FileSystemException {
    if (!late()) rethrow;
  } finally {
    await own.part.delete().then((_) {}, onError: (_) {});
    _aside.remove(path);
    own.over.complete();
  }
  return !late();
}

void setAside(File file, String Function() said) {
  if (!file.existsSync()) return;
  try {
    file.copySync('${file.path}.bad');
  } on FileSystemException catch (error) {
    recordFault('no copy kept: $error', null);
  }
  sayUnread(file, said);
}

void sayUnread(File file, String Function() said) {
  recordFault('could not be read: ${file.path}', null);
  final tell = _onUnread;
  tell == null ? _unread.add(said) : tell(said());
}

final List<String Function()> _unread = [];
void Function(String said)? _onUnread;

set onUnread(void Function(String said) tell) {
  _onUnread = tell;
  for (final said in _unread) {
    tell(said());
  }
  _unread.clear();
}

/// How many sets of displays an arrangement is remembered for. A machine meets
/// a handful (the laptop alone, at the desk, at the office), so the oldest of
/// more than this many is forgotten.
const int maxRememberedSetups = 8;

/// Arrangements by display setup out of a settings file or a project's own
/// record: only
/// entries that are a map under a string, the most recent last.
Map<String, Map<String, dynamic>> setupDocksFromJson(Object? raw) {
  if (raw is! Map) return const {};
  return {
    for (final e in raw.entries)
      if (e.key is String && e.value is Map)
        e.key as String: _upgradedDock((e.value as Map).cast<String, dynamic>()),
  };
}

Map<String, dynamic> _upgradedDock(Map<String, dynamic> dock) {
  try {
    final read = DockNode.fromJson(dock)?.toJson();
    return read == null ? dock : ({...dock}..remove('windows')..addAll(read));
  } catch (_) {
    return dock;
  }
}

const setupWorkspace = 'workspace';
const setupPreset = 'preset';

final RegExp autosavePath =
    RegExp(r'^(.*)[/\\]autosaves[/\\]([^/\\]+)\.autosave-\d+\.lum$');

Map<String, dynamic> bareSetupDock(Map<String, dynamic>? dock) =>
    {...?dock}..remove(setupWorkspace)..remove(setupPreset);

/// [docks] with [setup]'s arrangement now [dock], moved to the end as the most
/// recent, and the oldest dropped past [maxRememberedSetups].
Map<String, Map<String, dynamic>> rememberSetupDock(
    Map<String, Map<String, dynamic>> docks,
    String setup,
    Map<String, dynamic> dock) {
  final out = {
    for (final e in docks.entries)
      if (e.key != setup) e.key: e.value,
    setup: dock,
  };
  while (out.length > maxRememberedSetups) {
    out.remove(out.keys.first);
  }
  return out;
}

/// Where a floating window was left: how far it was dragged from the centre of
/// the app window, and how big it was made when it is one of the resizable
/// ones. Stored as an offset from centre rather than as a corner position so a
/// window opened on a smaller monitor than it was left on still lands somewhere
/// sensible.
class WindowPlacement {
  final Offset offset;
  final Size? size;

  const WindowPlacement(this.offset, this.size);

  Map<String, dynamic> toJson() => {
        'dx': offset.dx,
        'dy': offset.dy,
        if (size != null) 'w': size!.width,
        if (size != null) 'h': size!.height,
      };

  static WindowPlacement? fromJson(Map<String, dynamic> j) {
    final dx = j['dx'], dy = j['dy'];
    if (dx is! num || dy is! num) return null;
    final w = j['w'], h = j['h'];
    return WindowPlacement(
      Offset(dx.toDouble(), dy.toDouble()),
      w is num && h is num ? Size(w.toDouble(), h.toDouble()) : null,
    );
  }

  @override
  bool operator ==(Object other) =>
      other is WindowPlacement && other.offset == offset && other.size == size;

  @override
  int get hashCode => Object.hash(offset, size);
}

bool showColourMixingRows = false;

class WorkspaceTab {
  final WorkspacePreset? preset;
  final String? user;

  WorkspaceTab.preset(WorkspacePreset page) : preset = page, user = null;
  WorkspaceTab.user(String name) : user = name, preset = null;

  String get id => preset?.name ?? 'user-$user';
  String get title => preset?.title ?? user!;
}

class Workspace extends ChangeNotifier {
  DockSplit dock = defaultLayout();

  /// The arrangement last used with each set of displays, by
  /// [displaySetupOf], most recent last: a laptop alone and a laptop with a
  /// second screen each bring back their own. [dock] is the one in use, and
  /// [dockSetup] the set of displays it was last used with.
  Map<String, Map<String, dynamic>> setupDocks = {};
  String? dockSetup;

  /// The display the video monitor was on with each set of displays, as
  /// `[x, y, width, height]`, by [displaySetupOf], with a fifth number once it
  /// is switched off there.
  Map<String, List<double>> videoMonitors = {};
  LumitColorScheme colorScheme = LumitColorScheme.dark;
  ThemeShape themeShape = ThemeShape.studio;

  /// The person's own style in use, by name, or null for the built-in
  /// [themeShape]. With one in use, [themeShape] is the style it starts from.
  String? customStyle;

  /// The styles in the styles folder, read at launch and whenever the folder
  /// changes, so a saved edit shows straight away.
  List<StyleSheet> styles = const [];
  StreamSubscription<FileSystemEvent>? _stylesWatch;
  String? _stylesWatched;
  Timer? _stylesSoon;
  bool _stylesRead = false;

  /// The folder the profile in use keeps its library in, or null for the one
  /// beside the settings (profiles.dart).
  static String? libraryHome;

  static String stylesFolder() => _libraryFolder('styles');

  static String mediaLibraryFolder() => _libraryFolder('media-library');

  static String themesFolder() => _libraryFolder('themes');

  static String shortcutsFolder() => _libraryFolder('shortcuts');

  static String _libraryFolder(String kind) =>
      '${libraryHome ?? storeFile().parent.path}${Platform.pathSeparator}$kind';

  /// The current profile's library home as profiles.dart last wrote it, so
  /// the folders are right before anything reads one.
  static String? _homeOnFile() {
    try {
      final j = jsonDecode(File('${storeFile().parent.path}'
              '${Platform.pathSeparator}profiles.json')
          .readAsStringSync());
      if (j case {'current': final String id, 'profiles': final List<dynamic> all}) {
        for (final p in all) {
          if (p case {'id': final String at, 'library_home': final String home}
              when at == id) {
            return home;
          }
        }
      }
    } catch (_) {
      // No profiles yet: the folders beside the settings.
    }
    return null;
  }

  StyleSheet? get activeStyle {
    for (final s in styles) {
      if (s.name == customStyle) return s;
    }
    return null;
  }

  void reloadStyles() {
    _readStyles();
    recompose();
  }

  /// Read the icons and styles folders again, and redraw only if something
  /// in them changed. Called when the window comes back, so a file edited
  /// elsewhere shows without a button.
  void refreshFromDisk() {
    final icons = IconStyle.reload();
    String stamp() => [for (final s in styles) s.name + s.source].join();
    final before = stamp();
    _readStyles();
    if (icons || stamp() != before) recompose();
  }

  /// Read the styles folder, making it if it isn't there so it is easy to
  /// find, and start watching it.
  void _readStyles() {
    _stylesRead = true;
    final folder = stylesFolder();
    try {
      Directory(folder).createSync(recursive: true);
    } on FileSystemException {
      // A read-only settings folder still opens Lumit, with no styles.
    }
    styles = StyleSheet.readFolder(folder);
    // One read for a burst of events, as a save is often several. A watch
    // that fails or ends, as when the folder goes, is dropped, and the next
    // resume arms a new one. So is one on another profile's folder.
    void drop() {
      _stylesWatch?.cancel();
      _stylesWatch = null;
    }

    if (_stylesWatched != folder) drop();
    if (_stylesWatch == null && Directory(folder).existsSync()) {
      _stylesWatched = folder;
      _stylesWatch = Directory(folder).watch(recursive: true).listen(
        (event) {
          final madeJustBefore = event.path.endsWith(folder);
          if (madeJustBefore) return;
          _stylesSoon?.cancel();
          _stylesSoon =
              Timer(const Duration(milliseconds: 100), refreshFromDisk);
        },
        onError: (Object _) => drop(),
        onDone: drop,
      );
    }
    final style = activeStyle;
    if (style != null) {
      themeShape = style.base;
      // Its own fonts, if it has any. Those loaded before are in use at once.
      // A font that can't be read redraws only for its line in Settings,
      // and only once, though the folder is read every time the window
      // comes back.
      unawaited(style.loadFonts().then((loaded) {
        if (!identical(activeStyle, style)) return;
        final said = style.problems.join('\n');
        if (loaded) {
          beforeLookChange?.call();
          recompose();
        } else if (said != _saidProblems) {
          recompose();
        }
        _saidProblems = said;
      }));
    }
    // Under the person's own icons: the style's.
    IconStyle.under = [if (style?.iconFolder case final icons?) icons];
    IconStyle.reload();
  }

  String _saidProblems = '';

  /// Called just before the look changes as a whole: a style or shape
  /// picked, a style's fonts arriving, the window turning see-through. The
  /// shell draws back the look as it was (shell/look_fade.dart).
  VoidCallback? beforeLookChange;

  void setCustomStyle(String name) {
    beforeLookChange?.call();
    customStyle = name;
    reloadStyles();
    save();
  }
  Color? accentOverride;
  AnimationLevel animationLevel = AnimationLevel.all;

  List<CustomTheme> customThemes = [];

  final Map<String, File> _themeFiles = {};

  /// Read the themes folder again, after something else changed it. A theme
  /// in use that has gone falls back as a deleted one does.
  void reloadThemes() {
    _readThemes();
    if (customThemeName != null && activeCustomTheme == null) {
      customThemeName = null;
      save();
    }
    recompose();
  }

  /// Every theme file in the folder. The name inside wins over the file's,
  /// and a second file with a name already read goes by its file's.
  void _readThemes() {
    customThemes = [];
    _themeFiles.clear();
    if (_keepingThemes) {
      for (final entry in _themesKept!) {
        if (entry is! Map) continue;
        final theme = CustomTheme.fromJson(entry.cast<String, dynamic>());
        if (theme != null) customThemes.add(theme);
      }
      return;
    }
    final List<File> files;
    try {
      files = Directory(themesFolder())
          .listSync()
          .whereType<File>()
          .where((f) => f.path.endsWith('.$themeFileExtension'))
          .toList()
        ..sort((a, b) => a.path.compareTo(b.path));
    } on FileSystemException {
      return;
    }
    final read = <(String, File, CustomTheme)>[];
    for (final file in files) {
      try {
        final name = file.path.split(RegExp(r'[\\/]')).last;
        final stem = name.substring(0, name.lastIndexOf('.'));
        final theme = readThemeFile(file.readAsStringSync(), name: stem).theme;
        if (theme != null) read.add((stem, file, theme));
      } catch (_) {
        // A file that will not read is not a theme.
      }
    }
    bool isOwn(String stem, CustomTheme t) =>
        stem == t.name || '$stem.$themeFileExtension' == themeFileName(t.name);
    final own = {for (final (stem, _, t) in read) if (isOwn(stem, t)) t.name};
    for (final (stem, file, theme) in read) {
      final taken = _themeFiles.containsKey(theme.name) ||
          (!isOwn(stem, theme) && own.contains(theme.name));
      final named = taken ? theme.renamed(availableThemeName(stem)) : theme;
      customThemes.add(named);
      _themeFiles[named.name] = file;
    }
  }

  String? themeNameAt(String path) => _themeFiles.entries
      .where((e) => e.value.absolute.path == File(path).absolute.path)
      .firstOrNull
      ?.key;

  void _writeTheme(CustomTheme theme) {
    if (_keepingThemes) {
      _keepThemes();
      return;
    }
    try {
      final file = _themeFiles[theme.name];
      if (file == null) {
        _themeFiles[theme.name] = writeThemeFileInto(themesFolder(), theme);
      } else {
        writeWhole(file, encodeThemeFile(theme));
      }
    } on FileSystemException {
      // Kept until Lumit closes, as a save that fails is.
    }
  }

  void _keepThemes() {
    _themesKept = [for (final t in customThemes) t.toJson()];
  }

  void _dropThemeFile(String name) {
    if (_keepingThemes) {
      _keepThemes();
      return;
    }
    try {
      _themeFiles.remove(name)?.deleteSync();
    } on FileSystemException {
      // Already gone.
    }
  }

  /// The custom theme in use, by name, or null for the built-in
  /// [colorScheme]. Two fields rather than one because a built-in scheme is
  /// still what a custom theme is *built over*, and because a name that no
  /// longer matches a saved theme has to fall back to something — which it
  /// does, silently, to the built-in that is always there.
  String? customThemeName;

  CustomTheme? get activeCustomTheme => _customThemeNamed(customThemeName);

  CustomTheme? _customThemeNamed(String? name) {
    if (name == null) return null;
    for (final theme in customThemes) {
      if (theme.name == name) return theme;
    }
    return null;
  }

  /// Whether the Scopes panel draws in the theme's colours rather than the
  /// standard broadcast set. Off by default: a scope is read on a near-black
  /// graticule whatever the chrome, which is the same grading-accuracy
  /// reasoning that keeps the Viewer surround neutral
  /// (docs/15-DESIGN §8, §2.1). On, because it does look good.
  bool themedScopes = false;

  /// How each Scopes panel is set up, by the panel's instance number: its
  /// layout, each slot's instrument and options, and the trace brightness.
  /// Opaque to this file, so the panel decides what it keeps. A panel never
  /// opened has no entry.
  final Map<int, Map<String, dynamic>> scopeSetups = {};

  /// Keep a Scopes panel's setup. Saved without notifying: only that panel
  /// reads it, and it already holds the same values.
  void setScopeSetup(int instance, Map<String, dynamic> setup) {
    scopeSetups[instance] = setup;
    save();
  }

  /// Whether the start-up splash takes its colours from the theme rather than
  /// Lumit's own green and blue. On by default.
  bool themedSplash = true;

  /// The effects and presets the owner has starred in Effects & presets
  /// (owner, desk test), by the panel's own key — an effect's match name, or
  /// `preset:` and the preset's name.
  ///
  /// Here rather than in the panel because a favourite is a preference, not a
  /// view state: it has to survive the panel being closed, the workspace being
  /// switched and the application being restarted, which is exactly what this
  /// file is for. Opaque keys, so the panel decides what may be starred
  /// without this file learning about effect schemas.
  final Map<String, dynamic> assetBrowser = {};
  final Map<String, dynamic> presetBrowser = {};
  late final presetPreviewText =
      ValueNotifier<String>(presetBrowser['sampleText'] as String? ?? '');

  void setPresetPreviewText(String text) {
    if (text == presetPreviewText.value) return;
    if (text.isEmpty) {
      presetBrowser.remove('sampleText');
    } else {
      presetBrowser['sampleText'] = text;
    }
    presetPreviewText.value = text;
    _saveSoon();
  }

  final Set<String> favouriteEffects = <String>{};

  bool isFavouriteEffect(String key) => favouriteEffects.contains(key);

  void toggleFavouriteEffect(String key) {
    if (!favouriteEffects.remove(key)) favouriteEffects.add(key);
    settingsChanged();
  }

  /// The expressions saved from the Expressions panel, script by name. They
  /// live in the settings file, and travel as the file [encodeExpressions]
  /// writes.
  final Map<String, String> savedExpressions = <String, String>{};

  /// The language each saved expression is written in. A name with no entry
  /// is Rhai, which is every expression saved before there was a choice.
  final Map<String, BridgeExpressionLanguage> savedExpressionLanguages =
      <String, BridgeExpressionLanguage>{};

  BridgeExpressionLanguage savedExpressionLanguage(String name) =>
      savedExpressionLanguages[name] ?? BridgeExpressionLanguage.rhai;

  /// The language a new expression starts in, wherever one is made: a row's
  /// Set expression, Animation ▸ Add expression, the Expressions panel's New,
  /// a link. JavaScript until Settings says otherwise, as the starters and a
  /// link to an effect's row can only be written in it.
  BridgeExpressionLanguage defaultExpressionLanguage =
      BridgeExpressionLanguage.javaScript;

  void setDefaultExpressionLanguage(BridgeExpressionLanguage language) {
    defaultExpressionLanguage = language;
    settingsChanged();
  }

  /// The saved languages as the settings file and the exchange file keep
  /// them: only the names that are not Rhai.
  Map<String, String> _encodedExpressionLanguages() => {
        for (final MapEntry(:key, :value) in savedExpressionLanguages.entries)
          if (savedExpressions.containsKey(key) &&
              value != BridgeExpressionLanguage.rhai)
            key: expressionLanguageId(value),
      };

  String encodeExpressions() => jsonEncode({
        'lumit_expressions': savedExpressions,
        'languages': _encodedExpressionLanguages(),
      });

  /// Take in a file [encodeExpressions] wrote and say how many it held, or
  /// null when [text] isn't one. A name already taken by a different script
  /// keeps both, the new one under a numbered name.
  int? importExpressions(String text) {
    final Object? read;
    try {
      read = jsonDecode(text);
    } catch (_) {
      return null;
    }
    if (read case {'lumit_expressions': final Map<dynamic, dynamic> saved}) {
      final languages = (read as Map<dynamic, dynamic>)['languages'];
      var count = 0;
      for (final MapEntry(:key, :value) in saved.entries) {
        if (key is! String || value is! String) continue;
        final language = expressionLanguageOfId(
            languages is Map<dynamic, dynamic> ? languages[key] : null);
        var name = key;
        for (var n = 2;
            savedExpressions.containsKey(name) &&
                (savedExpressions[name] != value ||
                    savedExpressionLanguage(name) != language);
            n++) {
          name = '$key $n';
        }
        _storeExpression(name, value, language);
        count++;
      }
      settingsChanged();
      return count;
    }
    return null;
  }

  void _storeExpression(
      String name, String text, BridgeExpressionLanguage language) {
    savedExpressions[name] = text;
    if (language == BridgeExpressionLanguage.rhai) {
      savedExpressionLanguages.remove(name);
    } else {
      savedExpressionLanguages[name] = language;
    }
  }

  void saveExpression(String name, String text,
      [BridgeExpressionLanguage language = BridgeExpressionLanguage.rhai]) {
    _storeExpression(name, text, language);
    settingsChanged();
  }

  void deleteExpression(String name) {
    savedExpressionLanguages.remove(name);
    if (savedExpressions.remove(name) != null) settingsChanged();
  }

  /// The last eight colours applied through the colour picker, newest first,
  /// each as red, green and blue. Kept here so they outlast a restart.
  final List<List<double>> recentColours = [];

  /// Put a colour at the front of [recentColours]. Saved at once and nobody
  /// is told: the picker reads the list when it opens.
  void rememberColour(double r, double g, double b) {
    recentColours
      ..removeWhere((c) => c[0] == r && c[1] == g && c[2] == b)
      ..insert(0, [r, g, b]);
    if (recentColours.length > 8) recentColours.length = 8;
    save();
  }

  /// Whether an effect's own graph — Levels' histogram, a Curves channel —
  /// draws entirely in the theme's colours (owner, desk test). Off by default,
  /// and for the same reason the scopes toggle is: a red curve should be red.
  /// With it off the *channel* views take the standard R, G and B, and only
  /// Master takes the theme colour; with it on the whole graph is themed.
  bool themedEffectGraphs = false;

  bool get showColourMixing => showColourMixingRows;

  /// The side of a Curves plot, in logical pixels — the graph-size option After
  /// Effects offers as small, medium and large.
  double curvePlotSize = 150;

  /// The ticks Save preset last left: which parts of a layer go in the file.
  bool presetSaveEffects = true;
  bool presetSaveKeys = true;
  bool presetSaveAnimators = true;

  /// Where Normalise puts a sound's loudest sample, in dB.
  double normaliseTargetDb = -1;

  /// The Effect controls panel's keyframe strip: whether it is shown, and
  /// how wide its column is.
  bool fxKeyStrip = true;
  double fxKeyStripWidth = 220;

  /// Whether the Viewer's surround takes the theme's own surface rather than
  /// the neutral grey. Off by default, and for the same reason the scopes
  /// toggle is: a grade cannot be judged against a tinted surround
  /// (docs/15-DESIGN §2.1/§11). Offered anyway, because a neutral rectangle in
  /// the middle of a themed shell is a thing people want to turn off.
  bool themedViewerSurround = false;

  /// Whether the Viewer smooths the picture when it is zoomed past 1:1. Off,
  /// so a magnified pixel is a square and what is on screen is what is in the
  /// frame — the reason to zoom in is usually to look at the pixels. On,
  /// Flutter's bilinear filtering blends them, which is gentler on the eye
  /// when the zoom is being used to frame rather than to inspect.
  bool smoothZoomedViewer = false;

  bool precomposeMoveAttributes = true;
  bool precomposeAdjustDuration = true;
  bool precomposeOpenNewComp = false;

  Map<String, dynamic>? lastCompSettings;

  /// The Start in Cut tick of the New composition window, as it was last left.
  bool startInCut = false;

  Map<String, dynamic> captionSettings = {};

  List<Map<String, dynamic>> pendingCaptionStyles = [];

  int staggerStep = 1;
  LayerStaggerOrder staggerOrder = LayerStaggerOrder.topDown;

  /// How far each layer overlaps the one before it. Above nought the panel
  /// lays them end to end rather than a step apart.
  int staggerOverlap = 0;
  bool staggerCrossfade = false;

  /// The Timeline outline's columns: the group order, each group's width and
  /// the groups switched off, as the Timeline wrote them. Null until a column
  /// is first moved, and the Timeline opens on its defaults.
  Map<String, dynamic>? timelineColumns;

  PerformanceSettings performance = PerformanceSettings();
  InterfaceSettings interface = InterfaceSettings();

  /// Whether Lumit looks for a newer version on launch.
  bool autoUpdate = true;

  bool shareUsage = true;

  bool usageNoticeSeen = true;

  DateTime? proReminderDue;

  String usageId = '';

  /// Whether updates follow nightly builds rather than stable releases. Null
  /// until the user chooses, which the updater reads as "whatever is running"
  /// (`UpdateService.followsNightly`).
  bool? nightlyUpdates;

  /// Whether a nightly build wears its own icon. Off shows the regular one
  /// (`app_icon.dart`). Means nothing to a stable build, which has only one.
  bool nightlyIcon = true;

  /// What Discord shows while Lumit is open. Names are a choice and not the
  /// default, since a project's name can be somebody else's secret.
  DiscordStatus discordStatus = DiscordStatus.app;

  bool liveEndpoint = false;

  bool tangentPanels = false;

  List<String> midiInputs = [];

  List<Map<String, dynamic>> midiMappings = [];

  /// Whether the welcome screen opens on launch. Off, Lumit opens straight into
  /// the shell, whose Viewer offers the same three ways to start.
  bool showWelcomeOnLaunch = true;

  String projectTemplate = '';

  /// The graphics template Insert title places in the Cut timeline, as its
  /// file in the library, or empty for a plain Text layer.
  String titleTemplate = '';

  String scriptsFolder = '';

  String blenderPath = '';

  final Map<ScriptEvent, String> eventScripts = {};

  /// When the last update check finished, in milliseconds since the epoch.
  /// Zero means never. Kept so six launches in a morning ask GitHub once.
  int lastUpdateCheckMs = 0;

  /// Whether the first-run screen has had its answer (docs/07 §13.1).
  ///
  /// **True unless [load] finds no settings file.** Only loading can tell a
  /// genuine first run from a `Workspace` built for some other reason — every
  /// widget test constructs one, and a default of false would put the screen
  /// over the whole suite. A file that predates this field also answers true:
  /// an existing settings file means an existing user, and asking them where
  /// they came from after months of work would be absurd.
  bool firstRunDone = true;

  void setEditingStyle({required bool speedGraph}) {
    interface.retimeOpensToSpeed = speedGraph;
    firstRunDone = true;
    settingsChanged();
  }

  void skipFirstRun() {
    firstRunDone = true;
    settingsChanged();
  }

  /// Whether the guided tour has been finished or skipped (shell/tour.dart),
  /// after which it only opens from the Help menu.
  ///
  /// True unless [load] finds no settings file, for the reason [firstRunDone]
  /// is: a new machine is shown round once, and somebody who has been working
  /// in Lumit for months is not.
  bool tourDone = true;

  void finishTour() {
    if (tourDone) return;
    tourDone = true;
    settingsChanged();
  }

  /// The keymap as the engine last serialised it, stored verbatim and never
  /// read here (docs/07 §15). A keymap is machine-local settings and this is
  /// the machine-local settings file; the *rules* stay in Rust, so what sits in
  /// this field is an opaque blob the frontend only ferries. Null until the
  /// user changes a binding, which is what makes the shipped defaults the
  /// default rather than a copy of them written out at first launch.
  String? keymapJson;
  bool earlierShortcuts = false;

  /// Where [keymapJson] was last taken from whole: a shipped preset's name,
  /// or a saved set's file name. Null once a binding has changed since.
  String? keymapSet;

  String? keyLayout;

  bool keysByPlace = false;

  void setKeymapJson(String json, {String? set}) {
    earlierShortcuts = false;
    keymapJson = json;
    keymapSet = set;
    save();
  }

  /// Remember the rendered-frame cache budget the user just set, so the next
  /// launch asks the engine for the same one. The engine holds the live budget
  /// but has no store behind it, so without this the number resets on restart
  /// while every other setting survives. Written straight away for the same
  /// reason the keymap is: it is a deliberate act, not a per-frame event.
  void setCacheBudgetBytes(int bytes) {
    performance.cacheBudgetBytes = bytes;
    save();
  }

  void setVramBudgetBytes(int bytes) {
    performance.vramBudgetBytes = bytes;
    save();
  }

  void setDiskBudgetBytes(int bytes) {
    performance.diskBudgetBytes = bytes;
    save();
  }

  /// What playback does at the end of the work area (docs/07 §9). Through
  /// [settingsChanged] rather than a bare save, because the deck draws the
  /// mode and must redraw it.
  void setLoopMode(LoopMode mode) {
    performance.loop = mode;
    settingsChanged();
  }

  /// The output the user chose to hear Lumit through, by the engine's own id,
  /// or null to follow whatever the machine plays through (docs/09 §3.1).
  ///
  /// A sound card is a property of the machine, not of the work, so it lives in
  /// the settings file rather than in a project — and it is stored by id rather
  /// than by position in the list, because a device unplugged and plugged back
  /// in does not come back in the same place. The frontend never interprets it:
  /// it hands the id to the engine on boot and on every change, and the engine
  /// decides what to do when the device is not there any more.
  String? audioDevice;

  /// Choose the output and write the file. A deliberate act, like the keymap,
  /// so it is saved straight away rather than batched.
  void setAudioDevice(String? id) {
    audioDevice = id;
    save();
  }

  /// How late this machine's sound is heard, in milliseconds, so playback
  /// can hold the picture back to meet it. Bluetooth headphones are the usual
  /// reason. Below zero the picture is the late one, as on a television.
  int audioOffsetMs = 0;

  void setAudioOffsetMs(int ms) {
    audioOffsetMs = ms;
    save();
  }

  /// How long a control let go in Touch takes to glide back to its keys, in
  /// milliseconds.
  int touchReturnMs = 250;

  void setTouchReturnMs(int ms) {
    touchReturnMs = ms;
    save();
  }

  static const shuttleSpeeds = [2, 3, 4, 5, 6, 7, 8, 16, 32];
  static const defaultShuttleSpeeds = {2, 4, 8, 16, 32};
  Set<int> _selectedShuttleSpeeds = defaultShuttleSpeeds;
  Set<int> get selectedShuttleSpeeds => _selectedShuttleSpeeds;
  int _shuttleStepPercent = 50;
  double get shuttleStep => _shuttleStepPercent / 100;
  BridgeShuttleAudio shuttleAudio = BridgeShuttleAudio.speech;

  void setShuttleSpeeds(Set<int> speeds) {
    _selectedShuttleSpeeds = Set.unmodifiable(shuttleSpeeds.where(speeds.contains));
    save();
  }

  void setShuttleStep(double value) {
    final percent = (value * 100).round().clamp(1, 3100);
    if (percent == _shuttleStepPercent) return;
    _shuttleStepPercent = percent;
    save();
  }

  void setShuttleAudio(BridgeShuttleAudio mode) {
    shuttleAudio = mode;
    save();
  }

  int nextShuttlePercent(int current, int direction, {required bool fine}) {
    if (direction == 0) return current;
    if (current == 0) return direction.sign * 100;
    final speed = current.abs();
    final faster = current.sign == direction.sign;
    if (!faster && speed == 100) return 0;
    if (fine) {
      final next = speed + (faster ? _shuttleStepPercent : -_shuttleStepPercent);
      return current.sign * next.clamp(100, shuttleSpeeds.last * 100);
    }
    for (final preset in faster ? shuttleSpeeds : shuttleSpeeds.reversed) {
      if (!_selectedShuttleSpeeds.contains(preset)) continue;
      final percent = preset * 100;
      if (faster ? percent > speed : percent < speed) {
        return current.sign * percent;
      }
    }
    return faster ? current : current.sign * 100;
  }

  bool scrubOnDrag = false;

  void setScrubOnDrag(bool on) {
    scrubOnDrag = on;
    save();
  }

  /// What the others in a shared project see this person called, or null
  /// until one has been typed. The person's, not the work's, so it lives here.
  String? shareName;

  void setShareName(String? name) {
    shareName = name;
    save();
  }

  /// Whether sharing a project asks the router to open its port, so people
  /// outside this network can join. On until the person says otherwise: it
  /// is what lets a link work for someone far away with nothing to set up.
  bool shareOutside = true;

  void setShareOutside(bool on) {
    shareOutside = on;
    save();
  }

  /// Whether a shared project keeps a room at Lumit's own relay, for an
  /// account with Lumit Pro that has typed no relay of its own. On until the
  /// person says otherwise, for the reason [shareOutside] is.
  bool shareCloud = true;

  void setShareCloud(bool on) {
    shareCloud = on;
    save();
  }

  /// Whether the account's phones may start, cancel and remove exports here.
  /// This machine's own answer, so in no profile group.
  bool phonesExport = true;

  void setPhonesExport(bool on) {
    phonesExport = on;
    save();
  }

  /// Whether the account's other computers may send exports here, and the
  /// folders looked in for footage one of them sends, so what is already
  /// here is not sent again. This machine's own, so in no profile group.
  bool remoteTakes = true;
  List<String> remoteFolders = const [];

  void setRemoteTakes(bool on) {
    remoteTakes = on;
    save();
  }

  void setRemoteFolders(List<String> folders) {
    remoteFolders = List.unmodifiable(folders);
    save();
  }

  /// Whether closing the window leaves Lumit running in the tray, so the
  /// phones still see this computer. This machine's own, so in no profile
  /// group, as is [openAtSignIn].
  bool keepRunning = false;

  /// Whether Lumit starts in the tray when the person signs in. Only ever on
  /// with [keepRunning].
  bool openAtSignIn = false;

  void setKeepRunning(bool on) {
    keepRunning = on;
    if (!on) openAtSignIn = false;
    save();
  }

  void setOpenAtSignIn(bool on) {
    openAtSignIn = on && keepRunning;
    save();
  }

  /// Whether the system shows a notification when an export ends while
  /// Lumit isn't in front. This machine's own, so in no profile group.
  bool notifyExports = true;

  void setNotifyExports(bool on) {
    notifyExports = on;
    save();
  }

  List<String> addedCodecs = const [];

  void setCodecAdded(String codec, bool on) {
    addedCodecs = [
      for (final kept in addedCodecs)
        if (kept != codec) kept,
      if (on) codec,
    ];
    save();
    notifyListeners();
  }

  void clearAddedCodecs() {
    addedCodecs = const [];
    save();
    notifyListeners();
  }

  /// The relay a shared project keeps a room at, as `host` or `host:port`,
  /// or null for none. Somebody's own server, which Lumit only uses once it
  /// has been typed here.
  String? shareRelay;

  void setShareRelay(String? relay) {
    shareRelay = relay;
    save();
  }

  /// How fast this computer sends and takes footage in a shared project, in
  /// kilobytes a second. Nought is as fast as the line goes.
  int shareUpLimit = 0;
  int shareDownLimit = 0;

  /// Whether this computer makes stand-ins of its footage for the others in
  /// a shared project, and whether it asks for stand-ins of what it lacks
  /// without being told to.
  bool shareGive = true;
  bool shareTake = true;

  /// How much smaller than the footage the stand-ins this computer makes
  /// are: its size divided by [shareSize] each way, and a new picture every
  /// [shareEvery] frames. Each is 1, 2 or 4.
  int shareSize = 1;
  int shareEvery = 1;

  /// Called whenever any of the six above changes, and once they are read
  /// from disk: what hands them to the engine.
  VoidCallback? onShareFootage;

  void setShareLimits({int? up, int? down}) {
    shareUpLimit = (up ?? shareUpLimit).clamp(0, 10000000);
    shareDownLimit = (down ?? shareDownLimit).clamp(0, 10000000);
    onShareFootage?.call();
    save();
  }

  void setShareFootage({bool? give, bool? take, int? size, int? every}) {
    shareGive = give ?? shareGive;
    shareTake = take ?? shareTake;
    shareSize = size ?? shareSize;
    shareEvery = every ?? shareEvery;
    onShareFootage?.call();
    save();
  }

  /// For each extension that has been shown, by its id: the number of the
  /// dock pane it is shown in. Kept after the extension is removed, so one
  /// installed again comes back where it was.
  final Map<String, int> extensionSlots = {};

  void setExtensionSlot(String id, int slot) {
    extensionSlots[id] = slot;
    save();
  }

  /// For each extension, by its id: the folders the person picked for it to
  /// watch. An extension can ask to watch one of these again without the
  /// picker, and no other.
  final Map<String, List<String>> extensionFolders = {};

  void setExtensionFolders(String id, List<String> folders) {
    extensionFolders[id] = folders;
    save();
  }

  List<String> get chosenPaths => [
        projectTemplate,
        titleTemplate,
        scriptsFolder,
        blenderPath,
        performance.diskCacheFolder ?? '',
        ...remoteFolders,
        ...eventScripts.values,
        for (final folders in extensionFolders.values) ...folders,
      ];

  static const int maxShareHosted = 16;

  /// For each project this machine has shared and not stopped sharing, by the
  /// engine's id for it: the port and the invite's secret, written
  /// `port/key`. Sharing that project again with them makes the same invite,
  /// so the people who hold it find their way back. Newest last, and the
  /// oldest goes once there are [maxShareHosted].
  final Map<String, String> shareHosted = {};

  void setShareHosted(String project, String? how) {
    shareHosted.remove(project);
    if (how != null) shareHosted[project] = how;
    while (shareHosted.length > maxShareHosted) {
      shareHosted.remove(shareHosted.keys.first);
    }
    save();
  }

  /// The projects kept online whose originals this machine gives Lumit's
  /// server, by the engine's id for each. The host's choice, made a project
  /// at a time, because originals are large and the storage is the host's.
  final Set<String> shareOriginals = {};

  void setShareOriginals(String project, bool on) {
    on ? shareOriginals.add(project) : shareOriginals.remove(project);
    save();
  }

  /// For each copy of a project kept online, by the engine's id for it: how
  /// many edits of each recent sitting the copy had in front of it when it
  /// was last open. A copy opened again is told what it missed, and this is
  /// what lets that be counted from where it left off.
  final Map<String, Map<String, int>> shareWatched = {};

  void setShareWatched(String project, Map<String, int> watched) {
    shareWatched.remove(project);
    if (watched.isNotEmpty) shareWatched[project] = watched;
    while (shareWatched.length > maxShareHosted) {
      shareWatched.remove(shareWatched.keys.first);
    }
    save();
  }

  /// For a project kept online whose host has just made a new invite: that
  /// invite, from the server taking it until the engine has it. Lumit going
  /// down between the two would otherwise lose the only copy, and the host's
  /// own machine could not find its project again.
  final Map<String, String> shareMoved = {};

  void setShareMoved(String project, String? link) {
    shareMoved.remove(project);
    if (link != null) shareMoved[project] = link;
    save();
  }

  /// How often Lumit writes a spare copy of every open project, in minutes,
  /// and how many copies it keeps (docs/10 §4). Zero minutes is off.
  ///
  /// Application settings rather than project data — how often this machine
  /// copies your work is a property of the machine — so they live here and are
  /// handed to the engine at boot and on every change. The timer itself is the
  /// engine's, because the document is: the frontend never decides when a copy
  /// is due, and never asks whether one is.
  int autosaveMinutes = 5;
  int autosaveKeep = 5;

  void setAutosave(int minutes, int keep) {
    autosaveMinutes = minutes;
    autosaveKeep = keep;
    save();
  }

  /// Remember where the disk cache should live: the engine's own location name,
  /// and the folder for the custom one (null for the other two).
  void setDiskCacheLocation(String location, String? folder) {
    performance.diskCacheLocation = location;
    performance.diskCacheFolder = folder;
    save();
  }

  String? lastProjectPath;

  final Map<String, SavedSession> sessions = {};

  LumitTheme _theme = LumitTheme.dark();
  LumitTheme get theme => _theme;

  LumitTheme _solidTheme = LumitTheme.dark();
  LumitTheme get solidTheme => _solidTheme;

  Workspace() {
    recompose();
  }

  factory Workspace.open() => Workspace()
    ..load()
    .._backgroundSaves = !kIsWeb;

  /// A workspace as a new install has it, never loaded and never drawn, so
  /// its fields are the shipped defaults. Building the theme would reset the
  /// look the app is showing, so this one doesn't.
  Workspace.shipped();

  /// A theme shown but not saved — the customise window's live preview. It
  /// overrides everything while set, and clearing it recomposes from the stored
  /// selection, so a discarded edit leaves nothing behind.
  LumitTheme? _preview;

  void previewTheme(LumitTheme theme) {
    _preview = theme;
    _theme = theme;
    notifyListeners();
  }

  void clearPreview() {
    _preview = null;
    recompose();
  }

  /// The scheme being hovered in the colour scheme list. The interface is
  /// drawn in it but nothing is saved, and null puts the saved one back.
  ThemeChoice? _looking;

  void previewChoice(ThemeChoice? choice) {
    if (_looking == choice) return;
    _looking = choice;
    recompose();
  }

  Color? _lookingAccent;

  void previewAccent(Color? accent) {
    if (_lookingAccent == accent) return;
    _lookingAccent = accent;
    recompose();
  }

  LumitTheme themeAt(double pixelRatio) {
    if (Materials.pixelRatio != pixelRatio) {
      Materials.pixelRatio = pixelRatio;
      _theme = _theme.copyWith();
    }
    return _theme;
  }

  /// Rebuild the theme from the current appearance fields: the single funnel
  /// every Appearance control uses.
  void recompose() {
    // Density rides on every theme this method can build, preview included:
    // it is a setting about rows rather than about colours, so no colour
    // choice — a scheme, a custom theme, a live preview — gets to lose it.
    final density = DensityTokens.forShape(themeShape, interface.compact);
    // The icon weight and the person's own icons ride with the theme: set
    // here so every glyph reads them on its next build.
    IconStyle.weight = IconStyle.weightOf(interface.iconSet);
    LumitTheme.labelCaseChoice = interface.labelCase;
    if (IconStyle.folder == null) {
      IconStyle.folder =
          '${storeFile().parent.path}${Platform.pathSeparator}icons';
      IconStyle.reload();
    }
    if (!_stylesRead) _readStyles();
    final style = activeStyle;
    StyleSheet.current = style;
    StyleSheet.solid = interface.reduceTransparency;
    final shape = style?.tokens();
    final backdrop =
        StyleSheet.solid ? Backdrop.none : style?.backdrop ?? Backdrop.none;
    // Going solid, the room is solid in this frame, before the material
    // behind it goes, so nothing black shows between the two.
    if (backdrop == Backdrop.none) WindowBackdrop.showing = false;
    LumitTheme dressed(LumitTheme t) =>
        style == null ? t : applyTokens(t, style.colours(t));
    // A room picture shows through wherever the room is painted, and so does
    // a see-through window, clear unless the style tints the room. Last, so
    // the Room setting can't paint over either.
    LumitTheme seen(LumitTheme t) {
      _solidTheme = t;
      WindowBackdrop.tint = const Color(0x00000000);
      final picture = style?.roomPicture;
      if (picture != null && !StyleSheet.solid && File(picture).existsSync()) {
        return t.copyWith(room: const Color(0x00000000));
      }
      if (style != null && WindowBackdrop.showing) {
        // The window's root paints the style's tint once. Painted by every
        // part that stands on the room, it would build up where they overlap.
        WindowBackdrop.tint =
            style.colours(t)['room'] ?? const Color(0x00000000);
        return t.copyWith(room: const Color(0x00000000));
      }
      return t;
    }
    if (_preview != null) {
      _theme = seen(
          _withRoom(_preview!.copyWith(tokens: shape, density: density)));
      _askBackdrop(backdrop);
      notifyListeners();
      return;
    }
    // A hovered scheme is built the same way as the saved one, so the preview
    // is what picking it would give.
    final looking = _looking;
    final custom = looking == null
        ? activeCustomTheme
        : _customThemeNamed(looking.customName);
    if (custom != null) {
      // A custom theme carries its own accent among its colours, so the
      // accent override does not apply on top — it would silently overwrite
      // a choice the user made in the editor.
      _theme = seen(_withRoom(dressed(
          custom.build(themeShape).copyWith(tokens: shape, density: density))));
    } else {
      _theme = seen(_withRoom(dressed(LumitTheme.forScheme(
        looking?.scheme ?? colorScheme,
        themeShape,
        accentOverride: _lookingAccent ?? accentOverride,
      ).copyWith(tokens: shape, density: density))));
    }
    _askBackdrop(backdrop);
    notifyListeners();
  }

  /// The window behind it all, dark or light as the theme is. Its answer
  /// comes back to [recompose] when it changes.
  void _askBackdrop(Backdrop kind) {
    WindowBackdrop.onChange ??= () {
      beforeLookChange?.call();
      recompose();
    };
    WindowBackdrop.want(kind, dark: _theme.mode == ThemeMode2.dark);
    WindowBackdrop.ground(_solidTheme.m.ground);
  }

  /// The room Lantern's cards stand in, from the setting: the theme's own
  /// (night for a dark theme, day for a light one, unless a custom theme names
  /// another), day, or night. Studio is never roomed, so the
  /// colour is carried and never drawn.
  LumitTheme _withRoom(LumitTheme t) => switch (interface.room) {
        LanternRoom.auto => t,
        LanternRoom.day => t.mode == ThemeMode2.light
            ? t
            : t.copyWith(room: LumitTheme.dayRoom),
        LanternRoom.night => t.copyWith(room: LumitTheme.nightRoom),
      };

  List<ThemeChoice> get themeChoices => [
        for (final s in LumitColorScheme.values)
          if (s.mode == ThemeMode2.dark) ThemeChoice.builtIn(s),
        for (final s in LumitColorScheme.values)
          if (s.mode == ThemeMode2.light) ThemeChoice.builtIn(s),
        for (final t in customThemes) ThemeChoice.custom(t.name),
      ];

  /// What the picker shows as selected. A custom theme whose name no longer
  /// matches anything saved falls back to the built-in underneath it.
  ThemeChoice get themeChoice => activeCustomTheme != null
      ? ThemeChoice.custom(activeCustomTheme!.name)
      : ThemeChoice.builtIn(colorScheme);

  LumitColorScheme get baseScheme =>
      activeCustomTheme?.baseScheme ?? colorScheme;

  void choose(ThemeChoice choice) {
    final custom = choice.customName;
    if (custom != null) {
      setCustomTheme(custom);
    } else {
      setScheme(choice.scheme!);
    }
  }

  void setScheme(LumitColorScheme s) {
    colorScheme = s;
    customThemeName = null;
    recompose();
    save();
  }

  void setCustomTheme(String name) {
    customThemeName = name;
    recompose();
    save();
  }

  void saveCustomTheme(CustomTheme theme) {
    final at = customThemes.indexWhere((t) => t.name == theme.name);
    if (at >= 0) {
      customThemes[at] = theme;
    } else {
      customThemes.add(theme);
    }
    _writeTheme(theme);
    customThemeName = theme.name;
    recompose();
    save();
  }

  /// A name no saved theme holds: [wanted] itself when it is free, else the
  /// same with a number after it. Two themes cannot share a name — the name
  /// *is* the identity, both in the picker and in the workspace file — so
  /// every route that adds one comes through here rather than overwriting
  /// somebody's work by accident.
  String availableThemeName(String wanted) {
    final base = wanted.trim().isEmpty ? l10n.themeUnnamed : wanted.trim();
    var tried = base;
    for (var n = 2; customThemes.any((t) => t.name == tried); n++) {
      tried = '$base $n';
    }
    return tried;
  }

  /// Copy the theme in use into one of the user's own, and select it. Returns
  /// the name it landed under.
  ///
  /// Works from a built-in scheme as well as from a custom theme: "start from
  /// this one and change a few things" is the same wish either way, and it is
  /// how a built-in becomes editable without the editor having to ask for a
  /// name first.
  String duplicateActiveTheme() {
    final name = availableThemeName('${themeChoice.label} copy');
    saveCustomTheme(CustomTheme.from(name, solidTheme, base: baseScheme));
    return name;
  }

  /// Take an imported theme in and select it. Returns the name it landed under,
  /// which differs from the file's when a theme already had it — an import
  /// never overwrites one of the user's own.
  String importCustomTheme(CustomTheme imported) {
    final name = availableThemeName(imported.name);
    saveCustomTheme(imported.renamed(name));
    return name;
  }

  /// Take in the theme file at [path] and select it. Why it was refused, or
  /// null when it went in.
  Future<String?> importThemeFile(String path) async {
    final String text;
    try {
      text = await File(path).readAsString();
    } catch (error) {
      recordFault('File unreadable: $error', null);
      return l10n.keymapFileUnreadable;
    }
    final file = path.split(RegExp(r'[\\/]')).last;
    final read = readThemeFile(text,
        name: file.contains('.')
            ? file.substring(0, file.lastIndexOf('.'))
            : file);
    final theme = read.theme;
    if (theme == null) return read.refusal;
    importCustomTheme(theme);
    return null;
  }

  /// Rename one of the user's themes, keeping its place in the list and the
  /// selection on it. Returns the name it now has — [to] when that was free,
  /// else [to] with a number after it — or null when [from] is not a saved
  /// theme.
  String? renameCustomTheme(String from, String to) {
    final at = customThemes.indexWhere((t) => t.name == from);
    if (at < 0) return null;
    final wanted = to.trim();
    if (wanted.isEmpty || wanted == from) return from;
    final name = availableThemeName(wanted);
    customThemes[at] = customThemes[at].renamed(name);
    _dropThemeFile(from);
    _writeTheme(customThemes[at]);
    if (customThemeName == from) customThemeName = name;
    recompose();
    save();
    return name;
  }

  /// Forget a custom theme. Selecting it afterwards is impossible, so a
  /// session using it falls back to its built-in scheme.
  void deleteCustomTheme(String name) {
    customThemes.removeWhere((t) => t.name == name);
    _dropThemeFile(name);
    if (customThemeName == name) customThemeName = null;
    recompose();
    save();
  }

  /// Turn automatic update checks on or off. Written straight out: it is one
  /// boolean, and a setting that did not survive the restart it is about would
  /// be a poor joke.
  void setAutoUpdate(bool on) {
    autoUpdate = on;
    settingsChanged();
  }

  void setShareUsage(bool on) {
    shareUsage = on;
    usageNoticeSeen = true;
    settingsChanged();
  }

  void setUsageId(String id) {
    usageId = id;
    save();
  }

  void setNightlyUpdates(bool on) {
    nightlyUpdates = on;
    settingsChanged();
  }

  void setNightlyIcon(bool on) {
    nightlyIcon = on;
    settingsChanged();
  }

  void setDiscordStatus(DiscordStatus status) {
    discordStatus = status;
    settingsChanged();
  }

  void setLiveEndpoint(bool on) {
    liveEndpoint = on;
    settingsChanged();
  }

  void setTangentPanels(bool on) {
    tangentPanels = on;
    settingsChanged();
  }

  void setMidiInputs(List<String> names) {
    midiInputs = names;
    settingsChanged();
  }

  void setMidiMappings(List<Map<String, dynamic>> mappings) {
    midiMappings = mappings;
    settingsChanged();
  }

  void setProjectTemplate(String path) {
    projectTemplate = path;
    settingsChanged();
  }

  void setTitleTemplate(String path) {
    titleTemplate = path;
    settingsChanged();
  }

  void setScriptsFolder(String path) {
    scriptsFolder = path;
    settingsChanged();
  }

  void setBlenderPath(String path) {
    blenderPath = path;
    settingsChanged();
  }

  void setEventScript(ScriptEvent event, String? script) {
    if (script == null) {
      eventScripts.remove(event);
    } else {
      eventScripts[event] = script;
    }
    settingsChanged();
  }

  void setShowWelcomeOnLaunch(bool on) {
    showWelcomeOnLaunch = on;
    settingsChanged();
  }

  /// Record that a check has just happened, so the next launch does not repeat
  /// it. Saved without notifying — nothing on screen reads this.
  void rememberUpdateCheck(int atMillis) {
    lastUpdateCheckMs = atMillis;
    save();
  }

  void setThemedScopes(bool on) {
    themedScopes = on;
    settingsChanged();
  }

  void setThemedSplash(bool on) {
    themedSplash = on;
    settingsChanged();
  }

  void setShowColourMixing(bool on) {
    showColourMixingRows = on;
    settingsChanged();
  }

  void setThemedEffectGraphs(bool on) {
    themedEffectGraphs = on;
    settingsChanged();
  }

  void setCurvePlotSize(double pixels) {
    curvePlotSize = pixels;
    settingsChanged();
  }

  void setPresetSaveParts(
      {required bool effects, required bool keys, required bool animators}) {
    presetSaveEffects = effects;
    presetSaveKeys = keys;
    presetSaveAnimators = animators;
    settingsChanged();
  }

  void setNormaliseTargetDb(double db) {
    normaliseTargetDb = db;
    settingsChanged();
  }

  void setFxKeyStrip(bool shown) {
    fxKeyStrip = shown;
    settingsChanged();
  }

  void setFxKeyStripWidth(double pixels) {
    fxKeyStripWidth = pixels;
    settingsChanged();
  }

  void setThemedViewerSurround(bool on) {
    themedViewerSurround = on;
    settingsChanged();
  }

  void setSmoothZoomedViewer(bool on) {
    smoothZoomedViewer = on;
    settingsChanged();
  }

  void setPrecomposeSettings({
    required bool moveAttributes,
    required bool adjustDuration,
    required bool openNewComp,
  }) {
    precomposeMoveAttributes = moveAttributes;
    precomposeAdjustDuration = adjustDuration;
    precomposeOpenNewComp = openNewComp;
    settingsChanged();
  }

  void rememberCompSettings(Map<String, dynamic> settings) {
    lastCompSettings = settings;
    settingsChanged();
  }

  void rememberStartInCut(bool value) {
    if (startInCut == value) return;
    startInCut = value;
    settingsChanged();
  }

  void setCaptionSettings(Map<String, dynamic> settings) {
    captionSettings = settings;
    settingsChanged();
  }

  void setStagger(
      {int? step, LayerStaggerOrder? order, int? overlap, bool? crossfade}) {
    staggerStep = step ?? staggerStep;
    staggerOrder = order ?? staggerOrder;
    staggerOverlap = overlap ?? staggerOverlap;
    staggerCrossfade = crossfade ?? staggerCrossfade;
    settingsChanged();
  }

  /// Saved straight away and without notifying: the Timeline already shows
  /// what it is writing.
  void setTimelineColumns(Map<String, dynamic> columns) {
    timelineColumns = columns;
    save();
  }

  void setShape(ThemeShape s) {
    beforeLookChange?.call();
    themeShape = s;
    customStyle = null;
    recompose();
    save();
  }

  void setAccent(Color? c) {
    accentOverride = c;
    recompose();
    save();
  }

  void setAnimationLevel(AnimationLevel a) {
    animationLevel = a;
    settingsChanged();
  }

  /// A setting was edited in place: persist it and tell everything drawing
  /// from it. The one notify-and-save funnel — [interface] and [performance]
  /// edits call it directly, and the boolean setters above fold into it.
  void settingsChanged() {
    notifyListeners();
    save();
  }

  void resetWorkspaceLayout([WorkspacePreset? target]) {
    final preset = target ?? activePreset;
    if (preset != null) {
      _assetLooks[preset.name] =
          _newAssetLook(pictures: preset == WorkspacePreset.cut);
    }
    applyWorkspacePreset(preset ?? WorkspacePreset.edit,
        shipped: preset != null);
  }

  Map<String, dynamic> get _assetLooks => switch (assetBrowser['workspaces']) {
        final Map<String, dynamic> looks => looks,
        _ => assetBrowser['workspaces'] = <String, dynamic>{},
      };

  String _lookOn = '';

  Map<String, dynamic> get assetLook {
    final user = activeUserWorkspace;
    final id =
        user == null ? activePreset?.name ?? '' : WorkspaceTab.user(user).id;
    if (_assetLooks[_lookOn] case final Map<String, dynamic> last
        when id.isEmpty && _lookOn.isNotEmpty) {
      _assetLooks[''] = _asRead(last);
    }
    return _lookOf(_lookOn = id, dock);
  }

  Map<String, dynamic> _lookOf(String id, DockSplit dock) =>
      switch (_assetLooks[id]) {
        final Map<String, dynamic> look => look,
        _ => _assetLooks[id] = _newAssetLook(
            pictures: (WorkspacePreset.values.asNameMap()[id] ??
                    _nearestPreset(dock)) ==
                WorkspacePreset.cut,
            from: assetBrowser),
      };

  void _readyLooks() {
    for (final preset in WorkspacePreset.values) {
      _lookOf(preset.name, dock);
    }
    for (final own in userWorkspaces) {
      if (DockNode.fromJson(own.dock) case final DockSplit dock) {
        _lookOf(WorkspaceTab.user(own.name).id, dock);
      }
    }
    assetLook;
  }

  static Map<String, dynamic> _newAssetLook(
      {required bool pictures, Map<String, dynamic> from = const {}}) {
    Map<String, dynamic> browse(String key) {
      final was = switch (from[key]) { final Map saved => saved, _ => const {} };
      final strips = was['strips'] == true || was['view'] == 'strips';
      final info = was['info'] == true;
      final strip = was['selection_strip'] != false;
      return {
        'size': switch (was['size']) {
          final num size when strips || size != 54 && size != 50 =>
            size.toDouble(),
          _ => pictures ? 41.0 : 0.0,
        },
        'strips': strips,
        'info': info,
        'sort': was['sort'] ?? (key == 'library' ? 'name' : 'manual'),
        'down': was['down'] == true,
        'selection_strip': strip,
        'selection_by_type':
            strip && (was['selection_by_type'] ?? !info) == true,
      };
    }

    return {
      'navigator': pictures && from['navigator'] != false,
      'navigator_width': switch (from['navigator_width']) {
        final num width => width.toDouble(),
        _ => 178.0,
      },
      'project': browse('project'),
      'library': browse('library'),
      'columns': {'widths': <String, dynamic>{}, 'hidden': <dynamic>[]},
    };
  }

  /// Rearrange to one of the four shipped presets (docs/07 §1.6). Only the
  /// arrangement changes: no panel closes, reloads or re-evaluates anything.
  void applyWorkspacePreset(WorkspacePreset preset, {bool shipped = false}) {
    if (activePreset != preset || borrowed) {
      rememberActiveWorkspaceLayout();
      dock = _storedDock(preset.name) ?? presetLayout(preset);
      _chosen();
    }
    if (shipped) {
      _chosen();
      presetDocks.remove(preset.name);
      dock = presetLayout(preset);
    }
    activePreset = preset;
    activeUserWorkspace = null;
    notifyListeners();
    save();
    presetApplied.value++;
  }

  /// Bumped every time a shipped preset or one of the user's own is applied —
  /// pressing the strip's word a second time included. Its own notifier
  /// rather than [notifyListeners] because this class notifies for a theme
  /// edit too, and a listener acting
  /// on "the user asked for this arrangement" must not fire on those; and
  /// because re-applying the preset already in force notifies nobody else.
  ///
  /// The Timeline is a listener, to open what the Audio arrangement shows.
  final ValueNotifier<int> presetApplied = ValueNotifier<int>(0);

  /// Which shipped preset the arrangement was last set to, for the toolbar's
  /// workspace strip to tick (docs/07 §1.4).
  ///
  /// Stored beside the arrangement, so one the user has moved still ticks its
  /// preset after a restart.
  WorkspacePreset? activePreset;

  bool get audioWorkspace {
    if (activePreset == WorkspacePreset.audio) return true;
    final panes = panesIn(dock);
    return panes.contains(Panel.audioTimeline.pane()) &&
        !panes.contains(Panel.cutTimeline.pane());
  }
  Map<String, Map<String, dynamic>> presetDocks = {};

  ({Map<String, dynamic> dock, WorkspacePreset? preset, String? user})? _own;

  String? _given;

  bool get borrowed => _own != null;

  Map<String, dynamic> get ownDock => _own?.dock ?? dock.toJson();

  Map<String, dynamic> get ownSetupDock => {
        ...ownDock,
        setupWorkspace: (borrowed ? _own!.user : activeUserWorkspace) ?? '',
        setupPreset: presetOnFile,
      };

  String get presetOnFile =>
      (borrowed ? _own!.preset : activePreset)?.name ?? _unnamed ?? '';

  bool get _asGiven {
    if (_given == null) return false;
    if (placedPanels(dock.toJson()) == _given) return true;
    _given = null;
    return false;
  }

  void _chosen() {
    _own = null;
    _given = null;
    _unnamed = null;
  }

  void borrowDock(DockSplit theirs, {Object? saved}) {
    keepPresetDock();
    (theirs, saved, _) = _sinceMerged(theirs, preset: saved);
    _own ??= (
      dock: dock.toJson(),
      preset: activePreset,
      user: activeUserWorkspace,
    );
    dock = theirs;
    tickMatchingPreset(saved: saved);
  }

  void giveBackDock() {
    if (!borrowed) return;
    _takeBack();
    settingsChanged();
  }

  void _takeBack() {
    final own = _own!;
    _own = null;
    if (DockNode.fromJson(own.dock) case final DockSplit mine) {
      dock = mine;
      activePreset = own.preset;
      activeUserWorkspace =
          userWorkspaces.any((w) => w.name == own.user) ? own.user : null;
      _given = placedPanels(dock.toJson());
    }
  }

  void openDock(DockSplit saved, {Object? preset, Object? user}) {
    keepPresetDock();
    _own = null;
    _unnamed = null;
    (saved, preset, user) = _sinceMerged(saved,
        preset: preset, user: user, keep: _keepMerged);
    dock = saved;
    tickMatchingPreset(saved: preset, user: user);
    if (user is String) {
      final id = WorkspaceTab.user(user).id;
      if (_assetLooks.containsKey(id)) _lookOn = id;
    }
    _given = placedPanels(dock.toJson());
  }

  void showDock(DockSplit remembered, {Object? user, Object? saved}) {
    keepPresetDock();
    if (user == null && activeUserWorkspace != null) saved ??= '';
    if (!borrowed) _unnamed = null;
    (remembered, saved, user) = _sinceMerged(remembered,
        preset: saved, user: user, keep: borrowed ? null : _keepMerged);
    final (preset, was) = (activePreset, placedPanels(dock.toJson()));
    dock = remembered;
    if (borrowed) return;
    if (user != null) {
      activeUserWorkspace =
          userWorkspaces.where((w) => w.name == user).firstOrNull?.name;
      if (activeUserWorkspace != null) activePreset = null;
    }
    if (activeUserWorkspace == null) tickMatchingPreset(saved: saved);
    final now = dock.toJson();
    _given = placedPanels(now);
    if (preset == null ||
        preset != activePreset ||
        placedPanels(bareSetupDock(setupDocks[dockSetup])) != _given) {
      return;
    }
    final shipped = presetLayout(preset).toJson();
    if (placedPanels(presetDocks[preset.name] ?? shipped) != was) return;
    if (_given == placedPanels(shipped)) {
      presetDocks.remove(preset.name);
    } else {
      presetDocks[preset.name] = now;
    }
  }

  void showOwnDock(DockSplit remembered, {Object? user, Object? saved}) {
    final (theirs, preset, theirUser) =
        (dock, activePreset, activeUserWorkspace);
    _takeBack();
    showDock(remembered, user: user, saved: saved);
    _own = (
      dock: dock.toJson(),
      preset: activePreset,
      user: activeUserWorkspace,
    );
    dock = theirs;
    activePreset = preset;
    activeUserWorkspace = theirUser;
  }

  VoidCallback holdDock() {
    final held = dock.toJson();
    final (preset, user) = (activePreset, activeUserWorkspace);
    final (own, given, unnamed) = (_own, _given, _unnamed);
    final kept = {...presetDocks};
    return () {
      final found = DockNode.fromJson(held);
      if (found is! DockSplit) return;
      dock = found;
      activePreset = preset;
      activeUserWorkspace = user;
      _own = own;
      _given = given;
      _unnamed = unnamed;
      presetDocks = {...kept};
    };
  }

  void keepPresetDock({bool moved = false}) {
    final preset = activePreset;
    if (preset == null || borrowed) return;
    final now = dock.toJson();
    final shipped =
        placedPanels(now) == placedPanels(presetLayout(preset).toJson());
    if (_asGiven) {
      if (!shipped) presetDocks.putIfAbsent(preset.name, () => now);
      return;
    }
    if (shipped) {
      if (moved) presetDocks.remove(preset.name);
    } else {
      presetDocks[preset.name] = now;
    }
  }

  DockSplit? _storedDock(String preset) {
    final kept = presetDocks[preset];
    if (kept == null) return null;
    try {
      final parsed = DockNode.fromJson(kept);
      return parsed is DockSplit ? parsed : null;
    } catch (_) {
      return null;
    }
  }

  static const _mergedPresets = ['effects', 'retiming'];

  String? _unnamed;

  static String? _mergedPresetOf(DockSplit was) {
    final has = panelsIn(was).toSet();
    if (!has.contains(Panel.easing) ||
        has.contains(Panel.align) ||
        _nearestPreset(was) != WorkspacePreset.edit) {
      return null;
    }
    return has.contains(Panel.stagger) ? 'retiming' : 'effects';
  }

  (DockSplit, Object?, Object?) _sinceMerged(DockSplit was,
      {Object? preset,
      Object? user,
      String? Function(String preset, DockSplit was)? keep}) {
    if (userWorkspaces.any((w) => w.name == user)) return (was, preset, user);
    if (isFormerLayout(was)) {
      return (defaultLayout(), WorkspacePreset.edit.name, '');
    }
    if (isFormerExport(was)) {
      return (
        presetLayout(WorkspacePreset.export),
        WorkspacePreset.export.name,
        ''
      );
    }
    final merged = preset is String ? preset : _mergedPresetOf(was);
    if (!_mergedPresets.contains(merged)) return (was, preset, user);
    return keep == null
        ? (was, WorkspacePreset.edit.name, '')
        : (was, '', keep(merged!, was) ?? '');
  }

  String? _keepMerged(String preset, DockSplit was, {bool numbered = false}) {
    _readUserWorkspaces();
    final now = was.toJson();
    var name = userWorkspaces
        .where((w) => _arranged(w.dock) == _arranged(now))
        .firstOrNull
        ?.name;
    if (name == null) {
      final language = interface.language;
      useLocale(language == null ? systemLocale() : localeFromTag(language));
      final title =
          preset == 'effects' ? l10n.workspaceEffects : l10n.workspaceRetiming;
      final kept = UserWorkspace(availableWorkspaceName(title), now);
      if (kept.name != title && !numbered || !_writeUserWorkspace(kept)) {
        _unnamed = preset;
        return null;
      }
      name = kept.name;
      userWorkspaces.add(kept);
      _sortUserWorkspaces();
    }
    _unnamed = null;
    final id = WorkspaceTab.user(name).id;
    if (_workspaceOrder.isEmpty) {
      _workspaceOrder.addAll(
          'edit effects nodes colour audio retiming cut export'.split(' '));
    }
    final slot = _workspaceOrder.indexOf(preset);
    if (slot >= 0) {
      _workspaceOrder.removeAt(slot);
      if (!_workspaceOrder.contains(id)) _workspaceOrder.insert(slot, id);
    }
    return name;
  }

  static WorkspacePreset _nearestPreset(DockSplit dock) {
    final here = panelsIn(dock).toSet();
    int shared(WorkspacePreset p) =>
        here.intersection(panelsIn(presetLayout(p)).toSet()).length;
    return WorkspacePreset.values
        .reduce((a, b) => shared(b) > shared(a) ? b : a);
  }

  static String placedPanels(Object? dock) =>
      jsonEncode(dock).replaceAll(RegExp(r'"active":\d+,'), '');

  static String _arranged(Object? dock) =>
      placedPanels(dock).replaceAll(RegExp(r'"open":\[[\d,]*\],'), '');

  /// Tick the preset whose panels the arrangement has in the same places and
  /// at the same sizes, else [saved], else, in a file from before the name was
  /// kept, the nearest. For an arrangement read from a file
  /// rather than chosen: the stored one at launch, a project's own as it
  /// opens. Which tab is in front does not count, because start-up fronts
  /// Project whatever was stored. One of the user's own is ticked instead
  /// while it still matches: the strip never shows two.
  void tickMatchingPreset({Object? saved, Object? user}) {
    final here = dock.toJson();
    final now = placedPanels(here);
    final shipped = WorkspacePreset.values
        .where((p) => placedPanels(presetLayout(p).toJson()) == now)
        .firstOrNull;
    activeUserWorkspace = userWorkspaces
        .where((w) =>
            user is String
                ? w.name == user && _arranged(w.dock) == _arranged(here)
                : saved is! String &&
                    shipped == null &&
                    placedPanels(w.dock) == now)
        .firstOrNull
        ?.name;
    activePreset = activeUserWorkspace != null
        ? null
        : shipped ??
            (saved is String
                ? WorkspacePreset.values.asNameMap()[saved]
                : _nearestPreset(dock));
  }

  static const compWorkspacesKept = 200;
  final Map<String, String> compWorkspaces = {};

  void noteCompWorkspace(String comp) {
    final tab = workspaceTabs.where(isActiveTab).firstOrNull;
    if (tab == null || tab.preset == WorkspacePreset.export) return;
    if (compWorkspaces.keys.firstOrNull == comp &&
        compWorkspaces[comp] == tab.id) {
      return;
    }
    final before = Map.of(compWorkspaces)..remove(comp);
    compWorkspaces
      ..clear()
      ..[comp] = tab.id
      ..addEntries(before.entries.take(compWorkspacesKept - 1));
  }

  WorkspaceTab compWorkspace(String comp, {required bool nle}) =>
      workspaceTabs.where((tab) => tab.id == compWorkspaces[comp]).firstOrNull ??
      WorkspaceTab.preset(nle ? WorkspacePreset.cut : WorkspacePreset.edit);

  final List<UserWorkspace> userWorkspaces = [];
  final _workspaceOrder = <String>[];
  String? activeUserWorkspace;

  /// The folder the user's workspaces live in — `%APPDATA%\lumit\workspaces`
  /// in the application, a folder under [storeOverride] in a test.
  static Directory userWorkspaceDir() => Directory(
        '${storeFile().parent.path}${Platform.pathSeparator}workspaces',
      );

  /// The file [name] is kept in. The name is escaped rather than replaced, so
  /// two workspaces whose names differ only in punctuation cannot land on one
  /// file — and an ordinary name still reads as itself in the folder.
  static File userWorkspaceFile(String name) => File(
        '${userWorkspaceDir().path}${Platform.pathSeparator}'
        '${_workspaceStem(name)}.$workspaceFileExtension',
      );

  static String _workspaceStem(String name) {
    final whole = Uri.encodeComponent(name).replaceAll('%20', ' ');
    if (whole.length <= 230) return whole;
    final mark = sha1.convert(utf8.encode(name)).toString().substring(0, 12);
    return '${whole.substring(0, 200)} $mark';
  }

  /// Read the folder. Best-effort throughout: one unreadable file costs its
  /// workspace, never the launch.
  void loadUserWorkspaces() {
    userWorkspaces.clear();
    _readUserWorkspaces();
  }

  void _readUserWorkspaces() {
    try {
      final dir = userWorkspaceDir();
      if (!dir.existsSync()) return;
      for (final entry in dir.listSync()) {
        if (entry is! File) continue;
        try {
          final read = UserWorkspace.fromJson(
            jsonDecode(entry.readAsStringSync()),
          );
          if (read != null && !userWorkspaces.any((w) => w.name == read.name)) {
            userWorkspaces.add(read);
          }
        } catch (_) {}
      }
      _sortUserWorkspaces();
    } catch (_) {}
  }

  void _sortUserWorkspaces() =>
      userWorkspaces.sort(
          (a, b) => a.name.toLowerCase().compareTo(b.name.toLowerCase()));

  static bool _writeUserWorkspace(UserWorkspace w) {
    try {
      final f = userWorkspaceFile(w.name);
      f.parent.createSync(recursive: true);
      writeWhole(f, w.encode());
      return true;
    } catch (_) {
      return false;
    }
  }

  /// A name none of the user's workspaces holds: [wanted] when it is free,
  /// else the same with a number after it. The name is the identity here — the
  /// strip shows it and the store files by it — so every route that adds one
  /// comes through here rather than overwriting somebody's arrangement.
  String availableWorkspaceName(String wanted, {String? besides}) {
    final base = wanted.trim();
    var tried = base;
    bool taken(UserWorkspace w) =>
        w.name != besides && w.name.toLowerCase() == tried.toLowerCase();
    bool onDisk() {
      try {
        final file = userWorkspaceFile(tried);
        return file.existsSync() &&
            (besides == null ||
                !FileSystemEntity.identicalSync(
                    file.path, userWorkspaceFile(besides).path));
      } catch (_) {
        return false;
      }
    }

    for (var n = 2; userWorkspaces.any(taken) || onDisk(); n++) {
      tried = '$base $n';
    }
    return tried;
  }

  /// Save the arrangement on screen under a name of the user's own (*Save as
  /// new workspace…*) and switch to it, unless it is another project's own.
  /// Returns the name it landed under, if [wanted] was taken another one.
  String saveWorkspaceAs(String wanted) {
    rememberActiveWorkspaceLayout();
    final saved = UserWorkspace(availableWorkspaceName(wanted), dock.toJson());
    userWorkspaces.add(saved);
    _sortUserWorkspaces();
    _writeUserWorkspace(saved);
    _assetLooks[WorkspaceTab.user(saved.name).id] = _asRead(assetLook);
    if (!borrowed) {
      keepPresetDock();
      _chosen();
      activePreset = null;
      activeUserWorkspace = saved.name;
    }
    settingsChanged();
    return saved.name;
  }

  /// Rearrange to one of the user's own. Only the arrangement changes, exactly
  /// as for a preset: nothing closes, reloads or re-evaluates.
  void applyUserWorkspace(String name) {
    final at = userWorkspaces.indexWhere((w) => w.name == name);
    if (at < 0) return;
    final parsed = DockNode.fromJson(userWorkspaces[at].dock);
    if (parsed is! DockSplit) return;
    rememberActiveWorkspaceLayout();
    _chosen();
    dock = parsed;
    activePreset = null;
    activeUserWorkspace = name;
    notifyListeners();
    save();
    presetApplied.value++;
  }

  /// Rename one of the user's own, keeping the selection on it. Returns the
  /// name it now has — [to] when that was free, else [to] with a number after
  /// it — or null when [from] is not one of them.
  String? renameUserWorkspace(String from, String to) {
    final at = userWorkspaces.indexWhere((w) => w.name == from);
    if (at < 0) return null;
    final wanted = to.trim();
    if (wanted.isEmpty || wanted == from) return from;
    final renamed =
        UserWorkspace(availableWorkspaceName(wanted, besides: from), userWorkspaces[at].dock);
    if (!_writeUserWorkspace(renamed)) return from;
    final slot = _workspaceOrder.indexOf(WorkspaceTab.user(from).id);
    if (slot >= 0) _workspaceOrder[slot] = WorkspaceTab.user(renamed.name).id;
    userWorkspaces[at] = renamed;
    _sortUserWorkspaces();
    _deleteUserWorkspaceFile(from, keep: renamed.name);
    _userWorkspaceIsNow(from, renamed.name);
    return renamed.name;
  }

  void _userWorkspaceIsNow(String from, String? to) {
    final was = WorkspaceTab.user(from).id;
    final now = to == null ? '' : WorkspaceTab.user(to).id;
    final look = _assetLooks.remove(was);
    if (to != null || activeUserWorkspace == from) _assetLooks[now] = look;
    if (_lookOn == was) _lookOn = now;
    if (activeUserWorkspace == from) activeUserWorkspace = to;
    if (_own case final own? when own.user == from) {
      _own = (dock: own.dock, preset: own.preset, user: to);
    }
    for (final dock in setupDocks.values) {
      if (dock[setupWorkspace] == from) dock[setupWorkspace] = to ?? '';
    }
    compWorkspaces.updateAll(
        (_, tab) => tab == was ? WorkspaceTab.user(to ?? '').id : tab);
    settingsChanged();
  }

  /// Forget one of the user's own. The arrangement on screen stays as it is —
  /// deleting the name it was saved under is not a reason to move the panels.
  void deleteUserWorkspace(String name) {
    if (!userWorkspaces.any((w) => w.name == name)) return;
    userWorkspaces.removeWhere((w) => w.name == name);
    _deleteUserWorkspaceFile(name);
    _workspaceOrder.remove(WorkspaceTab.user(name).id);
    _userWorkspaceIsNow(name, null);
  }

  static void _deleteUserWorkspaceFile(String name, {String? keep}) {
    try {
      final f = userWorkspaceFile(name);
      if (!f.existsSync()) return;
      if (keep != null &&
          FileSystemEntity.identicalSync(f.path, userWorkspaceFile(keep).path)) {
        return;
      }
      f.deleteSync();
    } on FileSystemException {
      return;
    }
  }

  /// Take an imported workspace in. Returns the name it landed under, which
  /// differs from the file's when one of the user's own already had it — an
  /// import never overwrites an arrangement they made.
  String importUserWorkspace(UserWorkspace imported) {
    final landed =
        UserWorkspace(availableWorkspaceName(imported.name), imported.dock);
    userWorkspaces.add(landed);
    if (DockNode.fromJson(landed.dock) case final DockSplit dock) {
      _assetLooks[WorkspaceTab.user(landed.name).id] = _newAssetLook(
          pictures: _nearestPreset(dock) == WorkspacePreset.cut);
    }
    _sortUserWorkspaces();
    _writeUserWorkspace(landed);
    settingsChanged();
    return landed.name;
  }

  List<WorkspaceTab> get workspaceTabs {
    final tabs = [
      for (final preset in WorkspacePreset.values) WorkspaceTab.preset(preset),
      for (final saved in userWorkspaces) WorkspaceTab.user(saved.name),
    ];
    if (_workspaceOrder.isEmpty) return tabs;
    final remaining = {for (final tab in tabs) tab.id: tab};
    return [
      for (final id in _workspaceOrder)
        if (remaining.remove(id) case final tab?) tab,
      ...remaining.values,
    ];
  }

  bool isActiveTab(WorkspaceTab tab) => tab.preset != null
      ? activePreset == tab.preset
      : activeUserWorkspace == tab.user;

  void openWorkspace(WorkspaceTab tab) {
    if (tab.preset case final preset?) {
      applyWorkspacePreset(preset);
    } else {
      applyUserWorkspace(tab.user!);
    }
  }

  void moveWorkspace(WorkspaceTab from, WorkspaceTab to) {
    final ids = workspaceTabs.map((t) => t.id).toList();
    final old = ids.indexOf(from.id);
    final next = ids.indexOf(to.id);
    if (old < 0 || next < 0 || old == next) return;
    ids.insert(next, ids.removeAt(old));
    _workspaceOrder
      ..clear()
      ..addAll(ids);
    notifyListeners();
    save();
  }

  bool switchToWorkspaceSlot(int slot) {
    final tabs = workspaceTabs;
    if (slot < 1 || slot > tabs.length) return false;
    openWorkspace(tabs[slot - 1]);
    return true;
  }

  int? get activeWorkspaceSlot {
    final index = workspaceTabs.indexWhere(isActiveTab);
    return index < 0 ? null : index + 1;
  }

  void rememberActiveWorkspaceLayout() {
    if (activePreset != null) {
      keepPresetDock(moved: true);
      return;
    }
    final active = activeUserWorkspace;
    if (borrowed || _asGiven) return;
    if (_unnamed case final merged? when active == null) {
      final look = assetLook;
      activeUserWorkspace = _keepMerged(merged, dock, numbered: true);
      if (activeUserWorkspace case final name?) {
        _assetLooks.putIfAbsent(
            WorkspaceTab.user(name).id, () => _asRead(look));
      }
      return;
    }
    if (active == null) return;
    final at = userWorkspaces.indexWhere((w) => w.name == active);
    if (at < 0) return;
    final updated = UserWorkspace(active, dock.toJson());
    userWorkspaces[at] = updated;
    _writeUserWorkspace(updated);
  }

  void touch() {
    rememberActiveWorkspaceLayout();
    settingsChanged();
  }

  /// Remember the file a project was just opened from or saved to, so the next
  /// launch can reopen it. Persisted immediately; no theme rebuild is needed, so
  /// this does not notify listeners.
  void rememberProject(String path) {
    if (autosavePath.hasMatch(path)) return;
    lastProjectPath = path;
    // In the browser every open is a new folder, so the name is the file.
    recentProjects
      ..removeWhere((p) =>
          p == path || kIsWeb && p.split('/').last == path.split('/').last)
      ..insert(0, path);
    _recentOpened[path] = DateTime.now().toIso8601String();
    if (recentProjects.length > maxRecentProjects) {
      recentProjects.removeRange(maxRecentProjects, recentProjects.length);
    }
    _pruneRecentOpened();
    save();
  }

  /// The projects opened or saved most recently, newest first — File ▸ Open
  /// recent, and the welcome screen's list. Paths only: whether the file is
  /// still there is not asked until someone picks it, because a network drive
  /// that is slow to answer must not hold up a menu opening.
  final List<String> recentProjects = [];

  /// How many the list keeps. Ten is the length every editor settled on: long
  /// enough to reach last week's work, short enough to read at a glance.
  static const int maxRecentProjects = 10;

  /// When each remembered project was last opened **here**, ISO-8601 by path.
  ///
  /// Kept beside the list rather than inside it so nothing that reads
  /// [recentProjects] has to change. It is this machine's own record of when
  /// the user last had the project open — not the file's timestamp, which would
  /// cost a `stat` per row on a network drive to answer a question about
  /// *their* work rather than the file's.
  final Map<String, String> _recentOpened = {};

  /// When [path] was last opened here, or null for a project remembered before
  /// this was recorded (or never opened on this machine).
  DateTime? recentOpenedAt(String path) =>
      DateTime.tryParse(_recentOpened[path] ?? '');

  /// Forget one project — the × at the end of its row on the welcome screen.
  /// No question asked: the file is untouched and File ▸ Open brings it back.
  void forgetProject(String path) {
    if (!recentProjects.remove(path)) return;
    _recentOpened.remove(path);
    notifyListeners();
    save();
  }

  void clearRecentProjects() {
    if (recentProjects.isEmpty) return;
    recentProjects.clear();
    _recentOpened.clear();
    notifyListeners();
    save();
  }

  /// Drop the stamps of projects that have fallen off the end of the list, so
  /// the store does not grow a timestamp for every project ever opened.
  void _pruneRecentOpened() =>
      _recentOpened.removeWhere((path, _) => !recentProjects.contains(path));

  /// The command palette entries run most recently, newest first — what
  /// "recently used entries rank first" (docs/07 §12) is worth once the app has
  /// been closed and opened again. Labels, because a label is what the palette
  /// ranks on and what it shows.
  final List<String> paletteRecents = [];

  /// How many the list keeps. Long enough to hold a day's habits, short enough
  /// that something tried once last month stops leading an empty palette.
  static const int maxPaletteRecents = 20;

  /// Remember that the palette ran [label]. Nothing on screen watches this.
  void noteCommandRun(String label) {
    paletteRecents
      ..remove(label)
      ..insert(0, label);
    if (paletteRecents.length > maxPaletteRecents) {
      paletteRecents.removeRange(maxPaletteRecents, paletteRecents.length);
    }
    _saveSoon();
  }

  /// Remember [session] for the project at [path], so the next open restores
  /// it. Written once the changes have stopped for a second, or by whatever
  /// calls [flushSession] or [save] first. Nothing when it is unchanged.
  void rememberSession(String path, SavedSession session) {
    if (sessions[path] == session) return;
    sessions[path] = session;
    _saveSoon();
  }

  Timer? _sessionSoon;

  void _saveSoon() {
    _sessionSoon?.cancel();
    _sessionSoon = Timer(const Duration(seconds: 1), save);
  }

  Future<void> flushSession() async {
    if (_sessionSoon != null || _owed || _saving != null) {
      await save(tries: 200);
    }
  }

  SavedSession? sessionFor(String path) => sessions[path];

  final Map<String, WindowPlacement> windowPlacements = {};

  /// Remember where a window was dragged or resized to. Written straight away
  /// like the other deliberate acts here — moving a window happens once in a
  /// while, not per frame — and a no-op when nothing actually changed.
  void rememberWindow(String id, WindowPlacement placement) {
    if (windowPlacements[id] == placement) return;
    windowPlacements[id] = placement;
    save();
  }

  /// Somewhere other than the real settings file to read and write — set by
  /// the test harness, null in the application.
  ///
  /// **Why this exists.** A test builds a `Workspace` and any setter on it
  /// calls [save]; without a redirect that wrote *defaults* straight over the
  /// developer's own `%APPDATA%` file, so every `flutter test` run silently
  /// reset their settings. The store is machine state, and a test run must
  /// not be able to reach it.
  static String? storeOverride;

  /// `%APPDATA%\lumit\flutter-workspace.json` on Windows; a dotfolder
  /// fallback elsewhere. No plugin needed, and nothing machine-specific ever
  /// enters the repository.
  static File storeFile() {
    final override = storeOverride;
    if (override != null) return File(override);
    // A test that never set the override, or let it go with a save still to
    // come, must not reach this machine's own file either.
    if (Platform.environment.containsKey('FLUTTER_TEST')) {
      return File('${Directory.systemTemp.path}${Platform.pathSeparator}'
          'lumit-test-stray${Platform.pathSeparator}workspace.json');
    }
    final base = Platform.environment['APPDATA'] ??
        '${Platform.environment['HOME'] ?? '.'}/.config';
    return File('$base${Platform.pathSeparator}lumit'
        '${Platform.pathSeparator}flutter-workspace.json');
  }

  Map<String, dynamic> toJson() => {
        // 2: the playback mode is taken back to the shipped default once, for
        // stores written before it changed — see [applyJson].
        'version': 2,
        if (_workspaceOrder.isNotEmpty) 'workspace_order': _workspaceOrder.toList(),
        'dock': ownDock,
        'preset': presetOnFile,
        'user_workspace': (borrowed ? _own!.user : activeUserWorkspace) ?? '',
        'preset_docks': presetDocks,
        'color_scheme': colorScheme.name,
        'theme_shape': themeShape.name,
        'custom_style': customStyle,
        'accent_override': accentOverride == null
            ? null
            : [
                (accentOverride!.r * 255).round(),
                (accentOverride!.g * 255).round(),
                (accentOverride!.b * 255).round(),
              ],
        'animation_level': animationLevel.name,
        'performance': performance.toJson(),
        'interface': interface.toJson(),
        'first_run_done': firstRunDone,
        'tour_done': tourDone,
        'auto_update': autoUpdate,
        'share_usage': shareUsage,
        'usage_notice_seen': usageNoticeSeen,
        'pro_reminder_due': proReminderDue?.toIso8601String(),
        'usage_id': usageId,
        'nightly_updates': nightlyUpdates,
        'nightly_icon': nightlyIcon,
        'discord_status': discordStatus.name,
        'live_endpoint': liveEndpoint,
        'tangent_panels': tangentPanels,
        'midi_inputs': midiInputs,
        'midi_mappings': midiMappings,
        'show_welcome_on_launch': showWelcomeOnLaunch,
        'project_template': projectTemplate,
        'title_template': titleTemplate,
        'scripts_folder': scriptsFolder,
        'blender_path': blenderPath,
        'event_scripts': {
          for (final MapEntry(:key, :value) in eventScripts.entries)
            key.name: value,
        },
        'last_update_check_ms': lastUpdateCheckMs,
        'keymap': keymapJson,
        'keymap_set': keymapSet,
        'key_layout': keyLayout,
        'keys_by_place': keysByPlace,
        'audio_device': audioDevice,
        'audio_offset_ms': audioOffsetMs,
        'touch_return_ms': touchReturnMs,
        'scrub_on_drag': scrubOnDrag,
        'shuttle_speeds': selectedShuttleSpeeds.toList(),
        'shuttle_step_percent': _shuttleStepPercent,
        'shuttle_audio': shuttleAudio.name,
        'share_name': shareName,
        'share_router': shareOutside,
        'share_relay': shareRelay,
        'share_cloud': shareCloud,
        'phones_export': phonesExport,
        'remote_takes': remoteTakes,
        'remote_folders': remoteFolders,
        'keep_running': keepRunning,
        'open_at_sign_in': openAtSignIn,
        'notify_exports': notifyExports,
        'added_codecs': addedCodecs,
        'share_up_limit': shareUpLimit,
        'share_down_limit': shareDownLimit,
        'share_give': shareGive,
        'share_take': shareTake,
        'share_size': shareSize,
        'share_every': shareEvery,
        'extension_slots': extensionSlots,
        'extension_folders': extensionFolders,
        'share_hosted': shareHosted,
        'share_originals': shareOriginals.toList(),
        'share_watched': shareWatched,
        'share_moved': shareMoved,
        'autosave_minutes': autosaveMinutes,
        'autosave_keep': autosaveKeep,
        if (_themesKept != null) 'custom_themes': _themesKept,
        'custom_theme': customThemeName,
        'themed_scopes': themedScopes,
        'scope_setups': {
          for (final e in scopeSetups.entries) '${e.key}': e.value,
        },
        'themed_splash': themedSplash,
        'asset_browser': assetBrowser,
        'preset_browser': presetBrowser,
        'favourite_effects': favouriteEffects.toList()..sort(),
        'saved_expressions': savedExpressions,
        'saved_expression_languages': _encodedExpressionLanguages(),
        'default_expression_language':
            expressionLanguageId(defaultExpressionLanguage),
        'recent_colours': [...recentColours],
        'themed_effect_graphs': themedEffectGraphs,
        'show_colour_mixing': showColourMixing,
        'curve_plot_size': curvePlotSize,
        'preset_save_effects': presetSaveEffects,
        'preset_save_keys': presetSaveKeys,
        'preset_save_animators': presetSaveAnimators,
        'normalise_target_db': normaliseTargetDb,
        'fx_key_strip': fxKeyStrip,
        'fx_key_strip_width': fxKeyStripWidth,
        'themed_viewer_surround': themedViewerSurround,
        'smooth_zoomed_viewer': smoothZoomedViewer,
        'precompose_move_attributes': precomposeMoveAttributes,
        'precompose_adjust_duration': precomposeAdjustDuration,
        'precompose_open_new_comp': precomposeOpenNewComp,
        'last_comp_settings': lastCompSettings,
        'start_in_cut': startInCut,
        'caption_settings': captionSettings,
        'caption_styles': pendingCaptionStyles,
        'stagger_step': staggerStep,
        'stagger_order': staggerOrder.name,
        'stagger_overlap': staggerOverlap,
        'stagger_crossfade': staggerCrossfade,
        'timeline_columns': timelineColumns,
        'last_project_path': lastProjectPath,
        'recent_projects': recentProjects,
        'recent_opened': _recentOpened,
        'palette_recents': paletteRecents,
        'sessions': {
          for (final e in sessions.entries) e.key: e.value.toJson(),
        },
        'windows': {
          for (final e in windowPlacements.entries) e.key: e.value.toJson(),
        },
        if (setupDocks.isNotEmpty) 'setup_docks': setupDocks,
        if (dockSetup != null) 'dock_setup': dockSetup,
        if (videoMonitors.isNotEmpty) 'video_monitors': videoMonitors,
      };

  void applyJson(Map<String, dynamic> j, {bool launch = false}) {
    if (j['interface'] case final Map saved) {
      final language = saved['language'];
      interface.language = language is String ? language : null;
    }
    final d = j['dock'];
    if (d is Map<String, dynamic>) {
      final parsed = DockNode.fromJson(d);
      if (parsed is DockSplit) dock = parsed;
    }
    _workspaceOrder.clear();
    if (j['workspace_order'] case final List order) {
      _workspaceOrder.addAll(order.whereType<String>().toSet());
    }
    presetDocks = {...setupDocksFromJson(j['preset_docks'] ?? j['page_layouts'])};
    _own = null;
    String? keep(String preset, DockSplit was) =>
        _keepMerged(preset, was, numbered: launch);
    _merged = false;
    for (final name in ['edit', ..._mergedPresets]) {
      final kept = _storedDock(name);
      if (kept == null) continue;
      if (isFormerLayout(kept) || name != 'edit' && keep(name, kept) != null) {
        presetDocks.remove(name);
        _merged = true;
      }
    }
    if (_storedDock(WorkspacePreset.export.name) case final kept?
        when isFormerExport(kept)) {
      presetDocks.remove(WorkspacePreset.export.name);
      _merged = true;
    }
    _unnamed = null;
    final (was, ticked, theirs) =
        (dock, j['preset'] ?? j['active_page'], j['user_workspace']);
    final (now, preset, user) = d is Map
        ? _sinceMerged(was, preset: ticked, user: theirs, keep: keep)
        : (was, ticked, theirs);
    dock = now;
    if (preset != ticked || user != theirs) _merged = true;
    tickMatchingPreset(saved: preset, user: user);
    _given = placedPanels(dock.toJson());
    colorScheme = LumitColorScheme.values.asNameMap()[j['color_scheme']] ??
        LumitColorScheme.dark;
    // The shapes were once called Sharp and Round, and a settings file written
    // then still says so. Sharp is Studio unchanged; Round is what Lantern
    // replaced. Desk was retired, and the nearest to it is Studio.
    const oldShapeNames = {
      'sharp': 'studio',
      'round': 'lantern',
      'desk': 'studio',
    };
    final shapeName = j['theme_shape'];
    themeShape =
        ThemeShape.values.asNameMap()[oldShapeNames[shapeName] ?? shapeName] ??
            ThemeShape.studio;
    final style = j['custom_style'];
    customStyle = style is String ? style : null;
    // The folder was read before the style was known, so its icons are read
    // again by the recompose below.
    _stylesRead = false;
    final acc = j['accent_override'];
    accentOverride = acc is List && acc.length == 3
        ? Color.fromARGB(0xff, acc[0] as int, acc[1] as int, acc[2] as int)
        : null;
    animationLevel = AnimationLevel.values.asNameMap()[j['animation_level']] ??
        AnimationLevel.all;
    if (j['performance'] is Map<String, dynamic>) {
      performance = PerformanceSettings.fromJson(j['performance']);
    }
    // **The one-time playback reset**. Making Every frame the shipped default
    // changed what a machine with *no* settings file gets, and nothing else: a
    // store written before it says `adaptive` — the old default, written out
    // whether or not anybody chose it — and keeps saying so for ever, which is
    // why an upgraded install still opened on Adaptive res. Version 2 takes the
    // mode back to the default once. A store already at 2 is left alone, so a
    // choice made since is a choice.
    final version = j['version'];
    if ((version is int ? version : 1) < 2) {
      performance.playback = PerformanceSettings().playback;
    }
    if (j['interface'] is Map<String, dynamic>) {
      interface = InterfaceSettings.fromJson(j['interface']);
    }
    final kept = j['interface'] is Map ? j['interface'] as Map : const {};
    final lantern = themeShape == ThemeShape.lantern;
    if (shapeName == 'desk') {
      if (kept['tool_bar_position'] case null || 'auto') {
        interface.toolBarPosition = ToolBarPosition.left;
      }
      if (kept['icon_set'] case null || 'styleChoice') {
        interface.iconSet = IconSet.engraved;
      }
    }
    if (kept['viewer_bars'] case null || 'auto') {
      interface.viewerBars = lantern || shapeName == 'desk'
          ? ViewerBars.deck
          : ViewerBars.split;
    }
    if (kept['timeline_minimap'] == null) interface.timelineMinimap = lantern;
    // Absent means an existing user, not a new one — see the field.
    firstRunDone = j['first_run_done'] as bool? ?? true;
    tourDone = j['tour_done'] as bool? ?? true;
    // Absent means a settings file written before there were updates to check
    // for; the default is on, and an existing user gets the same offer a new
    // one does.
    autoUpdate = j['auto_update'] as bool? ?? true;
    shareUsage = j['share_usage'] as bool? ?? true;
    usageNoticeSeen = j['usage_notice_seen'] as bool? ?? false;
    final due = j['pro_reminder_due'];
    proReminderDue = due is String ? DateTime.tryParse(due) : null;
    usageId = j['usage_id'] as String? ?? '';
    nightlyUpdates = j['nightly_updates'] as bool?;
    nightlyIcon = j['nightly_icon'] as bool? ?? true;
    // By name. Absent, or a name no build wrote, is the shipped default.
    discordStatus = DiscordStatus.values.asNameMap()[j['discord_status']] ??
        DiscordStatus.app;
    liveEndpoint = j['live_endpoint'] as bool? ?? false;
    tangentPanels = j['tangent_panels'] as bool? ?? false;
    midiInputs = [
      if (j['midi_inputs'] case final List<dynamic> names)
        for (final name in names)
          if (name is String) name,
    ];
    midiMappings = [
      if (j['midi_mappings'] case final List<dynamic> mappings)
        for (final mapping in mappings)
          if (mapping is Map<String, dynamic>) mapping,
    ];
    // Absent means a settings file written before the screen could be turned
    // off, and the answer for those is the same as for a new user: show it.
    showWelcomeOnLaunch = j['show_welcome_on_launch'] as bool? ?? true;
    projectTemplate = j['project_template'] as String? ?? '';
    titleTemplate = j['title_template'] as String? ?? '';
    scriptsFolder = j['scripts_folder'] as String? ?? '';
    blenderPath = j['blender_path'] as String? ?? '';
    eventScripts.clear();
    if (j['event_scripts'] case final Map<String, dynamic> scripts) {
      for (final MapEntry(:key, :value) in scripts.entries) {
        final event = ScriptEvent.values.asNameMap()[key];
        if (event != null && value is String) eventScripts[event] = value;
      }
    }
    lastUpdateCheckMs = j['last_update_check_ms'] as int? ?? 0;
    keymapJson = j['keymap'] is String ? j['keymap'] as String : null;
    keymapSet = j['keymap_set'] is String ? j['keymap_set'] as String : null;
    earlierShortcuts = keymapJson == null &&
        j.containsKey('keymap') &&
        !j.containsKey('start_in_cut');
    keyLayout = j['key_layout'] is String ? j['key_layout'] as String : null;
    keysByPlace = j['keys_by_place'] == true;
    // Absent, or empty from a hand-edited file, means follow the machine —
    // which is what every settings file written before this field existed was
    // already doing.
    final device = j['audio_device'];
    audioDevice = device is String && device.isNotEmpty ? device : null;
    audioOffsetMs = j['audio_offset_ms'] as int? ?? 0;
    touchReturnMs = (j['touch_return_ms'] as int? ?? 250).clamp(0, 2000);
    scrubOnDrag = j['scrub_on_drag'] == true;
    final speeds = j['shuttle_speeds'] ?? j['shuttle_steps'];
    _selectedShuttleSpeeds = speeds is List
        ? Set.unmodifiable(shuttleSpeeds.where(speeds.contains))
        : defaultShuttleSpeeds;
    final step = j['shuttle_step_percent'];
    _shuttleStepPercent = step is int ? step.clamp(1, 3100) : 50;
    shuttleAudio = BridgeShuttleAudio.values.asNameMap()[j['shuttle_audio']] ??
        BridgeShuttleAudio.speech;
    final sharedAs = j['share_name'];
    shareName = sharedAs is String && sharedAs.isNotEmpty ? sharedAs : null;
    // Under a new name: the old one was written as off for everybody, back
    // when off was what a person who had never touched it got.
    final outside = j['share_router'];
    shareOutside = outside is bool ? outside : true;
    final relay = j['share_relay'];
    shareRelay = relay is String && relay.isNotEmpty ? relay : null;
    shareCloud = j['share_cloud'] is! bool || j['share_cloud'] as bool;
    phonesExport = j['phones_export'] is! bool || j['phones_export'] as bool;
    remoteTakes = j['remote_takes'] is! bool || j['remote_takes'] as bool;
    final folders = j['remote_folders'];
    remoteFolders = List.unmodifiable(
        [if (folders is List) ...folders.whereType<String>()]);
    keepRunning = j['keep_running'] == true;
    openAtSignIn = keepRunning && j['open_at_sign_in'] == true;
    notifyExports = j['notify_exports'] is! bool || j['notify_exports'] as bool;
    final codecs = j['added_codecs'];
    addedCodecs = [if (codecs is List) ...codecs.whereType<String>()];
    final (up, down) = (j['share_up_limit'], j['share_down_limit']);
    shareUpLimit = up is int ? up.clamp(0, 10000000) : 0;
    shareDownLimit = down is int ? down.clamp(0, 10000000) : 0;
    shareGive = j['share_give'] is! bool || j['share_give'] as bool;
    shareTake = j['share_take'] is! bool || j['share_take'] as bool;
    final (size, every) = (j['share_size'], j['share_every']);
    shareSize = const [1, 2, 4].contains(size) ? size as int : 1;
    shareEvery = const [1, 2, 4].contains(every) ? every as int : 1;
    onShareFootage?.call();
    extensionSlots.clear();
    final slots = j['extension_slots'];
    if (slots is Map) {
      for (final MapEntry(:key, :value) in slots.entries) {
        if (key is String && value is int) extensionSlots[key] = value;
      }
    }
    extensionFolders.clear();
    final watched = j['extension_folders'];
    if (watched is Map) {
      for (final MapEntry(:key, :value) in watched.entries) {
        if (key is String && value is List) {
          extensionFolders[key] = value.whereType<String>().toList();
        }
      }
    }
    shareHosted.clear();
    final hosted = j['share_hosted'];
    if (hosted is Map) {
      for (final MapEntry(:key, :value) in hosted.entries) {
        if (key is String && value is String) shareHosted[key] = value;
      }
    }
    shareOriginals.clear();
    final originals = j['share_originals'];
    if (originals is List) shareOriginals.addAll(originals.whereType<String>());
    shareWatched.clear();
    final sawEdits = j['share_watched'];
    if (sawEdits is Map) {
      for (final MapEntry(:key, :value) in sawEdits.entries) {
        if (key is! String || value is! Map) continue;
        shareWatched[key] = {
          for (final MapEntry(key: sitting, value: edits) in value.entries)
            if (sitting is String && edits is int) sitting: edits,
        };
      }
    }
    shareMoved.clear();
    final moved = j['share_moved'];
    if (moved is Map) {
      for (final MapEntry(:key, :value) in moved.entries) {
        if (key is String && value is String) shareMoved[key] = value;
      }
    }
    // Absent means the shipped cadence, which is what a file written before the
    // Autosave page existed was already getting. Zero minutes is off and is
    // kept; a negative number is a hand-edited file and reads as off too, since
    // there is no sense in which it could mean anything else.
    autosaveMinutes = (j['autosave_minutes'] as int? ?? 5).clamp(0, 240);
    autosaveKeep = (j['autosave_keep'] as int? ?? 5).clamp(1, 50);
    _readThemes();
    customThemeName =
        j['custom_theme'] is String ? j['custom_theme'] as String : null;
    themedScopes = j['themed_scopes'] == true;
    scopeSetups
      ..clear()
      ..addAll({
        if (j['scope_setups'] case final Map<dynamic, dynamic> setups)
          for (final MapEntry(:key, :value) in setups.entries)
            if (int.tryParse('$key') case final int n when value is Map)
              n: value.cast<String, dynamic>(),
      });
    themedSplash = j['themed_splash'] != false;
    assetBrowser
      ..clear()
      ..addAll({
        'workspaces': <String, dynamic>{},
        if (j['asset_browser'] case final Map saved) ...saved.cast<String, dynamic>(),
      });
    presetBrowser
      ..clear()
      ..addAll({if (j['preset_browser'] case final Map saved) ...saved.cast<String, dynamic>()});
    favouriteEffects
      ..clear()
      ..addAll([
        if (j['favourite_effects'] case final List<dynamic> starred)
          for (final key in starred)
            if (key is String) key,
      ]);
    savedExpressions
      ..clear()
      ..addAll({
        if (j['saved_expressions'] case final Map<dynamic, dynamic> saved)
          for (final MapEntry(:key, :value) in saved.entries)
            if (key is String && value is String) key: value,
      });
    savedExpressionLanguages
      ..clear()
      ..addAll({
        if (j['saved_expression_languages']
            case final Map<dynamic, dynamic> languages)
          for (final MapEntry(:key, :value) in languages.entries)
            if (key is String && value == 'javascript')
              key: BridgeExpressionLanguage.javaScript,
      });
    defaultExpressionLanguage = j['default_expression_language'] == 'rhai'
        ? BridgeExpressionLanguage.rhai
        : BridgeExpressionLanguage.javaScript;
    recentColours
      ..clear()
      ..addAll([
        if (j['recent_colours'] case final List<dynamic> colours)
          for (final c in colours.take(8))
            if (c case [final num r, final num g, final num b])
              [r.toDouble(), g.toDouble(), b.toDouble()],
      ]);
    themedEffectGraphs = j['themed_effect_graphs'] == true;
    showColourMixingRows = j['show_colour_mixing'] == true;
    // Absent means a file written before the size could be chosen: medium.
    curvePlotSize = (j['curve_plot_size'] as num?)?.toDouble() ?? 150;
    presetSaveEffects = j['preset_save_effects'] as bool? ?? true;
    presetSaveKeys = j['preset_save_keys'] as bool? ?? true;
    presetSaveAnimators = j['preset_save_animators'] as bool? ?? true;
    normaliseTargetDb = (j['normalise_target_db'] as num?)?.toDouble() ?? -1;
    fxKeyStrip = j['fx_key_strip'] as bool? ?? true;
    fxKeyStripWidth = (j['fx_key_strip_width'] as num?)?.toDouble() ?? 220;
    themedViewerSurround = j['themed_viewer_surround'] == true;
    smoothZoomedViewer = j['smooth_zoomed_viewer'] == true;
    precomposeMoveAttributes = j['precompose_move_attributes'] as bool? ?? true;
    precomposeAdjustDuration = j['precompose_adjust_duration'] as bool? ?? true;
    precomposeOpenNewComp = j['precompose_open_new_comp'] as bool? ?? false;
    startInCut = j['start_in_cut'] == true;
    lastCompSettings = j['last_comp_settings'] is Map<String, dynamic>
        ? j['last_comp_settings'] as Map<String, dynamic>
        : null;
    captionSettings = j['caption_settings'] is Map<String, dynamic>
        ? j['caption_settings'] as Map<String, dynamic>
        : {};
    pendingCaptionStyles = [
      if (j['caption_styles'] case final List<dynamic> styles)
        ...styles.whereType<Map<String, dynamic>>(),
    ];
    staggerStep = (j['stagger_step'] as num?)?.toInt() ?? 1;
    staggerOrder = LayerStaggerOrder.values.asNameMap()[j['stagger_order']] ??
        LayerStaggerOrder.topDown;
    staggerOverlap = (j['stagger_overlap'] as num?)?.toInt() ?? 0;
    staggerCrossfade = j['stagger_crossfade'] as bool? ?? false;
    // Absent means a file written before the columns were kept: the defaults.
    final columns = j['timeline_columns'];
    timelineColumns = columns is Map<String, dynamic> ? columns : null;
    lastProjectPath = j['last_project_path'] is String
        ? j['last_project_path'] as String
        : null;
    recentProjects.clear();
    final rawRecent = j['recent_projects'];
    if (rawRecent is List) {
      recentProjects
          .addAll(rawRecent.whereType<String>().take(maxRecentProjects));
    }
    // Absent for a settings file written before the welcome screen recorded
    // these: the dates simply read blank until each project is next opened.
    _recentOpened.clear();
    final rawOpened = j['recent_opened'];
    if (rawOpened is Map) {
      rawOpened.forEach((key, value) {
        if (key is String && value is String) _recentOpened[key] = value;
      });
      _pruneRecentOpened();
    }
    // Trimmed on the way in as well as on the way out, so a store written by a
    // build with a longer list does not keep one.
    paletteRecents.clear();
    final rawPalette = j['palette_recents'];
    if (rawPalette is List) {
      paletteRecents
          .addAll(rawPalette.whereType<String>().take(maxPaletteRecents));
    }
    sessions.clear();
    final rawSessions = j['sessions'];
    if (rawSessions is Map) {
      rawSessions.forEach((key, value) {
        if (key is String && value is Map) {
          sessions[key] = SavedSession.fromJson(value.cast<String, dynamic>());
        }
      });
    }
    setupDocks = {...setupDocksFromJson(j['setup_docks'])};
    dockSetup = j['dock_setup'] is String ? j['dock_setup'] as String : null;
    videoMonitors = {
      if (j['video_monitors'] case final Map monitors)
        for (final e in monitors.entries)
          if (e.key is String &&
              e.value is List &&
              const [4, 5].contains((e.value as List).length) &&
              (e.value as List).every((n) => n is num))
            e.key as String: [
              for (final n in e.value as List) (n as num).toDouble()
            ],
    };
    windowPlacements.clear();
    final rawWindows = j['windows'];
    if (rawWindows is Map) {
      rawWindows.forEach((key, value) {
        if (key is String && value is Map) {
          final p = WindowPlacement.fromJson(value.cast<String, dynamic>());
          if (p != null) windowPlacements[key] = p;
        }
      });
    }
    if (!(groupOf(dock, Panel.project.pane())?.stacked ?? false)) {
      activatePanelTab(dock, Panel.project);
    }
    recompose();
  }

  void load() {
    libraryHome = _homeOnFile();
    try {
      libraryUseHome(home: libraryHome);
    } catch (_) {
      // No engine to tell, as in a test.
    }
    // The user's own workspaces and themes are their own files, so they are
    // read whether or not there is a settings file to read.
    loadUserWorkspaces();
    _readThemes();
    tickMatchingPreset();
    _sweepBeside(storeFile().parent);
    try {
      final f = storeFile();
      if (!f.existsSync()) {
        // Nothing on file for this machine: that, and only that, is a first
        // run. A corrupt file below is *not* — it belongs to somebody who has
        // used Lumit already, and losing their settings is enough of an insult
        // without being asked to introduce themselves again.
        firstRunDone = false;
        tourDone = false;
        usageNoticeSeen = false;
        return;
      }
      final j = whenFree(() => jsonDecode(f.readAsStringSync()));
      if (j is Map<String, dynamic>) {
        _keysRead = {
          ...j.keys,
          for (final under in j.values)
            if (under is Map<String, dynamic>) ...under.keys,
        };
        final moved = _writeOutThemes(j['custom_themes']);
        applyJson(j, launch: true);
        // The settings stop holding them, so this happens once.
        if (moved || _merged) save();
      }
    } catch (error) {
      if (_damaged(error)) setAside(storeFile(), () => l10n.settingsReset);
    } finally {
      _readyLooks();
      _onFile = _asRead(toJson());
    }
  }

  bool _merged = false;

  Map<String, dynamic>? _onFile;
  Set<String> _keysRead = const {};

  static Map<String, dynamic> _asRead(Map<String, dynamic> json) =>
      jsonDecode(jsonEncode(json)) as Map<String, dynamic>;

  static Map<String, dynamic> _withOtherWindows(Map<String, dynamic> mine,
      Map<String, dynamic> was, Map<String, dynamic> file, Set<String> keysRead) {
    const inside = {'interface', 'performance', 'asset_browser', 'workspaces'};
    return {
      for (final MapEntry(:key, :value) in mine.entries)
        key: switch ((value, was[key], file[key])) {
          _ when !file.containsKey(key) => value,
          (
            final Map<String, dynamic> now,
            final Map<String, dynamic> then,
            final Map<String, dynamic> there
          )
              when inside.contains(key) =>
            _withOtherWindows(now, then, there, keysRead),
          _ when jsonEncode(value) == jsonEncode(was[key]) => file[key],
          (
            final Map<String, dynamic> now,
            final Object? then,
            final Map<String, dynamic> there
          )
              when _keptByItem.contains(key) =>
            _itemsOfBoth(now, then is Map ? then : const {}, there),
          (
            final List<dynamic> now,
            final Object? then,
            final List<dynamic> there
          )
              when _keptByItem.contains(key) =>
            _itemsOfBoth(
              {for (final item in now) jsonEncode(item): item},
              {
                if (then is List)
                  for (final item in then) jsonEncode(item): item
              },
              {for (final item in there) jsonEncode(item): item},
            ).values.toList(),
          _ => value,
        },
      for (final MapEntry(:key, :value) in file.entries)
        if (!mine.containsKey(key) &&
            !was.containsKey(key) &&
            !keysRead.contains(key))
          key: value,
    };
  }

  static const _keptByItem = {
    'caption_styles',
    'event_scripts',
    'extension_folders',
    'extension_slots',
    'favourite_effects',
    'midi_mappings',
    'palette_recents',
    'preset_docks',
    'recent_colours',
    'recent_opened',
    'recent_projects',
    'remote_folders',
    'saved_expression_languages',
    'saved_expressions',
    'share_hosted',
    'scope_setups',
    'sessions',
    'setup_docks',
    'share_moved',
    'share_originals',
    'share_watched',
    'video_monitors',
    'windows',
  };

  static Map<String, dynamic> _itemsOfBoth(Map<String, dynamic> mine,
      Map<dynamic, dynamic> was, Map<String, dynamic> file) {
    bool kept(String key) =>
        was.containsKey(key) && jsonEncode(mine[key]) == jsonEncode(was[key]);
    return {
      for (final MapEntry(:key, :value) in mine.entries)
        if (!kept(key))
          key: value
        else if (file.containsKey(key))
          key: file[key],
      for (final MapEntry(:key, :value) in file.entries)
        if (!mine.containsKey(key) && !was.containsKey(key)) key: value,
    };
  }

  /// Themes kept in the settings, from before each was a file, written out
  /// the first time there is no themes folder. A name already taken by a
  /// file is numbered, never written over. True when there were any.
  bool _writeOutThemes(Object? kept) {
    _themesKept = null;
    final folder = themesFolder();
    if (kept is! List || kept.isEmpty) return false;
    if (Directory(folder).existsSync()) return _joinThemes(kept, folder);
    // Written beside the folder and moved in whole, so a failure leaves no
    // folder and the next start tries again.
    final half = Directory('$folder.moving');
    try {
      if (half.existsSync()) half.deleteSync(recursive: true);
      half.createSync(recursive: true);
      for (final entry in kept) {
        if (entry is! Map) continue;
        final theme = CustomTheme.fromJson(entry.cast<String, dynamic>());
        if (theme != null) writeThemeFileInto(half.path, theme);
      }
      half.renameSync(folder);
      return true;
    } on FileSystemException {
      try {
        half.deleteSync(recursive: true);
      } on FileSystemException {
        // Left for the next try to clear.
      }
      _themesKept = kept;
      _themesKeptFor = folder;
      return false;
    }
  }

  /// Themes kept in the settings when a themes folder is there already, as
  /// when the library brought one from another computer before these were
  /// moved: each joins it, an identical one is skipped and a name already
  /// taken is numbered, so none is written over or lost.
  bool _joinThemes(List<dynamic> kept, String folder) {
    final there = {for (final t in customThemes) t.name: t};
    try {
      for (final entry in kept) {
        if (entry is! Map) continue;
        final read = CustomTheme.fromJson(entry.cast<String, dynamic>());
        if (read == null) continue;
        var theme = read;
        final same = there[read.name];
        if (same != null) {
          if (jsonEncode(same.toJson()) == jsonEncode(read.toJson())) continue;
          var n = 2;
          while (there.containsKey('${read.name} $n')) {
            n++;
          }
          theme = read.renamed('${read.name} $n');
        }
        writeThemeFileInto(folder, theme);
        there[theme.name] = theme;
      }
      return true;
    } on FileSystemException {
      _themesKept = kept;
      _themesKeptFor = folder;
      return false;
    }
  }

  /// Themes still kept in the settings, because writing them out failed,
  /// and the themes folder they are for. Read and written back there until
  /// a later start moves them all.
  List<dynamic>? _themesKept;
  String? _themesKeptFor;
  bool get _keepingThemes =>
      _themesKept != null && _themesKeptFor == themesFolder();

  bool _backgroundSaves = false;
  bool _owed = false;
  int _pendingTries = 0;
  Future<void>? _saving;

  Future<void> save({int tries = _freeTries}) {
    _sessionSoon?.cancel();
    _sessionSoon = null;
    if (!_backgroundSaves) {
      try {
        _onFile = _write(_snapshot(tries));
        _owed = false;
      } catch (_) {
        _owed = true;
      }
      return Future.value();
    }
    _pendingTries = max(_pendingTries, tries);
    return _saving ??= Future.microtask(_writePending);
  }

  _WorkspaceWrite _snapshot(int tries) => (
    path: storeFile().path,
    current: toJson(),
    previous: _onFile,
    keysRead: _keysRead,
    tries: tries,
    waits: _backgroundSaves,
  );

  Future<void> _writePending() async {
    while (_pendingTries > 0) {
      final tries = _pendingTries;
      _pendingTries = 0;
      try {
        _onFile = await compute(_write, _snapshot(tries));
        _owed = false;
      } catch (_) {
        _owed = true;
      }
    }
    _saving = null;
  }

  static Map<String, dynamic> _write(_WorkspaceWrite update) {
    final f = File(update.path);
    f.parent.createSync(recursive: true);
    final mine = _asRead(update.current);
    final lock = File('${f.path}.lock');
    final held = _claim(lock, update.tries, waits: update.waits);
    try {
      final was = update.previous;
      final there =
          was != null && f.existsSync() ? _onDisk(f, update.tries) : null;
      final whole = was != null && there is Map<String, dynamic>
          ? _withOtherWindows(mine, was, there, update.keysRead)
          : mine;
      writeWhole(f, const JsonEncoder.withIndent('  ').convert(whole),
          tries: update.tries);
      return mine;
    } finally {
      if (held) _release(lock);
    }
  }

  static bool _claim(File lock, int tries, {required bool waits}) {
    final waited = Stopwatch()..start();
    while (tries > 0 && !kIsWeb) {
      try {
        lock.createSync(exclusive: true);
        return true;
      } on FileSystemException {
        final old = DateTime.now().subtract(_lockLasts);
        var held = false;
        try {
          held = !lock.lastModifiedSync().isBefore(old);
          if (!held) lock.deleteSync();
        } on FileSystemException {
          // Whoever held it has just let go, or still has it.
        }
        if (!held || !waits || waited.elapsed > _lockLasts) tries--;
        sleep(_freeWait);
      }
    }
    return false;
  }

  static void _release(File lock) {
    try {
      whenFree(lock.deleteSync);
    } on FileSystemException {
      // A later save clears it.
    }
  }

  static Object? _onDisk(File f, int tries) {
    try {
      return whenFree(() => jsonDecode(f.readAsStringSync()), tries: tries);
    } catch (error) {
      if (_damaged(error)) return null;
      rethrow;
    }
  }

  // --- Project thumbnails ---------------------------------------------------
  //
  // The picture of a project as it looked when it was last saved, shown on the
  // welcome screen's recent rows.
  //
  // **It lives beside the settings file, not inside the `.lum`.** It is this
  // machine's snapshot of the user's own work, rewritten on every save, and a
  // project handed to somebody else has no business carrying a still of the
  // sender's screen into their copy. Beside the store also means the test
  // redirect above covers it for nothing: a `flutter test` run writes its
  // thumbnails into the same scratch folder its settings go to.

  /// How many pixels across a project thumbnail is captured at, whichever road
  /// takes it.
  ///
  /// The welcome row draws it 64 wide, so this is that at 200 % and no more: a
  /// picture nobody will ever see at full size is bytes on somebody's disk,
  /// milliseconds on every save, and — on the engine's road — pixels crossing
  /// the bridge that nothing will look at.
  static const int projectThumbnailPixels = 128;

  /// The folder the thumbnails live in — `%APPDATA%\lumit\thumbnails` in the
  /// application, the scratch folder under [storeOverride] in a test.
  static Directory thumbnailDir() => Directory(
        '${storeFile().parent.path}${Platform.pathSeparator}thumbnails',
      );

  /// The key a project's thumbnail is filed under: a digest of its path, so no
  /// part of a user's folder names reaches the file system here and two
  /// projects both called `Untitled.lum` keep their own picture.
  ///
  /// The path is folded to one spelling first — back-slashes forward, and lower
  /// case on Windows, where `C:\Work\a.lum` and `c:/work/A.LUM` are one file —
  /// so a project saved through the picker and the same project listed on a
  /// recent row land on the same key rather than on two.
  static String thumbnailKey(String path) {
    final forward = path.replaceAll('\\', '/');
    final folded = Platform.isWindows ? forward.toLowerCase() : forward;
    return sha1.convert(utf8.encode(folded)).toString();
  }

  /// Where the project at [path] keeps its thumbnail. The file may not exist:
  /// a project not saved since the feature landed, or one whose picture failed
  /// to capture, simply has none, and the row draws its placeholder.
  static File thumbnailFile(String path) => File(
        '${thumbnailDir().path}${Platform.pathSeparator}'
        '${thumbnailKey(path)}.png',
      );

  /// File [png] as the project's thumbnail, replacing whatever was there.
  ///
  /// Best-effort, like every other write in this class: a read-only appdata
  /// folder or a full disk costs the user a placeholder on one row, and must
  /// never cost them a save.
  static void writeThumbnail(String path, Uint8List png) {
    try {
      final f = thumbnailFile(path);
      f.parent.createSync(recursive: true);
      f.writeAsBytesSync(png);
    } catch (_) {}
  }

  /// The engine's own picture of [comp] at [frame] as a PNG — the road that
  /// needs no Viewer.
  ///
  /// **A field rather than a function**, so a test can put its own picture here:
  /// no widget test has a graphics adapter to render one on, and the wiring is
  /// what those tests are about.
  static Future<Uint8List?> Function(CompositionReference comp, int frame)
      compThumbnailPng = compStillPng;

  /// The engine's picture of [comp] at [frame], its longer side no more than
  /// [maxEdge], for whoever asked to draw and then dispose of. Null on a
  /// machine with nothing to draw it on.
  static Future<Image?> compStill(CompositionReference comp, int frame,
      {int maxEdge = projectThumbnailPixels}) async {
    final still =
        await landed(() => comp.thumbnail(frame: frame, maxEdge: maxEdge));
    if (still == null || still.width == 0 || still.height == 0) return null;
    final decoded = Completer<Image>();
    decodeImageFromPixels(still.rgba, still.width, still.height,
        PixelFormat.rgba8888, decoded.complete);
    return decoded.future;
  }

  static Future<Uint8List?> compStillPng(CompositionReference comp, int frame,
      {int maxEdge = projectThumbnailPixels}) async {
    final image = await compStill(comp, frame, maxEdge: maxEdge);
    if (image == null) return null;
    // RGBA in, PNG out, both through `dart:ui` — the same encoder the Viewer's
    // own photograph goes through, so the two roads file the same kind of file.
    try {
      final png = await image.toByteData(format: ImageByteFormat.png);
      return png?.buffer.asUint8List();
    } finally {
      image.dispose();
    }
  }

  /// File the engine's picture of [comp] at [frame] as the thumbnail of the
  /// project at [path]. Best-effort throughout: a machine with no graphics
  /// adapter, a comp that will not draw and an unwritable folder all cost one
  /// row its picture, which is a state the row is built for.
  static Future<void> fileCompThumbnail(String path, CompositionReference comp,
      {int frame = 0}) async {
    try {
      final png = await compThumbnailPng(comp, frame);
      if (png != null) writeThumbnail(path, png);
    } catch (_) {}
  }
}

class ThemeChoice {
  final LumitColorScheme? scheme;
  final String? customName;

  const ThemeChoice.builtIn(LumitColorScheme this.scheme) : customName = null;
  const ThemeChoice.custom(String this.customName) : scheme = null;

  String get label => scheme?.label ?? customName!;

  /// The heading this choice sits under. Light and dark first because that is
  /// what anyone is choosing by; the user's own last, because they are theirs.
  String get group => scheme == null
      ? l10n.custom
      : scheme!.mode == ThemeMode2.light
          ? l10n.schemeLight
          : l10n.schemeDark;

  @override
  bool operator ==(Object other) =>
      other is ThemeChoice &&
      other.scheme == scheme &&
      other.customName == customName;

  @override
  int get hashCode => Object.hash(scheme, customName);
}

typedef _WorkspaceWrite = ({
  String path,
  Map<String, dynamic> current,
  Map<String, dynamic>? previous,
  Set<String> keysRead,
  int tries,
  bool waits,
});
